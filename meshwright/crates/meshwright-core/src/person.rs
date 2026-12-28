//! Parametric rigged adult person (`mw.person`, slice 61).
//!
//! Runtime pipeline:
//! 1. Decode embedded `person_body.bin.z` once via `OnceLock`.
//! 2. Blend base cage + 125 joints across the 8 lever tables (`age`, `weight`, `muscle`,
//!    `height`, `head`, `frame`, `bust`, `firmness`).
//! 3. Apply procedural body rules (`hips`, `eyes`, `old_face`, `hunch`, `gravity`).
//! 4. Subdivide the 1,621-point, 1,606-face smooth cage to `detail` (`low`=0, `medium`=1, `high`=2)
//!    and ground the subdivided surface exactly to `y = 0`.
//! 5. Compute bone heat on the 1,621-point cage using `crate::auto_skin::vertex_weights`,
//!    subdivide those weights through the exact same Catmull-Clark stencils (`S_L @ W`),
//!    and attach them via `PolyCage::cage_skin` while keeping `SkinBinding::Auto`.

#[path = "person_feet.rs"]
mod feet;
#[path = "person_pregnancy.rs"]
mod pregnancy;
#[path = "person_hands.rs"]
pub(crate) mod hands;
#[path = "person_kneel.rs"]
pub(crate) mod kneel;
pub use kneel::kneel_support;
pub use hands::{hand_distance, hands_intersect};

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, OnceLock};

use serde::{Deserialize, Serialize};

use crate::auto_skin::{pack4, segment_closest};
use crate::material::{BaseMaterial, MaterialSpec};
use crate::math::{round4, Aabb, Color, RigidTransform, Vec3};
use crate::morph::{MorphSource, MorphSpec, ResolvedMorphTarget};
use crate::outline::OutlineOverride;
use crate::person_data::{anatomy_data, body_data, PersonBodyData, SexAnatomyPatch, SexData};
use crate::person_rules::{
    apply_ccgen_patch, apply_engine_anatomy_polish, apply_eyes, apply_female_hole_border_smooth,
    apply_gravity, apply_hips, apply_hunch,
    apply_lean_rule, apply_legs_rule, apply_old_body, apply_old_face, apply_overweight_rule,
    apply_penis_dial_and_region, apply_region_dials, cage_stretch, expand_and_validate_regions,
    female_gravity_collar_faces, male_gravity_collar_pts, place_smooth_cap_center,
    LeverValues, RegionDial, SelfCheckReport, StretchReport,
};
use crate::rig::{PartSkinData, Skeleton, SkinBinding};
use crate::rig_bind::deform_bones;
use crate::scene::{
    validate_finite, validate_name, Asset, Group, MeshNode, Part, PartGameMeta, PartKind, PartMesh,
    Primitive, SceneNode, Triangle,
};
use crate::style::StyleKind;
use crate::subdiv::{
    triangulate_poly_mesh_with_indices_and_uv_mask, PolyCage, PolyFace, PolyMesh,
};
use crate::toon::DetailTag;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PersonSex {
    Male,
    Female,
}

impl PersonSex {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "m" | "male" | "man" => Ok(Self::Male),
            "f" | "female" | "woman" => Ok(Self::Female),
            other => Err(format!(
                "sex: unknown value {other:?}; choose \"male\" (\"m\") or \"female\" (\"f\")"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Male => "male",
            Self::Female => "female",
        }
    }

    pub fn is_male(self) -> bool {
        matches!(self, Self::Male)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PersonDetail {
    Low,
    Medium,
    High,
}

impl PersonDetail {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "low" => Ok(Self::Low),
            "medium" => Ok(Self::Medium),
            "high" => Ok(Self::High),
            other => Err(format!(
                "detail: unknown value {other:?}; choose \"low\", \"medium\", or \"high\""
            )),
        }
    }

    pub fn levels(self) -> usize {
        match self {
            Self::Low => 0,
            Self::Medium => 1,
            Self::High => 2,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

/// Pre-subdivided cage-level skin weights carried on `PolyCage` so `build_scene_tree` skips
/// expensive level-2 bone heat while preserving `SkinBinding::Auto` semantics.
#[derive(Debug, Clone, PartialEq)]
pub struct CageSkinWeights {
    pub bone_names: Vec<String>,
    pub tri_joints: Vec<[[u16; 4]; 3]>,
    pub tri_weights: Vec<[[f32; 4]; 3]>,
}

/// Anchor tying a crotch-only / non-shared surface point (`_BODY_POINT >= body_point_count`)
/// back to the shared body numbering (`0..body_point_count`) so callers can follow all points
/// across `anatomy=False` and `anatomy=True`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PointAnchor {
    /// Surface point index (`_POINT`) of this crotch-only point.
    pub point: u32,
    /// Its `_BODY_POINT` id (`>= body_point_count`).
    pub body_point: u32,
    /// Single nearest shared body point id (`0..body_point_count`).
    pub nearest_body_point: u32,
    /// Distance (mm) from this point to the nearest point on the shared body triangle.
    pub distance_mm: f64,
    /// Three shared body point ids (`0..body_point_count`) of the nearest shared body triangle.
    pub body_points: [u32; 3],
    /// Barycentric weights `[w0, w1, w2]` summing to 1.0 on that shared body triangle.
    pub weights: [f64; 3],
    /// Residual world offset `[dx, dy, dz]` (metres) from the barycentric anchor to this point.
    pub offset: [f64; 3],
}

/// Shared body surface point (`0..body_point_count`) that shifts by more than `1.0 mm`
/// between `anatomy=False` and `anatomy=True` because the genital junction reshapes the pubis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MovedByAnatomy {
    pub body_point: u32,
    pub distance_mm: f64,
}

fn default_anatomy_default_on() -> String {
    "on".to_string()
}

/// Stage 4f: each breast's shape dials as built (0.5 is the default shape; `size` is the side's
/// size against the pair's, `lift_m` and `turn_deg` its own height and outward turn).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BustShapeReport {
    pub left: crate::person_rules::BustShape,
    pub right: crate::person_rules::BustShape,
}

/// Additive metadata reported under `report["person"]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PersonReport {
    #[serde(default)]
    pub pregnancy: f64,
    /// Greatest forward change from this body's neutral abdomen, in mm.
    #[serde(default)]
    pub belly_projection_mm: f64,
    pub sex: String,
    pub anatomy: bool,
    #[serde(default = "default_anatomy_default_on")]
    pub anatomy_default: String,
    pub detail: String,
    pub age: f64,
    pub height_m: f64,
    pub weight: f64,
    pub muscle: f64,
    pub frame: f64,
    pub hips: f64,
    #[serde(default)]
    pub legs: f64,
    pub head: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bust: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub firmness: Option<f64>,
    /// Stage 4f: the shape dials as built, when any leaves its default.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub bust_shape: Option<BustShapeReport>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub penis: Option<f64>,
    pub hunch: f64,
    pub cage_points: usize,
    pub cage_faces: usize,
    pub surface_points: usize,
    #[serde(default)]
    pub hand_triangles: BTreeMap<String, usize>,
    #[serde(default)]
    pub hand_checks: Vec<hands::HandCheck>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kneel_checks: Vec<kneel::KneelCheck>,
    pub body_point_count: usize,
    pub crotch_point_count: usize,
    /// First `_BODY_POINT` ID used by the smooth crotch cap when `anatomy=False` (placed right
    /// after the last anatomy `_BODY_POINT` of the same sex so no `_BODY_POINT` number ever
    /// refers to two different places across `anatomy=False` and `anatomy=True`).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub smooth_cap_body_point_start: Option<u32>,
    pub point_attribute: String,
    pub body_point_attribute: String,
    pub point_order: String,
    #[serde(skip_serializing_if = "BTreeMap::is_empty", default)]
    pub morph_errors_mm: BTreeMap<String, f64>,
    pub self_check: SelfCheckReport,
    pub stretch: StretchReport,
    /// Advice entries for any whole-body or region dial pulled past the human range (stage 3).
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub beyond_human: Vec<BeyondHumanAdvice>,
    /// Advice for dials ignored with the selected anatomy or sex.
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub advice: Vec<String>,
    /// Per-point barycentric anchors for crotch-only points (written to `points.json` and
    /// `Person.crotch_anchors`, skipped from `report.json` to keep reports compact).
    #[serde(skip)]
    pub crotch_anchors: Vec<PointAnchor>,
    /// Shared body points (`0..body_point_count`) moved > 1.0 mm by `anatomy=True`
    /// (written to `points.json` as `moved_by_anatomy`, skipped from `report.json`).
    #[serde(skip)]
    pub moved_by_anatomy: Vec<MovedByAnatomy>,
    /// Outer surface points of the smooth convex genital garment envelope (anatomy=True only;
    /// skipped from `report.json`, used by `follow_skin` bind push-out so garments drape over
    /// one smooth rounded mass joined to pubis, groin, and inner thighs).
    #[serde(skip)]
    pub genital_envelope_pts: Vec<Vec3>,
    /// Interior sagittal anchor `(x_half, y_anc, z_anc)` of the genital envelope (`anatomy=True`).
    #[serde(skip)]
    pub genital_envelope_anchor: Option<Vec3>,
    /// Stage 4d Item 2: nipple & areola summary (adults with `anatomy=True` only).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub nipple: Option<NippleReport>,
    /// Internal conformal nipple/areola mesh spec when anatomy is enabled.
    #[serde(skip)]
    pub nipple_spec: Option<Arc<NippleMeshSpec>>,
    /// Stage 4d Item 2: adult raised nipple domes `(center, normal, radius_m, projection_m)` for
    /// garment clearance push-out so fitted tops have 0 nipple points outside.
    #[serde(skip)]
    pub nipple_domes: Vec<(Vec3, Vec3, f64, f64)>,
    /// Slice 71 (F1): procedural eyeballs, teeth arches, and tongue mesh spec.
    #[serde(skip)]
    pub face_spec: Option<Arc<crate::person_head::PersonFaceMeshSpec>>,
    /// Slice 71 (F1): additive `report["person"]["face"]` summary.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub face: Option<FaceReport>,
    /// Slice 68 Item 3: per-key morph statistics keyed by target name (body + bound parts).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub keys: BTreeMap<String, crate::morph::PersonKeyReportEntry>,
    /// Slice 68 Item 3: per-key mirror asymmetry (mm) computed on the body's surface mirror map.
    #[serde(skip)]
    pub key_asymmetry_mm: BTreeMap<String, f64>,
    /// Slice 68 Item 4: per-key largest rig bone head offset (mm) at weight 1.
    #[serde(skip)]
    pub key_max_joint_offset_mm: BTreeMap<String, f64>,
    /// Slice 68 Item 4: per-key rig bone head offsets in metres (bone parent space), exported on
    /// the skinned mesh as `extras.joint_offsets` (omitting bones < 0.05 mm and empty keys).
    #[serde(skip)]
    pub key_joint_offsets: BTreeMap<String, BTreeMap<String, [f64; 3]>>,
    /// Slice 74 (F3): ordered list of active expression/speech key names for `report["person"]["face"]["expressions"]`.
    #[serde(skip)]
    pub expression_names: Vec<String>,
}

/// Per-eye frame in the `Head` bone's local coordinate frame (Slice 74 Item 2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FaceRigEye {
    pub bone: String,
    pub center: [f64; 3],
    pub forward: [f64; 3],
    pub up: [f64; 3],
    pub radius_m: f64,
}

/// Jaw bone endpoints in the `Head` bone's local coordinate frame (Slice 74 Item 2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FaceRigJaw {
    pub bone: String,
    pub center: [f64; 3],
    pub tip: [f64; 3],
}

/// Gaze rotation limits in degrees (Slice 74 Item 2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FaceRigLimits {
    pub yaw_deg: f64,
    pub pitch_up_deg: f64,
    pub pitch_down_deg: f64,
}

/// Upper-eyelid follow coupling for downward eye pitch (Slice 74 Item 2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FaceRigLidFollow {
    pub ratio: f64,
    pub pitch_down_max_deg: f64,
    pub morph_left: String,
    pub morph_right: String,
}

/// Eye and jaw look-at rig geometry in the `Head` bone's frame (`report["person"]["face"]["rig"]`
/// and `p.face_rig`, Slice 74 Item 2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FaceRigReport {
    pub head_bone: String,
    pub left_eye: FaceRigEye,
    pub right_eye: FaceRigEye,
    pub jaw: FaceRigJaw,
    pub limits: FaceRigLimits,
    pub safe_clamp: FaceRigLimits,
    pub upper_lid_follow: FaceRigLidFollow,
}

/// Serializable F1/F3 face summary on `report["person"]["face"]` (Slices 71 & 74).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FaceReport {
    pub eye_radius_mm: f64,
    pub ipd_mm: f64,
    pub eye_clearance_mm: f64,
    pub gaze_clamp_yaw_deg: f64,
    pub gaze_clamp_pitch_up_deg: f64,
    pub gaze_clamp_pitch_down_deg: f64,
    pub rest_pupil_visible: f64,
    pub rest_iris_visible: f64,
    pub teeth_visible_at_rest: f64,
    pub ear_standoff_mm: f64,
    pub ear_groove_depth_mm: f64,
    pub ear_lobe_free_mm: f64,
    pub ear_height_mm: f64,
    pub face_map_islands: usize,
    pub bones: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub expressions: Vec<crate::person_expr::FaceExpressionReport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rig: Option<FaceRigReport>,
}

/// Build the eye/jaw look-at rig description in the `Head` bone's local coordinate frame
/// (`report["person"]["face"]["rig"]` and `p.face_rig`, Slice 74 Item 2).
pub fn build_face_rig_report(plan: &PersonPlan, skel: &Skeleton) -> Option<FaceRigReport> {
    let fs = plan.face_spec.as_ref()?;
    let head_bi = skel.bone_index("Head")?;
    let le_bi = skel.bone_index("LeftEye")?;
    let re_bi = skel.bone_index("RightEye")?;
    let jaw_bi = skel.bone_index("Jaw")?;

    let head_origin = skel.bones[head_bi].head;
    let r6 = |v: f64| (v * 1_000_000.0).round() / 1_000_000.0;
    let v3 = |p: Vec3| [r6(p.x), r6(p.y), r6(p.z)];
    let norm_or = |v: Vec3, fallback: Vec3| {
        let l = v.length();
        if l > 1e-9 {
            v.scale(1.0 / l)
        } else {
            fallback
        }
    };

    let le_b = &skel.bones[le_bi];
    let re_b = &skel.bones[re_bi];
    let jaw_b = &skel.bones[jaw_bi];
    let up = norm_or(plan.head_meta.head_ey, Vec3::new(0.0, 1.0, 0.0));
    let le_fwd = norm_or(le_b.tail.sub(le_b.head), Vec3::new(0.0, 0.0, 1.0));
    let re_fwd = norm_or(re_b.tail.sub(re_b.head), Vec3::new(0.0, 0.0, 1.0));

    Some(FaceRigReport {
        head_bone: "Head".to_string(),
        left_eye: FaceRigEye {
            bone: "LeftEye".to_string(),
            center: v3(le_b.head.sub(head_origin)),
            forward: v3(le_fwd),
            up: v3(up),
            radius_m: r6(fs.eye_radius_m),
        },
        right_eye: FaceRigEye {
            bone: "RightEye".to_string(),
            center: v3(re_b.head.sub(head_origin)),
            forward: v3(re_fwd),
            up: v3(up),
            radius_m: r6(fs.eye_radius_m),
        },
        jaw: FaceRigJaw {
            bone: "Jaw".to_string(),
            center: v3(jaw_b.head.sub(head_origin)),
            tip: v3(jaw_b.tail.sub(head_origin)),
        },
        limits: FaceRigLimits {
            yaw_deg: crate::anim::EYE_GAZE_LIMIT_YAW_DEG,
            pitch_up_deg: crate::anim::EYE_GAZE_LIMIT_PITCH_UP_DEG,
            pitch_down_deg: crate::anim::EYE_GAZE_LIMIT_PITCH_DOWN_DEG,
        },
        safe_clamp: FaceRigLimits {
            yaw_deg: round4(fs.gaze_clamp_yaw_deg),
            pitch_up_deg: round4(fs.gaze_clamp_pitch_up_deg),
            pitch_down_deg: round4(fs.gaze_clamp_pitch_down_deg),
        },
        upper_lid_follow: FaceRigLidFollow {
            ratio: round4(crate::anim::UPPER_LID_FOLLOW_RATIO),
            pitch_down_max_deg: crate::anim::EYE_GAZE_LIMIT_PITCH_DOWN_DEG,
            morph_left: "blinkLeft".to_string(),
            morph_right: "blinkRight".to_string(),
        },
    })
}

/// Serializable nipple & areola summary on `report["person"]["nipple"]` (Stage 4d Item 2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NippleReport {
    pub areola_size: f64,
    pub nipple_size: f64,
    pub nipple_projection: f64,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub nipple_ratio: Option<f64>,
    pub areola_diameter_mm: f64,
    pub nipple_diameter_mm: f64,
    pub nipple_projection_mm: f64,
    /// Stage 4e: how far below the breast's apex the nipple sits, along the skin.
    #[serde(default)]
    pub site_drop_mm: f64,
    pub areola_color: String,
    pub nipple_color: String,
}

/// Internal specification for building the conformal circular nipple/areola `PartMesh` in
/// `scene.rs` once the active `StyleKind` is known (raised 3D form in `realistic`/`painted`/
/// `neutral`, flat colour shape in `toon`/`flat`).
#[derive(Debug, Clone, PartialEq)]
pub struct NippleMeshSpec {
    pub areola_radius_m: f64,
    pub nipple_radius_m: f64,
    pub nipple_projection_m: f64,
    pub areola_color: Color,
    pub nipple_color: Color,
    /// Stage 4e: the skin's own colour, which a realistic areola fades into at its edge.
    pub skin_color: Color,
    /// Stage 4e: how far below the breast's apex the nipple sits, along the skin. A heavy
    /// breast carries its nipple on the lower pole, where it points down and forward.
    pub site_drop_m: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BeyondHumanAdvice {
    pub dial: String,
    pub value: f64,
    pub range: String,
}

#[derive(Debug, Clone)]
pub struct PersonParams {
    pub pregnancy: f64,
    pub sex: PersonSex,
    pub levers: LeverValues,
    /// When true (`hunch` was omitted), auto-derive mild kyphosis above age 50 and apply
    /// stage-2 `apply_old_body` + extra age sag. When false (explicit `hunch` given), keep
    /// exact reference parity.
    pub auto_age: bool,
    pub height_m: Option<f64>,
    pub anatomy: bool,
    pub anatomy_default: String,
    /// Stage 4d Item 2: adult nipple & areola dials (defaults 0.5; colours derived from skin tone).
    pub areola_size: f64,
    pub nipple_size: f64,
    pub nipple_projection: f64,
    pub nipple_ratio: Option<f64>,
    pub areola_color: Option<Color>,
    pub nipple_color: Option<Color>,
    /// Stage 4e: `areola_size`, `nipple_size`, `nipple_projection` left unset by the caller.
    /// An unset dial grows with the bust; a dial that was given is taken as it stands.
    pub nipple_auto: [bool; 3],
    pub gravity: bool,
    pub detail: PersonDetail,
    pub color: Color,
    pub material: Option<MaterialSpec>,
    pub name: String,
    /// Per-point cage offsets `(point_index, delta_m)` applied before subdivision.
    pub cage_moves: Vec<(usize, Vec3)>,
    /// Per-point surface offsets `(point_index, delta_m)` applied after subdivision.
    pub surface_moves: Vec<(usize, Vec3)>,
    /// Optional per-region procedural pulls (`size`, `width`, `length`, `depth`, `girth`, `move`).
    pub regions: BTreeMap<String, RegionDial>,
    /// Caller-level adult-only advice strings collected during argument handling.
    pub advice: Vec<String>,
}

/// Default auto-hunch from age when `hunch` is omitted: 0 at 45 and below, rising smoothly
/// (~0.18 at 65, ~0.24 at 70, ~0.41 at 85, ~0.48 at 90) so elderly posture reads unmistakably
/// without compressing the front chest into a hard crease.
pub fn auto_hunch_for_age(age: f64) -> f64 {
    if age <= 45.0 {
        0.0
    } else {
        let t = ((age - 45.0) / 45.0).clamp(0.0, 1.0);
        (0.48 * t.powf(1.30)).clamp(0.0, 0.50)
    }
}

fn age_sag_scale(age: f64, auto_age: bool) -> f64 {
    if !auto_age {
        return 1.0;
    }
    // Young adults (<= 27) stay firm and high (zero gravity droop so heavy young reads young!).
    if age <= 27.0 {
        return 0.0;
    }
    if age <= 45.0 {
        let t = ((age - 27.0) / 18.0).clamp(0.0, 1.0);
        let s = t * t * (3.0 - 2.0 * t);
        return 0.85 * s;
    }
    let t = ((age - 45.0) / 40.0).clamp(0.0, 1.0);
    let s = t * t * (3.0 - 2.0 * t);
    0.85 + 0.70 * s
}

/// Interpolate the young adult stature targets before blending to the base at 25.
fn who_stature_for_age(sex: PersonSex, age: f64) -> f64 {
    let (h18, h25) = match sex {
        PersonSex::Male => (1.749, 1.7492),
        PersonSex::Female => (1.606, 1.6058),
    };
    h18 + ((age - 18.0) / 7.0) * (h25 - h18)
}

pub(crate) fn validate_age(age: f64) -> Result<(), String> {
    validate_finite("age", age)?;
    if age < 18.0 {
        return Err(format!("person: people are adults, age 18 or more (got {age})"));
    }
    Ok(())
}

impl PersonParams {
    /// Validate adult inputs (rejecting ages below 18,
    /// non-positive region factors, unknown region names, non-finite numbers) and return
    /// `beyond_human` advice entries for any dial pulled past the human range.
    pub fn validate(&mut self) -> Result<Vec<BeyondHumanAdvice>, String> {
        validate_name("name", &self.name)?;
        let mut advice: Vec<BeyondHumanAdvice> = Vec::new();
        let mut check_soft = |label: &str, v: f64, lo: f64, hi: f64| -> Result<(), String> {
            validate_finite(label, v)?;
            if v < lo || v > hi {
                advice.push(BeyondHumanAdvice {
                    dial: label.to_string(),
                    value: round4(v),
                    range: format!("{lo}..{hi}"),
                });
            }
            Ok(())
        };
        validate_age(self.levers.age)?;
        if !(0.0..=1.0).contains(&self.pregnancy) {
            return Err("pregnancy must be finite and in 0..1".into());
        }
        if self.pregnancy > 0.0 && self.sex.is_male() {
            return Err("pregnancy requires a female adult (age >= 18)".into());
        }
        if !self.anatomy || self.sex != PersonSex::Male {
            self.levers.penis = 0.5;
            self.regions.remove("penis");
        }
        // Preserve the reported source range for extrapolated ages above 90.
        check_soft("age", self.levers.age, 0.5, 90.0)?;
        check_soft("weight", self.levers.weight, -0.5, 2.0)?;
        check_soft("muscle", self.levers.muscle, 0.0, 1.0)?;
        check_soft("bust", self.levers.bust, 0.0, 1.0)?;
        check_soft("firmness", self.levers.firmness, 0.0, 1.0)?;
        if self.anatomy && self.sex == PersonSex::Male {
            check_soft("penis", self.levers.penis, 0.0, 1.0)?;
        }
        if !self.anatomy {
            self.areola_size = 0.5;
            self.nipple_size = 0.5;
            self.nipple_projection = 0.5;
            self.nipple_ratio = None;
            self.areola_color = None;
            self.nipple_color = None;
        } else {
            validate_finite("areola_size", self.areola_size)?;
            validate_finite("nipple_size", self.nipple_size)?;
            validate_finite("nipple_projection", self.nipple_projection)?;
            if self.areola_size < 0.0 {
                return Err(format!("areola_size: {} must be >= 0", self.areola_size));
            }
            if self.nipple_size < 0.0 {
                return Err(format!("nipple_size: {} must be >= 0", self.nipple_size));
            }
            if self.nipple_projection < 0.0 {
                return Err(format!(
                    "nipple_projection: {} must be >= 0",
                    self.nipple_projection
                ));
            }
            check_soft("areola_size", self.areola_size, 0.0, 1.0)?;
            check_soft("nipple_size", self.nipple_size, 0.0, 1.0)?;
            check_soft("nipple_projection", self.nipple_projection, 0.0, 1.0)?;
            if let Some(nr) = self.nipple_ratio {
                validate_finite("nipple_ratio", nr)?;
                if nr <= 0.0 || nr >= 1.0 {
                    return Err(format!("nipple_ratio: {nr} must be in (0, 1)"));
                }
                check_soft("nipple_ratio", nr, 0.10, 0.60)?;
            }
        }
        if self.auto_age {
            self.levers.hunch = auto_hunch_for_age(self.levers.age);
        }
        check_soft("hunch", self.levers.hunch, 0.0, 1.0)?;
        check_soft("head", self.levers.head, -1.0, 1.0)?;
        check_soft("frame", self.levers.frame, -1.0, 1.0)?;
        check_soft("hips", self.levers.hips, -1.0, 1.0)?;
        check_soft("legs", self.levers.legs, -1.0, 1.0)?;

        // Check region dials (refusing unknown names or factors <= 0) and record `beyond_human`
        // advice for extreme pulls on the caller's keys. Penis uses a Veale-consistent range
        // (`0.6..1.5`); old body/head regions keep `0.5..2.0` and `0.15 m`; fine face regions and
        // new face fields use NAMES.md human soft limits.
        let expanded_regions = expand_and_validate_regions(&self.regions)?;
        for (rname, d) in &self.regions {
            let is_fine = crate::person_rules::is_fine_face_region(rname)
                || matches!(
                    rname.as_str(),
                    "brows" | "cheekbones" | "eyes" | "nostrils" | "lips" | "mouth_corners" | "ear_lobes" | "ear_tips"
                );
            for (fname, val) in [
                ("size", d.size),
                ("width", d.width),
                ("length", d.length),
                ("depth", d.depth),
                ("girth", d.girth),
                ("fullness", d.fullness),
            ] {
                let (lo_r, hi_r, rng_lbl) = if rname == "penis" {
                    (0.6_f64, 1.5_f64, "0.6..1.5")
                } else if fname == "fullness"
                    || (is_fine
                        && fname == "depth"
                        && matches!(
                            rname.as_str(),
                            "chin" | "eyes" | "eye_l" | "eye_r" | "brows" | "brow_l" | "brow_r" | "nose_bridge"
                        ))
                {
                    (0.4_f64, 1.9_f64, "0.4..1.9")
                } else if is_fine {
                    (0.5_f64, 1.8_f64, "0.5..1.8")
                } else {
                    (0.5_f64, 2.0_f64, "0.5..2.0")
                };
                if val < lo_r || val > hi_r {
                    advice.push(BeyondHumanAdvice {
                        dial: format!("regions.{rname}.{fname}"),
                        value: round4(val),
                        range: rng_lbl.to_string(),
                    });
                }
            }
            let ml = d.move_xyz.length();
            let (max_m, ml_lbl) = if is_fine {
                match rname.as_str() {
                    "eyes" | "eye_l" | "eye_r" | "nose_tip" | "mouth_corners" | "mouth_corner_l"
                    | "mouth_corner_r" => (0.010_f64, "0.0..0.010 m"),
                    "brows" | "brow_l" | "brow_r" => (0.012_f64, "0.0..0.012 m"),
                    _ => (0.015_f64, "0.0..0.015 m"),
                }
            } else {
                (0.15_f64, "0.0..0.15 m")
            };
            if ml > max_m {
                advice.push(BeyondHumanAdvice {
                    dial: format!("regions.{rname}.move"),
                    value: round4(ml),
                    range: ml_lbl.to_string(),
                });
            }
            if d.angle.abs() > 1e-12 {
                let (lim, lbl) = match rname.as_str() {
                    "eyes" | "eye_l" | "eye_r" => (20.0_f64, "-20.0..20.0 deg"),
                    "ears" | "ear_l" | "ear_r" => (30.0_f64, "-30.0..30.0 deg"),
                    _ => (25.0_f64, "-25.0..25.0 deg"),
                };
                if d.angle < -lim || d.angle > lim {
                    advice.push(BeyondHumanAdvice {
                        dial: format!("regions.{rname}.angle"),
                        value: round4(d.angle),
                        range: lbl.to_string(),
                    });
                }
            }
            for (fname, val, lo_s, hi_s, lbl) in [
                ("curve", d.curve, -1.5_f64, 1.5_f64, "-1.5..1.5"),
                ("square", d.square, -1.5_f64, 1.5_f64, "-1.5..1.5"),
                ("fold", d.fold, -1.5_f64, 1.5_f64, "-1.5..1.5"),
                ("flare", d.flare, -1.5_f64, 1.5_f64, "-1.5..1.5"),
                ("point", d.point, -1.0_f64, 1.5_f64, "-1.0..1.5"),
            ] {
                if val.abs() > 1e-12 && (val < lo_s || val > hi_s) {
                    advice.push(BeyondHumanAdvice {
                        dial: format!("regions.{rname}.{fname}"),
                        value: round4(val),
                        range: lbl.to_string(),
                    });
                }
            }
        }
        self.regions = expanded_regions;

        for (i, d) in &self.cage_moves {
            validate_finite(&format!("cage_moves[{i}].x"), d.x)?;
            validate_finite(&format!("cage_moves[{i}].y"), d.y)?;
            validate_finite(&format!("cage_moves[{i}].z"), d.z)?;
        }
        for (i, d) in &self.surface_moves {
            validate_finite(&format!("surface_moves[{i}].x"), d.x)?;
            validate_finite(&format!("surface_moves[{i}].y"), d.y)?;
            validate_finite(&format!("surface_moves[{i}].z"), d.z)?;
        }
        if let Some(hm) = self.height_m {
            validate_finite("height", hm)?;
            if hm < 0.0 {
                return Err(format!("height: {hm} must be >= 0"));
            }
            if (0.0..=1.0).contains(&hm) {
                self.levers.height = hm;
            } else {
                let data = body_data();
                let (min_h, max_h) = stature_range(data, self.sex);
                if hm < min_h - 0.05 || hm > max_h + 0.05 {
                    advice.push(BeyondHumanAdvice {
                        dial: "height".to_string(),
                        value: round4(hm),
                        range: format!("{:.2}..{:.2} m", min_h, max_h),
                    });
                }
                self.levers.height = height_metres_to_lever(data, self.sex, hm).clamp(0.0, 1.0);
            }
        } else {
            validate_finite("height", self.levers.height)?;
            if self.levers.height < 0.0 || self.levers.height > 1.0 {
                advice.push(BeyondHumanAdvice {
                    dial: "height".to_string(),
                    value: round4(self.levers.height),
                    range: "0..1".to_string(),
                });
            }
        }
        Ok(advice)
    }
}

fn sex_data(data: &PersonBodyData, sex: PersonSex) -> &SexData {
    match sex {
        PersonSex::Male => &data.male,
        PersonSex::Female => &data.female,
    }
}

fn stature_of(verts: &[Vec3]) -> f64 {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for p in verts {
        if p.y < lo {
            lo = p.y;
        }
        if p.y > hi {
            hi = p.y;
        }
    }
    hi - lo
}

/// Returns `(min_stature_m, max_stature_m)` over the `height` lever's `0..1` steps.
pub fn stature_range(data: &PersonBodyData, sex: PersonSex) -> (f64, f64) {
    let curve = height_stature_curve(data, sex);
    (curve.first().unwrap().1, curve.last().unwrap().1)
}

fn height_stature_curve(data: &PersonBodyData, sex: PersonSex) -> Vec<(f64, f64)> {
    let li = data.lever_index["height"];
    let lt = &data.levers[li];
    let sd = sex_data(data, sex);
    let sld = sd.lever_data[li].as_ref().unwrap();

    let mut pts: Vec<(f64, f64)> = Vec::with_capacity(lt.steps.len() + 1);
    pts.push((lt.base, stature_of(&sd.base_verts)));
    for (si, &step_v) in lt.steps.iter().enumerate() {
        let mut v = sd.base_verts.clone();
        for (i, d) in sld.vert_deltas[si].iter().enumerate() {
            v[i] = v[i].add(*d);
        }
        pts.push((step_v, stature_of(&v)));
    }
    pts.sort_by(|a, b| a.0.total_cmp(&b.0));
    pts
}

fn height_metres_to_lever(data: &PersonBodyData, sex: PersonSex, target_m: f64) -> f64 {
    let curve = height_stature_curve(data, sex);
    if target_m <= curve[0].1 {
        let (x0, y0) = curve[0];
        let (x1, y1) = curve[1];
        return (x0 + (target_m - y0) * (x1 - x0) / (y1 - y0)).clamp(0.0, 1.0);
    }
    let last = curve.len() - 1;
    if target_m >= curve[last].1 {
        let (x0, y0) = curve[last - 1];
        let (x1, y1) = curve[last];
        return (x0 + (target_m - y0) * (x1 - x0) / (y1 - y0)).clamp(0.0, 1.0);
    }
    for i in 0..last {
        let (x0, y0) = curve[i];
        let (x1, y1) = curve[i + 1];
        if target_m >= y0 && target_m <= y1 {
            let t = (target_m - y0) / (y1 - y0).max(1e-12);
            return x0 + t * (x1 - x0);
        }
    }
    0.5
}

fn lever_value(lv: &LeverValues, name: &str) -> f64 {
    match name {
        "age" => lv.age,
        "weight" => lv.weight,
        "muscle" => lv.muscle,
        "height" => lv.height,
        "head" => lv.head,
        "frame" => lv.frame,
        "bust" => lv.bust,
        "firmness" => lv.firmness,
        _ => 0.0,
    }
}

fn add_lever_move(
    out: &mut [Vec3],
    steps: &[f64],
    base: f64,
    deltas: &[Vec<Vec3>],
    v: f64,
) {
    add_lever_move_scaled(out, steps, base, deltas, v, 1.0);
}

fn add_lever_move_scaled(
    out: &mut [Vec3],
    steps: &[f64],
    base: f64,
    deltas: &[Vec<Vec3>],
    v: f64,
    mult: f64,
) {
    if mult.abs() <= 1e-12 {
        return;
    }
    // Build sorted (x, Option<step_idx>) where None represents base (zero delta).
    let mut xs: Vec<(f64, Option<usize>)> = Vec::with_capacity(steps.len() + 1);
    for (i, &s) in steps.iter().enumerate() {
        xs.push((s, Some(i)));
    }
    xs.push((base, None));
    xs.sort_by(|a, b| a.0.total_cmp(&b.0));

    let seg = if v <= xs[0].0 {
        0
    } else if v >= xs[xs.len() - 1].0 {
        xs.len() - 2
    } else {
        let mut idx = 0;
        while idx + 1 < xs.len() && xs[idx + 1].0 < v {
            idx += 1;
        }
        idx
    };

    let (x0, i0) = xs[seg];
    let (x1, i1) = xs[seg + 1];
    let t = (v - x0) / (x1 - x0);
    let w0 = (1.0 - t) * mult;
    let w1 = t * mult;

    match (i0, i1) {
        (Some(a), Some(b)) => {
            let da = &deltas[a];
            let db = &deltas[b];
            for k in 0..out.len() {
                out[k] = out[k].add(da[k].scale(w0)).add(db[k].scale(w1));
            }
        }
        (Some(a), None) => {
            let da = &deltas[a];
            for k in 0..out.len() {
                out[k] = out[k].add(da[k].scale(w0));
            }
        }
        (None, Some(b)) => {
            let db = &deltas[b];
            for k in 0..out.len() {
                out[k] = out[k].add(db[k].scale(w1));
            }
        }
        (None, None) => {}
    }
}

fn anatomy_patch(sex: PersonSex) -> &'static SexAnatomyPatch {
    let ad = anatomy_data();
    match sex {
        PersonSex::Male => &ad.male,
        PersonSex::Female => &ad.female,
    }
}

/// Evaluate the person cage vertices, faces, and 125 joints before grounding (reference parity mode:
/// `auto_age = false`, no per-point cage moves).
///
/// # Panics
/// Panics for a non-finite age or one below 18. Use `build_cage_raw_with_options`
/// to handle invalid input as an error.
pub fn build_cage_raw(
    sex: PersonSex,
    lv: &LeverValues,
    anatomy: bool,
    gravity: bool,
) -> (
    Vec<Vec3>,
    Vec<Vec<usize>>,
    Vec<Vec3>,
    HashMap<String, Vec<usize>>,
    StretchReport,
) {
    let empty_reg = BTreeMap::new();
    build_cage_raw_with_options(sex, lv, anatomy, gravity, false, &[], &empty_reg)
        .expect("build_cage_raw requires a valid adult age")
}

/// Softly compress lever extrapolation strictly OUTSIDE `[lo, hi]` so MakeHuman linear table
/// extrapolation (`head=2.0`, `muscle=1.6`, `age=95`, etc.) grows visibly past human limits
/// without ever turning facial or limb triangles inside out, while keeping values inside
/// `[lo, hi]` 100% bit-for-bit identical for reference parity.
fn soft_extrap_table(v: f64, lo: f64, hi: f64, max_over: f64) -> f64 {
    if v >= lo && v <= hi {
        v
    } else if v > hi {
        hi + max_over * ((v - hi) / max_over).tanh()
    } else {
        lo - max_over * ((lo - v) / max_over).tanh()
    }
}

/// Evaluate the person cage vertices, faces, and 125 joints before grounding:
/// - `anatomy=false`: 1,621 body vertices, 1,606 closed smooth-cap faces (point 850 is the smooth
///   cap center).
/// - `anatomy=true`: reference `ccgen.py` pure-quad genital layout spliced onto body points `0..1620`
///   (reusing point 850 as an interior genital point): 1,961 points / 1,946 faces (male) or
///   1,893 points / 1,878 faces (female).
/// - `auto_age`: when true, applies `apply_old_body` and amplified gravity sag above age 45.
/// - `cage_moves`: optional per-point offsets applied before subdivision.
/// - `regions`: optional validated per-region procedural pulls (`size`, `width`, `length`, `depth`, `move`).
pub fn build_cage_raw_with_options(
    sex: PersonSex,
    lv: &LeverValues,
    anatomy: bool,
    gravity: bool,
    auto_age: bool,
    cage_moves: &[(usize, Vec3)],
    regions: &BTreeMap<String, RegionDial>,
) -> Result<
    (
        Vec<Vec3>,
        Vec<Vec<usize>>,
        Vec<Vec3>,
        HashMap<String, Vec<usize>>,
        StretchReport,
    ),
    String,
> {
    validate_age(lv.age)?;
    let (v, f, j, c, s, _) =
        build_cage_inner(sex, lv, anatomy, gravity, auto_age, cage_moves, regions, auto_age, false)?;
    Ok((v, f, j, c, s))
}

/// Stage A of cage evaluation: lever tables + procedural rules up through hands/feet sculpt,
/// stopping right before `apply_region_dials`. Cached on `PersonPlan` so region-only, bust-only,
/// and move-only shape keys skip the entire lever table pipeline.
#[allow(clippy::too_many_arguments)]
fn build_cage_pre_regions(
    sex: PersonSex,
    lv: &LeverValues,
    anatomy: bool,
    gravity: bool,
    auto_age: bool,
    shape_feet: bool,
    mitten: bool,
) -> (Vec<Vec3>, Vec<Vec3>, HashMap<String, Vec<usize>>) {
    let data = body_data();
    let sd = sex_data(data, sex);
    let mut body_verts = sd.base_verts.clone();
    let mut joints = sd.base_joints.clone();

    // Helper: soft-extrapolate a lever value past its stored table steps.
    let clamp_lever_v = |lt: &crate::person_data::LeverTable, raw_v: f64| -> f64 {
        if lt.name == "weight" {
            // Keep MakeHuman lever lookup strictly inside 0..=1; extended weight is handled by
            // `apply_overweight_rule` (> 1.0) and `apply_lean_rule` (< 0.0).
            raw_v.clamp(0.0, 1.0)
        } else {
            let lo = lt.steps.iter().copied().fold(lt.base, f64::min);
            let hi = lt.steps.iter().copied().fold(lt.base, f64::max);
            let span = (hi - lo).max(1e-6);
            let over = match lt.name.as_str() {
                "head" => span * 0.65,
                "muscle" => span * 0.70,
                // Preserve the original table span for extrapolation above 90.
                "age" => (90.0 - 0.5) * 0.25,
                _ => span * 0.55,
            };
            soft_extrap_table(raw_v, lo, hi, over)
        }
    };

    // Apply age first. Young adult men use a fading contribution from the
    // shared 16-year sample. Explicit hunch uses the ordinary age steps.
    if let Some(&age_li) = data.lever_index.get("age") {
        let lt = &data.levers[age_li];
        if let Some(ref sld) = sd.lever_data[age_li] {
            if auto_age && lv.age <= 25.0 {
                let mult = if sex.is_male() {
                    if lv.age == 18.0 {
                        // Keep the original endpoint rounding, one ULP below 0.44.
                        1.0 - 0.56
                    } else if lv.age <= 21.0 {
                        let t = (lv.age - 18.0) / 3.0;
                        0.44 - 0.28 * t
                    } else if lv.age < 24.0 {
                        let t = (lv.age - 21.0) / 3.0;
                        0.16 * (1.0 - t)
                    } else {
                        0.0
                    }
                } else {
                    0.0
                };
                if mult > 1e-9 {
                    add_lever_move_scaled(&mut body_verts, &lt.steps, lt.base, &sld.vert_deltas, 16.0, mult);
                    if let Some(ref jd) = sld.joint_deltas {
                        add_lever_move_scaled(&mut joints, &lt.steps, lt.base, jd, 16.0, mult);
                    }
                }
            } else {
                let v = clamp_lever_v(lt, lv.age);
                if (v - lt.base).abs() > 1e-12 {
                    add_lever_move(&mut body_verts, &lt.steps, lt.base, &sld.vert_deltas, v);
                    if let Some(ref jd) = sld.joint_deltas {
                        add_lever_move(&mut joints, &lt.steps, lt.base, jd, v);
                    }
                }
            }
        }
    }
    let h_after_age = stature_of(&body_verts);

    // Apply the other levers in table order.
    for (li, lt) in data.levers.iter().enumerate() {
        if lt.name == "age" {
            continue;
        }
        let Some(ref sld) = sd.lever_data[li] else {
            continue;
        };
        let mut v = lever_value(lv, &lt.name);
        if auto_age && !sex.is_male() {
            // Stage 4d Item 1: cap MakeHuman's narrow, pointed `bust > 0.5` table at 0.5 on the
            // engine path (`apply_full_bust_sculpt` builds the full, round 3D globe above 0.5),
            // while keeping `bust <= 0.5` and explicit-hunch reference parity 100% untouched.
            if lt.name == "bust" && v > 0.5 {
                v = 0.5;
            } else if lt.name == "firmness" && lv.bust > 0.5 {
                let t = ((lv.bust - 0.5) / 0.20).clamp(0.0, 1.0);
                v = v * (1.0 - t) + 0.5 * t;
            }
        }
        if auto_age && sex.is_male() && lv.age < 24.0 {
            if lt.name == "frame" || lt.name == "weight" {
                const KNOTS: [(f64, f64, f64); 3] = [
                    (18.0, -0.12, -0.08),
                    (21.0, -0.04, -0.03),
                    (24.0, 0.00, 0.00),
                ];
                let mut f_off = 0.0;
                let mut w_off = 0.0;
                for w in KNOTS.windows(2) {
                    if lv.age >= w[0].0 && lv.age <= w[1].0 {
                        let t = (lv.age - w[0].0) / (w[1].0 - w[0].0);
                        f_off = w[0].1 + (w[1].1 - w[0].1) * t;
                        w_off = w[0].2 + (w[1].2 - w[0].2) * t;
                        break;
                    }
                }
                if lt.name == "frame" {
                    v += f_off;
                } else {
                    v = (v + w_off).max(0.0);
                }
            }
        }
        v = clamp_lever_v(lt, v);
        if (v - lt.base).abs() <= 1e-12 {
            continue;
        }
        add_lever_move_scaled(&mut body_verts, &lt.steps, lt.base, &sld.vert_deltas, v, 1.0);
        if let Some(ref jd) = sld.joint_deltas {
            add_lever_move_scaled(&mut joints, &lt.steps, lt.base, jd, v, 1.0);
        }
    }

    // Blend young adult stature to the unscaled base at 25.
    let who_ratio = if lv.age < 25.0 && auto_age {
        let r = who_stature_for_age(sex, lv.age) / h_after_age.max(0.20);
        let blend = ((25.0 - lv.age) / 7.0).clamp(0.0, 1.0);
        1.0 + (r - 1.0) * blend
    } else {
        1.0
    };
    if (who_ratio - 1.0).abs() > 1e-9 {
        let y_floor = body_verts
            .iter()
            .map(|p| p.y)
            .fold(f64::INFINITY, f64::min);
        for p in &mut body_verts {
            p.x *= who_ratio;
            p.y = y_floor + (p.y - y_floor) * who_ratio;
            p.z *= who_ratio;
        }
        for j in &mut joints {
            j.x *= who_ratio;
            j.y = y_floor + (j.y - y_floor) * who_ratio;
            j.z *= who_ratio;
        }
    }

    apply_hips(&mut body_verts, &mut joints, data, lv.hips);
    let stature_pre_legs = stature_of(&body_verts);
    apply_eyes(&mut body_verts, data, 1.0);
    if lv.legs.abs() > 1e-9 {
        apply_legs_rule(&mut body_verts, &mut joints, data, lv.legs, stature_pre_legs);
    }

    let stature_rules = stature_of(&body_verts);
    if auto_age {
        apply_engine_anatomy_polish(
            &mut body_verts,
            &mut joints,
            data,
            sex.is_male(),
            lv.weight,
            stature_rules,
        );
    }

    apply_old_face(&mut body_verts, &joints, data, lv.age);
    apply_hunch(&mut body_verts, &mut joints, data, lv.hunch);

    if auto_age {
        apply_old_body(
            &mut body_verts,
            &mut joints,
            data,
            sex.is_male(),
            lv.age,
            lv.weight,
            lv.bust,
            stature_rules,
        );
    }
    if lv.weight > 1.0 {
        apply_overweight_rule(
            &mut body_verts,
            &joints,
            data,
            sex.is_male(),
            lv.weight,
            lv.age,
            stature_rules,
        );
    } else if lv.weight < 0.0 {
        apply_lean_rule(
            &mut body_verts,
            &mut joints,
            data,
            sex.is_male(),
            lv.weight,
            stature_rules,
        );
    }
    // Stage 4e: above `bust = 0.5` the breast is no longer sculpted on the cage; `drape_bust`
    // shapes it on the surface after subdivision (`person_bust.rs`).

    let sag_scale = age_sag_scale(lv.age, auto_age);
    let creases = if !sex.is_male() {
        let stature = stature_of(&body_verts);
        let p1_pts = if anatomy {
            apply_female_hole_border_smooth(&mut body_verts, data, stature)
        } else {
            // Keep smooth-cap female body points consistent without pulling the cap border
            // inward when anatomy=False, using the 4 smooth-cap faces for volume.
            [Vec3::ZERO; 6]
        };
        if gravity {
            if anatomy {
                let collar_faces = female_gravity_collar_faces(data);
                apply_gravity(
                    &mut body_verts,
                    data,
                    false,
                    lv,
                    &collar_faces,
                    &p1_pts,
                    sag_scale,
                    auto_age,
                )
            } else {
                apply_gravity(
                    &mut body_verts,
                    data,
                    false,
                    lv,
                    &data.faces,
                    &[],
                    sag_scale,
                    auto_age,
                )
            }
        } else {
            HashMap::new()
        }
    } else if gravity {
        // Male: use the 6-point `penis1` root collar so male `belly` gravity matches reference
        // `ccgen.build("m")` to < 0.0005 mm across all levers (including age=70, weight=0.9).
        let stature = stature_of(&body_verts);
        let p1_pts = male_gravity_collar_pts(&body_verts, stature);
        let collar_faces = female_gravity_collar_faces(data);
        apply_gravity(
            &mut body_verts,
            data,
            true,
            lv,
            &collar_faces,
            &p1_pts,
            sag_scale,
            auto_age,
        )
    } else {
        HashMap::new()
    };

    if shape_feet {
        feet::sculpt(&mut body_verts, &mut joints, data, lv, sex.is_male());
    }
    // Explicit hunch on the unstyled table is the reference parity path.
    if auto_age {
        hands::sculpt(&mut body_verts, &mut joints, data, lv, sex.is_male(), mitten);
    }
    (body_verts, joints, creases)
}

/// Stage B+C of cage evaluation: apply `regions`, attach anatomy patch + penis dial (or smooth cap),
/// and apply `cage_moves`. Does not compute the stretch reference cage.
#[allow(clippy::too_many_arguments)]
fn finalize_cage_post_regions(
    mut body_verts: Vec<Vec3>,
    mut joints: Vec<Vec3>,
    sex: PersonSex,
    lv: &LeverValues,
    anatomy: bool,
    gravity: bool,
    auto_age: bool,
    cage_moves: &[(usize, Vec3)],
    regions: &BTreeMap<String, RegionDial>,
) -> Result<(Vec<Vec3>, Vec<Vec<usize>>, Vec<Vec3>, crate::person_head::HeadGeometryMeta), String> {
    let data = body_data();
    let damped_regions;
    let eff_regions = if crate::person_face::has_face_mix_collision(regions) {
        damped_regions = crate::person_face::damp_face_mix_dials(regions);
        &damped_regions
    } else {
        regions
    };
    if !eff_regions.is_empty() {
        let pre_v = body_verts.clone();
        let pre_j = joints.clone();
        apply_region_dials(&mut body_verts, &mut joints, data, eff_regions);
        crate::person_keys::symmetrize_symmetric_region_deltas(
            &pre_v,
            &mut body_verts,
            &pre_j,
            &mut joints,
            data,
            eff_regions,
        );
    }

    let ht = crate::person_head::head_topo();
    let (mut body_part, gen_extra) = if anatomy {
        let (mut gv, _) = apply_ccgen_patch(
            &body_verts,
            &data.faces[..data.n_body_faces],
            anatomy_patch(sex),
        );
        if sex.is_male() {
            let stature = stature_of(&body_verts);
            apply_penis_dial_and_region(
                &mut gv,
                lv.penis,
                regions.get("penis"),
                auto_age && gravity,
                stature,
            );
        }
        let ge = gv.split_off(data.n_verts);
        (gv, ge)
    } else {
        let stature = stature_of(&body_verts);
        place_smooth_cap_center(&mut body_verts, data, stature);
        (body_verts, Vec::new())
    };

    // Slice 71 (faces F1): replace eye caps, mouth seal, and floating mouth balloon with
    // watertight symmetric almond eye pockets and closed-at-rest mouth cavity (1 component).
    let head_meta = crate::person_head::apply_head_cage_surgery(
        &mut body_part,
        &mut joints,
        data,
        sex,
        lv,
        auto_age,
        eff_regions,
    );
    let mut verts = body_part;
    verts.extend_from_slice(&gen_extra);
    let mut faces = ht.body_faces.clone();
    if anatomy {
        faces.extend(crate::person_head::shift_genital_faces(
            &anatomy_patch(sex).gen_faces,
            data.n_verts,
        ));
    } else {
        faces.extend(ht.smooth_cap_faces.iter().cloned());
    }

    for &(idx, delta) in cage_moves {
        if idx >= verts.len() {
            return Err(format!(
                "cage_moves: point index {idx} is out of range (cage has {} points)",
                verts.len()
            ));
        }
        verts[idx] = verts[idx].add(delta);
    }

    Ok((verts, faces, joints, head_meta))
}

#[allow(clippy::too_many_arguments)]
fn build_cage_inner_with_pre(
    sex: PersonSex,
    lv: &LeverValues,
    anatomy: bool,
    gravity: bool,
    auto_age: bool,
    cage_moves: &[(usize, Vec3)],
    regions: &BTreeMap<String, RegionDial>,
    shape_feet: bool,
    mitten: bool,
) -> Result<
    (
        Vec<Vec3>,
        Vec<Vec<usize>>,
        Vec<Vec3>,
        HashMap<String, Vec<usize>>,
        StretchReport,
        crate::person_head::HeadGeometryMeta,
        Vec<Vec3>,
        Vec<Vec3>,
    ),
    String,
> {
    let data = body_data();
    let sd = sex_data(data, sex);
    let (pre_verts, pre_joints, creases) =
        build_cage_pre_regions(sex, lv, anatomy, gravity, auto_age, shape_feet, mitten);
    let (verts, faces, joints, head_meta) = finalize_cage_post_regions(
        pre_verts.clone(),
        pre_joints.clone(),
        sex,
        lv,
        anatomy,
        gravity,
        auto_age,
        cage_moves,
        regions,
    )?;

    // Base reference cage for stretch check (same sex, default levers, same anatomy, gravity=false)
    let mut base_body = sd.base_verts.clone();
    let mut base_joints = sd.base_joints.clone();
    apply_eyes(&mut base_body, data, 1.0);
    if shape_feet {
        feet::sculpt(&mut base_body, &mut base_joints.clone(), data, &LeverValues::default(), sex.is_male());
    }
    if auto_age {
        hands::sculpt(&mut base_body, &mut base_joints.clone(), data, &LeverValues::default(), sex.is_male(), mitten);
    }
    if anatomy && !sex.is_male() {
        let base_stature = stature_of(&base_body);
        let _ = apply_female_hole_border_smooth(&mut base_body, data, base_stature);
    }
    let (mut base_body_part, base_gen_extra) = if anatomy {
        let mut bv = apply_ccgen_patch(
            &base_body,
            &data.faces[..data.n_body_faces],
            anatomy_patch(sex),
        )
        .0;
        if sex.is_male() && auto_age && gravity {
            let base_stature = stature_of(&base_body);
            apply_penis_dial_and_region(&mut bv, 0.5, None, true, base_stature);
        }
        let ge = bv.split_off(data.n_verts);
        (bv, ge)
    } else {
        let base_stature = stature_of(&base_body);
        place_smooth_cap_center(&mut base_body, data, base_stature);
        (base_body, Vec::new())
    };
    let empty_regions = BTreeMap::new();
    let _ = crate::person_head::apply_head_cage_surgery(
        &mut base_body_part,
        &mut base_joints,
        data,
        sex,
        &LeverValues::default(),
        auto_age,
        &empty_regions,
    );
    let mut base_verts = base_body_part;
    base_verts.extend_from_slice(&base_gen_extra);
    let stretch = cage_stretch(&verts, &base_verts, &faces, data);

    Ok((verts, faces, joints, creases, stretch, head_meta, pre_verts, pre_joints))
}

#[allow(clippy::too_many_arguments)]
fn build_cage_inner(
    sex: PersonSex,
    lv: &LeverValues,
    anatomy: bool,
    gravity: bool,
    auto_age: bool,
    cage_moves: &[(usize, Vec3)],
    regions: &BTreeMap<String, RegionDial>,
    shape_feet: bool,
    mitten: bool,
) -> Result<
    (
        Vec<Vec3>,
        Vec<Vec<usize>>,
        Vec<Vec3>,
        HashMap<String, Vec<usize>>,
        StretchReport,
        crate::person_head::HeadGeometryMeta,
    ),
    String,
> {
    let (v, f, j, c, s, hm, _, _) = build_cage_inner_with_pre(
        sex,
        lv,
        anatomy,
        gravity,
        auto_age,
        cage_moves,
        regions,
        shape_feet,
        mitten,
    )?;
    Ok((v, f, j, c, s, hm))
}

#[inline]
fn canon_edge(a: usize, b: usize) -> (usize, usize) {
    if a < b {
        (a, b)
    } else {
        (b, a)
    }
}

/// Exact smooth closed-manifold Catmull-Clark step matching `subdiv.rs:catmull_clark_step`
/// vertex-for-vertex and face-for-face.
fn catmull_clark_positions(verts: &[Vec3], faces: &[Vec<usize>]) -> (Vec<Vec3>, Vec<Vec<usize>>) {
    let nv = verts.len();
    let nf = faces.len();

    let mut face_pts = Vec::with_capacity(nf);
    for f in faces {
        let mut s = Vec3::ZERO;
        for &v in f {
            s = s.add(verts[v]);
        }
        face_pts.push(s.scale(1.0 / (f.len() as f64)));
    }

    let mut edge_to_id: HashMap<(usize, usize), usize> = HashMap::with_capacity(nf * 4);
    let mut edges: Vec<(usize, usize)> = Vec::with_capacity(nf * 2);
    let mut edge_faces: Vec<[usize; 2]> = Vec::with_capacity(nf * 2);
    let mut edge_face_cnt: Vec<u8> = Vec::with_capacity(nf * 2);
    let mut vert_faces: Vec<Vec<usize>> = vec![Vec::new(); nv];
    let mut vert_edges: Vec<Vec<usize>> = vec![Vec::new(); nv];

    for (fi, f) in faces.iter().enumerate() {
        let m = f.len();
        for k in 0..m {
            let u = f[k];
            let v = f[(k + 1) % m];
            vert_faces[u].push(fi);
            let ek = canon_edge(u, v);
            let eid = *edge_to_id.entry(ek).or_insert_with(|| {
                let id = edges.len();
                edges.push(ek);
                edge_faces.push([0, 0]);
                edge_face_cnt.push(0);
                vert_edges[ek.0].push(id);
                vert_edges[ek.1].push(id);
                id
            });
            let c = edge_face_cnt[eid] as usize;
            if c < 2 {
                edge_faces[eid][c] = fi;
            }
            edge_face_cnt[eid] = edge_face_cnt[eid].saturating_add(1);
        }
    }

    let ne = edges.len();
    let mut new_verts = Vec::with_capacity(nv + ne + nf);

    for vi in 0..nv {
        let p = verts[vi];
        let inc_e = &vert_edges[vi];
        let inc_f = &vert_faces[vi];
        let n_val = inc_e.len();
        if n_val == 0 || inc_f.is_empty() {
            new_verts.push(p);
            continue;
        }
        let mut f_avg = Vec3::ZERO;
        for &fi in inc_f {
            f_avg = f_avg.add(face_pts[fi]);
        }
        f_avg = f_avg.scale(1.0 / (inc_f.len() as f64));

        let mut r_avg = Vec3::ZERO;
        for &eid in inc_e {
            let (u, v) = edges[eid];
            let other = if u == vi { v } else { u };
            r_avg = r_avg.add(p.add(verts[other]).scale(0.5));
        }
        r_avg = r_avg.scale(1.0 / (n_val as f64));
        let nf_val = n_val as f64;
        new_verts.push(
            f_avg
                .add(r_avg.scale(2.0))
                .add(p.scale(nf_val - 3.0))
                .scale(1.0 / nf_val),
        );
    }

    for eid in 0..ne {
        let (u, v) = edges[eid];
        if edge_face_cnt[eid] >= 2 {
            let f0 = face_pts[edge_faces[eid][0]];
            let f1 = face_pts[edge_faces[eid][1]];
            new_verts.push(verts[u].add(verts[v]).add(f0).add(f1).scale(0.25));
        } else {
            new_verts.push(verts[u].add(verts[v]).scale(0.5));
        }
    }
    new_verts.extend_from_slice(&face_pts);

    let edge_base = nv;
    let face_base = nv + ne;
    let mut new_faces = Vec::with_capacity(nf * 4);
    for (fi, f) in faces.iter().enumerate() {
        let m = f.len();
        let fp = face_base + fi;
        for k in 0..m {
            let vc = f[k];
            let vn = f[(k + 1) % m];
            let vp = f[(k + m - 1) % m];
            let en = edge_base + edge_to_id[&canon_edge(vc, vn)];
            let ep = edge_base + edge_to_id[&canon_edge(vp, vc)];
            new_faces.push(vec![vc, en, fp, ep]);
        }
    }
    (new_verts, new_faces)
}

fn add_scaled_weights(acc: &mut Vec<(usize, f64)>, src: &[(usize, f64)], scale: f64) {
    if scale == 0.0 {
        return;
    }
    for &(b, w) in src {
        let sw = w * scale;
        if let Some(entry) = acc.iter_mut().find(|(eb, _)| *eb == b) {
            entry.1 += sw;
        } else {
            acc.push((b, sw));
        }
    }
}

fn prune_weights(ws: &mut Vec<(usize, f64)>) {
    ws.retain(|(_, w)| *w > 1e-6);
    ws.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    if ws.len() > 8 {
        ws.truncate(8);
    }
    let s: f64 = ws.iter().map(|(_, w)| *w).sum();
    if s > 1e-12 {
        for (_, w) in ws.iter_mut() {
            *w /= s;
        }
    }
}

/// Subdivide sparse bone-weight vectors through one exact Catmull-Clark step (`S_1 @ W`).
fn catmull_clark_weights_step(
    weights: &[Vec<(usize, f64)>],
    faces: &[Vec<usize>],
) -> (Vec<Vec<(usize, f64)>>, Vec<Vec<usize>>) {
    let nv = weights.len();
    let nf = faces.len();

    let mut face_ws: Vec<Vec<(usize, f64)>> = Vec::with_capacity(nf);
    for f in faces {
        let mut acc = Vec::with_capacity(8);
        let inv = 1.0 / (f.len() as f64);
        for &v in f {
            add_scaled_weights(&mut acc, &weights[v], inv);
        }
        prune_weights(&mut acc);
        face_ws.push(acc);
    }

    let mut edge_to_id: HashMap<(usize, usize), usize> = HashMap::with_capacity(nf * 4);
    let mut edges: Vec<(usize, usize)> = Vec::with_capacity(nf * 2);
    let mut edge_faces: Vec<[usize; 2]> = Vec::with_capacity(nf * 2);
    let mut edge_face_cnt: Vec<u8> = Vec::with_capacity(nf * 2);
    let mut vert_faces: Vec<Vec<usize>> = vec![Vec::new(); nv];
    let mut vert_edges: Vec<Vec<usize>> = vec![Vec::new(); nv];

    for (fi, f) in faces.iter().enumerate() {
        let m = f.len();
        for k in 0..m {
            let u = f[k];
            let v = f[(k + 1) % m];
            vert_faces[u].push(fi);
            let ek = canon_edge(u, v);
            let eid = *edge_to_id.entry(ek).or_insert_with(|| {
                let id = edges.len();
                edges.push(ek);
                edge_faces.push([0, 0]);
                edge_face_cnt.push(0);
                vert_edges[ek.0].push(id);
                vert_edges[ek.1].push(id);
                id
            });
            let c = edge_face_cnt[eid] as usize;
            if c < 2 {
                edge_faces[eid][c] = fi;
            }
            edge_face_cnt[eid] = edge_face_cnt[eid].saturating_add(1);
        }
    }

    let ne = edges.len();
    let mut new_ws: Vec<Vec<(usize, f64)>> = Vec::with_capacity(nv + ne + nf);

    for vi in 0..nv {
        let inc_e = &vert_edges[vi];
        let inc_f = &vert_faces[vi];
        let n_val = inc_e.len();
        if n_val == 0 || inc_f.is_empty() {
            new_ws.push(weights[vi].clone());
            continue;
        }
        let nf_val = n_val as f64;
        let mut acc = Vec::with_capacity(8);
        // ((n - 3) / n) * P + (1 / n) * F_avg + (2 / n) * R_avg
        // Since R_avg = (1/n) * sum_e 0.5*(P + nb) = 0.5*P + (0.5/n)*sum_nb,
        // total P weight is (n - 3)/n + 1/n = (n - 2)/n, always >= 0 for n >= 2.
        add_scaled_weights(&mut acc, &weights[vi], (nf_val - 2.0) / nf_val);
        let f_scale = 1.0 / (nf_val * (inc_f.len() as f64));
        for &fi in inc_f {
            add_scaled_weights(&mut acc, &face_ws[fi], f_scale);
        }
        let nb_scale = 1.0 / (nf_val * nf_val);
        for &eid in inc_e {
            let (u, v) = edges[eid];
            let other = if u == vi { v } else { u };
            add_scaled_weights(&mut acc, &weights[other], nb_scale);
        }
        prune_weights(&mut acc);
        new_ws.push(acc);
    }

    for eid in 0..ne {
        let (u, v) = edges[eid];
        let mut acc = Vec::with_capacity(8);
        if edge_face_cnt[eid] >= 2 {
            add_scaled_weights(&mut acc, &weights[u], 0.25);
            add_scaled_weights(&mut acc, &weights[v], 0.25);
            add_scaled_weights(&mut acc, &face_ws[edge_faces[eid][0]], 0.25);
            add_scaled_weights(&mut acc, &face_ws[edge_faces[eid][1]], 0.25);
        } else {
            add_scaled_weights(&mut acc, &weights[u], 0.5);
            add_scaled_weights(&mut acc, &weights[v], 0.5);
        }
        prune_weights(&mut acc);
        new_ws.push(acc);
    }
    new_ws.extend(face_ws);

    let edge_base = nv;
    let face_base = nv + ne;
    let mut new_faces = Vec::with_capacity(nf * 4);
    for (fi, f) in faces.iter().enumerate() {
        let m = f.len();
        let fp = face_base + fi;
        for k in 0..m {
            let vc = f[k];
            let vn = f[(k + 1) % m];
            let vp = f[(k + m - 1) % m];
            let en = edge_base + edge_to_id[&canon_edge(vc, vn)];
            let ep = edge_base + edge_to_id[&canon_edge(vp, vc)];
            new_faces.push(vec![vc, en, fp, ep]);
        }
    }
    (new_ws, new_faces)
}

/// Precomputed static Catmull-Clark topology step for a fixed `(sex, anatomy, levels)` cage.
/// Eliminates all per-call `HashMap` edge lookups and face-list rebuilds during subdivision.
struct CcLevelStep {
    nv_in: usize,
    faces_in: Vec<Vec<usize>>,
    edges: Vec<(usize, usize)>,
    edge_faces: Vec<[usize; 2]>,
    edge_face_cnt: Vec<u8>,
    vert_faces: Vec<Vec<usize>>,
    vert_edges: Vec<Vec<usize>>,
    next_faces: Vec<Vec<usize>>,
}

impl CcLevelStep {
    fn build(nv_in: usize, faces_in: Vec<Vec<usize>>) -> Self {
        let nf = faces_in.len();
        let mut edge_to_id: HashMap<(usize, usize), usize> = HashMap::with_capacity(nf * 4);
        let mut edges: Vec<(usize, usize)> = Vec::with_capacity(nf * 2);
        let mut edge_faces: Vec<[usize; 2]> = Vec::with_capacity(nf * 2);
        let mut edge_face_cnt: Vec<u8> = Vec::with_capacity(nf * 2);
        let mut vert_faces: Vec<Vec<usize>> = vec![Vec::new(); nv_in];
        let mut vert_edges: Vec<Vec<usize>> = vec![Vec::new(); nv_in];

        for (fi, f) in faces_in.iter().enumerate() {
            let m = f.len();
            for k in 0..m {
                let u = f[k];
                let v = f[(k + 1) % m];
                vert_faces[u].push(fi);
                let ek = canon_edge(u, v);
                let eid = *edge_to_id.entry(ek).or_insert_with(|| {
                    let id = edges.len();
                    edges.push(ek);
                    edge_faces.push([0, 0]);
                    edge_face_cnt.push(0);
                    vert_edges[ek.0].push(id);
                    vert_edges[ek.1].push(id);
                    id
                });
                let c = edge_face_cnt[eid] as usize;
                if c < 2 {
                    edge_faces[eid][c] = fi;
                }
                edge_face_cnt[eid] = edge_face_cnt[eid].saturating_add(1);
            }
        }
        let ne = edges.len();
        let edge_base = nv_in;
        let face_base = nv_in + ne;
        let mut next_faces = Vec::with_capacity(nf * 4);
        for (fi, f) in faces_in.iter().enumerate() {
            let m = f.len();
            let fp = face_base + fi;
            for k in 0..m {
                let vc = f[k];
                let vn = f[(k + 1) % m];
                let vp = f[(k + m - 1) % m];
                let en = edge_base + edge_to_id[&canon_edge(vc, vn)];
                let ep = edge_base + edge_to_id[&canon_edge(vp, vc)];
                next_faces.push(vec![vc, en, fp, ep]);
            }
        }
        Self {
            nv_in,
            faces_in,
            edges,
            edge_faces,
            edge_face_cnt,
            vert_faces,
            vert_edges,
            next_faces,
        }
    }

    fn nv_out(&self) -> usize {
        self.nv_in + self.edges.len() + self.faces_in.len()
    }

    fn apply_positions(&self, verts: &[Vec3]) -> Vec<Vec3> {
        let nv = self.nv_in;
        let nf = self.faces_in.len();
        let ne = self.edges.len();

        let mut face_pts = Vec::with_capacity(nf);
        for f in &self.faces_in {
            let mut s = Vec3::ZERO;
            for &v in f {
                s = s.add(verts[v]);
            }
            face_pts.push(s.scale(1.0 / (f.len() as f64)));
        }

        let mut new_verts = Vec::with_capacity(nv + ne + nf);
        for vi in 0..nv {
            let inc_e = &self.vert_edges[vi];
            let inc_f = &self.vert_faces[vi];
            let n_val = inc_e.len();
            if n_val == 0 || inc_f.is_empty() {
                new_verts.push(verts[vi]);
                continue;
            }
            let mut f_avg = Vec3::ZERO;
            for &fi in inc_f {
                f_avg = f_avg.add(face_pts[fi]);
            }
            f_avg = f_avg.scale(1.0 / (inc_f.len() as f64));

            let mut r_avg = Vec3::ZERO;
            for &eid in inc_e {
                let (u, v) = self.edges[eid];
                r_avg = r_avg.add(verts[u].add(verts[v]).scale(0.5));
            }
            r_avg = r_avg.scale(1.0 / (n_val as f64));

            let nf_val = n_val as f64;
            let p = verts[vi];
            new_verts.push(
                f_avg
                    .add(r_avg.scale(2.0))
                    .add(p.scale(nf_val - 3.0))
                    .scale(1.0 / nf_val),
            );
        }

        for eid in 0..ne {
            let (u, v) = self.edges[eid];
            if self.edge_face_cnt[eid] >= 2 {
                let f0 = face_pts[self.edge_faces[eid][0]];
                let f1 = face_pts[self.edge_faces[eid][1]];
                new_verts.push(verts[u].add(verts[v]).add(f0).add(f1).scale(0.25));
            } else {
                new_verts.push(verts[u].add(verts[v]).scale(0.5));
            }
        }
        new_verts.extend_from_slice(&face_pts);
        new_verts
    }

    fn apply_weights(&self, weights: &[Vec<(usize, f64)>]) -> Vec<Vec<(usize, f64)>> {
        let nv = self.nv_in;
        let nf = self.faces_in.len();
        let ne = self.edges.len();

        let mut face_ws: Vec<Vec<(usize, f64)>> = Vec::with_capacity(nf);
        for f in &self.faces_in {
            let mut acc = Vec::with_capacity(8);
            let inv = 1.0 / (f.len() as f64);
            for &v in f {
                add_scaled_weights(&mut acc, &weights[v], inv);
            }
            prune_weights(&mut acc);
            face_ws.push(acc);
        }

        let mut new_ws: Vec<Vec<(usize, f64)>> = Vec::with_capacity(nv + ne + nf);
        for vi in 0..nv {
            let inc_e = &self.vert_edges[vi];
            let inc_f = &self.vert_faces[vi];
            let n_val = inc_e.len();
            if n_val == 0 || inc_f.is_empty() {
                new_ws.push(weights[vi].clone());
                continue;
            }
            let nf_val = n_val as f64;
            let mut acc = Vec::with_capacity(8);
            add_scaled_weights(&mut acc, &weights[vi], (nf_val - 2.0) / nf_val);
            let f_scale = 1.0 / (nf_val * (inc_f.len() as f64));
            for &fi in inc_f {
                add_scaled_weights(&mut acc, &face_ws[fi], f_scale);
            }
            let nb_scale = 1.0 / (nf_val * nf_val);
            for &eid in inc_e {
                let (u, v) = self.edges[eid];
                let other = if u == vi { v } else { u };
                add_scaled_weights(&mut acc, &weights[other], nb_scale);
            }
            prune_weights(&mut acc);
            new_ws.push(acc);
        }

        for eid in 0..ne {
            let (u, v) = self.edges[eid];
            let mut acc = Vec::with_capacity(8);
            if self.edge_face_cnt[eid] >= 2 {
                add_scaled_weights(&mut acc, &weights[u], 0.25);
                add_scaled_weights(&mut acc, &weights[v], 0.25);
                add_scaled_weights(&mut acc, &face_ws[self.edge_faces[eid][0]], 0.25);
                add_scaled_weights(&mut acc, &face_ws[self.edge_faces[eid][1]], 0.25);
            } else {
                add_scaled_weights(&mut acc, &weights[u], 0.5);
                add_scaled_weights(&mut acc, &weights[v], 0.5);
            }
            prune_weights(&mut acc);
            new_ws.push(acc);
        }
        new_ws.extend(face_ws);
        new_ws
    }
}

struct CachedSubdivTopo {
    hands: Vec<hands::Sample>,
    feet: [feet::Patch; 2],
    original_faces: Vec<Vec<usize>>,
    steps: Vec<CcLevelStep>,
    final_faces: Vec<Vec<usize>>,
    face_zones: Vec<crate::person_head::FaceZone>,
    /// Precomputed interior adjacent face pairs `(f0, f1)` and open-edge count for O(N) `self_check`.
    adj_face_pairs: Vec<(usize, usize)>,
    open_edges: usize,
    /// The same for `original_faces` (the explicit-hunch parity path at two levels).
    original_adj_face_pairs: Vec<(usize, usize)>,
    original_open_edges: usize,
    body_point_ids: Vec<u32>,
    body_point_count: usize,
    smooth_cap_start: Option<u32>,
    /// Slice 68 Item 3: exact involutionary mirror map over surface vertices built once on the
    /// symmetric base body (topological Catmull-Clark propagation from the 1,621-vertex cage).
    mirror_map: Vec<Option<usize>>,
}

impl CachedSubdivTopo {
    fn subdivide_positions(&self, cage_verts: &[Vec3]) -> Vec<Vec3> {
        let mut cur = cage_verts.to_vec();
        for step in &self.steps {
            cur = step.apply_positions(&cur);
        }
        cur
    }

    fn subdivide_weights(&self, cage_ws: &[Vec<(usize, f64)>]) -> Vec<Vec<(usize, f64)>> {
        let mut cur = cage_ws.to_vec();
        for step in &self.steps {
            cur = step.apply_weights(&cur);
        }
        cur
    }

    /// Fast zero-HashMap equivalent of `self_check_poly` using cached face adjacency and an
    /// X-sorted sweep for coincident vertices (`< 1e-5 m`). Identical counts, ~30x faster!
    fn fast_self_check(&self, verts: &[Vec3]) -> SelfCheckReport {
        self.fast_self_check_on(verts, &self.final_faces, &self.adj_face_pairs, self.open_edges)
    }

    /// The same check on the faces before the feet are re-cut (`original_faces`).
    fn fast_self_check_original(&self, verts: &[Vec3]) -> SelfCheckReport {
        self.fast_self_check_on(
            verts,
            &self.original_faces,
            &self.original_adj_face_pairs,
            self.original_open_edges,
        )
    }

    fn fast_self_check_on(
        &self,
        verts: &[Vec3],
        faces: &[Vec<usize>],
        adj_face_pairs: &[(usize, usize)],
        open_edges: usize,
    ) -> SelfCheckReport {
        let nf = faces.len();
        let mut normals = Vec::with_capacity(nf);
        for f in faces {
            let n = if f.len() == 4 {
                let p0 = verts[f[0]];
                let p1 = verts[f[1]];
                let p2 = verts[f[2]];
                let p3 = verts[f[3]];
                p1.sub(p0).cross(p2.sub(p0)).add(p3.sub(p2).cross(p0.sub(p2)))
            } else if f.len() >= 3 {
                // The whole polygon's area vector (a fan from its first corner), as
                // `self_check_poly` takes it: the mitten hands at Low have faces of five and more.
                let p0 = verts[f[0]];
                let mut acc = Vec3::ZERO;
                for k in 1..(f.len() - 1) {
                    acc = acc.add(verts[f[k]].sub(p0).cross(verts[f[k + 1]].sub(p0)));
                }
                acc
            } else {
                Vec3::ZERO
            };
            let l = n.length();
            normals.push(n.scale(1.0 / (l + 1e-15)));
        }
        let mut folded = vec![false; nf];
        for &(f0, f1) in adj_face_pairs {
            if normals[f0].dot(normals[f1]) < -0.2 {
                folded[f0] = true;
                folded[f1] = true;
            }
        }
        let total_folds = folded.iter().filter(|&&b| b).count();

        // X-sorted sweep for coincident vertices within 1e-5 m (no HashMap / Vec allocations).
        let tol = 1e-5_f64;
        let tol2 = tol * tol;
        let mut order: Vec<usize> = (0..verts.len()).collect();
        order.sort_unstable_by(|&a, &b| verts[a].x.total_cmp(&verts[b].x));
        let mut coincident = 0usize;
        for ii in 0..order.len() {
            let a = order[ii];
            let pa = verts[a];
            let max_x = pa.x + tol;
            for &b in &order[(ii + 1)..] {
                let pb = verts[b];
                if pb.x > max_x {
                    break;
                }
                if (pb.y - pa.y).abs() < tol
                    && (pb.z - pa.z).abs() < tol
                    && pa.sub(pb).length_sq() < tol2
                {
                    coincident += 1;
                }
            }
        }
        SelfCheckReport {
            open_edges,
            coincident,
            total_folds,
            total_faces: nf,
        }
    }
}

fn build_subdiv_topo(sex: PersonSex, anatomy: bool, levels: usize) -> CachedSubdivTopo {
    let data = body_data();
    let ht = crate::person_head::head_topo();
    let patch = anatomy_patch(sex);
    let mut anat_faces: Vec<Vec<usize>> = ht.body_faces.clone();
    anat_faces.extend(crate::person_head::shift_genital_faces(
        &patch.gen_faces,
        data.n_verts,
    ));
    // Compute exact surface vertex count of the anatomy mesh for this sex & level so smooth-cap
    // crotch points on `anatomy=False` start strictly AFTER the last anatomy `_BODY_POINT`.
    let mut anat_nv = patch.n_total + ht.gen_offset;
    {
        let mut af = anat_faces.clone();
        for _ in 0..levels {
            let step = CcLevelStep::build(anat_nv, af);
            anat_nv = step.nv_out();
            af = step.next_faces;
        }
    }

    let (cage_nv, cage_faces) = if anatomy {
        (patch.n_total + ht.gen_offset, anat_faces)
    } else {
        let mut sm_faces = ht.body_faces.clone();
        sm_faces.extend(ht.smooth_cap_faces.iter().cloned());
        (ht.n_body_verts, sm_faces)
    };
    let mut cage_zones = ht.body_face_zones.clone();
    cage_zones.resize(cage_faces.len(), crate::person_head::FaceZone::Skin);
    let _ = cage_zones;

    let mut steps = Vec::with_capacity(levels);
    let mut cur_nv = cage_nv;
    let mut cur_faces = cage_faces.clone();
    for _ in 0..levels {
        let step = CcLevelStep::build(cur_nv, cur_faces);
        cur_nv = step.nv_out();
        cur_faces = step.next_faces.clone();
        steps.push(step);
    }

    let crotch_start = if anatomy {
        None
    } else {
        Some(anat_nv as u32)
    };
    let (body_point_ids, body_point_count) = compute_shared_body_point_ids(
        cage_nv,
        &cage_faces,
        data,
        levels,
        crotch_start,
    );

    let feet = feet::patches(&steps, &cur_faces);
    let original_faces = cur_faces.clone();
    feet::surface(&mut vec![Vec3::ZERO; cur_nv], &vec![Vec3::ZERO; cage_nv], &feet, levels, Some(&mut cur_faces));
    let mut hand_samples = hands::samples(cage_nv, &steps);
    if levels == 0 {
        hands::mitten_faces(&mut cur_faces, &mut hand_samples);
    }
    let face_zones = crate::person_head::classify_surface_face_zones(cage_nv, &cage_faces, &cur_faces, levels);
    // Precompute interior face adjacency pairs & open-edge count once for fast_self_check.
    let (adj_face_pairs, open_edges) = face_adjacency(&cur_faces);
    let (original_adj_face_pairs, original_open_edges) = face_adjacency(&original_faces);

    // Slice 68 Item 3: build surface mirror map once on the symmetric F1 base topology.
    let base_cage_verts: Vec<Vec3> = {
        let sd = sex_data(data, sex);
        let (mut body_part, gen_extra) = if anatomy {
            let mut gv = apply_ccgen_patch(
                &sd.base_verts,
                &data.faces[..data.n_body_faces],
                patch,
            )
            .0;
            let ge = gv.split_off(data.n_verts);
            (gv, ge)
        } else {
            (sd.base_verts.clone(), Vec::new())
        };
        let mut base_j = sd.base_joints.clone();
        let empty_regions = BTreeMap::new();
        let _ = crate::person_head::apply_head_cage_surgery(
            &mut body_part,
            &mut base_j,
            data,
            sex,
            &LeverValues::default(),
            true,
            &empty_regions,
        );
        body_part.extend_from_slice(&gen_extra);
        body_part
    };
    let mut mirror_map = crate::person_keys::build_cage_mirror_for_topology(data, &base_cage_verts);
    for step in &steps {
        mirror_map = crate::person_keys::propagate_mirror_step(
            &mirror_map,
            step.nv_in,
            &step.edges,
            &step.faces_in,
        );
    }

    CachedSubdivTopo {
        hands: hand_samples,
        feet,
        original_faces,
        steps,
        final_faces: cur_faces,
        face_zones,
        adj_face_pairs,
        open_edges,
        original_adj_face_pairs,
        original_open_edges,
        body_point_ids,
        body_point_count,
        smooth_cap_start: crotch_start,
        mirror_map,
    }
}

/// Pairs of faces that share an edge, and the number of edges that do not have exactly two faces.
fn face_adjacency(faces: &[Vec<usize>]) -> (Vec<(usize, usize)>, usize) {
    let mut edge_faces_map: HashMap<(usize, usize), [usize; 2]> =
        HashMap::with_capacity(faces.len() * 2);
    let mut edge_cnt_map: HashMap<(usize, usize), u8> = HashMap::with_capacity(faces.len() * 2);
    for (fi, f) in faces.iter().enumerate() {
        let m = f.len();
        for k in 0..m {
            let ek = canon_edge(f[k], f[(k + 1) % m]);
            let cnt = edge_cnt_map.entry(ek).or_insert(0);
            let slot = *cnt as usize;
            if slot < 2 {
                edge_faces_map.entry(ek).or_insert([0, 0])[slot] = fi;
            }
            *cnt = cnt.saturating_add(1);
        }
    }
    let mut adj_face_pairs = Vec::with_capacity(edge_cnt_map.len());
    let mut open_edges = 0usize;
    for (ek, cnt) in edge_cnt_map {
        if cnt == 2 {
            let fs = edge_faces_map[&ek];
            adj_face_pairs.push((fs[0], fs[1]));
        } else {
            open_edges += 1;
        }
    }
    (adj_face_pairs, open_edges)
}

fn cached_subdiv_topo(sex: PersonSex, anatomy: bool, levels: usize) -> &'static CachedSubdivTopo {
    static CACHE: [OnceLock<CachedSubdivTopo>; 12] = [const { OnceLock::new() }; 12];
    let si = if sex.is_male() { 0 } else { 1 };
    let ai = if anatomy { 1 } else { 0 };
    let li = levels.min(2);
    let slot = (si * 2 + ai) * 3 + li;
    CACHE[slot].get_or_init(|| build_subdiv_topo(sex, anatomy, li))
}

fn make_poly_mesh(
    verts: Vec<Vec3>,
    faces: &[Vec<usize>],
    has_mat: bool,
    face_zones: &[crate::person_head::FaceZone],
    skin_color: &Color,
) -> PolyMesh {
    let mouth_lin = Color::parse("#3d1414")
        .expect("valid mouth cavity hex")
        .to_linear_rgb();
    let skin_lin = skin_color.to_linear_rgb();
    let socket_lin = [
        skin_lin[0] * 0.16,
        skin_lin[1] * 0.14,
        skin_lin[2] * 0.14,
    ];
    let poly_faces = faces
        .iter()
        .enumerate()
        .map(|(fi, f)| {
            let material_idx = has_mat.then_some(0);
            let zone = face_zones
                .get(fi)
                .copied()
                .unwrap_or(crate::person_head::FaceZone::Skin);
            let vertex_colors = match zone {
                crate::person_head::FaceZone::MouthCavity => Some(vec![mouth_lin; f.len()]),
                crate::person_head::FaceZone::EyeSocket => Some(vec![socket_lin; f.len()]),
                _ => None,
            };
            PolyFace {
                verts: f.clone(),
                color_idx: 0,
                texture_idx: None,
                material_idx,
                uvs: Vec::new(),
                vertex_colors,
            }
        })
        .collect();
    PolyMesh {
        verts,
        faces: poly_faces,
        creases: Vec::new(),
    }
}

/// Uniform scaling for explicit stature outside the height table.
#[derive(Debug, Clone, Copy)]
pub struct StatureWarp {
    pub active: bool,
    pub uniform_scale: f64,
}

impl StatureWarp {
    fn identity() -> Self {
        Self {
            active: false,
            uniform_scale: 1.0,
        }
    }

    fn build(stature_m: f64, target_m: f64) -> Self {
        if stature_m <= 1e-6 || (target_m - stature_m).abs() <= 0.001 {
            return Self::identity();
        }
        Self {
            active: true,
            uniform_scale: target_m / stature_m,
        }
    }

    #[inline]
    fn apply(&self, p: Vec3) -> Vec3 {
        if !self.active {
            return p;
        }
        p.scale(self.uniform_scale)
    }
}

#[derive(Debug, Clone)]
pub struct PersonPlan {
    pub belly_projection_mm: f64,
    pub params: PersonParams,
    pub cage_verts: Vec<Vec3>,
    pub cage_faces: Vec<Vec<usize>>,
    pub subdiv_verts: Vec<Vec3>,
    pub subdiv_faces: Vec<Vec<usize>>,
    pub subdiv_face_zones: Vec<crate::person_head::FaceZone>,
    pub head_meta: crate::person_head::HeadGeometryMeta,
    /// Canonical shared body point ID per `subdiv_verts` entry (`_BODY_POINT`): identical across
    /// `anatomy=False` and `anatomy=True` for all `0..body_point_count` non-crotch points.
    pub body_point_ids: Vec<u32>,
    pub body_point_count: usize,
    pub smooth_cap_body_point_start: Option<u32>,
    pub crotch_anchors: Vec<PointAnchor>,
    pub moved_by_anatomy: Vec<MovedByAnatomy>,
    pub genital_envelope_pts: Vec<Vec3>,
    pub genital_envelope_anchor: Option<Vec3>,
    pub joints: HashMap<String, Vec3>,
    pub creases: HashMap<String, Vec<Vec3>>,
    face_landmarks_cache: std::sync::OnceLock<BTreeMap<String, crate::person_face::FaceLandmark>>,
    pub ground_dy: f64,
    pub stature_m: f64,
    pub stature_scale: f64,
    pub stature_warp: StatureWarp,
    pub self_check: SelfCheckReport,
    pub stretch: StretchReport,
    pub beyond_human: Vec<BeyondHumanAdvice>,
    pub advice: Vec<String>,
    pub nipple_report: Option<NippleReport>,
    pub nipple_spec: Option<Arc<NippleMeshSpec>>,
    pub nipple_domes: Vec<(Vec3, Vec3, f64, f64)>,
    pub face_spec: Option<Arc<crate::person_head::PersonFaceMeshSpec>>,
    /// Slice 68: cached cage vertices & joints right before `apply_region_dials` so region-only,
    /// bust-only, and move-only shape keys reuse the base lever-table work without redoing it.
    pub pre_region_verts: Vec<Vec3>,
    pub pre_region_joints: Vec<Vec3>,
}

impl PersonPlan {
    /// Lazily compute and cache the 39 anatomical face landmarks on the outer body surface.
    pub fn face_landmarks(&self) -> &BTreeMap<String, crate::person_face::FaceLandmark> {
        self.face_landmarks_cache.get_or_init(|| {
            crate::person_face::find_face_landmarks(
                self.cage_verts.len(),
                &self.cage_faces,
                &self.subdiv_verts,
                &self.subdiv_faces,
                &self.body_point_ids,
                &self.joints,
                self.params.detail.levels(),
                body_data(),
            )
        })
    }
}

/// Compute canonical shared body point IDs (`_BODY_POINT`) across `anatomy=False` and
/// `anatomy=True` (male & female) at any subdivision level `0, 1, 2`.
///
/// Every subdivided vertex derived from the shared 1,620 body cage points (`0..1621` excluding
/// point `850`) and 1,602 body cage faces (`data.faces[..1602]`) gets a deterministic ID in
/// `0..body_point_count` that is 100% identical regardless of `anatomy` or `sex`. Every
/// crotch-only vertex (point `850`, smooth cap, or genital patch) receives sequential IDs
/// starting at `body_point_count` in `_POINT` order.
fn compute_shared_body_point_ids(
    cage_nv: usize,
    cage_faces: &[Vec<usize>],
    _data: &PersonBodyData,
    levels: usize,
    crotch_id_start: Option<u32>,
) -> (Vec<u32>, usize) {
    let ht = crate::person_head::head_topo();
    let mut canon_nv = ht.n_body_verts; // F1 shared body verts (vertex 850 unused in body faces)
    let mut canon_faces: Vec<Vec<usize>> = ht.body_faces.clone();
    let n_canon_body_faces = canon_faces.len();

    let mut actual_nv = cage_nv;
    let mut actual_faces: Vec<Vec<usize>> = cage_faces.to_vec();
    let mut actual_to_canon: Vec<Option<usize>> = (0..actual_nv)
        .map(|v| {
            if v < ht.n_body_verts && v != 850 {
                Some(v)
            } else {
                None
            }
        })
        .collect();
    let mut actual_face_to_canon: Vec<Option<usize>> = (0..actual_faces.len())
        .map(|fi| if fi < n_canon_body_faces { Some(fi) } else { None })
        .collect();

    for _ in 0..levels {
        // 1. Canonical body-only topology step (matches catmull_clark_positions edge/face order).
        let canon_nf = canon_faces.len();
        let mut canon_edge_to_id: HashMap<(usize, usize), usize> =
            HashMap::with_capacity(canon_nf * 4);
        let mut canon_ne = 0usize;
        for f in &canon_faces {
            let m = f.len();
            for k in 0..m {
                let ek = canon_edge(f[k], f[(k + 1) % m]);
                canon_edge_to_id.entry(ek).or_insert_with(|| {
                    let id = canon_ne;
                    canon_ne += 1;
                    id
                });
            }
        }
        let canon_edge_base = canon_nv;
        let canon_face_base = canon_nv + canon_ne;
        let mut canon_child_base = Vec::with_capacity(canon_nf);
        let mut next_canon_faces = Vec::with_capacity(canon_nf * 4);
        for (fi, f) in canon_faces.iter().enumerate() {
            let m = f.len();
            canon_child_base.push(next_canon_faces.len());
            let fp = canon_face_base + fi;
            for k in 0..m {
                let vc = f[k];
                let vn = f[(k + 1) % m];
                let vp = f[(k + m - 1) % m];
                let en = canon_edge_base + canon_edge_to_id[&canon_edge(vc, vn)];
                let ep = canon_edge_base + canon_edge_to_id[&canon_edge(vp, vc)];
                next_canon_faces.push(vec![vc, en, fp, ep]);
            }
        }
        let next_canon_nv = canon_nv + canon_ne + canon_nf;

        // 2. Actual mesh topology step (exact same edge/face order as catmull_clark_positions).
        let actual_nf = actual_faces.len();
        let mut actual_edge_to_id: HashMap<(usize, usize), usize> =
            HashMap::with_capacity(actual_nf * 4);
        let mut actual_edges: Vec<(usize, usize)> = Vec::with_capacity(actual_nf * 2);
        for f in &actual_faces {
            let m = f.len();
            for k in 0..m {
                let ek = canon_edge(f[k], f[(k + 1) % m]);
                actual_edge_to_id.entry(ek).or_insert_with(|| {
                    let id = actual_edges.len();
                    actual_edges.push(ek);
                    id
                });
            }
        }
        let actual_ne = actual_edges.len();
        let actual_edge_base = actual_nv;
        let actual_face_base = actual_nv + actual_ne;

        let mut next_actual_to_canon: Vec<Option<usize>> =
            Vec::with_capacity(actual_nv + actual_ne + actual_nf);
        // Old vertices keep their canonical id.
        next_actual_to_canon.extend_from_slice(&actual_to_canon);
        // Edge vertices map to canonical edge vertex iff both endpoints are body verts and their
        // edge belongs to the canonical body mesh.
        for &(u, v) in &actual_edges {
            let mapped = match (actual_to_canon[u], actual_to_canon[v]) {
                (Some(cu), Some(cv)) => canon_edge_to_id
                    .get(&canon_edge(cu, cv))
                    .map(|&ceid| canon_edge_base + ceid),
                _ => None,
            };
            next_actual_to_canon.push(mapped);
        }
        // Face vertices map to canonical face vertex iff face is a body face.
        for fi in 0..actual_nf {
            next_actual_to_canon.push(actual_face_to_canon[fi].map(|cfi| canon_face_base + cfi));
        }

        let mut next_actual_faces = Vec::with_capacity(actual_nf * 4);
        let mut next_actual_face_to_canon = Vec::with_capacity(actual_nf * 4);
        for (fi, f) in actual_faces.iter().enumerate() {
            let m = f.len();
            let fp = actual_face_base + fi;
            let c_base = actual_face_to_canon[fi].map(|cfi| canon_child_base[cfi]);
            for k in 0..m {
                let vc = f[k];
                let vn = f[(k + 1) % m];
                let vp = f[(k + m - 1) % m];
                let en = actual_edge_base + actual_edge_to_id[&canon_edge(vc, vn)];
                let ep = actual_edge_base + actual_edge_to_id[&canon_edge(vp, vc)];
                next_actual_faces.push(vec![vc, en, fp, ep]);
                next_actual_face_to_canon.push(c_base.map(|b| b + k));
            }
        }

        canon_nv = next_canon_nv;
        canon_faces = next_canon_faces;
        actual_nv = actual_nv + actual_ne + actual_nf;
        actual_faces = next_actual_faces;
        actual_to_canon = next_actual_to_canon;
        actual_face_to_canon = next_actual_face_to_canon;
    }

    // Dense shared IDs: canonical indices 0..canon_nv excluding unused 850 -> 0..body_point_count.
    // On `anatomy=True`, anatomy-only points take `body_point_count .. anat_nv - 1`.
    // On `anatomy=False`, smooth-cap crotch points start at `crotch_id_start` (`anat_nv`) so no
    // `_BODY_POINT` number ever refers to two different places across `anatomy=False` and `True`.
    let body_point_count = canon_nv - 1;
    let mut next_crotch = crotch_id_start.unwrap_or(body_point_count as u32);
    let mut ids = Vec::with_capacity(actual_nv);
    for m in actual_to_canon {
        if let Some(cid) = m {
            let dense = if cid < 850 { cid } else { cid - 1 };
            ids.push(dense as u32);
        } else {
            ids.push(next_crotch);
            next_crotch += 1;
        }
    }
    (ids, body_point_count)
}

/// Exact fingertip / thumbtip position computed from the subdivided body surface points in a
/// finger region, replacing the heuristic `+0.6`/`+0.5` distal-bone extrapolation.
fn surface_finger_tip(
    subdiv_verts: &[Vec3],
    data: &PersonBodyData,
    region_name: &str,
    distal_joint: Vec3,
    prev_joint: Vec3,
) -> Vec3 {
    let dir = distal_joint.sub(prev_joint);
    let len = dir.length();
    if len <= 1e-9 {
        return distal_joint;
    }
    let u = dir.scale(1.0 / len);
    let mut max_proj = f64::NEG_INFINITY;
    let mut candidates: Vec<(f64, Vec3)> = Vec::new();
    let n_body = data.n_verts.min(subdiv_verts.len());
    for i in 0..n_body {
        if data.region_names[data.point_region[i] as usize] == region_name {
            let p = subdiv_verts[i];
            let proj = p.sub(distal_joint).dot(u);
            if proj > max_proj {
                max_proj = proj;
            }
            candidates.push((proj, p));
        }
    }
    if candidates.is_empty() || !max_proj.is_finite() {
        return distal_joint;
    }
    // Average the vertices within 3 mm of the furthest surface point along the distal bone axis
    // so the tip lands squarely on the rounded fingertip cap rather than an off-center corner.
    let mut acc = Vec3::ZERO;
    let mut cnt = 0usize;
    for (proj, p) in candidates {
        if proj >= max_proj - 0.003 {
            acc = acc.add(p);
            cnt += 1;
        }
    }
    if cnt > 0 {
        acc.scale(1.0 / (cnt as f64))
    } else {
        distal_joint
    }
}

fn round6(v: f64) -> f64 {
    (v * 1_000_000.0).round() / 1_000_000.0
}

/// For every crotch-only / non-shared surface vertex (`body_point_ids[vi] >= body_point_count`),
/// find its nearest shared body triangle (`0..body_point_count`) and barycentric anchor + residual
/// offset so callers can follow all points seamlessly across `anatomy=False` and `anatomy=True`.
fn compute_crotch_anchors(
    sv: &[Vec3],
    sf: &[Vec<usize>],
    body_point_ids: &[u32],
    body_point_count: usize,
) -> Vec<PointAnchor> {
    let bpc = body_point_count as u32;
    let crotch_pts: Vec<usize> = (0..sv.len())
        .filter(|&vi| body_point_ids[vi] >= bpc)
        .collect();
    if crotch_pts.is_empty() {
        return Vec::new();
    }
    let mut c_min = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut c_max = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for &vi in &crotch_pts {
        let p = sv[vi];
        c_min = Vec3::new(c_min.x.min(p.x), c_min.y.min(p.y), c_min.z.min(p.z));
        c_max = Vec3::new(c_max.x.max(p.x), c_max.y.max(p.y), c_max.z.max(p.z));
    }
    let pad = 0.12_f64;
    let box_min = Vec3::new(c_min.x - pad, c_min.y - pad, c_min.z - pad);
    let box_max = Vec3::new(c_max.x + pad, c_max.y + pad, c_max.z + pad);

    // Collect shared-body triangles near the crotch bounding box (typically ~150-600 triangles).
    let mut cand_tris: Vec<[usize; 3]> = Vec::new();
    let mut cand_verts: BTreeSet<usize> = BTreeSet::new();
    let in_box = |p: Vec3| -> bool {
        p.x >= box_min.x
            && p.x <= box_max.x
            && p.y >= box_min.y
            && p.y <= box_max.y
            && p.z >= box_min.z
            && p.z <= box_max.z
    };
    for f in sf {
        if f.len() < 3 || !f.iter().all(|&v| body_point_ids[v] < bpc) {
            continue;
        }
        if !f.iter().any(|&v| in_box(sv[v])) {
            continue;
        }
        for &v in f {
            cand_verts.insert(v);
        }
        if f.len() == 3 {
            cand_tris.push([f[0], f[1], f[2]]);
        } else {
            for k in 1..(f.len() - 1) {
                cand_tris.push([f[0], f[k], f[k + 1]]);
            }
        }
    }
    // Fallback if pad was too tight: include all shared-body faces.
    if cand_tris.is_empty() {
        for f in sf {
            if f.len() < 3 || !f.iter().all(|&v| body_point_ids[v] < bpc) {
                continue;
            }
            for &v in f {
                cand_verts.insert(v);
            }
            for k in 1..(f.len() - 1) {
                cand_tris.push([f[0], f[k], f[k + 1]]);
            }
        }
    }
    let cand_vert_list: Vec<usize> = cand_verts.into_iter().collect();

    let mut anchors = Vec::with_capacity(crotch_pts.len());
    for vi in crotch_pts {
        let p = sv[vi];
        let mut best_d2 = f64::INFINITY;
        let mut best_tri = [0usize; 3];
        let mut best_q = p;
        let mut best_bary = [1.0, 0.0, 0.0];
        for &t in &cand_tris {
            let (q, bary) = closest_point_on_tri(p, sv[t[0]], sv[t[1]], sv[t[2]]);
            let d2 = p.sub(q).length_sq();
            if d2 < best_d2 {
                best_d2 = d2;
                best_tri = t;
                best_q = q;
                best_bary = bary;
            }
        }
        let mut best_v_d2 = f64::INFINITY;
        let mut best_bp = body_point_ids[best_tri[0]];
        for &cv in &cand_vert_list {
            let d2 = p.sub(sv[cv]).length_sq();
            if d2 < best_v_d2 {
                best_v_d2 = d2;
                best_bp = body_point_ids[cv];
            }
        }
        let w0 = round6(best_bary[0]);
        let w1 = round6(best_bary[1]);
        let w2 = round6(1.0 - w0 - w1);
        let off = p.sub(best_q);
        anchors.push(PointAnchor {
            point: vi as u32,
            body_point: body_point_ids[vi],
            nearest_body_point: best_bp,
            distance_mm: round4(off.length() * 1000.0),
            body_points: [
                body_point_ids[best_tri[0]],
                body_point_ids[best_tri[1]],
                body_point_ids[best_tri[2]],
            ],
            weights: [w0, w1, w2],
            offset: [round6(off.x), round6(off.y), round6(off.z)],
        });
    }
    anchors
}

/// Stage 4e: what the default woman's flat chest fixes for the bust drape, per topology and
/// level of detail.
fn cached_bust_canon(anatomy: bool, levels: usize) -> &'static crate::person_bust::BustCanon {
    use crate::person_bust::{build_canon, BustCanon, LevelEdges};
    static CACHE: [OnceLock<BustCanon>; 6] = [const { OnceLock::new() }; 6];
    let li = levels.min(2);
    CACHE[(if anatomy { 3 } else { 0 }) + li].get_or_init(|| {
        let topo = cached_subdiv_topo(PersonSex::Female, anatomy, li);
        let data = body_data();
        let lv = LeverValues {
            bust: 0.0,
            ..LeverValues::default()
        };
        let empty = BTreeMap::new();
        let (wc, faces, wj, _, _) =
            build_cage_raw_with_options(PersonSex::Female, &lv, anatomy, true, true, &[], &empty)
                .expect("the default cage builds");
        let ht = crate::person_head::head_topo();
        let torso: Vec<bool> = (0..wc.len())
            .map(|i| i < ht.n_body_verts && data.region_names[ht.point_region[i] as usize] == "torso")
            .collect();
        let steps: Vec<LevelEdges> = topo
            .steps
            .iter()
            .map(|s| LevelEdges {
                nv_in: s.nv_in,
                edges: &s.edges,
            })
            .collect();
        build_canon(
            &faces,
            &torso,
            &steps,
            &topo.final_faces,
            &|c| topo.subdivide_positions(c),
            &wc,
            wj[data.joint_index["pelvis"]],
            wj[data.joint_index["neck"]],
        )
    })
}

struct BustWallCache {
    wall: Vec<Vec3>,
    field: crate::person_bust::WallField,
    frame: crate::person_bust::Frame,
    cage_len: usize,
}

fn build_bust_wall_cache(
    topo: &CachedSubdivTopo,
    levels: usize,
    sex: PersonSex,
    lv: &LeverValues,
    anatomy: bool,
    gravity: bool,
    auto_age: bool,
    outer_cage_moves: &[(usize, Vec3)],
    regions: &BTreeMap<String, RegionDial>,
    frame_fn: &dyn Fn(Vec3) -> Vec3,
) -> Result<BustWallCache, String> {
    use crate::person_bust::{Frame, WallField};
    let canon = cached_bust_canon(anatomy, levels);
    let lv_w = LeverValues { bust: 0.0, ..*lv };
    let mut regions_w = regions.clone();
    regions_w.remove("breast_l");
    regions_w.remove("breast_r");
    let (pre_v, pre_j, _) =
        build_cage_pre_regions(sex, &lv_w, anatomy, gravity, auto_age, auto_age, false);
    let (mut wc, _, mut wj, _) = finalize_cage_post_regions(
        pre_v,
        pre_j,
        sex,
        &lv_w,
        anatomy,
        gravity,
        auto_age,
        outer_cage_moves,
        &regions_w,
    )?;
    for p in wc.iter_mut() {
        *p = frame_fn(*p);
    }
    for p in wj.iter_mut() {
        *p = frame_fn(*p);
    }
    let cage_len = wc.len();
    let wall = topo.subdivide_positions(&wc);
    let data = body_data();
    let frame = Frame {
        pel: wj[data.joint_index["pelvis"]],
        neck: wj[data.joint_index["neck"]],
        k: stature_of(&wall) / canon.stature(),
    };
    let field = if levels == 0 {
        let t1 = cached_subdiv_topo(sex, anatomy, 1);
        let w1 = t1.subdivide_positions(&wc);
        WallField::build(&w1, &t1.final_faces, &cached_bust_canon(anatomy, 1).field_faces, &frame)
    } else {
        WallField::build(&wall, &topo.final_faces, &canon.field_faces, &frame)
    };
    Ok(BustWallCache {
        wall,
        field,
        frame,
        cage_len,
    })
}

/// Stage 4e: for a woman on the engine path with a bust above 0.5 (or heavy), drape the breasts
/// on a freshly subdivided surface. `sv` was built from these same arguments; `frame_fn` is
/// whatever the caller did to the cage before subdividing it (nothing, or the stature warp).
#[allow(clippy::too_many_arguments)]
fn drape_bust(
    sv: &mut [Vec3],
    topo: &CachedSubdivTopo,
    levels: usize,
    sex: PersonSex,
    lv: &LeverValues,
    anatomy: bool,
    gravity: bool,
    auto_age: bool,
    cage_moves: &[(usize, Vec3)],
    regions: &BTreeMap<String, RegionDial>,
    frame_fn: &dyn Fn(Vec3) -> Vec3,
) -> Result<(), String> {
    drape_bust_with_cache(
        sv,
        topo,
        levels,
        sex,
        lv,
        anatomy,
        gravity,
        auto_age,
        cage_moves,
        regions,
        frame_fn,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn drape_bust_with_cache(
    sv: &mut [Vec3],
    topo: &CachedSubdivTopo,
    levels: usize,
    sex: PersonSex,
    lv: &LeverValues,
    anatomy: bool,
    gravity: bool,
    auto_age: bool,
    cage_moves: &[(usize, Vec3)],
    regions: &BTreeMap<String, RegionDial>,
    frame_fn: &dyn Fn(Vec3) -> Vec3,
    wall_cache: Option<&BustWallCache>,
) -> Result<(), String> {
    use crate::person_bust::{drape, BustSpec};
    let Some(mut spec) = BustSpec::for_levers(!sex.is_male(), auto_age, lv) else {
        return Ok(());
    };
    spec.dials = [regions.get("breast_l").copied(), regions.get("breast_r").copied()];
    let canon = cached_bust_canon(anatomy, levels);
    let (inner, outer): (Vec<(usize, Vec3)>, Vec<(usize, Vec3)>) = cage_moves
        .iter()
        .copied()
        .partition(|(i, _)| canon.inner_cage.binary_search(i).is_ok());
    let owned_cache;
    let wc_ref = match wall_cache {
        Some(c) => c,
        None => {
            owned_cache = build_bust_wall_cache(
                topo, levels, sex, lv, anatomy, gravity, auto_age, &outer, regions, frame_fn,
            )?;
            &owned_cache
        }
    };
    if wc_ref.wall.len() != sv.len() {
        return Ok(());
    }
    let inner_sv = if inner.is_empty() {
        None
    } else {
        let mut d = vec![Vec3::ZERO; wc_ref.cage_len];
        for (i, dl) in inner {
            d[i] = d[i].add(dl);
        }
        Some(topo.subdivide_positions(&d))
    };
    drape(
        sv,
        &wc_ref.wall,
        &wc_ref.field,
        &wc_ref.frame,
        canon,
        &spec,
        inner_sv.as_deref(),
    );
    Ok(())
}

fn eval_subdiv_for_params(
    params: &PersonParams,
    topo: &CachedSubdivTopo,
    levels: usize,
) -> Result<
    (
        Vec<Vec3>,
        Vec<Vec<usize>>,
        Vec<Vec3>,
        HashMap<String, Vec<usize>>,
        StretchReport,
        crate::person_head::HeadGeometryMeta,
        Vec<Vec3>,
        f64,
        f64,
        Vec<Vec3>,
        Vec<Vec3>,
    ),
    String,
> {
    let (cage_verts, cage_faces, joint_pts, crease_ids, stretch, head_meta, pre_verts, pre_joints) =
        build_cage_inner_with_pre(
            params.sex,
            &params.levers,
            params.anatomy,
            params.gravity,
            params.auto_age,
            &params.cage_moves,
            &params.regions,
            params.auto_age || levels != 2,
            levels == 0,
        )?;
    let mut sv = topo.subdivide_positions(&cage_verts);
    crate::person_head::enforce_eyeball_clearance(&mut sv, &head_meta);
    hands::detail(&mut sv, topo, params.auto_age);
    drape_bust(
        &mut sv,
        topo,
        levels,
        params.sex,
        &params.levers,
        params.anatomy,
        params.gravity,
        params.auto_age,
        &params.cage_moves,
        &params.regions,
        &|p| p,
    )?;
    if params.auto_age || levels != 2 {
        feet::surface(&mut sv, &cage_verts, &topo.feet, levels, None);
    }
    for &(idx, delta) in &params.surface_moves {
        if idx >= sv.len() {
            return Err(format!(
                "surface_moves: point index {idx} is out of range (surface has {} points)",
                sv.len()
            ));
        }
        sv[idx] = sv[idx].add(delta);
    }
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for p in &sv {
        if p.y < min_y {
            min_y = p.y;
        }
        if p.y > max_y {
            max_y = p.y;
        }
    }
    Ok((
        cage_verts,
        cage_faces,
        joint_pts,
        crease_ids,
        stretch,
        head_meta,
        sv,
        -min_y,
        max_y - min_y,
        pre_verts,
        pre_joints,
    ))
}

/// Build the smooth convex garment envelope over `anatomy=True`'s genitals, joined smoothly to
/// the pubis, groin, perineum, and inner thighs so garments and `crotch_anchors` see one rounded
/// mass with no gap between the genitals and the body or thighs.
fn build_genital_envelope(
    sv_off: &[Vec3],
    sf_off: &[Vec<usize>],
    bpid_off: &[u32],
    sv_on: &[Vec3],
    bpid_on: &[u32],
    body_point_count: usize,
) -> (Vec<Vec3>, Vec<bool>, Vec<Vec3>, Option<Vec3>) {
    let nv = sv_off.len();
    let bpc = body_point_count as u32;
    let mut gen_pts: Vec<Vec3> = Vec::new();
    let mut g_min = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut g_max = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    // 5 mm spatial dedup of genital points keeps envelope math exact & under 2 ms at L2.
    let mut seen_g: HashMap<(i32, i32, i32), ()> = HashMap::new();
    for (vi, &bp) in bpid_on.iter().enumerate() {
        if bp >= bpc {
            let p = sv_on[vi];
            g_min = Vec3::new(g_min.x.min(p.x), g_min.y.min(p.y), g_min.z.min(p.z));
            g_max = Vec3::new(g_max.x.max(p.x), g_max.y.max(p.y), g_max.z.max(p.z));
            let key = (
                (p.x * 200.0).round() as i32,
                (p.y * 200.0).round() as i32,
                (p.z * 200.0).round() as i32,
            );
            if seen_g.insert(key, ()).is_none() {
                gen_pts.push(p);
            }
        }
    }
    if gen_pts.is_empty() {
        return (sv_off.to_vec(), vec![false; nv], Vec::new(), None);
    }

    let g_x_half = g_min.x.abs().max(g_max.x.abs());
    let y_anc = g_max.y + 0.040;
    let z_anc = g_min.z - 0.060;
    let env_anchor = Vec3::new(g_x_half, y_anc, z_anc);

    // Outward normals & adjacency of smooth-cap surface around the groin.
    let mut norms = vec![Vec3::ZERO; nv];
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); nv];
    let x_hw = g_x_half + 0.032;
    let y_lo = g_min.y - 0.014;
    let y_hi = g_max.y + 0.032;
    let z_lo = g_min.z - 0.012;
    let mut near_groin = vec![false; nv];
    for (i, &p) in sv_off.iter().enumerate() {
        if bpid_off[i] >= bpc
            || (p.x.abs() <= x_hw + 0.04 && p.y >= y_lo - 0.04 && p.y <= y_hi + 0.04 && p.z >= z_lo - 0.04)
        {
            near_groin[i] = true;
        }
    }
    for f in sf_off {
        let m = f.len();
        if m < 3 || !f.iter().any(|&v| near_groin[v]) {
            continue;
        }
        let mut fn_v = sv_off[f[1]].sub(sv_off[f[0]]).cross(sv_off[f[2]].sub(sv_off[f[0]]));
        if m == 4 {
            fn_v = fn_v.add(sv_off[f[2]].sub(sv_off[f[0]]).cross(sv_off[f[3]].sub(sv_off[f[0]])));
        }
        for k in 0..m {
            let a = f[k];
            let b = f[(k + 1) % m];
            norms[a] = norms[a].add(fn_v);
            if !adj[a].contains(&b) {
                adj[a].push(b);
            }
            if !adj[b].contains(&a) {
                adj[b].push(a);
            }
        }
    }
    for n in &mut norms {
        let l = n.length();
        if l > 1e-12 {
            *n = n.scale(1.0 / l);
        }
    }

    let g_coords: Vec<(f64, f64, f64)> = gen_pts
        .iter()
        .map(|&p| {
            let dy = p.y - y_anc;
            let dz = p.z - z_anc;
            (p.x, dy.hypot(dz), dy.atan2(dz))
        })
        .collect();

    let sstep = |t: f64| -> f64 {
        let c = t.clamp(0.0, 1.0);
        c * c * (3.0 - 2.0 * c)
    };

    let mut idx_reg: Vec<usize> = Vec::new();
    let mut fade = vec![0.0_f64; nv];
    let mut v_u_yz = vec![Vec3::ZERO; nv];
    let mut v_r = vec![0.0_f64; nv];
    let mut v_th = vec![0.0_f64; nv];
    let mut dr_hard = vec![0.0_f64; nv];
    let mut dr = vec![0.0_f64; nv];

    for i in 0..nv {
        if !near_groin[i] {
            continue;
        }
        let p = sv_off[i];
        let is_cap = bpid_off[i] >= bpc;
        let dy = p.y - y_anc;
        let dz = p.z - z_anc;
        let r = dy.hypot(dz).max(1e-9);
        let th = dy.atan2(dz);
        let u = Vec3::new(0.0, dy / r, dz / r);
        let face_fwd = norms[i].dot(u);
        v_r[i] = r;
        v_th[i] = th;
        v_u_yz[i] = u;
        if !(is_cap
            || (p.x.abs() <= x_hw
                && p.y >= y_lo
                && p.y <= y_hi
                && p.z >= z_lo
                && face_fwd > 0.05))
        {
            continue;
        }
        idx_reg.push(i);
        let fd = if is_cap {
            1.0
        } else {
            sstep((x_hw - p.x.abs()) / 0.048)
                * sstep((p.y - y_lo) / 0.042)
                * sstep((y_hi - p.y) / 0.045)
                * sstep((p.z - z_lo) / 0.028)
                * sstep((face_fwd - 0.05) / 0.42)
        };
        fade[i] = fd;
        let hard_scale = if is_cap { 1.0 } else { sstep((face_fwd - 0.10) / 0.35) };
        let mut best_h = 0.0_f64;
        let mut best_m = 0.0_f64;
        for &(gx, gr, gth) in &g_coords {
            let ex = (gr + 0.0010) - r;
            if ex <= 0.0 {
                continue;
            }
            let dx = p.x - gx;
            let dth = th - gth;
            let d_tight = (dx / 0.018) * (dx / 0.018) + (dth / 0.115) * (dth / 0.115);
            if d_tight < 1.0 && ex > best_h {
                best_h = ex;
            }
            let d_mound = (dx / 0.026) * (dx / 0.026) + (dth / 0.145) * (dth / 0.145);
            if d_mound < 9.0 {
                let mv = ex * (-d_mound).exp();
                if mv > best_m {
                    best_m = mv;
                }
            }
        }
        dr_hard[i] = best_h * hard_scale;
        dr[i] = dr_hard[i].max(best_m * fd);
    }

    // 24 Laplacian passes on scalar radial lift `dr` (keeping strict containment `dr >= dr_hard`).
    for _ in 0..24 {
        let prev = dr.clone();
        for &i in &idx_reg {
            if adj[i].is_empty() {
                continue;
            }
            let mut sum = 0.0_f64;
            for &j in &adj[i] {
                sum += prev[j];
            }
            let avg = sum / (adj[i].len() as f64);
            dr[i] = (prev[i] + 0.50 * (avg - prev[i])).max(dr_hard[i]);
        }
    }

    let mut sv_env = sv_off.to_vec();
    let mut moved = vec![false; nv];
    for &i in &idx_reg {
        if dr[i] > 1e-5 {
            sv_env[i] = sv_off[i].add(v_u_yz[i].scale(dr[i]));
            moved[i] = true;
        }
    }

    // 16 inverse-rest-length tangential relaxation passes maintaining strict containment over G.
    let mut adj_w: HashMap<usize, Vec<(usize, f64)>> = HashMap::with_capacity(idx_reg.len());
    for &i in &idx_reg {
        let mut ws = Vec::with_capacity(adj[i].len());
        for &j in &adj[i] {
            let l0 = sv_off[j].sub(sv_off[i]).length().max(1e-4);
            ws.push((j, 1.0 / l0));
        }
        adj_w.insert(i, ws);
    }
    for _ in 0..16 {
        let prev = sv_env.clone();
        for &i in &idx_reg {
            let Some(nbs) = adj_w.get(&i) else { continue };
            if nbs.is_empty() {
                continue;
            }
            let mut ws = 0.0_f64;
            let mut mean_p = Vec3::ZERO;
            for &(j, w) in nbs {
                ws += w;
                mean_p = mean_p.add(prev[j].scale(w));
            }
            mean_p = mean_p.scale(1.0 / ws.max(1e-12));
            let step = 0.45 * fade[i];
            let mut cand = prev[i].add(mean_p.sub(prev[i]).scale(step));
            let cdy = cand.y - y_anc;
            let cdz = cand.z - z_anc;
            let cr = cdy.hypot(cdz);
            let cth = cdy.atan2(cdz);
            let mut req_r = 0.0_f64;
            for &(gx, gr, gth) in &g_coords {
                let dx = (cand.x - gx) / 0.018;
                let dth = (cth - gth) / 0.115;
                if dx * dx + dth * dth < 1.0 {
                    let rr = gr + 0.0010;
                    if rr > req_r {
                        req_r = rr;
                    }
                }
            }
            if cr < req_r && cr > 1e-9 {
                let sc = req_r / cr;
                cand.y = y_anc + cdy * sc;
                cand.z = z_anc + cdz * sc;
            }
            if cand.sub(sv_off[i]).length_sq() > 1e-10 {
                moved[i] = true;
            }
            sv_env[i] = cand;
        }
    }

    // Collect deduplicated envelope + genital points for fast `bind_part` draping.
    let mut env_pts: Vec<Vec3> = Vec::with_capacity(idx_reg.len() + gen_pts.len());
    for &i in &idx_reg {
        if moved[i] || bpid_off[i] >= bpc {
            env_pts.push(sv_env[i]);
        }
    }
    env_pts.extend_from_slice(&gen_pts);
    (sv_env, moved, env_pts, Some(env_anchor))
}

/// Compute (a) the 49 smooth-cap crotch anchors (on `anatomy=False`, tied to shared body
/// triangles; on `anatomy=True`, sitting directly on the smooth convex genital garment envelope
/// within 0.0 mm <= 0.5 mm — never inside the genitals, never tucked between genitals and body
/// or under the scrotum against the perineum), (b) `moved_by_anatomy` (shared body points moved
/// > 1.0 mm by `anatomy=True`), and (c) the envelope point cloud for `follow_skin` push-out.
fn compute_anatomy_anchors_and_moved(
    params: &PersonParams,
    sv_cur: &[Vec3],
    sf_cur: &[Vec<usize>],
    bpid_cur: &[u32],
    body_point_count: usize,
    ground_dy: f64,
    stature_warp: StatureWarp,
    levels: usize,
) -> Result<(Vec<PointAnchor>, Vec<MovedByAnatomy>, Vec<Vec3>, Option<Vec3>), String> {
    let shift = Vec3::new(0.0, ground_dy, 0.0);
    let other_anat = !params.anatomy;
    let topo_other = cached_subdiv_topo(params.sex, other_anat, levels);
    let (cage_other, _, _joint_other, _, _, _) = build_cage_inner(
        params.sex,
        &params.levers,
        other_anat,
        params.gravity,
        params.auto_age,
        &params.cage_moves,
        &params.regions,
        params.auto_age || levels != 2,
        levels == 0,
    )?;
    let mut sv_other = topo_other.subdivide_positions(&cage_other);
    hands::detail(&mut sv_other, topo_other, params.auto_age);
    drape_bust(
        &mut sv_other,
        topo_other,
        levels,
        params.sex,
        &params.levers,
        other_anat,
        params.gravity,
        params.auto_age,
        &params.cage_moves,
        &params.regions,
        &|p| p,
    )?;
    if params.auto_age || levels != 2 {
        feet::surface(&mut sv_other, &cage_other, &topo_other.feet, levels, None);
    }
    for p in &mut sv_other {
        *p = stature_warp.apply(p.add(shift));
    }

    pregnancy::shape(&mut sv_other, topo_other, params.pregnancy);
    let bpid_other = &topo_other.body_point_ids;
    let (sv_off, sf_off, bpid_off, sv_on, sf_on, bpid_on) = if params.anatomy {
        (&sv_other[..], &topo_other.final_faces[..], &bpid_other[..], sv_cur, sf_cur, bpid_cur)
    } else {
        (sv_cur, sf_cur, bpid_cur, &sv_other[..], &topo_other.final_faces[..], &bpid_other[..])
    };

    // 1. Shared body points moved > 1.0 mm between anatomy=False and anatomy=True.
    let mut pos_off = vec![Vec3::ZERO; body_point_count];
    for (vi, &bp) in bpid_off.iter().enumerate() {
        if (bp as usize) < body_point_count {
            pos_off[bp as usize] = sv_off[vi];
        }
    }
    let mut moved: Vec<MovedByAnatomy> = Vec::new();
    for (vi, &bp) in bpid_on.iter().enumerate() {
        let b = bp as usize;
        if b < body_point_count {
            let d_mm = sv_on[vi].sub(pos_off[b]).length() * 1000.0;
            if d_mm > 1.0 {
                moved.push(MovedByAnatomy {
                    body_point: bp,
                    distance_mm: round4(d_mm),
                });
            }
        }
    }
    moved.sort_by_key(|m| m.body_point);

    // 2. Crotch anchors & smooth garment envelope:
    //    - On anatomy=False: tie the 49 smooth-cap points to shared body triangles.
    //    - On anatomy=True: build the smooth convex genital garment envelope `sv_env` and place
    //      every one of the 49 anchors directly on `sv_env`'s outer surface (0.00 mm <= 0.5 mm).
    let (anchors, env_pts, env_anchor) = if !params.anatomy {
        (
            compute_crotch_anchors(sv_off, sf_off, bpid_off, body_point_count),
            Vec::new(),
            None,
        )
    } else {
        let (sv_env, _, env_pts, env_anchor) =
            build_genital_envelope(sv_off, sf_off, bpid_off, sv_on, bpid_on, body_point_count);

        let mut cap_pts: Vec<usize> = Vec::new();
        let mut cap_min = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
        let mut cap_max = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for (vi, &bp) in bpid_off.iter().enumerate() {
            if (bp as usize) >= body_point_count {
                cap_pts.push(vi);
                let p = sv_env[vi];
                cap_min = Vec3::new(cap_min.x.min(p.x), cap_min.y.min(p.y), cap_min.z.min(p.z));
                cap_max = Vec3::new(cap_max.x.max(p.x), cap_max.y.max(p.y), cap_max.z.max(p.z));
            }
        }
        // Candidate triangles on `anatomy=True` inside expanded envelope AABB.
        let pad = 0.08_f64;
        let mut on_tris: Vec<[usize; 3]> = Vec::new();
        for f in sf_on {
            if f.len() < 3 {
                continue;
            }
            let p0 = sv_on[f[0]];
            if p0.x < cap_min.x - pad
                || p0.x > cap_max.x + pad
                || p0.y < cap_min.y - pad
                || p0.y > cap_max.y + pad
                || p0.z < cap_min.z - pad
                || p0.z > cap_max.z + pad
            {
                continue;
            }
            for k in 1..(f.len() - 1) {
                on_tris.push([f[0], f[k], f[k + 1]]);
            }
        }

        let mut out = Vec::with_capacity(cap_pts.len());
        for vi in cap_pts {
            let env_p = sv_env[vi];
            let mut best_d2 = f64::INFINITY;
            let mut best_tri = [0usize; 3];
            let mut best_bary = [1.0, 0.0, 0.0];
            let mut best_q = env_p;
            for &t in &on_tris {
                let (q, bary) = closest_point_on_tri(env_p, sv_on[t[0]], sv_on[t[1]], sv_on[t[2]]);
                let d2 = env_p.sub(q).length_sq();
                if d2 < best_d2 {
                    best_d2 = d2;
                    best_tri = t;
                    best_bary = bary;
                    best_q = q;
                }
            }
            let mut best_bp = bpid_on[best_tri[0]];
            let mut best_vd2 = f64::INFINITY;
            for &cv in &best_tri {
                let d2 = env_p.sub(sv_on[cv]).length_sq();
                if d2 < best_vd2 {
                    best_vd2 = d2;
                    best_bp = bpid_on[cv];
                }
            }
            let w0 = round6(best_bary[0]);
            let w1 = round6(best_bary[1]);
            let w2 = round6(1.0 - w0 - w1);
            let q_rec = sv_on[best_tri[0]]
                .scale(w0)
                .add(sv_on[best_tri[1]].scale(w1))
                .add(sv_on[best_tri[2]].scale(w2));
            let off = env_p.sub(q_rec);
            out.push(PointAnchor {
                point: vi as u32,
                body_point: bpid_off[vi],
                nearest_body_point: best_bp,
                distance_mm: round4(env_p.sub(best_q).length() * 1000.0),
                body_points: [
                    bpid_on[best_tri[0]],
                    bpid_on[best_tri[1]],
                    bpid_on[best_tri[2]],
                ],
                weights: [w0, w1, w2],
                offset: [round6(off.x), round6(off.y), round6(off.z)],
            });
        }
        (out, env_pts, env_anchor)
    };
    Ok((anchors, moved, env_pts, env_anchor))
}

/// Prepare a parametric person plan before building the rig & final skinned part.
pub fn prepare_person(mut params: PersonParams) -> Result<PersonPlan, String> {
    let beyond_human = params.validate()?;
    let data = body_data();
    let levels = params.detail.levels();
    let topo = cached_subdiv_topo(params.sex, params.anatomy, levels);

    // When height was requested in metres (> 1.0) on adults, solve `params.levers.height` cheaply
    // at cage level first (~0.4 ms/eval), then do at most one subdivided check (< 0.3 mm, bar 1 mm).
    let mut dh_per_m = 2.1_f64;
    if let Some(target_m) = params.height_m.filter(|&hm| hm > 1.0) {
        let cage_target = target_m + if levels > 0 { 0.004 } else { 0.0 };
        let mut h0 = params.levers.height;
        let s0 = stature_of(
            &build_cage_raw_with_options(
                params.sex,
                &params.levers,
                params.anatomy,
                params.gravity,
                params.auto_age,
                &params.cage_moves,
                &params.regions,
            )?
            .0,
        );
        let mut h1 = (h0 + (cage_target - s0) * dh_per_m).clamp(0.0, 1.0);
        if (h1 - h0).abs() > 1e-5 {
            let mut s_prev = s0;
            for _ in 0..3 {
                params.levers.height = h1;
                let s1 = stature_of(
                    &build_cage_raw_with_options(
                        params.sex,
                        &params.levers,
                        params.anatomy,
                        params.gravity,
                        params.auto_age,
                        &params.cage_moves,
                        &params.regions,
                    )?
                    .0,
                );
                let ds = s1 - s_prev;
                if ds.abs() > 1e-6 {
                    dh_per_m = ((h1 - h0) / ds).clamp(0.5, 6.0);
                }
                if (s1 - cage_target).abs() < 0.0002 {
                    break;
                }
                let h_next = (h1 + (cage_target - s1) * dh_per_m).clamp(0.0, 1.0);
                if (h_next - h1).abs() < 1e-6 {
                    break;
                }
                h0 = h1;
                s_prev = s1;
                h1 = h_next;
            }
            params.levers.height = h1;
        }
    }

    let (
        mut cage_verts,
        mut cage_faces,
        mut joint_pts,
        mut crease_ids,
        mut stretch,
        mut head_meta,
        mut sv,
        mut ground_dy,
        mut stature_m,
        pre_region_verts,
        pre_region_joints,
    ) = eval_subdiv_for_params(&params, topo, levels)?;
    let (mut pre_region_verts, mut pre_region_joints) = (pre_region_verts, pre_region_joints);

    // Single subdivided stature check/polish (hits < 0.3 mm without redundant subdiv passes).
    if let Some(target_m) = params.height_m.filter(|&hm| hm > 1.0) {
        let err = target_m - stature_m;
        if err.abs() > 0.0005 {
            let next_h = (params.levers.height + err * dh_per_m).clamp(0.0, 1.0);
            if (next_h - params.levers.height).abs() >= 1e-6 {
                params.levers.height = next_h;
                let res = eval_subdiv_for_params(&params, topo, levels)?;
                cage_verts = res.0;
                cage_faces = res.1;
                joint_pts = res.2;
                crease_ids = res.3;
                stretch = res.4;
                head_meta = res.5;
                sv = res.6;
                ground_dy = res.7;
                stature_m = res.8;
                pre_region_verts = res.9;
                pre_region_joints = res.10;
            }
        }
    }

    // Keep the exact L2 table connectivity for explicit-hunch parity.
    let raw_feet = !params.auto_age && levels == 2;
    let sf = if raw_feet { topo.original_faces.clone() } else { topo.final_faces.clone() };
    let body_point_ids = topo.body_point_ids.clone();
    let body_point_count = topo.body_point_count;
    let smooth_cap_body_point_start = topo.smooth_cap_start;

    let shift = Vec3::new(0.0, ground_dy, 0.0);
    // Soft-limit stature extrapolation: when `height_m` (> 1.0 m) lies outside MakeHuman's table
    // span, scale the grounded geometry and joints to hit the exact stature.
    let mut stature_warp = StatureWarp::identity();
    let mut stature_scale = 1.0_f64;
    if let Some(target_m) = params.height_m.filter(|&hm| hm > 1.0) {
        stature_warp = StatureWarp::build(stature_m, target_m);
        if stature_warp.active {
            stature_scale = stature_warp.uniform_scale;
            stature_m = target_m;
        }
    }

    for p in &mut cage_verts {
        *p = stature_warp.apply(p.add(shift));
    }
    for p in &mut sv {
        *p = stature_warp.apply(p.add(shift));
    }
    for p in &mut joint_pts {
        *p = stature_warp.apply(p.add(shift));
    }
    let pre_eye_sep = head_meta.eye_l_center.sub(head_meta.eye_r_center).length();
    head_meta.eye_l_center = stature_warp.apply(head_meta.eye_l_center.add(shift));
    head_meta.eye_r_center = stature_warp.apply(head_meta.eye_r_center.add(shift));
    head_meta.mouth_center = stature_warp.apply(head_meta.mouth_center.add(shift));
    head_meta.jaw_pivot = stature_warp.apply(head_meta.jaw_pivot.add(shift));
    head_meta.jaw_tip = stature_warp.apply(head_meta.jaw_tip.add(shift));
    if stature_warp.active {
        let new_eye_sep = head_meta.eye_l_center.sub(head_meta.eye_r_center).length();
        if pre_eye_sep > 1e-6 && new_eye_sep > 1e-6 {
            let s = new_eye_sep / pre_eye_sep;
            head_meta.eye_radius_m *= s;
            head_meta.eye_radius_uw_m *= s;
            head_meta.ipd_m *= s;
        }
    }

    let belly_projection_mm = 1000.0 * pregnancy::shape(&mut sv, topo, params.pregnancy);
    let (crotch_anchors, moved_by_anatomy, genital_envelope_pts, genital_envelope_anchor) =
        compute_anatomy_anchors_and_moved(
            &params,
            &sv,
            &sf,
            &body_point_ids,
            body_point_count,
            ground_dy,
            stature_warp,
            levels,
        )?;

    let subdiv_face_zones = if raw_feet {
        crate::person_head::classify_surface_face_zones(cage_verts.len(), &cage_faces, &sf, levels)
    } else {
        topo.face_zones.clone()
    };
    let mut self_check = if raw_feet {
        topo.fast_self_check_original(&sv)
    } else {
        topo.fast_self_check(&sv)
    };

    hands::landmarks(&sv, &mut joint_pts, data);
    if levels == 0 {
        hands::paddle_joints(&sv, &mut joint_pts, data);
    }
    let mut joints = HashMap::with_capacity(data.joint_names.len() + 4);
    for (i, name) in data.joint_names.iter().enumerate() {
        joints.insert(name.clone(), joint_pts[i]);
    }
    // Slice 69: fine face dials act on the subdivided surface and synchronize eye/lid/jaw/mouth joints.
    // Strict byte-for-byte no-op when no fine face dial is set.
    if crate::person_face::has_face_surface_dials(&params.regions) {
        let base_ref_owned = if crate::person_face::has_face_mix_collision(&params.regions) {
            let empty_reg = BTreeMap::new();
            let (base_cage, _, mut base_jpts, base_head_meta) = finalize_cage_post_regions(
                pre_region_verts.clone(),
                pre_region_joints.clone(),
                params.sex,
                &params.levers,
                params.anatomy,
                params.gravity,
                params.auto_age,
                &params.cage_moves,
                &empty_reg,
            )?;
            let mut bsv = topo.subdivide_positions(&base_cage);
            crate::person_head::enforce_eyeball_clearance(&mut bsv, &base_head_meta);
            for p in &mut bsv {
                *p = stature_warp.apply(p.add(shift));
            }
            if bsv.len() < sv.len() {
                bsv.extend_from_slice(&sv[bsv.len()..]);
            }
            for p in &mut base_jpts {
                *p = stature_warp.apply(p.add(shift));
            }
            let mut bjmap = HashMap::with_capacity(data.joint_names.len());
            for (i, name) in data.joint_names.iter().enumerate() {
                bjmap.insert(name.clone(), base_jpts[i]);
            }
            Some((bsv, bjmap))
        } else {
            None
        };
        crate::person_face::apply_face_dials_surface(
            cage_verts.len(),
            &cage_faces,
            &mut sv,
            &sf,
            &body_point_ids,
            &mut joints,
            levels,
            data,
            &params.regions,
            base_ref_owned.as_ref().map(|(v, j)| (v.as_slice(), j)),
        );
        if let Some(&le) = joints.get("l-eye") {
            head_meta.eye_l_center = le;
        }
        if let Some(&re) = joints.get("r-eye") {
            head_meta.eye_r_center = re;
        }
        if let Some(&jw) = joints.get("jaw") {
            head_meta.jaw_tip = jw;
        }
        // Scale procedural eyeball radius gently using the effective (mix-damped) eye size so
        // eyeballs always match F1's damped eyelid opening without turning into tiny beads or
        // crowding the lids on extreme mixes.
        let eye_damped;
        let eye_regs = if crate::person_face::has_face_mix_collision(&params.regions) {
            eye_damped = crate::person_face::damp_face_mix_dials(&params.regions);
            &eye_damped
        } else {
            &params.regions
        };
        let eye_sz_l = eye_regs.get("eye_l").map(|d| d.size).unwrap_or(1.0);
        let eye_sz_r = eye_regs.get("eye_r").map(|d| d.size).unwrap_or(1.0);
        let eye_sz_raw = 0.5 * (eye_sz_l + eye_sz_r);
        let eye_sz = (1.0 + 0.65 * (eye_sz_raw - 1.0)).clamp(0.84, 1.16);
        head_meta.eye_radius_m *= eye_sz;
        self_check = if raw_feet {
            topo.fast_self_check_original(&sv)
        } else {
            topo.fast_self_check(&sv)
        };
    }
    // Exact surface fingertips & thumbtips from the subdivided surface.
    let tip_specs = [
        ("l-middle-tip", "finger3_l", "l-finger-3-4", "l-finger-3-3"),
        ("r-middle-tip", "finger3_r", "r-finger-3-4", "r-finger-3-3"),
        ("l-thumb-tip", "finger1_l", "l-finger-1-4", "l-finger-1-3"),
        ("r-thumb-tip", "finger1_r", "r-finger-1-4", "r-finger-1-3"),
    ];
    for (tip_name, reg_name, j_dist, j_prev) in tip_specs {
        if let (Some(&d_pt), Some(&p_pt)) = (joints.get(j_dist), joints.get(j_prev)) {
            let tip = surface_finger_tip(&sv, data, reg_name, d_pt, p_pt);
            joints.insert(tip_name.to_string(), tip);
        }
    }
    // Stage 4c Item 2: export the 4 centerline landmarks of the adult male shaft for the
    // 3-bone spring-swing chain (`Penis1 -> Penis2 -> Penis3` parented to `Hips`).
    let gen_off = crate::person_head::head_topo().gen_offset;
    if params.anatomy && params.sex.is_male() && cage_verts.len() >= 1961 + gen_off {
        const RING0: [usize; 12] = [
            1646, 1647, 1648, 1649, 1654, 1655, 1650, 1658, 1659, 1651, 1652, 1653,
        ];
        const TIP_CAP: [usize; 3] = [1818, 1819, 1820];
        let mean_pts = |ids: &[usize]| -> Vec3 {
            let mut s = Vec3::ZERO;
            for &id in ids {
                s = s.add(cage_verts[id + gen_off]);
            }
            s.scale(1.0 / (ids.len() as f64))
        };
        let r4: [usize; 12] = std::array::from_fn(|j| 1662 + 3 * 12 + j);
        let r9: [usize; 12] = std::array::from_fn(|j| 1662 + 8 * 12 + j);
        joints.insert("genital-0".to_string(), mean_pts(&RING0));
        joints.insert("genital-1".to_string(), mean_pts(&r4));
        joints.insert("genital-2".to_string(), mean_pts(&r9));
        joints.insert("genital-3".to_string(), mean_pts(&TIP_CAP));
    }
    // Stage 4e group 5: where the draped breasts stand, for the two sway bones
    // (`LeftBreast`, `RightBreast` under `UpperChest`).
    if crate::person_bust::BustSpec::for_levers(!params.sex.is_male(), params.auto_age, &params.levers).is_some() {
        let canon = cached_bust_canon(params.anatomy, levels);
        for (s, tag) in ["l", "r"].into_iter().enumerate() {
            if let Some((base, tip)) = canon.sway_axis(s, &sv) {
                joints.insert(format!("breast-{tag}-0"), base);
                joints.insert(format!("breast-{tag}-1"), tip);
            }
        }
    }
    let mut creases = HashMap::with_capacity(crease_ids.len());
    for (name, ids) in crease_ids {
        creases.insert(name, ids.into_iter().map(|i| cage_verts[i]).collect());
    }

    // Slice 71 (F1): export face bone endpoints (`l-eye`, `r-eye`, `l-eye-tail`, `r-eye-tail`,
    // `jaw-pivot`, `jaw`) synchronized with Slice 69 eye and jaw/chin dials.
    let eye_bone_len = (head_meta.eye_radius_m * 2.0).max(0.012);
    joints.insert("l-eye".to_string(), head_meta.eye_l_center);
    joints.insert("r-eye".to_string(), head_meta.eye_r_center);
    joints.insert(
        "l-eye-tail".to_string(),
        head_meta.eye_l_center.add(head_meta.head_ez.scale(eye_bone_len)),
    );
    joints.insert(
        "r-eye-tail".to_string(),
        head_meta.eye_r_center.add(head_meta.head_ez.scale(eye_bone_len)),
    );
    joints.insert("jaw-pivot".to_string(), head_meta.jaw_pivot);
    joints.insert("jaw".to_string(), head_meta.jaw_tip);

    let (nipple_report, nipple_spec, nipple_domes) =
        compute_nipple_plan(&params, &sv, &sf, stature_m);
    let face_spec = Some(Arc::new(crate::person_head::compute_face_mesh_spec(
        &sv,
        &sf,
        &subdiv_face_zones,
        &head_meta,
    )));

    let advice = params.advice.clone();
    Ok(PersonPlan {
        belly_projection_mm,
        params,
        cage_verts,
        cage_faces,
        subdiv_verts: sv,
        subdiv_faces: sf,
        subdiv_face_zones,
        head_meta,
        body_point_ids,
        body_point_count,
        smooth_cap_body_point_start,
        crotch_anchors,
        moved_by_anatomy,
        genital_envelope_pts,
        genital_envelope_anchor,
        joints,
        creases,
        face_landmarks_cache: std::sync::OnceLock::new(),
        ground_dy,
        stature_m,
        stature_scale,
        stature_warp,
        self_check,
        stretch,
        beyond_human,
        advice,
        nipple_report,
        nipple_spec,
        nipple_domes,
        face_spec,
        pre_region_verts,
        pre_region_joints,
    })
}

fn allowed_bones_for_region(region: &str) -> &'static [&'static str] {
    match region {
        "ear_l" | "ear_r" => &["Head"],
        "head" | "mouth" | "nose" => &["Head", "Neck"],
        "torso" => &[
            "Hips",
            "Spine",
            "Chest",
            "UpperChest",
            "Neck",
            "LeftShoulder",
            "RightShoulder",
        ],
        "upperarm_l" => &["LeftUpperArm", "LeftShoulder", "LeftLowerArm"],
        "upperarm_r" => &["RightUpperArm", "RightShoulder", "RightLowerArm"],
        "forearm_l" => &["LeftLowerArm", "LeftUpperArm", "LeftHand"],
        "forearm_r" => &["RightLowerArm", "RightUpperArm", "RightHand"],
        "hand_l" => &[
            "LeftHand",
            "LeftLowerArm",
            "LeftThumbMetacarpal",
            "LeftIndexProximal",
            "LeftMiddleProximal",
            "LeftRingProximal",
            "LeftLittleProximal",
        ],
        "hand_r" => &[
            "RightHand",
            "RightLowerArm",
            "RightThumbMetacarpal",
            "RightIndexProximal",
            "RightMiddleProximal",
            "RightRingProximal",
            "RightLittleProximal",
        ],
        "finger1_l" => &[
            "LeftThumbMetacarpal",
            "LeftThumbProximal",
            "LeftThumbDistal",
            "LeftHand",
        ],
        "finger1_r" => &[
            "RightThumbMetacarpal",
            "RightThumbProximal",
            "RightThumbDistal",
            "RightHand",
        ],
        "finger2_l" => &[
            "LeftIndexProximal",
            "LeftIndexIntermediate",
            "LeftIndexDistal",
            "LeftHand",
        ],
        "finger2_r" => &[
            "RightIndexProximal",
            "RightIndexIntermediate",
            "RightIndexDistal",
            "RightHand",
        ],
        "finger3_l" => &[
            "LeftMiddleProximal",
            "LeftMiddleIntermediate",
            "LeftMiddleDistal",
            "LeftHand",
        ],
        "finger3_r" => &[
            "RightMiddleProximal",
            "RightMiddleIntermediate",
            "RightMiddleDistal",
            "RightHand",
        ],
        "finger4_l" => &[
            "LeftRingProximal",
            "LeftRingIntermediate",
            "LeftRingDistal",
            "LeftHand",
        ],
        "finger4_r" => &[
            "RightRingProximal",
            "RightRingIntermediate",
            "RightRingDistal",
            "RightHand",
        ],
        "finger5_l" => &[
            "LeftLittleProximal",
            "LeftLittleIntermediate",
            "LeftLittleDistal",
            "LeftHand",
        ],
        "finger5_r" => &[
            "RightLittleProximal",
            "RightLittleIntermediate",
            "RightLittleDistal",
            "RightHand",
        ],
        "thigh_l" => &["LeftUpperLeg", "LeftLowerLeg", "Hips"],
        "thigh_r" => &["RightUpperLeg", "RightLowerLeg", "Hips"],
        "shin_l" => &["LeftLowerLeg", "LeftFoot", "LeftUpperLeg"],
        "shin_r" => &["RightLowerLeg", "RightFoot", "RightUpperLeg"],
        "foot_l" => &["LeftFoot", "LeftToes", "LeftLowerLeg"],
        "foot_r" => &["RightFoot", "RightToes", "RightLowerLeg"],
        r if r.starts_with("toe") && r.ends_with("_l") => &["LeftToes", "LeftFoot"],
        r if r.starts_with("toe") && r.ends_with("_r") => &["RightToes", "RightFoot"],
        _ => &["Hips"],
    }
}

/// Compute clean anatomical cage skin weights on the 1,717-point cage, subdivide through `S_L`,
/// and smoothly feather hip/chest boundaries so zero trunk points above the hip joints take
/// thigh weight and zero mid-chest points take upper-arm weight.
fn compute_person_skin_weights(
    cage_verts: &[Vec3],
    cage_faces: &[Vec<usize>],
    subdiv_verts: &[Vec3],
    topo: &CachedSubdivTopo,
    data: &PersonBodyData,
    skel: &Skeleton,
    deform_names: &[String],
    female_large_bust: bool,
    sculpted_feet: bool,
) -> Vec<Vec<(usize, f64)>> {
    let n = cage_verts.len();
    let mut bone_idx = Vec::with_capacity(deform_names.len());
    let mut name_to_skel: HashMap<&str, usize> = HashMap::with_capacity(deform_names.len());
    for bn in deform_names {
        if let Some(bi) = skel.bone_index(bn) {
            bone_idx.push(bi);
            name_to_skel.insert(bn.as_str(), bi);
        }
    }

    let hips_bi = name_to_skel.get("Hips").copied().unwrap_or(0);
    let spine_bi = name_to_skel.get("Spine").copied().unwrap_or(hips_bi);
    let chest_mid_bi = name_to_skel.get("Chest").copied().unwrap_or(hips_bi);
    let chest_bi = name_to_skel.get("UpperChest").copied().unwrap_or(hips_bi);
    let neck_bi = name_to_skel.get("Neck").copied().unwrap_or(chest_bi);
    let head_bi = name_to_skel.get("Head").copied().unwrap_or(neck_bi);
    let lleg_bi = name_to_skel.get("LeftUpperLeg").copied().unwrap_or(hips_bi);
    let rleg_bi = name_to_skel.get("RightUpperLeg").copied().unwrap_or(hips_bi);
    let lshin_bi = name_to_skel.get("LeftLowerLeg").copied().unwrap_or(lleg_bi);
    let rshin_bi = name_to_skel.get("RightLowerLeg").copied().unwrap_or(rleg_bi);
    let larm_bi = name_to_skel.get("LeftUpperArm").copied().unwrap_or(hips_bi);
    let rarm_bi = name_to_skel.get("RightUpperArm").copied().unwrap_or(hips_bi);
    let lfore_bi = name_to_skel.get("LeftLowerArm").copied().unwrap_or(larm_bi);
    let rfore_bi = name_to_skel.get("RightLowerArm").copied().unwrap_or(rarm_bi);
    let lsh_bi = name_to_skel.get("LeftShoulder").copied().unwrap_or(hips_bi);
    let rsh_bi = name_to_skel.get("RightShoulder").copied().unwrap_or(hips_bi);

    let lfoot_bi = name_to_skel.get("LeftFoot").copied().unwrap_or(lshin_bi);
    let rfoot_bi = name_to_skel.get("RightFoot").copied().unwrap_or(rshin_bi);
    let ltoes_bi = name_to_skel.get("LeftToes").copied();
    let rtoes_bi = name_to_skel.get("RightToes").copied();
    let lhand_bi = name_to_skel.get("LeftHand").copied();
    let rhand_bi = name_to_skel.get("RightHand").copied();
    let l_finger_bis: BTreeSet<usize> = name_to_skel
        .iter()
        .filter(|(k, _)| {
            k.starts_with("LeftThumb")
                || k.starts_with("LeftIndex")
                || k.starts_with("LeftMiddle")
                || k.starts_with("LeftRing")
                || k.starts_with("LeftLittle")
        })
        .map(|(_, &bi)| bi)
        .collect();
    let r_finger_bis: BTreeSet<usize> = name_to_skel
        .iter()
        .filter(|(k, _)| {
            k.starts_with("RightThumb")
                || k.starts_with("RightIndex")
                || k.starts_with("RightMiddle")
                || k.starts_with("RightRing")
                || k.starts_with("RightLittle")
        })
        .map(|(_, &bi)| bi)
        .collect();
    let sk_stature = stature_of(cage_verts);
    let k_sk = if sk_stature >= 1.55 {
        1.0
    } else {
        (sk_stature / 1.55).clamp(0.35, 1.0)
    };
    let hip_y = skel.bones[lleg_bi].head.y.min(skel.bones[rleg_bi].head.y);
    let knee_y = skel.bones[lshin_bi].head.y.max(skel.bones[rshin_bi].head.y);
    let ankle_y = skel.bones[lfoot_bi].head.y.max(skel.bones[rfoot_bi].head.y);
    let lsh_head = skel.bones[larm_bi].head;
    let rsh_head = skel.bones[rarm_bi].head;
    let lel_head = skel.bones[lfore_bi].head;
    let rel_head = skel.bones[rfore_bi].head;
    let l_uarm_dir = lel_head.sub(lsh_head);
    let r_uarm_dir = rel_head.sub(rsh_head);
    let l_uarm_len = l_uarm_dir.length().max(0.06 * k_sk);
    let r_uarm_len = r_uarm_dir.length().max(0.06 * k_sk);
    let l_uarm_u = l_uarm_dir.scale(1.0 / l_uarm_len);
    let r_uarm_u = r_uarm_dir.scale(1.0 / r_uarm_len);
    let sh_abs_x = lsh_head.x.abs().max(rsh_head.x.abs());
    let sh_y = lsh_head.y.max(rsh_head.y);
    // Must stay strictly below `in_sh_zone`'s lower bound (`sh_y - 0.28 * k_sk`) so Hips/Spine never
    // compete with LeftUpperArm for the 4th skin slot on broad torsos!
    let upper_chest_y = (hip_y + 0.40 * (sh_y - hip_y)).min(sh_y - 0.32 * k_sk);

    // Continued-bone flag (child continues from parent's tail) matching auto_skin's PAST_TAIL rule.
    let mut continued = HashMap::with_capacity(bone_idx.len());
    for &b in &bone_idx {
        let tail = skel.bones[b].tail;
        let cont = bone_idx.iter().any(|&c| {
            skel.parent_indices[c] == Some(b) && skel.bones[c].head.sub(tail).length() < 1e-6
        });
        continued.insert(b, cont);
    }

    // Build deterministic cage adjacency + pinned pelvic/crotch sets.
    // Keep all genital interior points + hole_loop pinned to Hips = 1.0 so dense 1.1 mm genital
    // border triangles never receive stray UpperLeg weight.
    let mut adj: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n];
    for f in cage_faces {
        let m = f.len();
        for k in 0..m {
            let a = f[k];
            let b = f[(k + 1) % m];
            adj[a].insert(b);
            adj[b].insert(a);
        }
    }
    let ht = crate::person_head::head_topo();
    let n_body_f1 = ht.n_body_verts;
    let gen_off = ht.gen_offset;
    let mut pinned_hips = vec![false; n];
    if 850 < n {
        pinned_hips[850] = true;
    }
    if n > n_body_f1 {
        for i in n_body_f1..n {
            pinned_hips[i] = true;
        }
        for &i in &data.hole_loop {
            if i < n {
                pinned_hips[i] = true;
            }
        }
    }

    let mut is_large_breast_v = vec![false; n];
    if female_large_bust {
        let m_bl = &data.mass_maps["breast_l"];
        let m_br = &data.mass_maps["breast_r"];
        for v in 0..n.min(data.n_verts) {
            if m_bl[v].max(m_br[v]) > 0.06 {
                is_large_breast_v[v] = true;
            }
        }
    }

    // 1. Seed each cage vertex with its nearest anatomically valid bone.
    let mut cur_ws: Vec<Vec<(usize, f64)>> = Vec::with_capacity(n);
    for v in 0..n {
        if pinned_hips[v] {
            cur_ws.push(vec![(hips_bi, 1.0)]);
            continue;
        }
        let pv = cage_verts[v];
        let reg = data.region_names[ht.point_region[v] as usize].as_str();
        let allowed: &[&str] = if is_large_breast_v[v] {
            &["Chest", "UpperChest"]
        } else if reg == "upperarm_l"
            && pv.x < lsh_head.x * 0.98
            && pv.y < lsh_head.y - 0.03 * k_sk
        {
            &["UpperChest", "Chest", "LeftShoulder"]
        } else if reg == "upperarm_r"
            && pv.x > rsh_head.x * 0.98
            && pv.y < rsh_head.y - 0.03 * k_sk
        {
            &["UpperChest", "Chest", "RightShoulder"]
        } else if (reg == "thigh_l" || reg == "thigh_r") && pv.y > hip_y + 0.02 * k_sk {
            &["Hips"]
        } else if reg == "shin_l" && pv.y > knee_y - 0.012 * k_sk {
            &["LeftUpperLeg"]
        } else if reg == "shin_r" && pv.y > knee_y - 0.012 * k_sk {
            &["RightUpperLeg"]
        } else if reg == "finger1_l"
            && adj[v].iter().any(|&u| {
                u < data.n_verts
                    && matches!(
                        data.region_names[data.point_region[u] as usize].as_str(),
                        "hand_l" | "finger2_l"
                    )
            })
        {
            &["LeftHand", "LeftThumbMetacarpal"]
        } else if reg == "finger1_r"
            && adj[v].iter().any(|&u| {
                u < data.n_verts
                    && matches!(
                        data.region_names[data.point_region[u] as usize].as_str(),
                        "hand_r" | "finger2_r"
                    )
            })
        {
            &["RightHand", "RightThumbMetacarpal"]
        } else if reg == "finger2_l"
            && adj[v].iter().any(|&u| {
                u < data.n_verts
                    && matches!(
                        data.region_names[data.point_region[u] as usize].as_str(),
                        "hand_l" | "finger1_l"
                    )
            })
        {
            &["LeftHand", "LeftIndexProximal"]
        } else if reg == "finger2_r"
            && adj[v].iter().any(|&u| {
                u < data.n_verts
                    && matches!(
                        data.region_names[data.point_region[u] as usize].as_str(),
                        "hand_r" | "finger1_r"
                    )
            })
        {
            &["RightHand", "RightIndexProximal"]
        } else {
            allowed_bones_for_region(reg)
        };

        let mut best_d = f64::INFINITY;
        let mut best_bi = hips_bi;
        for &bn in allowed {
            let Some(&bi) = name_to_skel.get(bn) else {
                continue;
            };
            let a = skel.bones[bi].head;
            let b = skel.bones[bi].tail;
            let (mut d, _) = segment_closest(pv, a, b);
            let ab = b.sub(a);
            if *continued.get(&bi).unwrap_or(&false) && pv.sub(a).dot(ab) > ab.length_sq() {
                d *= 1.5;
            }
            if d < best_d - 1e-12 || ((d - best_d).abs() <= 1e-12 && bi < best_bi) {
                best_d = d;
                best_bi = bi;
            }
        }
        cur_ws.push(vec![(best_bi, 1.0)]);
    }

    // 2. Finite-support cage smoothing:
    //    - 3 global passes (keeps wrists, hands, fingers, ankles, feet crisp without distal bleed)
    //    - 40 localized passes on hip/groin/upper-thigh & 24 on proximal shoulder/armpit (keeps
    //      stretch <= 2.5x even on wide thighs & shoulders)
    //    - 12 localized passes around the knee joint (0 turned triangles on hag 95-deg bends)
    const GLOBAL_ITERS: usize = 3;
    const LOCAL_ITERS: usize = 96;
    const LAMBDA: f64 = 0.5;
    let thigh_span = (hip_y - knee_y).max(0.08);
    let knee_half = (0.11 * k_sk).min(0.34 * thigh_span);
    let hip_lo = knee_y + (0.08 * k_sk).min(0.28 * thigh_span);
    for iter in 0..(GLOBAL_ITERS + LOCAL_ITERS) {
        let local_only = iter >= GLOBAL_ITERS;
        let local_step = iter.saturating_sub(GLOBAL_ITERS);
        let mut next_ws: Vec<Vec<(usize, f64)>> = Vec::with_capacity(n);
        for v in 0..n {
            if pinned_hips[v] {
                next_ws.push(vec![(hips_bi, 1.0)]);
                continue;
            }
            let reg = data.region_names[ht.point_region[v] as usize].as_str();
            let pv = cage_verts[v];
            let t_larm = pv.sub(lsh_head).dot(l_uarm_u) / l_uarm_len;
            let t_rarm = pv.sub(rsh_head).dot(r_uarm_u) / r_uarm_len;
            let mut in_knee_zone = false;
            let mut in_hip_zone = false;
            if local_only {
                in_hip_zone = matches!(reg, "torso" | "thigh_l" | "thigh_r")
                    && pv.y > hip_lo
                    && pv.y < hip_y + 0.12 * k_sk;
                let in_sh_zone = local_step < 30
                    && ((reg == "torso" && pv.y > sh_y - 0.28 * k_sk)
                        || (reg == "upperarm_l" && t_larm < 0.85)
                        || (reg == "upperarm_r" && t_rarm < 0.85));
                in_knee_zone = local_step < 14
                    && matches!(reg, "thigh_l" | "thigh_r" | "shin_l" | "shin_r")
                    && (pv.y - knee_y).abs() < knee_half
                    && pv.y > ankle_y + (0.08 * k_sk).min(0.30 * (knee_y - ankle_y).max(0.06))
                    && pv.y < hip_y - (0.08 * k_sk).min(0.30 * thigh_span);
                if !in_hip_zone && !in_sh_zone && !in_knee_zone {
                    next_ws.push(cur_ws[v].clone());
                    continue;
                }
            }
            let block_thigh = (reg == "torso" && pv.y > hip_y + 0.05 * k_sk) || is_large_breast_v[v];
            // Block cross-side thigh bleed across the midline (x < -1 mm for left leg, x > +1 mm for right leg).
            let block_lleg_mid = pv.x < -0.001 && pv.y < hip_y + 0.08 * k_sk;
            let block_rleg_mid = pv.x > 0.001 && pv.y < hip_y + 0.08 * k_sk;
            let block_arm = (reg == "torso"
                && (pv.x.abs() < sh_abs_x * 0.60 || pv.y < sh_y - 0.135 * k_sk))
                || (matches!(reg, "upperarm_l" | "upperarm_r")
                    && pv.x.abs() < sh_abs_x * 0.95
                    && pv.y < sh_y - 0.095 * k_sk)
                || is_large_breast_v[v];
            // Redirect Hips & Spine into Chest above upper_chest_y, Neck into UpperChest below
            // sh_y on lateral torso/arms, and cross-side Shoulder into UpperChest so every armpit
            // vertex stays strictly within the 4 bones {Shoulder, UpperChest, Chest, UpperArm}
            // with ZERO pack4 truncation cliffs!
            let redirect_lower_torso = (reg == "torso" && pv.y > upper_chest_y)
                || matches!(reg, "upperarm_l" | "upperarm_r")
                || is_large_breast_v[v];
            let redirect_neck_armpit = (reg == "torso" && pv.y < sh_y + 0.06 * k_sk && pv.x.abs() > sh_abs_x * 0.40)
                || matches!(reg, "upperarm_l" | "upperarm_r");
            let redirect_cross_sh = reg == "torso" || matches!(reg, "upperarm_l" | "upperarm_r");
            let block_distal = reg == "torso"
                || (local_only
                    && !in_knee_zone
                    && matches!(reg, "upperarm_l" | "upperarm_r" | "thigh_l" | "thigh_r"));
            let block_shoulder_on_arm =
                matches!(reg, "forearm_l" | "forearm_r" | "hand_l" | "hand_r")
                    || (reg == "upperarm_l" && t_larm > 0.92)
                    || (reg == "upperarm_r" && t_rarm > 0.92);
            let block_hand_on_arm = matches!(reg, "upperarm_l" | "upperarm_r")
                || (reg == "forearm_l" && t_larm < 1.45)
                || (reg == "forearm_r" && t_rarm < 1.45);

            let nbs: Vec<usize> = adj[v]
                .iter()
                .copied()
                .filter(|&u| {
                    if block_thigh && u < n_body_f1 {
                        let ureg = data.region_names[ht.point_region[u] as usize].as_str();
                        !ureg.starts_with("thigh")
                    } else {
                        true
                    }
                })
                .collect();

            let mut acc = Vec::with_capacity(8);
            if nbs.is_empty() {
                acc.extend_from_slice(&cur_ws[v]);
            } else if local_only && in_hip_zone {
                add_scaled_weights(&mut acc, &cur_ws[v], 1.0 - LAMBDA);
                let mut w_sum = 0.0;
                for &u in &nbs {
                    let d = pv.sub(cage_verts[u]).length().max(0.002);
                    w_sum += 1.0 / (d * d);
                }
                for u in nbs {
                    let d = pv.sub(cage_verts[u]).length().max(0.002);
                    let we = (1.0 / (d * d)) / w_sum;
                    add_scaled_weights(&mut acc, &cur_ws[u], LAMBDA * we);
                }
            } else {
                add_scaled_weights(&mut acc, &cur_ws[v], 1.0 - LAMBDA);
                let nb_scale = LAMBDA / (nbs.len() as f64);
                for u in nbs {
                    add_scaled_weights(&mut acc, &cur_ws[u], nb_scale);
                }
            }
            if block_thigh {
                acc.retain(|(b, _)| *b != lleg_bi && *b != rleg_bi);
            }
            if block_lleg_mid {
                acc.retain(|(b, _)| *b != lleg_bi);
            }
            if block_rleg_mid {
                acc.retain(|(b, _)| *b != rleg_bi);
            }
            if pv.y < hip_y - 0.02 * k_sk && !is_large_breast_v[v] {
                let mut moved = 0.0;
                for (b, w) in acc.iter_mut() {
                    if *b == spine_bi || *b == chest_mid_bi || *b == chest_bi {
                        moved += *w;
                        *w = 0.0;
                    }
                }
                if moved > 0.0 {
                    add_scaled_weights(&mut acc, &[(hips_bi, 1.0)], moved);
                }
            }
            // Keep shin/knee weight strictly below upper thigh / groin even on short legs (`03_f_short`).
            if pv.y > knee_y + 0.36 * thigh_span {
                let mut ml = 0.0;
                let mut mr = 0.0;
                for (b, w) in acc.iter_mut() {
                    if *b == lshin_bi {
                        ml += *w;
                        *w = 0.0;
                    } else if *b == rshin_bi {
                        mr += *w;
                        *w = 0.0;
                    }
                }
                if ml > 0.0 && reg == "thigh_l" {
                    add_scaled_weights(&mut acc, &[(lleg_bi, 1.0)], ml);
                }
                if mr > 0.0 && reg == "thigh_r" {
                    add_scaled_weights(&mut acc, &[(rleg_bi, 1.0)], mr);
                }
            }
            if block_arm {
                acc.retain(|(b, _)| *b != larm_bi && *b != rarm_bi);
            }
            if redirect_lower_torso {
                let mut moved = 0.0;
                for (b, w) in acc.iter_mut() {
                    if *b == spine_bi || *b == hips_bi {
                        moved += *w;
                        *w = 0.0;
                    }
                }
                if moved > 0.0 {
                    add_scaled_weights(&mut acc, &[(chest_mid_bi, 1.0)], moved);
                }
            }
            if redirect_neck_armpit {
                let mut moved = 0.0;
                for (b, w) in acc.iter_mut() {
                    if *b == neck_bi || *b == head_bi {
                        moved += *w;
                        *w = 0.0;
                    }
                }
                if moved > 0.0 {
                    add_scaled_weights(&mut acc, &[(chest_bi, 1.0)], moved);
                }
            }
            if redirect_cross_sh {
                let mut moved = 0.0;
                for (b, w) in acc.iter_mut() {
                    if (pv.x > 0.01 && *b == rsh_bi) || (pv.x < -0.01 && *b == lsh_bi) {
                        moved += *w;
                        *w = 0.0;
                    }
                }
                if moved > 0.0 {
                    add_scaled_weights(&mut acc, &[(chest_bi, 1.0)], moved);
                }
            }
            // Keep distal toe tips (well ahead of the ball-of-foot hinge) cleanly on LeftToes/RightToes
            // so pinky-toe slivers never fold against Foot/LowerLeg during walk toe-off.
            if let Some(ltb) = ltoes_bi {
                if reg == "foot_l" && pv.z > skel.bones[ltb].head.z + 0.020 * k_sk {
                    acc.clear();
                    acc.push((ltb, 1.0));
                }
            }
            if let Some(rtb) = rtoes_bi {
                if reg == "foot_r" && pv.z > skel.bones[rtb].head.z + 0.020 * k_sk {
                    acc.clear();
                    acc.push((rtb, 1.0));
                }
            }
            if block_distal {
                let mut moved_l = 0.0;
                let mut moved_r = 0.0;
                for (b, w) in acc.iter_mut() {
                    if *b == lfore_bi {
                        moved_l += *w;
                        *w = 0.0;
                    } else if *b == rfore_bi {
                        moved_r += *w;
                        *w = 0.0;
                    } else if *b == lshin_bi || *b == rshin_bi {
                        *w = 0.0;
                    }
                }
                if moved_l > 0.0 && reg == "upperarm_l" {
                    add_scaled_weights(&mut acc, &[(larm_bi, 1.0)], moved_l);
                }
                if moved_r > 0.0 && reg == "upperarm_r" {
                    add_scaled_weights(&mut acc, &[(rarm_bi, 1.0)], moved_r);
                }
            }
            if block_shoulder_on_arm {
                acc.retain(|(b, _)| {
                    *b != lsh_bi
                        && *b != rsh_bi
                        && *b != chest_bi
                        && *b != chest_mid_bi
                        && *b != spine_bi
                        && *b != hips_bi
                });
            }
            if block_hand_on_arm {
                acc.retain(|(b, _)| {
                    Some(*b) != lhand_bi
                        && Some(*b) != rhand_bi
                        && !l_finger_bis.contains(b)
                        && !r_finger_bis.contains(b)
                });
            }
            if in_knee_zone {
                acc.retain(|(b, _)| *b != hips_bi && *b != lfoot_bi && *b != rfoot_bi);
            }
            // Keep thumb & fingers cleanly isolated from each other's bones, and keep the
            // thumb-index webbing strictly on Hand/ThumbMetacarpal so curling hands in `run`
            // never stretches the 0.6 mm webbing edge past 4.5x!
            if reg.starts_with("finger") {
                let allowed_f = allowed_bones_for_region(reg);
                acc.retain(|(b, _)| allowed_f.contains(&skel.bones[*b].name.as_str()));
                if matches!(reg, "finger1_l" | "finger1_r")
                    && adj[v].iter().any(|&u| {
                        u < data.n_verts
                            && matches!(
                                data.region_names[data.point_region[u] as usize].as_str(),
                                "hand_l" | "hand_r" | "finger2_l" | "finger2_r"
                            )
                    })
                {
                    acc.retain(|(b, _)| {
                        let bn = skel.bones[*b].name.as_str();
                        !bn.ends_with("Distal") && !bn.ends_with("Proximal")
                    });
                } else if matches!(reg, "finger2_l" | "finger2_r")
                    && adj[v].iter().any(|&u| {
                        u < data.n_verts
                            && matches!(
                                data.region_names[data.point_region[u] as usize].as_str(),
                                "hand_l" | "hand_r" | "finger1_l" | "finger1_r"
                            )
                    })
                {
                    acc.retain(|(b, _)| {
                        let bn = skel.bones[*b].name.as_str();
                        bn.ends_with("Hand") || bn.ends_with("IndexProximal")
                    });
                }
            } else if matches!(reg, "hand_l" | "hand_r") {
                acc.retain(|(b, _)| {
                    let bn = skel.bones[*b].name.as_str();
                    !bn.ends_with("Distal") && !bn.ends_with("Intermediate")
                });
            }
            prune_weights(&mut acc);
            if acc.is_empty() {
                acc.push((hips_bi, 1.0));
            }
            next_ws.push(acc);
        }
        cur_ws = next_ws;
    }

    // Stage 4c Item 2: weight the adult male shaft rings smoothly along `Hips -> Penis1 -> Penis2 -> Penis3`
    // AFTER body smoothing finishes so zero Penis weight bleeds onto thighs/torso and zero UpperLeg
    // weight leaks onto genitals! Seam rings (`hole_loop`, `850`, collar, `RING0`, `ROOT_EXTRA`,
    // `SCROTUM_BORDER`) stay strictly 100% `Hips`.
    if n >= 1961 + gen_off {
        if let (Some(&p1_bi), Some(&p2_bi), Some(&p3_bi)) = (
            name_to_skel.get("Penis1"),
            name_to_skel.get("Penis2"),
            name_to_skel.get("Penis3"),
        ) {
            let ring_ws: [(usize, f64, usize, f64); 13] = [
                (hips_bi, 0.72, p1_bi, 0.28), // ring 1
                (hips_bi, 0.35, p1_bi, 0.65), // ring 2
                (hips_bi, 0.10, p1_bi, 0.90), // ring 3
                (p1_bi, 0.85, p2_bi, 0.15),   // ring 4
                (p1_bi, 0.55, p2_bi, 0.45),   // ring 5
                (p1_bi, 0.25, p2_bi, 0.75),   // ring 6
                (p1_bi, 0.05, p2_bi, 0.95),   // ring 7
                (p2_bi, 0.85, p3_bi, 0.15),   // ring 8
                (p2_bi, 0.55, p3_bi, 0.45),   // ring 9
                (p2_bi, 0.25, p3_bi, 0.75),   // ring 10
                (p3_bi, 1.00, p3_bi, 0.00),   // ring 11
                (p3_bi, 1.00, p3_bi, 0.00),   // ring 12
                (p3_bi, 1.00, p3_bi, 0.00),   // ring 13
            ];
            for (k_off, &(ba, wa, bb, wb)) in ring_ws.iter().enumerate() {
                let base = 1662 + gen_off + k_off * 12;
                for j in 0..12 {
                    if wb > 1e-6 && ba != bb {
                        cur_ws[base + j] = vec![(ba, wa), (bb, wb)];
                    } else {
                        cur_ws[base + j] = vec![(ba, 1.0)];
                    }
                }
            }
            for vid in [1818usize + gen_off, 1819 + gen_off, 1820 + gen_off] {
                cur_ws[vid] = vec![(p3_bi, 1.0)];
            }
            // Subtle stride sway on the hanging lower scrotum (border pinned 100% to Hips).
            const SCROTUM_BORDER: [usize; 11] = [
                1822, 1823, 1824, 1825, 1826, 1830, 1833, 1834, 1837, 1838, 1841,
            ];
            for vid in (1821 + gen_off)..=(1960 + gen_off) {
                let p = cage_verts[vid];
                let mut min_d = f64::INFINITY;
                for &b in &SCROTUM_BORDER {
                    min_d = min_d.min(p.sub(cage_verts[b + gen_off]).length());
                }
                let t = (min_d / (0.024 * k_sk)).clamp(0.0, 1.0);
                let w_sway = 0.18 * t * t * (3.0 - 2.0 * t);
                if w_sway > 1e-4 {
                    cur_ws[vid] = vec![(hips_bi, 1.0 - w_sway), (p1_bi, w_sway)];
                }
            }
        }
    }

    // 3. Subdivide weights through the cached Catmull-Clark stencils (`S_L @ W`, zero HashMaps!).
    if sculpted_feet {
        feet::heel_weights(&mut cur_ws, skel);
    }
    hands::skin(&mut cur_ws, &name_to_skel, topo.steps.is_empty());
    let mut cur_ws = topo.subdivide_weights(&cur_ws);
    // 4. Smooth boundary feathering on the subdivided surface:
    //    - gently zero thigh weight over [hip_y + 0.015, hip_y + 0.085] (strictly zero > 8.5 cm above hips)
    //    - wide gentle armpit feather over [0.60, 1.32] * sh_abs_x (keeps 0.0000 chest-midline
    //      weight AND halves armpit slope so base/hag arm_raised stays <= 2.4x with ~0 flips)
    let sm = |t: f64| -> f64 {
        let c = t.clamp(0.0, 1.0);
        c * c * (3.0 - 2.0 * c)
    };
    let gentle = |t: f64| -> f64 {
        let c = t.clamp(0.0, 1.0);
        0.5 * c + 0.5 * c * c * (3.0 - 2.0 * c)
    };
    for (vi, ws) in cur_ws.iter_mut().enumerate() {
        let p = subdiv_verts[vi];
        let mut touched = false;
        if p.y > hip_y + 0.015 {
            let f = sm((hip_y + 0.085 - p.y) / 0.07);
            let mut moved = 0.0;
            for (b, w) in ws.iter_mut() {
                if *b == lleg_bi || *b == rleg_bi {
                    let keep = *w * f;
                    moved += *w - keep;
                    *w = keep;
                }
            }
            if moved > 0.0 {
                add_scaled_weights(ws, &[(hips_bi, 1.0)], moved);
                touched = true;
            }
        }
        if p.y < sh_y + 0.15 && p.x.abs() < sh_abs_x * 1.48 {
            // Wide gentle feather across [0.60, 1.38] * sh_abs_x on top of shoulder (keeps
            // abs(x) < 0.59 * sh_abs_x strictly 0.0 AND keeps deltoid-cap triangles cleanly
            // LeftShoulder-dominant: 0 flips on hag, base_man & base_woman arm_raised!).
            let fx_top = gentle((p.x.abs() - sh_abs_x * 0.60) / (sh_abs_x * 0.78).max(1e-6));
            let fx_pit = gentle((p.x.abs() - sh_abs_x * 0.60) / (sh_abs_x * 0.86).max(1e-6));
            let below = sm((sh_y + 0.04 - p.y) / 0.18);
            let fx_rib = 1.0 - sm((p.x.abs() - sh_abs_x * 0.92) / (sh_abs_x * 0.14).max(1e-6));
            let fy_rib = 1.0 - fx_rib * (1.0 - sm((p.y - (sh_y - 0.155)) / 0.045));
            let f = (fx_top * (1.0 - below) + fx_pit * below) * fy_rib;
            if f < 1.0 - 1e-9 {
                let mut moved_l = 0.0;
                let mut moved_r = 0.0;
                for (b, w) in ws.iter_mut() {
                    if *b == larm_bi {
                        let keep = *w * f;
                        moved_l += *w - keep;
                        *w = keep;
                    } else if *b == rarm_bi {
                        let keep = *w * f;
                        moved_r += *w - keep;
                        *w = keep;
                    }
                }
                let sh_share = sm((p.y - (sh_y - 0.15)) / 0.10);
                if moved_l > 0.0 {
                    add_scaled_weights(
                        ws,
                        &[(lsh_bi, sh_share), (chest_bi, 1.0 - sh_share)],
                        moved_l,
                    );
                    touched = true;
                }
                if moved_r > 0.0 {
                    add_scaled_weights(
                        ws,
                        &[(rsh_bi, sh_share), (chest_bi, 1.0 - sh_share)],
                        moved_r,
                    );
                    touched = true;
                }
            }
        }
        // Smoothly fold stray Catmull-Clark LowerArm into UpperArm ONLY deep in the armpit
        // (`torso_sh_w` in 0.18..0.42 -> smoothstep 0..1) so elbow bending in `walk` (`torso_sh_w <= 0.15`)
        // is 100% untouched while armpit vertices stay <= 4 bones with zero pack4 cliff!
        let torso_sh_w: f64 = ws
            .iter()
            .filter(|&&(b, _)| b == lsh_bi || b == rsh_bi || b == chest_bi || b == chest_mid_bi)
            .map(|&(_, w)| w)
            .sum();
        let fold_f = sm((torso_sh_w - 0.09) / 0.16);
        if fold_f > 1e-6 {
            let mut ml = 0.0;
            let mut mr = 0.0;
            for (b, w) in ws.iter_mut() {
                if *b == lfore_bi {
                    let take = *w * fold_f;
                    ml += take;
                    *w -= take;
                } else if *b == rfore_bi {
                    let take = *w * fold_f;
                    mr += take;
                    *w -= take;
                }
            }
            if ml > 0.0 {
                add_scaled_weights(ws, &[(larm_bi, 1.0)], ml);
                touched = true;
            }
            if mr > 0.0 {
                add_scaled_weights(ws, &[(rarm_bi, 1.0)], mr);
                touched = true;
            }
        }
        if touched {
            prune_weights(ws);
        }
    }

    cur_ws
}

/// Identify if `lv` differs from `base` on a single scalar lever; returns `(lever_id, signed_delta)`.
fn single_lever_diff(base: &LeverValues, lv: &LeverValues) -> Option<(u8, f64)> {
    let pairs = [
        (0u8, lv.age - base.age),
        (1, lv.weight - base.weight),
        (2, lv.muscle - base.muscle),
        (3, lv.height - base.height),
        (4, lv.head - base.head),
        (5, lv.frame - base.frame),
        (6, lv.bust - base.bust),
        (7, lv.firmness - base.firmness),
        (8, lv.hips - base.hips),
        (9, lv.hunch - base.hunch),
        (11, lv.legs - base.legs),
        (12, lv.penis - base.penis),
    ];
    let mut found: Option<(u8, f64)> = None;
    for (id, d) in pairs {
        if d.abs() > 1e-9 {
            if found.is_some() {
                return None;
            }
            found = Some((id, d));
        }
    }
    found
}

/// Stage 4e group 5: share of a sway bone's motion the apex of a draped breast takes.
const BREAST_SWAY_WEIGHT: f64 = 0.7;

/// Resolved surface + joints for one evaluated shape key (or half-way check point).
struct EvaluatedKeyState {
    lv: LeverValues,
    auto_age: bool,
    gravity: bool,
    pregnancy: f64,
    regions: BTreeMap<String, RegionDial>,
    stature_warp: StatureWarp,
    sv: Vec<Vec3>,
    joints_map: HashMap<String, Vec3>,
}

/// Resolve `height_m` (> 1.0 m) for a shape key using the same cage-level stature solver and
/// `StatureWarp` path as `prepare_person`.
#[allow(clippy::too_many_arguments)]
fn solve_key_height_and_warp(
    plan: &PersonPlan,
    topo: &CachedSubdivTopo,
    levels: usize,
    lv: &mut LeverValues,
    key_auto_age: bool,
    key_gravity: bool,
    key_height_m: Option<f64>,
    key_cage_moves: &[(usize, Vec3)],
    key_regions: &BTreeMap<String, RegionDial>,
) -> Result<StatureWarp, String> {
    let Some(hm) = key_height_m else {
        return Ok(plan.stature_warp);
    };
    if (0.0..=1.0).contains(&hm) {
        lv.height = hm;
        return Ok(StatureWarp::identity());
    }
    let data = body_data();
    let shape_feet = plan.params.auto_age || levels != 2;
    let mitten = levels == 0;
    lv.height = height_metres_to_lever(data, plan.params.sex, hm).clamp(0.0, 1.0);
    let cage_target = hm + if levels > 0 { 0.004 } else { 0.0 };
    let eval_cage_h = |h_val: f64| -> Result<f64, String> {
        let mut lvt = *lv;
        lvt.height = h_val;
        let (pv, pj, _) = build_cage_pre_regions(
            plan.params.sex,
            &lvt,
            plan.params.anatomy,
            key_gravity,
            key_auto_age,
            shape_feet,
            mitten,
        );
        let (cv, _, _, _) = finalize_cage_post_regions(
            pv,
            pj,
            plan.params.sex,
            &lvt,
            plan.params.anatomy,
            key_gravity,
            key_auto_age,
            key_cage_moves,
            key_regions,
        )?;
        Ok(stature_of(&cv))
    };
    let mut dh_per_m = 2.1_f64;
    let mut h0 = lv.height;
    let s0 = eval_cage_h(h0)?;
    let mut h1 = (h0 + (cage_target - s0) * dh_per_m).clamp(0.0, 1.0);
    if (h1 - h0).abs() > 1e-5 {
        let mut s_prev = s0;
        for _ in 0..3 {
            let s1 = eval_cage_h(h1)?;
            let ds = s1 - s_prev;
            if ds.abs() > 1e-6 {
                dh_per_m = ((h1 - h0) / ds).clamp(0.5, 6.0);
            }
            if (s1 - cage_target).abs() < 0.0002 {
                break;
            }
            let h_next = (h1 + (cage_target - s1) * dh_per_m).clamp(0.0, 1.0);
            if (h_next - h1).abs() < 1e-6 {
                break;
            }
            h0 = h1;
            s_prev = s1;
            h1 = h_next;
        }
        lv.height = h1;
    }
    let (pv, pj, _) = build_cage_pre_regions(
        plan.params.sex,
        lv,
        plan.params.anatomy,
        key_gravity,
        key_auto_age,
        shape_feet,
        mitten,
    );
    let (cv, _, _, _) = finalize_cage_post_regions(
        pv,
        pj,
        plan.params.sex,
        lv,
        plan.params.anatomy,
        key_gravity,
        key_auto_age,
        key_cage_moves,
        key_regions,
    )?;
    let sv0 = topo.subdivide_positions(&cv);
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for p in &sv0 {
        min_y = min_y.min(p.y);
        max_y = max_y.max(p.y);
    }
    let stature_now = max_y - min_y;
    Ok(StatureWarp::build(stature_now, hm))
}

/// Evaluate one key (or midpoint) surface & joints, reusing the base `PersonPlan`'s staged
/// caches up to the first stage that differs.
#[allow(clippy::too_many_arguments)]
fn eval_person_key_state(
    plan: &PersonPlan,
    topo: &CachedSubdivTopo,
    levels: usize,
    lv: &LeverValues,
    key_auto_age: bool,
    key_gravity: bool,
    key_pregnancy: f64,
    key_regions: &BTreeMap<String, RegionDial>,
    key_cage_moves: &[(usize, Vec3)],
    key_surface_moves: &[(usize, Vec3)],
    key_stature_warp: StatureWarp,
    base_bust_wall: &mut Option<BustWallCache>,
) -> Result<(Vec<Vec3>, HashMap<String, Vec3>), String> {
    use crate::person_keys::{
        bust_shapes_match, levers_match_pre_region_stage, non_breast_regions_match, regions_match,
    };

    let shift = Vec3::new(0.0, plan.ground_dy, 0.0);
    let shape_feet = plan.params.auto_age || levels != 2;
    let mitten = levels == 0;

    let stage_a_hit = key_auto_age == plan.params.auto_age
        && key_gravity == plan.params.gravity
        && levers_match_pre_region_stage(&plan.params.levers, lv);

    let same_warp = key_stature_warp.active == plan.stature_warp.active
        && (key_stature_warp.uniform_scale - plan.stature_warp.uniform_scale).abs() <= 1e-12;

    let stage_bc_hit = stage_a_hit
        && same_warp
        && (lv.penis - plan.params.levers.penis).abs() <= 1e-12
        && key_cage_moves == plan.params.cage_moves.as_slice()
        && regions_match(&plan.params.regions, key_regions);

    // Fast path for surface_moves-only keys (zero cage or subdiv work!).
    // Skip when face surface dials are active because `apply_face_dials_surface` runs AFTER
    // `surface_moves` in `prepare_person`.
    if stage_bc_hit
        && bust_shapes_match(&plan.params.levers.bust_shape, &lv.bust_shape)
        && (key_pregnancy - plan.params.pregnancy).abs() <= 1e-12
        && !crate::person_face::has_face_surface_dials(key_regions)
    {
        let mut sv = plan.subdiv_verts.clone();
        // Undo base surface_moves and apply key surface_moves (exact even if key modified them).
        for &(idx, delta) in &plan.params.surface_moves {
            if idx < sv.len() {
                sv[idx] = sv[idx].sub(delta);
            }
        }
        for &(idx, delta) in key_surface_moves {
            if idx >= sv.len() {
                return Err(format!(
                    "surface_moves: point index {idx} is out of range (surface has {} points)",
                    sv.len()
                ));
            }
            sv[idx] = sv[idx].add(delta);
        }
        return Ok((sv, plan.joints.clone()));
    }

    let (mverts, mut mjoints, mut mhead_meta) = if stage_bc_hit {
        let data = body_data();
        let base_joints: Vec<Vec3> = data
            .joint_names
            .iter()
            .map(|jn| plan.joints.get(jn).copied().unwrap_or(Vec3::ZERO))
            .collect();
        (plan.cage_verts.clone(), base_joints, plan.head_meta.clone())
    } else {
        let (pre_verts, pre_joints) = if stage_a_hit {
            (plan.pre_region_verts.clone(), plan.pre_region_joints.clone())
        } else {
            let (pv, pj, _) = build_cage_pre_regions(
                plan.params.sex,
                lv,
                plan.params.anatomy,
                key_gravity,
                key_auto_age,
                shape_feet,
                mitten,
            );
            (pv, pj)
        };
        let (mut cv, _, mut cj, mut hm) = finalize_cage_post_regions(
            pre_verts,
            pre_joints,
            plan.params.sex,
            lv,
            plan.params.anatomy,
            key_gravity,
            key_auto_age,
            key_cage_moves,
            key_regions,
        )?;
        for p in &mut cv {
            *p = key_stature_warp.apply(p.add(shift));
        }
        for p in &mut cj {
            *p = key_stature_warp.apply(p.add(shift));
        }
        let pre_eye_sep = hm.eye_l_center.sub(hm.eye_r_center).length();
        hm.eye_l_center = key_stature_warp.apply(hm.eye_l_center.add(shift));
        hm.eye_r_center = key_stature_warp.apply(hm.eye_r_center.add(shift));
        hm.mouth_center = key_stature_warp.apply(hm.mouth_center.add(shift));
        hm.jaw_pivot = key_stature_warp.apply(hm.jaw_pivot.add(shift));
        hm.jaw_tip = key_stature_warp.apply(hm.jaw_tip.add(shift));
        if key_stature_warp.active {
            let new_eye_sep = hm.eye_l_center.sub(hm.eye_r_center).length();
            if pre_eye_sep > 1e-6 && new_eye_sep > 1e-6 {
                let s = new_eye_sep / pre_eye_sep;
                hm.eye_radius_m *= s;
                hm.eye_radius_uw_m *= s;
                hm.ipd_m *= s;
            }
        }
        (cv, cj, hm)
    };

    let mut sv = topo.subdivide_positions(&mverts);
    crate::person_head::enforce_eyeball_clearance(&mut sv, &mhead_meta);
    hands::detail(&mut sv, topo, key_auto_age);

    // Reuse cached BustWallCache whenever the flat-chest wall inputs match the base person.
    let wall_matches_base = !plan.params.sex.is_male()
        && key_auto_age == plan.params.auto_age
        && key_gravity == plan.params.gravity
        && same_warp
        && key_cage_moves == plan.params.cage_moves.as_slice()
        && non_breast_regions_match(&plan.params.regions, key_regions)
        && {
            let b0 = LeverValues { bust: 0.0, ..plan.params.levers };
            let k0 = LeverValues { bust: 0.0, ..*lv };
            levers_match_pre_region_stage(&b0, &k0)
        };

    let needs_bust_drape = crate::person_bust::BustSpec::for_levers(
        !plan.params.sex.is_male(),
        key_auto_age,
        lv,
    )
    .is_some();

    if needs_bust_drape {
        if wall_matches_base {
            if base_bust_wall.is_none() {
                let canon = cached_bust_canon(plan.params.anatomy, levels);
                let outer: Vec<(usize, Vec3)> = plan
                    .params
                    .cage_moves
                    .iter()
                    .copied()
                    .filter(|(i, _)| canon.inner_cage.binary_search(i).is_err())
                    .collect();
                *base_bust_wall = Some(build_bust_wall_cache(
                    topo,
                    levels,
                    plan.params.sex,
                    &plan.params.levers,
                    plan.params.anatomy,
                    plan.params.gravity,
                    plan.params.auto_age,
                    &outer,
                    &plan.params.regions,
                    &|p| plan.stature_warp.apply(p.add(shift)),
                )?);
            }
            drape_bust_with_cache(
                &mut sv,
                topo,
                levels,
                plan.params.sex,
                lv,
                plan.params.anatomy,
                key_gravity,
                key_auto_age,
                key_cage_moves,
                key_regions,
                &|p| key_stature_warp.apply(p.add(shift)),
                base_bust_wall.as_ref(),
            )?;
        } else {
            drape_bust_with_cache(
                &mut sv,
                topo,
                levels,
                plan.params.sex,
                lv,
                plan.params.anatomy,
                key_gravity,
                key_auto_age,
                key_cage_moves,
                key_regions,
                &|p| key_stature_warp.apply(p.add(shift)),
                None,
            )?;
        }
    }

    if plan.params.auto_age || levels != 2 {
        feet::surface(&mut sv, &mverts, &topo.feet, levels, None);
    }
    for &(idx, delta) in key_surface_moves {
        if idx >= sv.len() {
            return Err(format!(
                "surface_moves: point index {idx} is out of range (surface has {} points)",
                sv.len()
            ));
        }
        sv[idx] = sv[idx].add(delta);
    }
    pregnancy::shape(&mut sv, topo, key_pregnancy);

    let data = body_data();
    hands::landmarks(&sv, &mut mjoints, data);
    if levels == 0 {
        hands::paddle_joints(&sv, &mut mjoints, data);
    }
    let mut joints_map: HashMap<String, Vec3> = HashMap::with_capacity(data.joint_names.len() + 8);
    for (i, name) in data.joint_names.iter().enumerate() {
        joints_map.insert(name.clone(), mjoints[i]);
    }
    if crate::person_face::has_face_surface_dials(key_regions) {
        let key_base_ref = if crate::person_face::has_face_mix_collision(key_regions)
            && plan.params.regions.is_empty()
            && plan.subdiv_verts.len() == sv.len()
        {
            Some((plan.subdiv_verts.as_slice(), &plan.joints))
        } else {
            None
        };
        crate::person_face::apply_face_dials_surface(
            mverts.len(),
            &plan.cage_faces,
            &mut sv,
            &plan.subdiv_faces,
            &plan.body_point_ids,
            &mut joints_map,
            levels,
            data,
            key_regions,
            key_base_ref,
        );
        if let Some(&le) = joints_map.get("l-eye") {
            mhead_meta.eye_l_center = le;
        }
        if let Some(&re) = joints_map.get("r-eye") {
            mhead_meta.eye_r_center = re;
        }
        if let Some(&jw) = joints_map.get("jaw") {
            mhead_meta.jaw_tip = jw;
        }
    }
    let gen_off = crate::person_head::head_topo().gen_offset;
    if plan.params.anatomy && plan.params.sex.is_male() && mverts.len() >= 1961 + gen_off {
        const RING0: [usize; 12] = [
            1646, 1647, 1648, 1649, 1654, 1655, 1650, 1658, 1659, 1651, 1652, 1653,
        ];
        const TIP_CAP: [usize; 3] = [1818, 1819, 1820];
        let mean_pts = |ids: &[usize]| -> Vec3 {
            let mut s = Vec3::ZERO;
            for &id in ids {
                s = s.add(mverts[id + gen_off]);
            }
            s.scale(1.0 / (ids.len() as f64))
        };
        let r4: [usize; 12] = std::array::from_fn(|j| 1662 + 3 * 12 + j);
        let r9: [usize; 12] = std::array::from_fn(|j| 1662 + 8 * 12 + j);
        joints_map.insert("genital-0".to_string(), mean_pts(&RING0));
        joints_map.insert("genital-1".to_string(), mean_pts(&r4));
        joints_map.insert("genital-2".to_string(), mean_pts(&r9));
        joints_map.insert("genital-3".to_string(), mean_pts(&TIP_CAP));
    }
    // Slice 71 (F1): export synchronized face bone endpoints (`LeftEye`, `RightEye`, `Jaw`)
    // so Slice 68's `extras.joint_offsets` carries per-key face bone offsets.
    let eye_bone_len = (mhead_meta.eye_radius_m * 2.0).max(0.012);
    joints_map.insert("l-eye".to_string(), mhead_meta.eye_l_center);
    joints_map.insert("r-eye".to_string(), mhead_meta.eye_r_center);
    joints_map.insert(
        "l-eye-tail".to_string(),
        mhead_meta.eye_l_center.add(mhead_meta.head_ez.scale(eye_bone_len)),
    );
    joints_map.insert(
        "r-eye-tail".to_string(),
        mhead_meta.eye_r_center.add(mhead_meta.head_ez.scale(eye_bone_len)),
    );
    joints_map.insert("jaw-pivot".to_string(), mhead_meta.jaw_pivot);
    joints_map.insert("jaw".to_string(), mhead_meta.jaw_tip);
    if crate::person_bust::BustSpec::for_levers(!plan.params.sex.is_male(), key_auto_age, lv).is_some() {
        let canon = cached_bust_canon(plan.params.anatomy, levels);
        for (s, tag) in ["l", "r"].into_iter().enumerate() {
            if let Some((base, tip)) = canon.sway_axis(s, &sv) {
                joints_map.insert(format!("breast-{tag}-0"), base);
                joints_map.insert(format!("breast-{tag}-1"), tip);
            }
        }
    }
    Ok((sv, joints_map))
}

/// Step 2 of 2 (legacy lever-only API): compute clean anatomical cage weights on the cage,
/// subdivide through `S_L`, attach optional lever morph targets, and return the bound `Part`.
pub fn finish_person_part(
    plan: &PersonPlan,
    skel: &Skeleton,
    morphs: &[(String, LeverValues)],
) -> Result<Part, String> {
    let specs: Vec<crate::person_keys::PersonKeySpec> = morphs
        .iter()
        .map(|(name, lv)| {
            crate::person_keys::PersonKeySpec::from_levers(name.clone(), &plan.params.levers, *lv)
        })
        .collect();
    finish_person_part_with_keys(plan, skel, &specs)
}

/// Step 2 of 2 (Slice 68 general keys): compute clean anatomical cage weights on the cage,
/// subdivide through `S_L`, attach optional general shape keys (levers, regions, bust dials,
/// cage/surface moves, pregnancy, gravity, height) with staged base reuse and worst in-between
/// error measurement (`morph_errors_mm`), and return the bound `Part`.
pub fn finish_person_part_with_keys(
    plan: &PersonPlan,
    skel: &Skeleton,
    keys: &[crate::person_keys::PersonKeySpec],
) -> Result<Part, String> {
    finish_person_part_with_keys_and_expressions(plan, skel, keys, &[])
}

/// Step 2 of 2 (Slice 68 general keys + Slice 74 face expression & speech keys): builds both
/// body/gene shape keys and per-body facial expression/viseme shape keys side-by-side without
/// clashing, attaching matching jaw-arc morphs to `{body}_mouth_parts`.
pub fn finish_person_part_with_keys_and_expressions(
    plan: &PersonPlan,
    skel: &Skeleton,
    keys: &[crate::person_keys::PersonKeySpec],
    expression_names: &[String],
) -> Result<Part, String> {
    use crate::person_keys::{
        bust_shapes_match, combine_point_moves, lerp_levers_full, lerp_regions,
        merge_region_patches, regions_match, validate_key_spec,
    };

    validate_age(plan.params.levers.age)?;
    let data = body_data();
    let has_mat = plan.params.material.is_some();
    let levels = plan.params.detail.levels();
    let topo = cached_subdiv_topo(plan.params.sex, plan.params.anatomy, levels);

    // 1-2. Clean anatomical cage weights subdivided through cached Catmull-Clark stencils.
    let deform_names = deform_bones(skel);
    let female_large_bust = !plan.params.sex.is_male() && plan.params.levers.bust > 0.75;
    let mut cur_ws = compute_person_skin_weights(
        &plan.cage_verts,
        &plan.cage_faces,
        &plan.subdiv_verts,
        topo,
        data,
        skel,
        &deform_names,
        female_large_bust,
        plan.params.auto_age || levels != 2,
    );
    if crate::person_bust::BustSpec::for_levers(
        !plan.params.sex.is_male(),
        plan.params.auto_age,
        &plan.params.levers,
    )
    .is_some()
    {
        let canon = cached_bust_canon(plan.params.anatomy, levels);
        for (s, name) in ["LeftBreast", "RightBreast"].into_iter().enumerate() {
            let Some(bi) = skel.bone_index(name) else {
                continue;
            };
            for (i, rho) in canon.inside(s) {
                if i >= cur_ws.len() {
                    continue;
                }
                let t = (1.0 - rho).clamp(0.0, 1.0);
                let w = BREAST_SWAY_WEIGHT * t * t * (3.0 - 2.0 * t);
                if w < 1e-4 {
                    continue;
                }
                for (_, x) in cur_ws[i].iter_mut() {
                    *x *= 1.0 - w;
                }
                cur_ws[i].push((bi, w));
                prune_weights(&mut cur_ws[i]);
            }
        }
    }

    if plan.params.auto_age || levels != 2 {
        feet::skin(&mut cur_ws, topo, skel);
    }

    // Slice 71 (F1): smooth `Jaw` fallback weights on chin & lower lip (`0.0` at mouth corners,
    // upper lip, nose, eyes, and ears; smoothly reaching `0.85` at the chin & lower mandible).
    if let Some(jaw_bi) = skel.bone_index("Jaw") {
        let hm = &plan.head_meta;
        let ex = hm.head_ex;
        let ey = hm.head_ey;
        let ez = hm.head_ez;
        let mc = hm.mouth_center;
        let pivot_l = hm.jaw_pivot.sub(mc);
        let pivot_z = pivot_l.dot(ez);
        let chin_l = hm.jaw_tip.sub(mc);
        let chin_y = chin_l.dot(ey).min(-0.018);
        let chin_drop = (-chin_y).max(0.018);
        let scale = (hm.head_height_m / 0.225).clamp(0.55, 1.30);
        // Mouth half-width from OUTER_MOUTH_LOOP corners (k=1 left, k=9 right)
        let mouth_hw = if crate::person_head::OUTER_MOUTH_LOOP[1] < plan.subdiv_verts.len()
            && crate::person_head::OUTER_MOUTH_LOOP[9] < plan.subdiv_verts.len()
        {
            0.5 * (plan.subdiv_verts[crate::person_head::OUTER_MOUTH_LOOP[1]]
                .sub(plan.subdiv_verts[crate::person_head::OUTER_MOUTH_LOOP[9]])
                .dot(ex)
                .abs())
            .clamp(0.014, 0.038)
        } else {
            0.024 * scale
        };
        // Exclude ear and eye-socket vertices strictly (100% Head on ears!).
        let mut is_ear_or_eye = vec![false; plan.subdiv_verts.len()];
        for (fi, f) in plan.subdiv_faces.iter().enumerate() {
            if matches!(
                plan.subdiv_face_zones.get(fi).copied(),
                Some(crate::person_head::FaceZone::Ear | crate::person_head::FaceZone::EyeSocket)
            ) {
                for &v in f {
                    if v < is_ear_or_eye.len() {
                        is_ear_or_eye[v] = true;
                    }
                }
            }
        }
        let neck_y = plan
            .joints
            .get("neck")
            .map(|n| n.sub(mc).dot(ey))
            .unwrap_or(chin_y - 0.045 * scale);
        let ss01 = |t: f64| -> f64 {
            let c = t.clamp(0.0, 1.0);
            c * c * (3.0 - 2.0 * c)
        };
        for (vi, &p) in plan.subdiv_verts.iter().enumerate() {
            if vi >= cur_ws.len() || is_ear_or_eye[vi] {
                continue;
            }
            let d = p.sub(mc);
            let lx = d.dot(ex);
            let ly = d.dot(ey);
            let lz = d.dot(ez);
            // Strictly zero above the closed lip parting line or behind the TMJ jaw pivot or below neck.
            if ly >= -0.0004 || lz <= pivot_z + 0.004 * scale || ly <= neck_y {
                continue;
            }
            // Vertical ramp below lip parting line: 0 at slit, smooth rise to 1.0 at chin.
            let wy_top = ss01((-ly - 0.0004) / (0.48 * chin_drop));
            // Smooth taper under the chin toward the neck (`chin_y` -> `neck_y`).
            let wy_bot = if ly < chin_y {
                1.0 - ss01((chin_y - ly) / (chin_y - neck_y).max(0.015))
            } else {
                1.0
            };
            // Forward-to-TMJ ramp: 0 at TMJ hinge under ear, 1.0 across anterior jaw & chin.
            let wz = ss01((lz - (pivot_z + 0.004 * scale)) / ((0.0 - pivot_z).max(0.030) * 0.55));
            // Lateral width envelope: strictly 0.0 at mouth corners near the lip line, expanding
            // smoothly down to the jaw angle along the lower mandible.
            let y_frac = ss01((-ly) / (0.75 * chin_drop));
            let x_inner = mouth_hw * (0.45 + 0.90 * y_frac);
            let x_outer = mouth_hw * (0.94 + 1.55 * y_frac);
            let wx = 1.0 - ss01((lx.abs() - x_inner) / (x_outer - x_inner).max(0.005));
            let w = 0.85 * wy_top * wy_bot * wz * wx;
            if w > 1e-4 {
                for (_, x) in cur_ws[vi].iter_mut() {
                    *x *= 1.0 - w;
                }
                cur_ws[vi].push((jaw_bi, w));
                prune_weights(&mut cur_ws[vi]);
            }
        }
    }

    // 3. Evaluate optional morph target surfaces & measure worst in-between error (mm) per key.
    //    Reuses cached base stages (`pre_region_verts`, `cage_verts`, `subdiv_verts`, and
    //    `BustWallCache`) up to the first stage each key changes.
    let mut base_bust_wall: Option<BustWallCache> = None;
    let mut built_morphs: Vec<(String, EvaluatedKeyState, bool)> = Vec::with_capacity(keys.len());

    for spec in keys {
        validate_name("morph name", &spec.name)?;
        let mut eff_lv = spec.levers.unwrap_or(plan.params.levers);
        let key_pregnancy = spec.pregnancy.unwrap_or(plan.params.pregnancy);
        let key_gravity = spec.gravity.unwrap_or(plan.params.gravity);
        let key_auto_age = plan.params.auto_age && !spec.explicit_hunch;
        validate_key_spec(
            plan.params.sex,
            plan.params.anatomy,
            &spec.name,
            &mut eff_lv,
            key_pregnancy,
            spec.height_m,
            &spec.extra_cage_moves,
            &spec.extra_surface_moves,
        )?;
        if key_auto_age {
            eff_lv.hunch = auto_hunch_for_age(eff_lv.age);
        }
        let key_regions = merge_region_patches(
            &plan.params.regions,
            &spec.region_patches,
            plan.params.sex,
            plan.params.anatomy,
        )?;
        let key_cage_moves = combine_point_moves(&plan.params.cage_moves, &spec.extra_cage_moves, 1.0);
        let key_surface_moves =
            combine_point_moves(&plan.params.surface_moves, &spec.extra_surface_moves, 1.0);
        let key_warp = solve_key_height_and_warp(
            plan,
            topo,
            levels,
            &mut eff_lv,
            key_auto_age,
            key_gravity,
            spec.height_m,
            &key_cage_moves,
            &key_regions,
        )?;
        let (sv, joints) = eval_person_key_state(
            plan,
            topo,
            levels,
            &eff_lv,
            key_auto_age,
            key_gravity,
            key_pregnancy,
            &key_regions,
            &key_cage_moves,
            &key_surface_moves,
            key_warp,
            &mut base_bust_wall,
        )?;
        let is_pure_lever = key_gravity == plan.params.gravity
            && (key_pregnancy - plan.params.pregnancy).abs() <= 1e-12
            && spec.height_m.is_none()
            && spec.extra_cage_moves.is_empty()
            && spec.extra_surface_moves.is_empty()
            && bust_shapes_match(&plan.params.levers.bust_shape, &eff_lv.bust_shape)
            && regions_match(&plan.params.regions, &key_regions);
        built_morphs.push((
            spec.name.clone(),
            EvaluatedKeyState {
                lv: eff_lv,
                auto_age: key_auto_age,
                gravity: key_gravity,
                pregnancy: key_pregnancy,
                regions: key_regions,
                stature_warp: key_warp,
                sv,
                joints_map: joints,
            },
            is_pure_lever,
        ));
    }

    // Compute worst in-between error (mm) for each morph key: when stepped keys share a single
    // scalar lever in the same direction (e.g. age_57 -> age_90), measure the piecewise
    // segment midpoint; otherwise measure the direct 0.5 midpoint from the base body (numbers
    // halved between base and key, moves halved).
    let mut morph_errors_mm: BTreeMap<String, f64> = BTreeMap::new();
    for (mi, (mname, st, is_pure_lever)) in built_morphs.iter().enumerate() {
        let mut seg_start_lv = plan.params.levers;
        let mut seg_start_sv: &[Vec3] = &plan.subdiv_verts;
        let mut used_stepped_seg = false;
        if *is_pure_lever {
            if let Some((lid, d_cur)) = single_lever_diff(&plan.params.levers, &st.lv) {
                let mut best_prev_d = 0.0_f64;
                for (oi, (_, o_st, o_pure)) in built_morphs.iter().enumerate() {
                    if oi == mi || !*o_pure {
                        continue;
                    }
                    if let Some((olid, d_o)) = single_lever_diff(&plan.params.levers, &o_st.lv) {
                        if olid == lid
                            && d_o * d_cur > 0.0
                            && d_o.abs() < d_cur.abs()
                            && d_o.abs() > best_prev_d
                        {
                            best_prev_d = d_o.abs();
                            seg_start_lv = o_st.lv;
                            seg_start_sv = &o_st.sv;
                            used_stepped_seg = true;
                        }
                    }
                }
            }
        }
        let mut mid_lv = lerp_levers_full(&seg_start_lv, &st.lv, 0.5);
        if st.auto_age {
            mid_lv.hunch = auto_hunch_for_age(mid_lv.age);
        }
        let (mid_regions, mid_cage_moves, mid_surface_moves, mid_preg, mid_warp) =
            if used_stepped_seg {
                (
                    plan.params.regions.clone(),
                    plan.params.cage_moves.clone(),
                    plan.params.surface_moves.clone(),
                    plan.params.pregnancy,
                    plan.stature_warp,
                )
            } else {
                let mr = lerp_regions(&plan.params.regions, &st.regions, 0.5);
                let mc = combine_point_moves(
                    &plan.params.cage_moves,
                    &keys[mi].extra_cage_moves,
                    0.5,
                );
                let ms = combine_point_moves(
                    &plan.params.surface_moves,
                    &keys[mi].extra_surface_moves,
                    0.5,
                );
                let mp = 0.5 * (plan.params.pregnancy + st.pregnancy);
                let mw = if let Some(hm) = keys[mi].height_m.filter(|&v| v > 1.0) {
                    let mid_hm = 0.5 * (plan.stature_m + hm);
                    solve_key_height_and_warp(
                        plan,
                        topo,
                        levels,
                        &mut mid_lv,
                        st.auto_age,
                        st.gravity,
                        Some(mid_hm),
                        &mc,
                        &mr,
                    )?
                } else {
                    st.stature_warp
                };
                (mr, mc, ms, mp, mw)
            };
        let (mid_sv, _) = eval_person_key_state(
            plan,
            topo,
            levels,
            &mid_lv,
            st.auto_age,
            st.gravity,
            mid_preg,
            &mid_regions,
            &mid_cage_moves,
            &mid_surface_moves,
            mid_warp,
            &mut base_bust_wall,
        )?;
        let mut worst_m = 0.0_f64;
        for i in 0..mid_sv.len().min(st.sv.len()).min(seg_start_sv.len()) {
            let lin = seg_start_sv[i].add(st.sv[i]).scale(0.5);
            let e = lin.sub(mid_sv[i]).length();
            if e > worst_m {
                worst_m = e;
            }
        }
        morph_errors_mm.insert(mname.clone(), round4(worst_m * 1000.0));
    }

    // Slice 74 (F3): validate & evaluate requested expression/speech shape keys without clashing
    // with user gene/body keys (`morphs=`).
    let resolved_expr_names = if expression_names.is_empty() {
        Vec::new()
    } else {
        crate::person_expr::resolve_expression_names(None, Some(expression_names))?
    };
    if !resolved_expr_names.is_empty() {
        let gene_names: BTreeSet<&str> = keys.iter().map(|k| k.name.as_str()).collect();
        for ename in &resolved_expr_names {
            if gene_names.contains(ename.as_str()) {
                return Err(format!(
                    "morph {ename:?}: name clashes with active facial expression key; rename the shape key or pass expressions=\"none\""
                ));
            }
        }
    }
    let evaluated_exprs = if !resolved_expr_names.is_empty() {
        crate::person_expr::evaluate_person_expressions(
            &plan.cage_verts,
            &plan.subdiv_verts,
            &plan.subdiv_faces,
            &plan.subdiv_face_zones,
            &plan.head_meta,
            &|cv| topo.subdivide_positions(cv),
            &resolved_expr_names,
        )
    } else {
        Vec::new()
    };

    // Slice 68 Items 3 & 4: compute per-key mirror asymmetry (mm) and rig bone head offsets.
    let mut key_asymmetry_mm: BTreeMap<String, f64> = BTreeMap::new();
    let mut key_max_joint_offset_mm: BTreeMap<String, f64> = BTreeMap::new();
    let mut key_joint_offsets: BTreeMap<String, BTreeMap<String, [f64; 3]>> = BTreeMap::new();
    for (mname, st, _) in &built_morphs {
        let asym = crate::person_keys::compute_key_asymmetry_mm(
            &plan.subdiv_verts,
            &st.sv,
            &topo.mirror_map,
        );
        key_asymmetry_mm.insert(mname.clone(), asym);
        let (joffs, max_jmm) = crate::person_keys::compute_key_joint_offsets(
            &plan.joints,
            &st.joints_map,
            skel,
        );
        key_max_joint_offset_mm.insert(mname.clone(), max_jmm);
        if !joffs.is_empty() {
            key_joint_offsets.insert(mname.clone(), joffs);
        }
    }
    for ev in &evaluated_exprs {
        let asym = crate::person_keys::compute_key_asymmetry_mm(
            &plan.subdiv_verts,
            &ev.subdiv_verts,
            &topo.mirror_map,
        );
        key_asymmetry_mm.insert(ev.name.clone(), asym);
        key_max_joint_offset_mm.insert(ev.name.clone(), 0.0);
    }

    // 4. Triangulate the base subdivided PolyMesh and pack per-corner skin weights.
    let mut base_poly = make_poly_mesh(
        plan.subdiv_verts.clone(),
        &plan.subdiv_faces,
        has_mat,
        &plan.subdiv_face_zones,
        &plan.params.color,
    );
    // Slice 71 (F1): attach canonical subdivided face-map UVs to every head polygon so all head
    // triangles pack as ONE seamless UV island (~25% of atlas) invariant across all bodies.
    let fmap = crate::person_head::canonical_face_map(levels);
    for (pf, sf) in base_poly.faces.iter_mut().zip(plan.subdiv_faces.iter()) {
        if let Some(cuvs) = fmap.face_uvs(sf, &plan.body_point_ids) {
            pf.uvs = cuvs.to_vec();
        }
    }
    hands::paint(&mut base_poly, topo, &plan.params.color);
    let (triangles, tri_mats, tri_verts, head_tri_mask) =
        triangulate_poly_mesh_with_indices_and_uv_mask(&base_poly, true, 82.0);

    let packed: Vec<([u16; 4], [f32; 4])> = cur_ws.iter().map(|ws| pack4(ws)).collect();
    let mut tri_joints = Vec::with_capacity(triangles.len());
    let mut tri_weights = Vec::with_capacity(triangles.len());
    for tv in &tri_verts {
        tri_joints.push([packed[tv[0]].0, packed[tv[1]].0, packed[tv[2]].0]);
        tri_weights.push([packed[tv[0]].1, packed[tv[1]].1, packed[tv[2]].1]);
    }
    let cage_skin = Arc::new(CageSkinWeights {
        bone_names: skel.bones.iter().map(|b| b.name.clone()).collect(),
        tri_joints,
        tri_weights,
    });

    let face_report = plan.face_spec.as_ref().map(|fs| {
        let mut bones = Vec::new();
        for bn in ["LeftEye", "RightEye", "Jaw"] {
            if skel.bone_index(bn).is_some() {
                bones.push(bn.to_string());
            }
        }
        let face_rig = build_face_rig_report(plan, skel);
        FaceReport {
            eye_radius_mm: round4(fs.eye_radius_m * 1000.0),
            ipd_mm: round4(plan.head_meta.ipd_m * 1000.0),
            eye_clearance_mm: round4(fs.eye_clearance_mm),
            gaze_clamp_yaw_deg: round4(fs.gaze_clamp_yaw_deg),
            gaze_clamp_pitch_up_deg: round4(fs.gaze_clamp_pitch_up_deg),
            gaze_clamp_pitch_down_deg: round4(fs.gaze_clamp_pitch_down_deg),
            rest_pupil_visible: round4(fs.rest_pupil_visible),
            rest_iris_visible: round4(fs.rest_iris_visible),
            teeth_visible_at_rest: 0.0,
            ear_standoff_mm: round4(plan.head_meta.ear_standoff_mm),
            ear_groove_depth_mm: round4(plan.head_meta.ear_groove_depth_mm),
            ear_lobe_free_mm: round4(plan.head_meta.ear_lobe_free_mm),
            ear_height_mm: round4(plan.head_meta.ear_height_mm),
            face_map_islands: 1,
            bones,
            expressions: evaluated_exprs
                .iter()
                .map(|ev| crate::person_expr::FaceExpressionReport {
                    name: ev.name.clone(),
                    bytes: 0,
                    max_move_mm: ev.max_move_mm,
                    moved_vertices: 0,
                    sparse: true,
                })
                .collect(),
            rig: face_rig,
        }
    });

    // Attach matching jaw-arc morph angles onto `face_spec` so `{body}_mouth_parts` follows
    // mouth-opening expressions when driven purely via morph weights.
    let eff_face_spec = plan.face_spec.as_ref().map(|fs| {
        if evaluated_exprs.is_empty() {
            Arc::clone(fs)
        } else {
            let mut next = (**fs).clone();
            next.expression_jaw_angles = evaluated_exprs
                .iter()
                .map(|ev| (ev.name.clone(), ev.jaw_open_deg))
                .collect();
            Arc::new(next)
        }
    });

    let person_meta = Arc::new(PersonReport {
        sex: plan.params.sex.as_str().to_string(),
        anatomy: plan.params.anatomy,
        anatomy_default: plan.params.anatomy_default.clone(),
        detail: plan.params.detail.as_str().to_string(),
        age: round4(plan.params.levers.age),
        height_m: round4(plan.stature_m),
        pregnancy: round4(plan.params.pregnancy),
        belly_projection_mm: round4(plan.belly_projection_mm),
        weight: round4(plan.params.levers.weight),
        muscle: round4(plan.params.levers.muscle),
        frame: round4(plan.params.levers.frame),
        hips: round4(plan.params.levers.hips),
        legs: round4(plan.params.levers.legs),
        head: round4(plan.params.levers.head),
        bust: if plan.params.sex == PersonSex::Female {
            Some(round4(plan.params.levers.bust))
        } else {
            None
        },
        firmness: if plan.params.sex == PersonSex::Female {
            Some(round4(plan.params.levers.firmness))
        } else {
            None
        },
        bust_shape: {
            let [l, r] = plan.params.levers.bust_shape;
            let drapes = crate::person_bust::BustSpec::for_levers(
                plan.params.sex == PersonSex::Female,
                plan.params.auto_age,
                &plan.params.levers,
            )
            .is_some();
            (drapes && !(l.is_default() && r.is_default()))
                .then_some(BustShapeReport { left: l, right: r })
        },
        penis: if plan.params.sex == PersonSex::Male && plan.params.anatomy {
            Some(round4(plan.params.levers.penis))
        } else {
            None
        },
        hunch: round4(plan.params.levers.hunch),
        cage_points: plan.cage_verts.len(),
        cage_faces: plan.cage_faces.len(),
        surface_points: plan.subdiv_verts.len(),
        hand_triangles: hands::counts(data),
        hand_checks: Vec::new(),
        kneel_checks: Vec::new(),
        body_point_count: plan.body_point_count,
        crotch_point_count: plan.subdiv_verts.len().saturating_sub(plan.body_point_count),
        smooth_cap_body_point_start: plan.smooth_cap_body_point_start,
        point_attribute: "_POINT".to_string(),
        body_point_attribute: "_BODY_POINT".to_string(),
        point_order: "subdiv_old_edge_face".to_string(),
        morph_errors_mm,
        self_check: plan.self_check.clone(),
        stretch: plan.stretch.clone(),
        crotch_anchors: plan.crotch_anchors.clone(),
        moved_by_anatomy: plan.moved_by_anatomy.clone(),
        genital_envelope_pts: plan.genital_envelope_pts.clone(),
        genital_envelope_anchor: plan.genital_envelope_anchor,
        nipple: plan.nipple_report.clone(),
        nipple_spec: plan.nipple_spec.clone(),
        nipple_domes: plan.nipple_domes.clone(),
        face_spec: eff_face_spec,
        face: face_report,
        beyond_human: plan.beyond_human.clone(),
        advice: plan.advice.clone(),
        keys: BTreeMap::new(),
        key_asymmetry_mm,
        key_max_joint_offset_mm,
        key_joint_offsets,
        expression_names: resolved_expr_names,
    });

    let skin_binding = Some(SkinBinding::Auto {
        bones: deform_names,
        cards: false,
    });

    let body_name = format!("{}_body", plan.params.name);
    let (part_colors, baked_materials, baked_tri_materials) = if has_mat && !tri_mats.is_empty() {
        (
            vec![plan.params.color.clone()],
            vec![plan.params.material.clone().unwrap()],
            tri_mats,
        )
    } else {
        (vec![plan.params.color.clone()], Vec::new(), Vec::new())
    };
    let pc = PolyCage {
        poly: base_poly,
        triangles,
        tri_verts,
        colors: part_colors.clone(),
        palette_colors: part_colors,
        textures: Vec::new(),
        has_baked_smooth: true,
        edit: None,
        cage_skin: Some(cage_skin),
        person_meta: Some(person_meta),
        body_point_ids: plan.body_point_ids.clone(),
        head_tri_mask,
    };

    let mut body = Part {
        name: Some(body_name),
        kind: PartKind::Cage,
        primitive: Primitive::Cage(Box::new(pc)),
        color: plan.params.color.clone(),
        transform: RigidTransform::IDENTITY,
        joint: None,
        texture: None,
        material: plan.params.material.clone(),
        baked_materials,
        baked_tri_materials,
        from_copy_op: false,
        is_mirrored_copy: false,
        deforms: Vec::new(),
        smooth_crease: Some(82.0),
        skin_binding,
        detail_tag: DetailTag::Main,
        // Crisp proportional silhouette line (~2.4 mm at 1.75 m stature) so toon outlines never
        // swallow arms/hands or bleed through eye/mouth hollows even in multi-person scenes.
        outline: OutlineOverride::Width(0.0024 * (plan.stature_m / 1.75).max(0.5)),
        glow: None,
        needs_general_unwrap: true,
        is_displaced: false,
        split_volume_ratio: None,
        bake_source: None,
        soft_covers: Vec::new(),
        cover_shell: None,
        baked_meta: None,
        decals: Vec::new(),
        stains: Vec::new(),
        auto_far_budget: None,
        game: PartGameMeta::default(),
    };

    for (mname, st, _) in built_morphs {
        body.game.morphs.push(MorphSpec {
            name: mname,
            source: MorphSource::CageVerts(Arc::new(st.sv)),
        });
    }
    for ev in evaluated_exprs {
        body.game.morphs.push(MorphSpec {
            name: ev.name,
            source: MorphSource::CageVerts(Arc::new(ev.subdiv_verts)),
        });
    }

    Ok(body)
}

/// Resolve pre-subdivided `CageSkinWeights` onto a `Skeleton` (remapping bone names to indices).
pub fn resolve_cage_skin(
    skel: &Skeleton,
    skeleton_index: usize,
    binding: &SkinBinding,
    cs: &CageSkinWeights,
) -> Option<crate::rig::PartSkinData> {
    let mut remap = Vec::with_capacity(cs.bone_names.len());
    for bn in &cs.bone_names {
        remap.push(skel.bone_index(bn)? as u16);
    }
    let mut tri_joints = Vec::with_capacity(cs.tri_joints.len());
    for tj in &cs.tri_joints {
        let mut mapped = [[0u16; 4]; 3];
        for c in 0..3 {
            for s in 0..4 {
                let old = tj[c][s] as usize;
                mapped[c][s] = if old < remap.len() { remap[old] } else { 0 };
            }
        }
        tri_joints.push(mapped);
    }
    Some(crate::rig::PartSkinData {
        skeleton_index,
        binding: binding.clone(),
        tri_joints,
        tri_weights: cs.tri_weights.clone(),
    })
}

/// Extract additive `report["person"]` metadata from the first person part in `asset`.
pub fn person_report_for_asset(asset: &Asset) -> Option<PersonReport> {
    fn walk(nodes: &[SceneNode]) -> Option<PersonReport> {
        for n in nodes {
            match n {
                SceneNode::Part(p) => {
                    if let Primitive::Cage(ref cage) = p.primitive {
                        if let Some(ref meta) = cage.person_meta {
                            return Some((**meta).clone());
                        }
                    }
                }
                SceneNode::Group(g) => {
                    if let Some(m) = walk(&g.children) {
                        return Some(m);
                    }
                }
                _ => {}
            }
        }
        None
    }
    walk(&asset.children)
}

/// Extract `crotch_anchors` from the first person part in `asset` (for `points.json`).
pub fn person_anchors_for_asset(asset: &Asset) -> Vec<PointAnchor> {
    person_report_for_asset(asset)
        .map(|r| r.crotch_anchors)
        .unwrap_or_default()
}

/// Extract `moved_by_anatomy` from the first person part in `asset` (for `points.json`).
pub fn person_moved_by_anatomy_for_asset(asset: &Asset) -> Vec<MovedByAnatomy> {
    person_report_for_asset(asset)
        .map(|r| r.moved_by_anatomy)
        .unwrap_or_default()
}

/// Merge `floating_parts` contact clusters for garments bound with `follow_skin=True` when the
/// garment sits within `MAX_GARMENT_GAP_M` (25 mm) of a person body's surface.
pub fn join_clusters_by_follow_skin(
    asset: &Asset,
    scene: &crate::scene::SceneMesh,
    clusters: Vec<crate::checks::ClusterInfo>,
) -> Vec<crate::checks::ClusterInfo> {
    if clusters.len() <= 1 {
        return clusters;
    }
    const MAX_GARMENT_GAP_M: f64 = 0.025;
    let mut follow_names: BTreeSet<String> = BTreeSet::new();
    let mut body_names: BTreeSet<String> = BTreeSet::new();
    fn collect_names(
        nodes: &[SceneNode],
        follow_names: &mut BTreeSet<String>,
        body_names: &mut BTreeSet<String>,
    ) {
        for n in nodes {
            match n {
                SceneNode::Part(p) => {
                    if let Some(ref name) = p.name {
                        if p.game.follow_skin.is_some() {
                            follow_names.insert(name.clone());
                        }
                        if let Primitive::Cage(ref cage) = p.primitive {
                            if cage.person_meta.is_some() {
                                body_names.insert(name.clone());
                            }
                        }
                    }
                }
                SceneNode::Group(g) => collect_names(&g.children, follow_names, body_names),
                _ => {}
            }
        }
    }
    collect_names(&asset.children, &mut follow_names, &mut body_names);
    // Anatomical sub-meshes emitted by a person body (eyeballs inside orbital sockets,
    // teeth/tongue inside mouth cavity, nipples on bust) belong to their owning body cluster.
    for bname in &body_names {
        for suffix in ["_eyes", "_mouth_parts", "_nipples"] {
            let sub = format!("{bname}{suffix}");
            if scene.meshes.iter().any(|m| m.name == sub) {
                follow_names.insert(sub);
            }
        }
    }
    if follow_names.is_empty() || body_names.is_empty() {
        return clusters;
    }

    let name_to_mesh: HashMap<&str, &crate::scene::PartMesh> = scene
        .meshes
        .iter()
        .map(|m| (m.name.as_str(), m))
        .collect();
    let mut part_to_cluster: HashMap<&str, usize> = HashMap::new();
    for (ci, cl) in clusters.iter().enumerate() {
        for pname in &cl.parts {
            part_to_cluster.insert(pname.as_str(), ci);
        }
    }

    let nc = clusters.len();
    let mut parent: Vec<usize> = (0..nc).collect();
    fn find_root(p: &mut [usize], mut x: usize) -> usize {
        while p[x] != x {
            p[x] = p[p[x]];
            x = p[x];
        }
        x
    }

    let gap_sq = MAX_GARMENT_GAP_M * MAX_GARMENT_GAP_M;
    for gname in &follow_names {
        let (Some(&gc), Some(&gm)) = (
            part_to_cluster.get(gname.as_str()),
            name_to_mesh.get(gname.as_str()),
        ) else {
            continue;
        };
        for bname in &body_names {
            let (Some(&bc), Some(&bm)) = (
                part_to_cluster.get(bname.as_str()),
                name_to_mesh.get(bname.as_str()),
            ) else {
                continue;
            };
            if find_root(&mut parent, gc) == find_root(&mut parent, bc) {
                continue;
            }
            // Quick AABB check expanded by MAX_GARMENT_GAP_M.
            if gm.bounds.max.x + MAX_GARMENT_GAP_M < bm.bounds.min.x
                || bm.bounds.max.x + MAX_GARMENT_GAP_M < gm.bounds.min.x
                || gm.bounds.max.y + MAX_GARMENT_GAP_M < bm.bounds.min.y
                || bm.bounds.max.y + MAX_GARMENT_GAP_M < gm.bounds.min.y
                || gm.bounds.max.z + MAX_GARMENT_GAP_M < bm.bounds.min.z
                || bm.bounds.max.z + MAX_GARMENT_GAP_M < gm.bounds.min.z
            {
                continue;
            }
            // Sample garment vertices against body triangles overlapping the garment's expanded AABB.
            let b_min = Vec3::new(
                gm.bounds.min.x - MAX_GARMENT_GAP_M,
                gm.bounds.min.y - MAX_GARMENT_GAP_M,
                gm.bounds.min.z - MAX_GARMENT_GAP_M,
            );
            let b_max = Vec3::new(
                gm.bounds.max.x + MAX_GARMENT_GAP_M,
                gm.bounds.max.y + MAX_GARMENT_GAP_M,
                gm.bounds.max.z + MAX_GARMENT_GAP_M,
            );
            let near_b: Vec<[Vec3; 3]> = bm
                .triangles
                .iter()
                .filter(|t| {
                    let tx0 = t.v[0].x.min(t.v[1].x).min(t.v[2].x);
                    let tx1 = t.v[0].x.max(t.v[1].x).max(t.v[2].x);
                    let ty0 = t.v[0].y.min(t.v[1].y).min(t.v[2].y);
                    let ty1 = t.v[0].y.max(t.v[1].y).max(t.v[2].y);
                    let tz0 = t.v[0].z.min(t.v[1].z).min(t.v[2].z);
                    let tz1 = t.v[0].z.max(t.v[1].z).max(t.v[2].z);
                    tx1 >= b_min.x
                        && tx0 <= b_max.x
                        && ty1 >= b_min.y
                        && ty0 <= b_max.y
                        && tz1 >= b_min.z
                        && tz0 <= b_max.z
                })
                .map(|t| t.v)
                .collect();
            let mut close = false;
            let step = (gm.triangles.len() / 64).max(1);
            'outer: for tri in gm.triangles.iter().step_by(step) {
                let p = tri.v[0];
                for bt in &near_b {
                    let (q, _) = closest_point_on_tri(p, bt[0], bt[1], bt[2]);
                    if p.sub(q).length_sq() <= gap_sq {
                        close = true;
                        break 'outer;
                    }
                }
            }
            if close {
                let ra = find_root(&mut parent, gc);
                let rb = find_root(&mut parent, bc);
                if ra != rb {
                    parent[ra] = rb;
                }
            }
        }
    }

    let mut groups: BTreeMap<usize, crate::checks::ClusterInfo> = BTreeMap::new();
    for (ci, cl) in clusters.into_iter().enumerate() {
        let r = find_root(&mut parent, ci);
        groups
            .entry(r)
            .and_modify(|g| {
                g.parts.extend(cl.parts.iter().cloned());
                g.nearest_cluster_distance_m =
                    g.nearest_cluster_distance_m.min(cl.nearest_cluster_distance_m);
            })
            .or_insert(cl);
    }
    groups.into_values().collect()
}

/// Move vertices of a `PolyCage` `Part` (including `p.body`) by index, recomputing triangle
/// positions and smooth normals in-place while preserving `tri_verts`, `_POINT`, `cage_skin`, and
/// `person_meta`.
pub fn move_part_points(part: &Part, moves: &[(usize, Vec3)]) -> Result<Part, String> {
    let mut out = part.clone();
    let Primitive::Cage(ref mut cage) = out.primitive else {
        return Err("move_points: only supported on cage or person body parts".to_string());
    };
    let nv = cage.poly.verts.len();
    for &(idx, delta) in moves {
        validate_finite("move_points.dx", delta.x)?;
        validate_finite("move_points.dy", delta.y)?;
        validate_finite("move_points.dz", delta.z)?;
        if idx >= nv {
            return Err(format!(
                "move_points: point index {idx} is out of range (part has {nv} points)"
            ));
        }
    }
    if moves.is_empty() {
        return Ok(out);
    }
    for &(idx, delta) in moves {
        cage.poly.verts[idx] = cage.poly.verts[idx].add(delta);
    }
    if cage.tri_verts.len() != cage.triangles.len() {
        return Err(
            "move_points: cage is missing triangle vertex index map (tri_verts)".to_string(),
        );
    }

    // Update triangle positions & face normals in place (preserving exact triangulation & _POINT).
    for (ti, &[v0, v1, v2]) in cage.tri_verts.iter().enumerate() {
        let p0 = cage.poly.verts[v0];
        let p1 = cage.poly.verts[v1];
        let p2 = cage.poly.verts[v2];
        let tri = &mut cage.triangles[ti];
        tri.v = [p0, p1, p2];
        let cross = p1.sub(p0).cross(p2.sub(p0));
        let len = cross.length();
        if len > 1e-15 {
            let n = cross.scale(1.0 / len);
            tri.normal = n;
            tri.v_normals = [n, n, n];
        }
    }

    if cage.has_baked_smooth {
        let crease_deg = out.smooth_crease.unwrap_or(82.0);
        let cos_thresh = crease_deg.to_radians().cos();
        let mut incident: Vec<Vec<usize>> = vec![Vec::new(); nv];
        for (ti, &[v0, v1, v2]) in cage.tri_verts.iter().enumerate() {
            incident[v0].push(ti);
            incident[v1].push(ti);
            incident[v2].push(ti);
        }
        let face_normals: Vec<Vec3> = cage.triangles.iter().map(|t| t.normal).collect();
        let face_areas: Vec<f64> = cage
            .triangles
            .iter()
            .map(|t| t.v[1].sub(t.v[0]).cross(t.v[2].sub(t.v[0])).length())
            .collect();
        for (ti, &[v0, v1, v2]) in cage.tri_verts.iter().enumerate() {
            let fn_i = face_normals[ti];
            let vs = [v0, v1, v2];
            for (c, &vi) in vs.iter().enumerate() {
                let mut acc = Vec3::ZERO;
                for &oj in &incident[vi] {
                    if face_normals[oj].dot(fn_i) >= cos_thresh {
                        acc = acc.add(face_normals[oj].scale(face_areas[oj].max(1e-12)));
                    }
                }
                let l = acc.length();
                cage.triangles[ti].v_normals[c] = if l > 1e-15 { acc.scale(1.0 / l) } else { fn_i };
            }
        }
    }

    Ok(out)
}

/// Closest point on triangle `(a, b, c)` to query point `p`, returning `(closest_point, barycentric)`.
fn closest_point_on_tri(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> (Vec3, [f64; 3]) {
    let ab = b.sub(a);
    let ac = c.sub(a);
    let ap = p.sub(a);
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, [1.0, 0.0, 0.0]);
    }
    let bp = p.sub(b);
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, [0.0, 1.0, 0.0]);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3).max(1e-18);
        return (a.add(ab.scale(v)), [1.0 - v, v, 0.0]);
    }
    let cp = p.sub(c);
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, [0.0, 0.0, 1.0]);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6).max(1e-18);
        return (a.add(ac.scale(w)), [1.0 - w, 0.0, w]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6)).max(1e-18);
        return (b.add(c.sub(b).scale(w)), [0.0, 1.0 - w, w]);
    }
    let denom = 1.0 / (va + vb + vc).max(1e-18);
    let v = vb * denom;
    let w = vc * denom;
    let u = 1.0 - v - w;
    (a.add(ab.scale(v)).add(ac.scale(w)), [u, v, w])
}

/// Ray-triangle intersection (Möller–Trumbore). Returns `Some(t)` for `t > 0` if hit.
fn ray_tri_intersect(orig: Vec3, dir: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Option<f64> {
    let e1 = b.sub(a);
    let e2 = c.sub(a);
    let pvec = dir.cross(e2);
    let det = e1.dot(pvec);
    if det.abs() < 1e-12 {
        return None;
    }
    let inv_det = 1.0 / det;
    let tvec = orig.sub(a);
    let u = tvec.dot(pvec) * inv_det;
    if !(-1e-6..=1.0 + 1e-6).contains(&u) {
        return None;
    }
    let qvec = tvec.cross(e1);
    let v = dir.dot(qvec) * inv_det;
    if v < -1e-6 || u + v > 1.0 + 1e-6 {
        return None;
    }
    let t = e2.dot(qvec) * inv_det;
    if t > 0.0 {
        Some(t)
    } else {
        None
    }
}

struct BodyWeightTransfer {
    bone_names: Vec<String>,
    body_point_skin: Vec<([u16; 4], [f32; 4])>,
    tris: Vec<[Vec3; 3]>,
    tri_normals: Vec<Vec3>,
    tri_vnormals: Vec<[Vec3; 3]>,
    tri_joints: Vec<[[u16; 4]; 3]>,
    tri_weights: Vec<[[f32; 4]; 3]>,
    env_pts: Vec<Vec3>,
    env_anchor: Option<Vec3>,
    nipple_domes: Vec<(Vec3, Vec3, f64, f64)>,
    cell_size: f64,
    grid: HashMap<(i32, i32, i32), Vec<usize>>,
}

impl BodyWeightTransfer {
    fn from_body(body: &Part) -> Result<Self, String> {
        let Primitive::Cage(ref cage) = body.primitive else {
            return Err("follow_skin: body part must be a person cage".to_string());
        };
        let Some(ref cs) = cage.cage_skin else {
            return Err("follow_skin: body part is missing cage skin weights".to_string());
        };
        if cage.tri_verts.len() != cage.triangles.len()
            || cs.tri_joints.len() != cage.triangles.len()
        {
            return Err("follow_skin: body skin weights do not match triangles".to_string());
        }
        let n_pts = cage.poly.verts.len();
        let mut body_point_skin = vec![([0u16; 4], [1.0f32, 0.0, 0.0, 0.0]); n_pts];
        let mut seen = vec![false; n_pts];
        for (ti, &[v0, v1, v2]) in cage.tri_verts.iter().enumerate() {
            let vs = [v0, v1, v2];
            for c in 0..3 {
                let vi = vs[c];
                if vi < n_pts && !seen[vi] {
                    body_point_skin[vi] = (cs.tri_joints[ti][c], cs.tri_weights[ti][c]);
                    seen[vi] = true;
                }
            }
        }

        let cell_size = 0.06_f64;
        let inv = 1.0 / cell_size;
        let mut tris = Vec::with_capacity(cage.triangles.len());
        let mut tri_normals = Vec::with_capacity(cage.triangles.len());
        let mut tri_vnormals = Vec::with_capacity(cage.triangles.len());
        let mut grid: HashMap<(i32, i32, i32), Vec<usize>> =
            HashMap::with_capacity(cage.triangles.len());
        let flipped = body.transform.is_reflected();
        for (ti, t) in cage.triangles.iter().enumerate() {
            let mut v = [
                body.transform.transform_point(t.v[0]),
                body.transform.transform_point(t.v[1]),
                body.transform.transform_point(t.v[2]),
            ];
            let mut vn = [
                body.transform.rot.mul_vec(t.v_normals[0]).normalize(),
                body.transform.rot.mul_vec(t.v_normals[1]).normalize(),
                body.transform.rot.mul_vec(t.v_normals[2]).normalize(),
            ];
            if flipped {
                v.swap(1, 2);
                vn.swap(1, 2);
            }
            let cross = v[1].sub(v[0]).cross(v[2].sub(v[0]));
            let fn_len = cross.length();
            let f_norm = if fn_len > 1e-15 {
                cross.scale(1.0 / fn_len)
            } else {
                body.transform.rot.mul_vec(t.normal).normalize()
            };
            tris.push(v);
            tri_normals.push(f_norm);
            tri_vnormals.push(vn);
            let min_x = (v[0].x.min(v[1].x).min(v[2].x) * inv).floor() as i32;
            let max_x = (v[0].x.max(v[1].x).max(v[2].x) * inv).floor() as i32;
            let min_y = (v[0].y.min(v[1].y).min(v[2].y) * inv).floor() as i32;
            let max_y = (v[0].y.max(v[1].y).max(v[2].y) * inv).floor() as i32;
            let min_z = (v[0].z.min(v[1].z).min(v[2].z) * inv).floor() as i32;
            let max_z = (v[0].z.max(v[1].z).max(v[2].z) * inv).floor() as i32;
            for cx in min_x..=max_x {
                for cy in min_y..=max_y {
                    for cz in min_z..=max_z {
                        grid.entry((cx, cy, cz)).or_default().push(ti);
                    }
                }
            }
        }
        let env_pts: Vec<Vec3> = cage
            .person_meta
            .as_ref()
            .map(|r| {
                r.genital_envelope_pts
                    .iter()
                    .map(|&p| body.transform.transform_point(p))
                    .collect()
            })
            .unwrap_or_default();
        let env_anchor = cage.person_meta.as_ref().and_then(|r| {
            r.genital_envelope_anchor.map(|a| {
                let p = body.transform.transform_point(Vec3::new(0.0, a.y, a.z));
                Vec3::new(a.x, p.y, p.z)
            })
        });
        let nipple_domes: Vec<(Vec3, Vec3, f64, f64)> = cage
            .person_meta
            .as_ref()
            .map(|r| {
                r.nipple_domes
                    .iter()
                    .map(|&(c, n, rad, proj)| {
                        (
                            body.transform.transform_point(c),
                            body.transform.rot.mul_vec(n).normalize(),
                            rad,
                            proj,
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(Self {
            bone_names: cs.bone_names.clone(),
            body_point_skin,
            tris,
            tri_normals,
            tri_vnormals,
            tri_joints: cs.tri_joints.clone(),
            tri_weights: cs.tri_weights.clone(),
            env_pts,
            env_anchor,
            nipple_domes,
            cell_size,
            grid,
        })
    }

    /// Nearest point on the body surface: returns `(tri_idx, closest_pt, outward_normal, bary, signed_dist)`.
    fn sample_surface(&self, p: Vec3) -> (usize, Vec3, Vec3, [f64; 3], f64) {
        let inv = 1.0 / self.cell_size;
        let gx = (p.x * inv).floor() as i32;
        let gy = (p.y * inv).floor() as i32;
        let gz = (p.z * inv).floor() as i32;

        let mut best_d2 = f64::INFINITY;
        let mut best_ti = 0usize;
        let mut best_q = p;
        let mut best_bary = [1.0, 0.0, 0.0];

        let mut found = false;
        for r in 0..=4i32 {
            let min_shell_dist = if r <= 1 {
                0.0
            } else {
                ((r - 1) as f64) * self.cell_size
            };
            if found && best_d2 <= min_shell_dist * min_shell_dist {
                break;
            }
            for dx in -r..=r {
                for dy in -r..=r {
                    for dz in -r..=r {
                        if r > 0 && dx.abs() != r && dy.abs() != r && dz.abs() != r {
                            continue;
                        }
                        if let Some(bucket) = self.grid.get(&(gx + dx, gy + dy, gz + dz)) {
                            for &ti in bucket {
                                let t = self.tris[ti];
                                let (q, bary) = closest_point_on_tri(p, t[0], t[1], t[2]);
                                let d2 = q.sub(p).length_sq();
                                if d2 < best_d2 {
                                    best_d2 = d2;
                                    best_ti = ti;
                                    best_q = q;
                                    best_bary = bary;
                                    found = true;
                                }
                            }
                        }
                    }
                }
            }
        }

        if !found {
            for (ti, t) in self.tris.iter().enumerate() {
                let (q, bary) = closest_point_on_tri(p, t[0], t[1], t[2]);
                let d2 = q.sub(p).length_sq();
                if d2 < best_d2 {
                    best_d2 = d2;
                    best_ti = ti;
                    best_q = q;
                    best_bary = bary;
                }
            }
        }

        let vn = self.tri_vnormals[best_ti];
        let n_interp = vn[0]
            .scale(best_bary[0])
            .add(vn[1].scale(best_bary[1]))
            .add(vn[2].scale(best_bary[2]));
        let n_len = n_interp.length();
        let n_out = if n_len > 1e-12 {
            n_interp.scale(1.0 / n_len)
        } else {
            self.tri_normals[best_ti]
        };
        let sd = p.sub(best_q).dot(n_out);
        (best_ti, best_q, n_out, best_bary, sd)
    }

    /// Cast a ray outward along `dir` from `p` (backed up by 15 mm) to detect whether `p` lies
    /// inside the closed body/genital surface. If `p` is inside (`exits > entries` ahead of `p`),
    /// returns `Some(exit_dist_m)` to the outermost exit point along `+dir`.
    fn ray_exit_distance(&self, p: Vec3, dir: Vec3, max_dist: f64) -> Option<f64> {
        let back = 0.015_f64;
        let orig = p.sub(dir.scale(back));
        let end = p.add(dir.scale(max_dist));
        let inv = 1.0 / self.cell_size;
        let min_x = (orig.x.min(end.x) * inv).floor() as i32;
        let max_x = (orig.x.max(end.x) * inv).floor() as i32;
        let min_y = (orig.y.min(end.y) * inv).floor() as i32;
        let max_y = (orig.y.max(end.y) * inv).floor() as i32;
        let min_z = (orig.z.min(end.z) * inv).floor() as i32;
        let max_z = (orig.z.max(end.z) * inv).floor() as i32;

        let mut seen_tris: BTreeSet<usize> = BTreeSet::new();
        let mut hits: Vec<(f64, f64)> = Vec::new();
        for cx in min_x..=max_x {
            for cy in min_y..=max_y {
                for cz in min_z..=max_z {
                    if let Some(bucket) = self.grid.get(&(cx, cy, cz)) {
                        for &ti in bucket {
                            if !seen_tris.insert(ti) {
                                continue;
                            }
                            let t = self.tris[ti];
                            if let Some(t_hit) = ray_tri_intersect(orig, dir, t[0], t[1], t[2]) {
                                let t_rel = t_hit - back;
                                if t_rel > -0.001 && t_rel <= max_dist {
                                    let nd = self.tri_normals[ti].dot(dir);
                                    if nd.abs() > 0.03 {
                                        hits.push((t_rel, nd));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        if hits.is_empty() {
            return None;
        }
        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Deduplicate shared-edge hits within 0.2 mm
        let mut dedup: Vec<(f64, f64)> = Vec::with_capacity(hits.len());
        for (t, nd) in hits {
            if dedup
                .last()
                .is_none_or(|&(pt, pnd)| (t - pt).abs() > 2e-4 || (nd * pnd) < 0.0)
            {
                dedup.push((t, nd));
            }
        }
        let mut exits = 0usize;
        let mut entries = 0usize;
        let mut first_entry = f64::INFINITY;
        let mut last_exit = 0.0_f64;
        let mut last_protrusion_exit = 0.0_f64;
        let mut has_protrusion_exit = false;
        for &(t_rel, nd) in &dedup {
            if t_rel >= -1e-4 {
                if nd > 0.0 {
                    exits += 1;
                    last_exit = last_exit.max(t_rel.max(0.0));
                    // Also catch protruding overhangs immediately in front of or directly below
                    // a crotch/front garment bridge (penis/scrotum/vulva hanging ahead/below a
                    // smooth-cap brief bridge) without EVER firing inward across the inner-thigh
                    // gap (where `p.x * dir.x < 0`) or backward into the gluteal cleft!
                    if dir.z > -0.05
                        && dir.x.abs() < 0.30
                        && (p.x.abs() <= 0.004 || p.x * dir.x >= -0.0002)
                        && t_rel <= 0.105
                        && nd > 0.15
                        && first_entry <= 0.022
                    {
                        has_protrusion_exit = true;
                        last_protrusion_exit = last_protrusion_exit.max(t_rel.max(0.0));
                    }
                } else {
                    entries += 1;
                    if t_rel < first_entry {
                        first_entry = t_rel;
                    }
                }
            }
        }
        if exits > entries {
            Some(last_exit)
        } else if has_protrusion_exit {
            Some(last_protrusion_exit)
        } else {
            None
        }
    }

    fn blend_anchor_weights(&self, bpts: [usize; 3], bw: [f64; 3]) -> ([u16; 4], [f32; 4]) {
        let mut acc: Vec<(usize, f64)> = Vec::with_capacity(8);
        for c in 0..3 {
            let w_b = bw[c];
            if w_b <= 1e-9 {
                continue;
            }
            let (js, ws) = self.body_point_skin[bpts[c]];
            for s in 0..4 {
                let w = (ws[s] as f64) * w_b;
                if w <= 1e-9 {
                    continue;
                }
                let b = js[s] as usize;
                if let Some(entry) = acc.iter_mut().find(|(eb, _)| *eb == b) {
                    entry.1 += w;
                } else {
                    acc.push((b, w));
                }
            }
        }
        prune_weights(&mut acc);
        pack4(&acc)
    }

    fn sample_at(&self, p: Vec3) -> ([u16; 4], [f32; 4]) {
        let (best_ti, _, _, best_bary, _) = self.sample_surface(p);
        let mut acc: Vec<(usize, f64)> = Vec::with_capacity(8);
        for c in 0..3 {
            let bw = best_bary[c];
            if bw <= 1e-9 {
                continue;
            }
            let js = self.tri_joints[best_ti][c];
            let ws = self.tri_weights[best_ti][c];
            for s in 0..4 {
                let w = (ws[s] as f64) * bw;
                if w <= 1e-9 {
                    continue;
                }
                let b = js[s] as usize;
                if let Some(entry) = acc.iter_mut().find(|(eb, _)| *eb == b) {
                    entry.1 += w;
                } else {
                    acc.push((b, w));
                }
            }
        }
        prune_weights(&mut acc);
        pack4(&acc)
    }

    fn bind_part(
        &self,
        skel: &Skeleton,
        garment: &Part,
        point_map: Option<&HashMap<usize, usize>>,
        anchors: Option<&HashMap<usize, ([usize; 3], [f64; 3])>>,
        clearance_m: Option<f64>,
    ) -> Result<Part, String> {
        let deform_names = deform_bones(skel);
        let n_body = self.body_point_skin.len();
        if let Some(pmap) = point_map {
            for (&g_idx, &b_idx) in pmap {
                if b_idx >= n_body {
                    return Err(format!(
                        "point_map[{g_idx}]: body point index {b_idx} is out of range (body has {n_body} points)"
                    ));
                }
            }
        }
        if let Some(amap) = anchors {
            for (&g_idx, &(bpts, bw)) in amap {
                for &b_idx in &bpts {
                    if b_idx >= n_body {
                        return Err(format!(
                            "anchors[{g_idx}]: body point index {b_idx} is out of range (body has {n_body} points)"
                        ));
                    }
                }
                let wsum = bw[0] + bw[1] + bw[2];
                if !wsum.is_finite() || wsum <= 1e-9 {
                    return Err(format!(
                        "anchors[{g_idx}]: weights {bw:?} must sum to a positive number"
                    ));
                }
            }
        }

        // Bind-time smooth draped skin push-out for cage garments: ensures a garment built on
        // `anatomy=False` (or tight to the skin) drapes smoothly outside the skin & genitals on
        // `anatomy=True` (at least `clearance_m`, default median positive clearance >= 1.5 mm)
        // with zero turned triangles, edge stretch <= 1.5x, distance to skin <= 25 mm, and
        // smooth round open rims (leg openings / waist hems).
        let mut working_garment = garment.clone();
        let mut pushed_verts: Vec<bool> = Vec::new();
        let mut pushed_skin: Vec<Option<([u16; 4], [f32; 4])>> = Vec::new();
        if garment.deforms.is_empty() {
            if let Primitive::Cage(ref cage) = garment.primitive {
                let nv = cage.poly.verts.len();
                let mut w_verts: Vec<Vec3> = cage
                    .poly
                    .verts
                    .iter()
                    .map(|&p| garment.transform.transform_point(p))
                    .collect();
                let orig_w = w_verts.clone();

                // Compute smooth garment vertex normals, adjacency, open boundary rings, and edge lengths.
                let mut g_norms = vec![Vec3::ZERO; nv];
                let mut adj: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); nv];
                let mut edge_face_cnt: HashMap<(usize, usize), usize> = HashMap::new();
                for f in &cage.poly.faces {
                    let m = f.verts.len();
                    if m < 3 {
                        continue;
                    }
                    let mut fn_acc = Vec3::ZERO;
                    for k in 1..(m - 1) {
                        let a = w_verts[f.verts[0]];
                        let b = w_verts[f.verts[k]];
                        let c = w_verts[f.verts[k + 1]];
                        fn_acc = fn_acc.add(b.sub(a).cross(c.sub(a)));
                    }
                    for k in 0..m {
                        let u = f.verts[k];
                        let v = f.verts[(k + 1) % m];
                        g_norms[u] = g_norms[u].add(fn_acc);
                        adj[u].insert(v);
                        adj[v].insert(u);
                        *edge_face_cnt.entry(canon_edge(u, v)).or_insert(0) += 1;
                    }
                }
                let mut is_boundary = vec![false; nv];
                let mut bnd_nbs: Vec<Vec<usize>> = vec![Vec::new(); nv];
                let mut edge_list: Vec<(usize, usize, f64)> = Vec::with_capacity(edge_face_cnt.len());
                for (&(u, v), &cnt) in &edge_face_cnt {
                    edge_list.push((u, v, orig_w[v].sub(orig_w[u]).length().max(1e-6)));
                    if cnt == 1 {
                        is_boundary[u] = true;
                        is_boundary[v] = true;
                        bnd_nbs[u].push(v);
                        bnd_nbs[v].push(u);
                    }
                }

                // Orient garment normals consistently outward against exterior body normals & estimate clearance.
                let mut pos_sds: Vec<f64> = Vec::with_capacity(nv);
                let mut align_sum = 0.0_f64;
                for i in 0..nv {
                    let (_, _, n_q, _, sd) = self.sample_surface(w_verts[i]);
                    if sd > 0.0005 {
                        pos_sds.push(sd);
                        if g_norms[i].length_sq() > 1e-18 {
                            align_sum += g_norms[i].normalize().dot(n_q);
                        }
                    }
                }
                let flip_g = if align_sum < 0.0 { -1.0 } else { 1.0 };
                for i in 0..nv {
                    let l = g_norms[i].length();
                    if l > 1e-12 {
                        g_norms[i] = g_norms[i].scale(flip_g / l);
                    } else {
                        let (_, _, n_q, _, _) = self.sample_surface(w_verts[i]);
                        g_norms[i] = n_q;
                    }
                }

                // Smooth drape direction field across 4 neighbor passes so adjacent crotch/front
                // vertices push in a coherent outward direction instead of splitting apart.
                let mut smooth_dir = g_norms.clone();
                for _ in 0..4 {
                    let prev = smooth_dir.clone();
                    for i in 0..nv {
                        if adj[i].is_empty() {
                            continue;
                        }
                        let mut acc = prev[i].scale(2.0);
                        for &j in &adj[i] {
                            acc = acc.add(prev[j]);
                        }
                        let l = acc.length();
                        if l > 1e-12 {
                            smooth_dir[i] = acc.scale(1.0 / l);
                        }
                    }
                }

                // Default trigger clearance: 1.2 mm when not specified (or explicit `clearance_m`)
                // so any garment already placed at/beyond its offset (e.g. 3.0 mm out) stays
                // 100% unmoved (0.000 mm <= 0.01 mm), including inside concave perineum/gluteal
                // creases! Once a protruding bulge is detected, the pushed patch drapes to
                // `target_clear` (default 3.0 mm) with a 15 mm smoothing zone around it.
                let trigger_clearance = if let Some(c) = clearance_m {
                    (c - 0.0003).max(0.0010)
                } else {
                    0.0011
                };
                let target_clear = if let Some(c) = clearance_m {
                    c.max(0.0015)
                } else {
                    0.0030
                };
                let chord_trigger = 0.0_f64;

                let g_tris_idx: Vec<[usize; 3]> = cage
                    .poly
                    .faces
                    .iter()
                    .flat_map(|f| {
                        let m = f.verts.len();
                        (1..m.saturating_sub(1)).map(move |k| [f.verts[0], f.verts[k], f.verts[k + 1]])
                    })
                    .collect();
                let orig_tri_norms: Vec<Vec3> = g_tris_idx
                    .iter()
                    .map(|&[a, b, c]| {
                        let fn_v = orig_w[b].sub(orig_w[a]).cross(orig_w[c].sub(orig_w[a]));
                        let l = fn_v.length();
                        if l > 1e-15 { fn_v.scale(flip_g / l) } else { smooth_dir[a] }
                    })
                    .collect();

                // Collect body surface vertices inside the garment's expanded AABB once.
                let mut g_min = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
                let mut g_max = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
                for &p in &orig_w {
                    g_min = Vec3::new(g_min.x.min(p.x), g_min.y.min(p.y), g_min.z.min(p.z));
                    g_max = Vec3::new(g_max.x.max(p.x), g_max.y.max(p.y), g_max.z.max(p.z));
                }
                let pad_b = 0.075_f64;
                let mut body_pts_in_box: Vec<(Vec3, Vec3)> = Vec::new();
                {
                    let mut seen_b: HashMap<(i64, i64, i64), ()> = HashMap::new();
                    for (ti, t) in self.tris.iter().enumerate() {
                        let vn = self.tri_vnormals[ti];
                        for c in 0..3 {
                            let bp = t[c];
                            if bp.x >= g_min.x - pad_b
                                && bp.x <= g_max.x + pad_b
                                && bp.y >= g_min.y - pad_b
                                && bp.y <= g_max.y + pad_b
                                && bp.z >= g_min.z - pad_b
                                && bp.z <= g_max.z + pad_b
                            {
                                let key = (
                                    (bp.x * 1e5).round() as i64,
                                    (bp.y * 1e5).round() as i64,
                                    (bp.z * 1e5).round() as i64,
                                );
                                if seen_b.insert(key, ()).is_none() {
                                    body_pts_in_box.push((bp, vn[c]));
                                }
                            }
                        }
                    }
                }

                // Pass 0: Detect penetrating garment vertices (inside skin or under trigger_clearance)
                // AND protruding body vertices poking strictly outside the interior of the garment
                // shell (ignoring open garment hems so uncovered skin never triggers!).
                // When a garment is already placed at/beyond clearance (e.g. 3.0 mm band on
                // anatomy=False), BOTH sets are empty and the garment stays 0.0000 mm unmoved!
                pushed_verts = vec![false; nv];
                let mut hard_pushed = vec![false; nv];
                let mut any_pushed = false;
                for i in 0..nv {
                    let (_, _, n_q, _, sd) = self.sample_surface(orig_w[i]);
                    let same_side = sd < 0.0 || n_q.dot(g_norms[i]) > 0.35;
                    if same_side && sd < trigger_clearance {
                        hard_pushed[i] = true;
                        any_pushed = true;
                    }
                }

                // Spatial grid on original garment vertices for fast O(1) nearest-vertex lookup.
                let gv_cell = 0.035_f64;
                let gv_inv = 1.0 / gv_cell;
                let mut gv_grid: HashMap<(i32, i32, i32), Vec<usize>> = HashMap::with_capacity(nv);
                for (i, &p) in orig_w.iter().enumerate() {
                    let key = (
                        (p.x * gv_inv).floor() as i32,
                        (p.y * gv_inv).floor() as i32,
                        (p.z * gv_inv).floor() as i32,
                    );
                    gv_grid.entry(key).or_default().push(i);
                }

                let mut poking_pts: Vec<(Vec3, Vec3)> = Vec::new();
                for &(bp, nb) in &body_pts_in_box {
                    let gx = (bp.x * gv_inv).floor() as i32;
                    let gy = (bp.y * gv_inv).floor() as i32;
                    let gz = (bp.z * gv_inv).floor() as i32;
                    let mut best_d2 = 0.095 * 0.095;
                    let mut best_gi: Option<usize> = None;
                    for dx in -2..=2 {
                        for dy in -2..=2 {
                            for dz in -2..=2 {
                                if let Some(bucket) = gv_grid.get(&(gx + dx, gy + dy, gz + dz)) {
                                    for &gi in bucket {
                                        let d2 = bp.sub(orig_w[gi]).length_sq();
                                        if d2 < best_d2 {
                                            best_d2 = d2;
                                            best_gi = Some(gi);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if let Some(gi) = best_gi {
                        if is_boundary[gi] {
                            continue;
                        }
                        let gn = g_norms[gi];
                        if nb.dot(gn) <= 0.15 {
                            continue;
                        }
                        let diff = bp.sub(orig_w[gi]);
                        let prot = diff.dot(gn);
                        let tang_sq = (diff.length_sq() - prot * prot).max(0.0);
                        if prot > chord_trigger && prot < 0.095 && tang_sq < 0.012 * 0.012 {
                            poking_pts.push((bp, nb));
                            hard_pushed[gi] = true;
                            any_pushed = true;
                        }
                    }
                }

                // Pass 1: On `anatomy=True` bodies with a genital garment envelope, drape any
                // garment covering the groin smoothly onto the convex sagittal-bar envelope
                // `self.env_pts + eff_clear` (joining smoothly to pubis, groin, and inner thighs
                // with zero glove/flap, zero fold tucked behind/between the genitals and thighs,
                // zero genital pokes in every clip, and strictly <= 15 mm smoothing zone).
                // On `anatomy=False` or non-groin penetrations, use the radial drape fallback.
                let eff_clear = target_clear.max(0.0030);
                let mut use_env_drape = false;
                if let Some(env_anc) = self.env_anchor.filter(|_| !self.env_pts.is_empty()) {
                    let g_x_half = env_anc.x;
                    let y_anc = env_anc.y;
                    let z_anc = env_anc.z;
                    let mut e_min = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
                    let mut e_max = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
                    for &p in &self.env_pts {
                        e_min = Vec3::new(e_min.x.min(p.x), e_min.y.min(p.y), e_min.z.min(p.z));
                        e_max = Vec3::new(e_max.x.max(p.x), e_max.y.max(p.y), e_max.z.max(p.z));
                    }
                    // Check if the garment overlaps the genital envelope bounding box.
                    if g_max.x >= e_min.x - 0.02
                        && g_min.x <= e_max.x + 0.02
                        && g_max.y >= e_min.y - 0.02
                        && g_min.y <= e_max.y + 0.02
                        && g_max.z >= e_min.z - 0.02
                        && g_min.z <= e_max.z + 0.02
                    {
                        let e_coords: Vec<(f64, f64, f64)> = self
                            .env_pts
                            .iter()
                            .map(|&p| {
                                let dy = p.y - y_anc;
                                let dz = p.z - z_anc;
                                (p.x, dy.hypot(dz), dy.atan2(dz))
                            })
                            .collect();
                        let mut env_dr_raw = vec![0.0_f64; nv];
                        let mut env_v_u = vec![Vec3::ZERO; nv];
                        let mut env_v_r = vec![0.0_f64; nv];
                        let mut env_v_th = vec![0.0_f64; nv];
                        let mut env_face_fwd = vec![0.0_f64; nv];
                        let mut env_hit = false;
                        let mut env_hard = vec![false; nv];
                        let g_span_y = (e_max.y - e_min.y).max(0.0);
                        let big_g = ((g_span_y - 0.14) / 0.14).clamp(0.0, 1.5);
                        let env_clear = eff_clear + 0.0014 + 0.0042 * big_g;
                        let dx_tol = (g_x_half * (0.60 + 1.45 * big_g)).max(0.022);
                        let dth_tol = 0.165 + 0.420 * big_g;
                        for i in 0..nv {
                            let p = orig_w[i];
                            let dy = p.y - y_anc;
                            let dz = p.z - z_anc;
                            let r = dy.hypot(dz).max(1e-9);
                            let th = dy.atan2(dz);
                            let u = Vec3::new(0.0, dy / r, dz / r);
                            let ff = g_norms[i].dot(u);
                            env_v_u[i] = u;
                            env_v_r[i] = r;
                            env_v_th[i] = th;
                            env_face_fwd[i] = ff;
                            if ff < -0.25 - 0.65 * big_g || g_norms[i].x.abs() > 0.85 + 0.15 * big_g.min(1.0) {
                                continue;
                            }
                            if p.x < e_min.x - 0.020 - 0.036 * big_g
                                || p.x > e_max.x + 0.020 + 0.036 * big_g
                                || p.y < e_min.y - 0.024
                                || p.y > e_max.y + 0.020
                                || p.z < e_min.z - 0.035 - 0.030 * big_g
                            {
                                continue;
                            }
                            let mut best_ex = 0.0_f64;
                            for &(ex_x, er, eth) in &e_coords {
                                let dx = (p.x - ex_x) / dx_tol;
                                let dth = (th - eth) / dth_tol;
                                if dx * dx + dth * dth < 1.0 {
                                    let ex = (er + env_clear) - r;
                                    if ex > best_ex {
                                        best_ex = ex;
                                    }
                                }
                            }
                            if best_ex > 0.0004 {
                                env_hard[i] = true;
                                env_dr_raw[i] = best_ex;
                                env_hit = true;
                                any_pushed = true;
                            }
                        }

                        if env_hit {
                            use_env_drape = true;
                            hard_pushed = env_hard;
                            let mut adj_w: Vec<Vec<(usize, f64)>> = vec![Vec::new(); nv];
                            for i in 0..nv {
                                for &j in &adj[i] {
                                    let l0 = orig_w[j].sub(orig_w[i]).length().max(1e-4);
                                    adj_w[i].push((j, 1.0 / l0));
                                }
                            }
                            let smooth_zone_m = 0.015_f64;
                            let hard_pts: Vec<Vec3> = (0..nv)
                                .filter(|&i| hard_pushed[i])
                                .map(|i| orig_w[i])
                                .collect();
                            let mut in_zone = vec![false; nv];
                            let mut fade = vec![0.0_f64; nv];
                            let sz2 = smooth_zone_m * smooth_zone_m;
                            for i in 0..nv {
                                if hard_pushed[i] {
                                    in_zone[i] = true;
                                    fade[i] = 1.0;
                                    continue;
                                }
                                let mut best_d2 = sz2;
                                for &hp in &hard_pts {
                                    let d2 = orig_w[i].sub(hp).length_sq();
                                    if d2 < best_d2 {
                                        best_d2 = d2;
                                    }
                                }
                                if best_d2 < sz2 {
                                    in_zone[i] = true;
                                    let ft = ((smooth_zone_m - best_d2.sqrt()) / smooth_zone_m)
                                        .clamp(0.0, 1.0);
                                    fade[i] = ft * ft * (3.0 - 2.0 * ft);
                                }
                            }

                            let mut dr = env_dr_raw.clone();
                            for _ in 0..16 {
                                let prev = dr.clone();
                                for i in 0..nv {
                                    if !in_zone[i] || adj_w[i].is_empty() {
                                        continue;
                                    }
                                    let mut w_sum = 0.0_f64;
                                    let mut acc = 0.0_f64;
                                    for &(j, w) in &adj_w[i] {
                                        w_sum += w;
                                        acc += prev[j] * w;
                                    }
                                    let avg = acc / w_sum.max(1e-12);
                                    let step = if hard_pushed[i] { 0.55 } else { 0.55 * fade[i] };
                                    dr[i] = (prev[i] + step * (avg - prev[i])).max(env_dr_raw[i]);
                                }
                            }
                            for i in 0..nv {
                                if in_zone[i] && dr[i] > 1e-6 {
                                    w_verts[i] = orig_w[i].add(env_v_u[i].scale(dr[i]));
                                    pushed_verts[i] = true;
                                }
                            }

                            // 20 tangential relaxation passes keeping every point strictly on/outside
                            // the smooth genital envelope + clearance!
                            for _ in 0..20 {
                                let prev = w_verts.clone();
                                for i in 0..nv {
                                    if !in_zone[i] || adj_w[i].is_empty() {
                                        continue;
                                    }
                                    let step = if hard_pushed[i] { 0.45 } else { 0.45 * fade[i] };
                                    let mut cand = if is_boundary[i] && bnd_nbs[i].len() == 2 {
                                        let a = bnd_nbs[i][0];
                                        let b = bnd_nbs[i][1];
                                        let mid = prev[a].add(prev[b]).scale(0.5);
                                        prev[i].add(mid.sub(prev[i]).scale(0.45 * step))
                                    } else if is_boundary[i] {
                                        prev[i]
                                    } else {
                                        let mut w_sum = 0.0_f64;
                                        let mut mean_p = Vec3::ZERO;
                                        for &(j, w) in &adj_w[i] {
                                            w_sum += w;
                                            mean_p = mean_p.add(prev[j].scale(w));
                                        }
                                        mean_p = mean_p.scale(1.0 / w_sum.max(1e-12));
                                        prev[i].add(mean_p.sub(prev[i]).scale(step))
                                    };
                                    let cdy = cand.y - y_anc;
                                    let cdz = cand.z - z_anc;
                                    let cr = cdy.hypot(cdz);
                                    let cth = cdy.atan2(cdz);
                                    let mut req_r = 0.0_f64;
                                    for &(ex_x, er, eth) in &e_coords {
                                        let dx = (cand.x - ex_x) / dx_tol;
                                        let dth = (cth - eth) / dth_tol;
                                        if dx * dx + dth * dth < 1.0 {
                                            let rr = er + env_clear;
                                            if rr > req_r {
                                                req_r = rr;
                                            }
                                        }
                                    }
                                    if cr < req_r && cr > 1e-9 {
                                        let sc = req_r / cr;
                                        cand.y = y_anc + cdy * sc;
                                        cand.z = z_anc + cdz * sc;
                                    }
                                    if cand.sub(orig_w[i]).length_sq() > 1e-10 {
                                        pushed_verts[i] = true;
                                    }
                                    w_verts[i] = cand;
                                }
                            }

                            // Final skin clearance check on moved vertices
                            for i in 0..nv {
                                if !pushed_verts[i] {
                                    continue;
                                }
                                let (_, _, n_q, _, sd) = self.sample_surface(w_verts[i]);
                                if sd < eff_clear {
                                    w_verts[i] =
                                        w_verts[i].add(n_q.scale(eff_clear - sd + 0.0005));
                                }
                            }

                            // Coherent pelvic/genital weight for the garment pouch so it moves
                            // together with the Hips + optional Penis1..3 swing chain in EVERY
                            // clip (walk, run, crouch, arm_raised, knee_bent -> zero genital pokes
                            // at every size!).
                            let hips_slot = self
                                .bone_names
                                .iter()
                                .position(|b| b == "Hips")
                                .unwrap_or(0) as u16;
                            let p1_slot = self.bone_names.iter().position(|b| b == "Penis1").map(|x| x as u16);
                            let p2_slot = self.bone_names.iter().position(|b| b == "Penis2").map(|x| x as u16);
                            let p3_slot = self.bone_names.iter().position(|b| b == "Penis3").map(|x| x as u16);
                            let penis_chain_geo: Option<(Vec3, Vec3, Vec3, Vec3, u16, u16, u16)> =
                                match (
                                    p1_slot,
                                    p2_slot,
                                    p3_slot,
                                    skel.bone_index("Penis1"),
                                    skel.bone_index("Penis2"),
                                    skel.bone_index("Penis3"),
                                ) {
                                    (Some(s1), Some(s2), Some(s3), Some(b1), Some(b2), Some(b3)) => Some((
                                        skel.bones[b1].head,
                                        skel.bones[b1].tail,
                                        skel.bones[b2].tail,
                                        skel.bones[b3].tail,
                                        s1,
                                        s2,
                                        s3,
                                    )),
                                    _ => None,
                                };
                            let organ_skin_for = |p_w: Vec3| -> ([u16; 4], [f32; 4]) {
                                let Some((c0, c1, c2, c3, s1, s2, s3)) = penis_chain_geo else {
                                    return ([hips_slot, 0, 0, 0], [1.0f32, 0.0, 0.0, 0.0]);
                                };
                                // Anterior/hanging pouch follows the shaft chain 100%; posterior perineum stays on Hips.
                                let z_fwd = ((p_w.z - (c0.z - 0.055)) / 0.035).clamp(0.0, 1.0);
                                let z_w = z_fwd * z_fwd * (3.0 - 2.0 * z_fwd);
                                if z_w <= 1e-4 {
                                    return ([hips_slot, 0, 0, 0], [1.0f32, 0.0, 0.0, 0.0]);
                                }
                                let l01 = c1.sub(c0).length().max(1e-4);
                                let l12 = c2.sub(c1).length().max(1e-4);
                                let l23 = c3.sub(c2).length().max(1e-4);
                                let l_all = l01 + l12 + l23;
                                // Project onto piecewise shaft polyline to get arc fraction u in [0, 1].
                                let proj_seg = |a: Vec3, b: Vec3| -> (f64, f64) {
                                    let ab = b.sub(a);
                                    let l2 = ab.length_sq().max(1e-12);
                                    let t = (p_w.sub(a).dot(ab) / l2).clamp(0.0, 1.0);
                                    let d = p_w.sub(a.add(ab.scale(t))).length();
                                    (d, t)
                                };
                                let (d0, t0) = proj_seg(c0, c1);
                                let (d1, t1) = proj_seg(c1, c2);
                                let (d2, t2) = proj_seg(c2, c3);
                                let u = if d0 <= d1 && d0 <= d2 {
                                    (t0 * l01) / l_all
                                } else if d1 <= d2 {
                                    (l01 + t1 * l12) / l_all
                                } else {
                                    (l01 + l12 + t2 * l23) / l_all
                                };
                                // Above root (y > c0.y) stays Hips; smooth Hips->Penis1->Penis2->Penis3 down shaft.
                                let sm_u = |x: f64| {
                                    let c = x.clamp(0.0, 1.0);
                                    c * c * (3.0 - 2.0 * c)
                                };
                                let mut acc: Vec<(usize, f64)> = Vec::with_capacity(4);
                                if p_w.y >= c0.y + 0.008 || u <= 0.02 {
                                    return ([hips_slot, 0, 0, 0], [1.0f32, 0.0, 0.0, 0.0]);
                                } else if u < 0.25 {
                                    let a = sm_u((u - 0.02) / 0.23) * z_w;
                                    acc.push((hips_slot as usize, 1.0 - a));
                                    acc.push((s1 as usize, a));
                                } else if u < 0.58 {
                                    let a = sm_u((u - 0.25) / 0.33);
                                    acc.push((hips_slot as usize, 1.0 - z_w));
                                    acc.push((s1 as usize, (1.0 - a) * z_w));
                                    acc.push((s2 as usize, a * z_w));
                                } else if u < 0.85 {
                                    let a = sm_u((u - 0.58) / 0.27);
                                    acc.push((hips_slot as usize, 1.0 - z_w));
                                    acc.push((s2 as usize, (1.0 - a) * z_w));
                                    acc.push((s3 as usize, a * z_w));
                                } else {
                                    acc.push((hips_slot as usize, 1.0 - z_w));
                                    acc.push((s3 as usize, z_w));
                                }
                                prune_weights(&mut acc);
                                pack4(&acc)
                            };

                            // Apply coherent pelvic/genital weights across the ENTIRE genital cover
                            // footprint so zero genital points poke through in walk, run, crouch,
                            // arm_raised, or knee_bent, smoothly blending back to thigh weights
                            // across the outer shoulder!
                            let mut weight_zone = vec![false; nv];
                            let mut weight_core = vec![false; nv];
                            let x_core_lim = g_x_half + 0.022 + 0.026 * big_g;
                            let x_zone_lim = x_core_lim + 0.026;
                            for i in 0..nv {
                                let p = orig_w[i];
                                let pw = w_verts[i];
                                let in_gen_box = (p.y >= e_min.y - 0.025 || pw.y >= e_min.y - 0.025)
                                    && p.y <= e_max.y + 0.024
                                    && (p.z >= e_min.z - 0.024 || pw.z >= e_min.z - 0.024)
                                    && p.x.abs() <= x_zone_lim;
                                if in_zone[i] || in_gen_box {
                                    weight_zone[i] = true;
                                    if (in_gen_box && p.x.abs() <= x_core_lim) || hard_pushed[i] {
                                        weight_core[i] = true;
                                    }
                                }
                            }

                            let mut zone_skin: Vec<([u16; 4], [f32; 4])> = (0..nv)
                                .map(|i| {
                                    if let Some(amap) = anchors {
                                        if let Some(&(bpts, bw)) = amap.get(&i) {
                                            return self.blend_anchor_weights(bpts, bw);
                                        }
                                    }
                                    let base = if let Some(pmap) = point_map {
                                        if let Some(&bp) = pmap.get(&i) {
                                            self.body_point_skin[bp]
                                        } else {
                                            self.sample_at(w_verts[i])
                                        }
                                    } else {
                                        self.sample_at(w_verts[i])
                                    };
                                    if !weight_zone[i] {
                                        return base;
                                    }
                                    let organ_skin = organ_skin_for(w_verts[i]);
                                    if weight_core[i] {
                                        return organ_skin;
                                    }
                                    let ax = orig_w[i].x.abs();
                                    let x_w = if ax <= x_core_lim {
                                        1.0
                                    } else if ax >= x_zone_lim {
                                        0.0
                                    } else {
                                        let u = (x_zone_lim - ax) / (x_zone_lim - x_core_lim);
                                        u * u * (3.0 - 2.0 * u)
                                    };
                                    let t = if hard_pushed[i] { x_w } else { x_w * fade[i].max(0.5) };
                                    if t <= 1e-6 {
                                        return base;
                                    }
                                    if t >= 1.0 - 1e-6 {
                                        return organ_skin;
                                    }
                                    let mut acc: Vec<(usize, f64)> = Vec::new();
                                    for &(sw, mult) in &[(base, 1.0 - t), (organ_skin, t)] {
                                        for s in 0..4 {
                                            let w = (sw.1[s] as f64) * mult;
                                            if w <= 1e-9 {
                                                continue;
                                            }
                                            let b = sw.0[s] as usize;
                                            if let Some(e) =
                                                acc.iter_mut().find(|(eb, _)| *eb == b)
                                            {
                                                e.1 += w;
                                            } else {
                                                acc.push((b, w));
                                            }
                                        }
                                    }
                                    prune_weights(&mut acc);
                                    pack4(&acc)
                                })
                                .collect();

                            // Smooth weights over the transition shoulder (keep the central
                            // genital cover core 100% coherent with Hips and `anchors` fixed).
                            for _ in 0..6 {
                                let prev = zone_skin.clone();
                                for i in 0..nv {
                                    if !weight_zone[i] || weight_core[i] || adj_w[i].is_empty() {
                                        continue;
                                    }
                                    if anchors.is_some_and(|am| am.contains_key(&i)) {
                                        continue;
                                    }
                                    let mut acc: Vec<(usize, f64)> = Vec::new();
                                    let mut add_sw = |sw: ([u16; 4], [f32; 4]), scale: f64| {
                                        for s in 0..4 {
                                            let w = (sw.1[s] as f64) * scale;
                                            if w <= 1e-9 {
                                                continue;
                                            }
                                            let b = sw.0[s] as usize;
                                            if let Some(e) =
                                                acc.iter_mut().find(|(eb, _)| *eb == b)
                                            {
                                                e.1 += w;
                                            } else {
                                                acc.push((b, w));
                                            }
                                        }
                                    };
                                    let mut w_sum = 0.0_f64;
                                    for &(_, w) in &adj_w[i] {
                                        w_sum += w;
                                    }
                                    add_sw(prev[i], w_sum);
                                    for &(j, w) in &adj_w[i] {
                                        add_sw(prev[j], w);
                                    }
                                    prune_weights(&mut acc);
                                    zone_skin[i] = pack4(&acc);
                                }
                            }
                            pushed_skin = vec![None; nv];
                            for i in 0..nv {
                                if weight_zone[i] {
                                    pushed_skin[i] = Some(zone_skin[i]);
                                }
                            }
                        }
                    }
                }

                if any_pushed && !use_env_drape {
                    // Collect all body vertices belonging to the protruding cluster (`VO`, within
                    // 18 mm of any poking or penetrated point).
                    let seed_pts: Vec<Vec3> = if !poking_pts.is_empty() {
                        poking_pts.iter().map(|&(p, _)| p).collect()
                    } else {
                        (0..nv)
                            .filter(|&i| hard_pushed[i])
                            .map(|i| orig_w[i])
                            .collect()
                    };
                    let mut vo: Vec<(Vec3, Vec3)> = Vec::new();
                    let seed_r2 = 0.018 * 0.018;
                    for &(bp, nb) in &body_pts_in_box {
                        if seed_pts.iter().any(|&sp| bp.sub(sp).length_sq() < seed_r2) {
                            vo.push((bp, nb));
                        }
                    }

                    // Compute inverse-rest-length adjacency weights so short edges stay short and
                    // stretch distributes evenly across the draped pouch.
                    let mut adj_w: Vec<Vec<(usize, f64)>> = vec![Vec::new(); nv];
                    for i in 0..nv {
                        for &j in &adj[i] {
                            let l0 = orig_w[j].sub(orig_w[i]).length().max(1e-4);
                            adj_w[i].push((j, 1.0 / l0));
                        }
                    }

                    let smooth_zone_m = 0.015_f64;
                    let eff_clear = target_clear.max(0.0030);

                    if !vo.is_empty() {
                        // Interior anchor well behind the protruding organ cluster along `-avg_n`
                        // so every outward-facing garment triangle around the bulge has a convex,
                        // non-crossing radial ray `u_g`.
                        let mut cen = Vec3::ZERO;
                        let mut avg_n = Vec3::ZERO;
                        for &(p, n) in &vo {
                            cen = cen.add(p);
                            avg_n = avg_n.add(n);
                        }
                        let inv_vo = 1.0 / (vo.len() as f64);
                        cen = cen.scale(inv_vo);
                        let nl = avg_n.length();
                        let dir_out = if nl > 1e-12 {
                            avg_n.scale(1.0 / nl)
                        } else {
                            Vec3::new(0.0, -0.25, 0.97)
                        };
                        let c_anchor = if dir_out.z > 0.35 && cen.x.abs() < 0.05 {
                            // Front crotch / pubis anatomy anchor inside pelvis midline
                            Vec3::new(0.0, cen.y + 0.065, (cen.z - 0.11).min(-0.03))
                        } else {
                            cen.sub(dir_out.scale(0.12)).add(Vec3::new(0.0, 0.04, 0.0))
                        };

                        let mut u_g = vec![Vec3::ZERO; nv];
                        let mut r0 = vec![0.0_f64; nv];
                        let mut face_out = vec![0.0_f64; nv];
                        for i in 0..nv {
                            let v = orig_w[i].sub(c_anchor);
                            let r = v.length().max(1e-9);
                            let u = v.scale(1.0 / r);
                            r0[i] = r;
                            u_g[i] = u;
                            face_out[i] = g_norms[i].dot(u);
                        }
                        let mut u_o = Vec::with_capacity(vo.len());
                        let mut ro = Vec::with_capacity(vo.len());
                        for &(p, _) in &vo {
                            let v = p.sub(c_anchor);
                            let r = v.length().max(1e-9);
                            ro.push(r);
                            u_o.push(v.scale(1.0 / r));
                        }

                        // Compute tight lower-bound radial lift `dr_raw` on vertices behind `VO`.
                        let mut dr_raw = vec![0.0_f64; nv];
                        let tight_a2 = 0.072 * 0.072;
                        let sig_h2 = 0.082 * 0.082;
                        for i in 0..nv {
                            if face_out[i] < 0.02 && !hard_pushed[i] {
                                continue;
                            }
                            let mut hit_any = false;
                            let mut best_dr = 0.0_f64;
                            let ui = u_g[i];
                            let ri = r0[i];
                            for k in 0..u_o.len() {
                                let a2 = (2.0 * (1.0 - ui.dot(u_o[k]))).max(0.0);
                                let ex = (ro[k] + eff_clear + 0.0005) - ri;
                                if ex > 0.0 {
                                    if a2 < tight_a2 {
                                        hit_any = true;
                                    }
                                    if a2 < 0.35 * 0.35 {
                                        let v = ex * (-a2 / sig_h2).exp();
                                        if v > best_dr {
                                            best_dr = v;
                                        }
                                    }
                                }
                            }
                            if hit_any {
                                hard_pushed[i] = true;
                                dr_raw[i] = best_dr;
                            }
                        }

                        // Strictly <= 15 mm smoothing zone around `hard_pushed`.
                        let hard_pts: Vec<Vec3> = (0..nv)
                            .filter(|&i| hard_pushed[i])
                            .map(|i| orig_w[i])
                            .collect();
                        let mut in_zone = vec![false; nv];
                        let mut fade = vec![0.0_f64; nv];
                        let sz2 = smooth_zone_m * smooth_zone_m;
                        for i in 0..nv {
                            if hard_pushed[i] {
                                in_zone[i] = true;
                                fade[i] = 1.0;
                                continue;
                            }
                            let mut best_d2 = sz2;
                            for &hp in &hard_pts {
                                let d2 = orig_w[i].sub(hp).length_sq();
                                if d2 < best_d2 {
                                    best_d2 = d2;
                                }
                            }
                            if best_d2 < sz2 {
                                in_zone[i] = true;
                                let ft = ((smooth_zone_m - best_d2.sqrt()) / smooth_zone_m).clamp(0.0, 1.0);
                                fade[i] = ft * ft * (3.0 - 2.0 * ft);
                            }
                        }

                        let mut dr = dr_raw.clone();
                        let sig_z2 = 0.12 * 0.12;
                        for i in 0..nv {
                            if !in_zone[i] || hard_pushed[i] || face_out[i] < -0.10 {
                                continue;
                            }
                            let ui = u_g[i];
                            let ri = r0[i];
                            let mut best_v = 0.0_f64;
                            for k in 0..u_o.len() {
                                let a2 = (2.0 * (1.0 - ui.dot(u_o[k]))).max(0.0);
                                if a2 < 0.40 * 0.40 {
                                    let ex = (ro[k] + eff_clear + 0.0005) - ri;
                                    if ex > 0.0 {
                                        let v = ex * (-a2 / sig_z2).exp();
                                        if v > best_v {
                                            best_v = v;
                                        }
                                    }
                                }
                            }
                            dr[i] = best_v * fade[i];
                        }

                        // 12 inverse-rest-length weighted smoothing passes on scalar radial lift `dr`.
                        for _ in 0..12 {
                            let prev = dr.clone();
                            for i in 0..nv {
                                if !in_zone[i] || adj_w[i].is_empty() {
                                    continue;
                                }
                                let mut w_sum = 0.0_f64;
                                let mut acc = 0.0_f64;
                                for &(j, w) in &adj_w[i] {
                                    w_sum += w;
                                    acc += prev[j] * w;
                                }
                                let avg = acc / w_sum.max(1e-12);
                                let step = if hard_pushed[i] { 0.55 } else { 0.55 * fade[i] };
                                dr[i] = (prev[i] + step * (avg - prev[i])).max(dr_raw[i] * 0.98);
                            }
                        }

                        for i in 0..nv {
                            if in_zone[i] && dr[i] > 1e-6 {
                                w_verts[i] = c_anchor.add(u_g[i].scale(r0[i] + dr[i]));
                                pushed_verts[i] = true;
                            }
                        }

                        // 20 inverse-rest-length weighted tangential relaxation passes on the star
                        // dome, keeping every vertex strictly on/outside the organ envelope!
                        let near_a2 = 0.075 * 0.075;
                        for _ in 0..20 {
                            let prev = w_verts.clone();
                            for i in 0..nv {
                                if !in_zone[i] || adj_w[i].is_empty() {
                                    continue;
                                }
                                let step = if hard_pushed[i] { 0.50 } else { 0.50 * fade[i] };
                                let mut cand = if is_boundary[i] && bnd_nbs[i].len() == 2 {
                                    let a = bnd_nbs[i][0];
                                    let b = bnd_nbs[i][1];
                                    let mid = prev[a].add(prev[b]).scale(0.5);
                                    prev[i].add(mid.sub(prev[i]).scale(0.45 * step))
                                } else if is_boundary[i] {
                                    prev[i]
                                } else {
                                    let mut w_sum = 0.0_f64;
                                    let mut mean_p = Vec3::ZERO;
                                    for &(j, w) in &adj_w[i] {
                                        w_sum += w;
                                        mean_p = mean_p.add(prev[j].scale(w));
                                    }
                                    mean_p = mean_p.scale(1.0 / w_sum.max(1e-12));
                                    prev[i].add(mean_p.sub(prev[i]).scale(step))
                                };
                                let vc = cand.sub(c_anchor);
                                let rc = vc.length().max(1e-9);
                                let uc = vc.scale(1.0 / rc);
                                let mut req_r = 0.0_f64;
                                for k in 0..u_o.len() {
                                    let a2 = (2.0 * (1.0 - uc.dot(u_o[k]))).max(0.0);
                                    if a2 < near_a2 {
                                        let rr = ro[k] + eff_clear + 0.0005;
                                        if rr > req_r {
                                            req_r = rr;
                                        }
                                    }
                                }
                                if rc < req_r {
                                    cand = c_anchor.add(uc.scale(req_r));
                                }
                                if cand.sub(orig_w[i]).length_sq() > 1e-10 {
                                    pushed_verts[i] = true;
                                }
                                w_verts[i] = cand;
                            }
                        }

                        // Final local skin clearance check on moved vertices
                        for i in 0..nv {
                            if !pushed_verts[i] {
                                continue;
                            }
                            let (_, _, n_q, _, sd) = self.sample_surface(w_verts[i]);
                            if sd < eff_clear {
                                w_verts[i] = w_verts[i].add(n_q.scale(eff_clear - sd + 0.0005));
                            }
                        }

                        // Coherent skin weights for the draped pouch so thigh bones on the side
                        // do not shear across a pelvis-bound protruding organ during walk clips.
                        // One set of weights for each separate place the body comes through
                        // (protruding points linked within 50 mm): a top pushed off the hips, the
                        // armpits and the bust is not one pouch, and its hem at the hip must not
                        // follow the arms. A garment pushed in one place is as it was.
                        let link2 = 0.05_f64 * 0.05;
                        let mut vo_cluster = vec![usize::MAX; vo.len()];
                        let mut n_clusters = 0usize;
                        for s in 0..vo.len() {
                            if vo_cluster[s] != usize::MAX {
                                continue;
                            }
                            vo_cluster[s] = n_clusters;
                            let mut stack = vec![s];
                            while let Some(a) = stack.pop() {
                                for k in 0..vo.len() {
                                    if vo_cluster[k] == usize::MAX
                                        && vo[a].0.sub(vo[k].0).length_sq() < link2
                                    {
                                        vo_cluster[k] = n_clusters;
                                        stack.push(k);
                                    }
                                }
                            }
                            n_clusters += 1;
                        }
                        let mut organ_accs: Vec<Vec<(usize, f64)>> = vec![Vec::new(); n_clusters];
                        for (k, &(p, _)) in vo.iter().enumerate() {
                            let organ_acc = &mut organ_accs[vo_cluster[k]];
                            let (js, ws) = self.sample_at(p);
                            for s in 0..4 {
                                let w = ws[s] as f64;
                                if w <= 1e-9 {
                                    continue;
                                }
                                let b = js[s] as usize;
                                if let Some(entry) = organ_acc.iter_mut().find(|(eb, _)| *eb == b) {
                                    entry.1 += w;
                                } else {
                                    organ_acc.push((b, w));
                                }
                            }
                        }
                        let organ_skins: Vec<([u16; 4], [f32; 4])> = organ_accs
                            .iter_mut()
                            .map(|acc| {
                                prune_weights(acc);
                                pack4(acc)
                            })
                            .collect();
                        let organ_skin_at = |q: Vec3| -> ([u16; 4], [f32; 4]) {
                            if n_clusters == 1 {
                                return organ_skins[0];
                            }
                            let mut best = (f64::INFINITY, 0usize);
                            for (k, &(p, _)) in vo.iter().enumerate() {
                                let d2 = p.sub(q).length_sq();
                                if d2 < best.0 {
                                    best = (d2, vo_cluster[k]);
                                }
                            }
                            organ_skins[best.1]
                        };

                        let mut zone_skin: Vec<([u16; 4], [f32; 4])> = (0..nv)
                            .map(|i| {
                                if let Some(amap) = anchors {
                                    if let Some(&(bpts, bw)) = amap.get(&i) {
                                        return self.blend_anchor_weights(bpts, bw);
                                    }
                                }
                                if pushed_verts[i] {
                                    let d_m = w_verts[i].sub(orig_w[i]).length();
                                    let t = (d_m / 0.006).clamp(0.0, 1.0);
                                    let base = if let Some(pmap) = point_map {
                                        if let Some(&bp) = pmap.get(&i) {
                                            self.body_point_skin[bp]
                                        } else {
                                            self.sample_at(w_verts[i])
                                        }
                                    } else {
                                        self.sample_at(w_verts[i])
                                    };
                                    let mut acc: Vec<(usize, f64)> = Vec::new();
                                    for &(sw, mult) in &[(base, 1.0 - t), (organ_skin_at(orig_w[i]), t)] {
                                        for s in 0..4 {
                                            let w = (sw.1[s] as f64) * mult;
                                            if w <= 1e-9 {
                                                continue;
                                            }
                                            let b = sw.0[s] as usize;
                                            if let Some(e) = acc.iter_mut().find(|(eb, _)| *eb == b) {
                                                e.1 += w;
                                            } else {
                                                acc.push((b, w));
                                            }
                                        }
                                    }
                                    prune_weights(&mut acc);
                                    pack4(&acc)
                                } else if let Some(pmap) = point_map {
                                    if let Some(&bp) = pmap.get(&i) {
                                        self.body_point_skin[bp]
                                    } else {
                                        self.sample_at(w_verts[i])
                                    }
                                } else {
                                    self.sample_at(w_verts[i])
                                }
                            })
                            .collect();

                        // Smooth skin weights across the draped pouch & its 15 mm fade zone.
                        for _ in 0..6 {
                            let prev = zone_skin.clone();
                            for i in 0..nv {
                                if !in_zone[i] || adj_w[i].is_empty() {
                                    continue;
                                }
                                if anchors.is_some_and(|am| am.contains_key(&i)) {
                                    continue;
                                }
                                let mut acc: Vec<(usize, f64)> = Vec::new();
                                let mut add_sw = |sw: ([u16; 4], [f32; 4]), scale: f64| {
                                    for s in 0..4 {
                                        let w = (sw.1[s] as f64) * scale;
                                        if w <= 1e-9 {
                                            continue;
                                        }
                                        let b = sw.0[s] as usize;
                                        if let Some(e) = acc.iter_mut().find(|(eb, _)| *eb == b) {
                                            e.1 += w;
                                        } else {
                                            acc.push((b, w));
                                        }
                                    }
                                };
                                let mut w_sum = 0.0_f64;
                                for &(_, w) in &adj_w[i] {
                                    w_sum += w;
                                }
                                add_sw(prev[i], w_sum);
                                for &(j, w) in &adj_w[i] {
                                    add_sw(prev[j], w);
                                }
                                prune_weights(&mut acc);
                                zone_skin[i] = pack4(&acc);
                            }
                        }

                        pushed_skin = vec![None; nv];
                        for i in 0..nv {
                            if in_zone[i] {
                                pushed_skin[i] = Some(zone_skin[i]);
                            }
                        }
                    } else {
                        // Pure vertex-clearance fallback if no protruding body cluster was found
                        for i in 0..nv {
                            if !hard_pushed[i] {
                                continue;
                            }
                            let (_, _, n_q, _, sd) = self.sample_surface(w_verts[i]);
                            if sd < eff_clear {
                                w_verts[i] = w_verts[i].add(n_q.scale(eff_clear - sd + 0.0005));
                                pushed_verts[i] = true;
                            }
                        }
                    }
                }

                // Stage 4d Item 2: smooth garment clearance over adult raised nipples so any
                // chest-covering top/shirt bound with `follow_skin=True` has 0 nipple points
                // outside standing and in walk (leaving waist/groin bands untouched!).
                if !self.nipple_domes.is_empty() {
                    for &(nc, nn, nr, nproj) in &self.nipple_domes {
                        if nproj <= 1e-4 {
                            continue;
                        }
                        let peak_req = nproj + 0.0006 + target_clear;
                        // A coarse garment may have no point over the nipple itself: lift the
                        // four points nearest its axis in full (the face that spans it), so
                        // the nipple cannot show between them.
                        let mut near: Vec<f64> = (0..nv)
                            .filter(|&i| g_norms[i].dot(nn) >= 0.20)
                            .filter_map(|i| {
                                let rel = w_verts[i].sub(nc);
                                let h = rel.dot(nn);
                                (h >= -0.015 && h < peak_req + 0.02).then(|| rel.sub(nn.scale(h)).length())
                            })
                            .collect();
                        near.sort_by(|a, b| a.total_cmp(b));
                        let r_face = near.get(3).copied().unwrap_or(0.0).min(0.045);
                        let r_core = (nr + 0.004).max(r_face + 0.001);
                        let r_halo = r_core + 0.018;
                        for i in 0..nv {
                            if g_norms[i].dot(nn) < 0.20 {
                                continue;
                            }
                            let rel = w_verts[i].sub(nc);
                            let h_cur = rel.dot(nn);
                            if h_cur < -0.015 || h_cur >= peak_req {
                                continue;
                            }
                            let r_lat = rel.sub(nn.scale(h_cur)).length();
                            if r_lat >= r_halo {
                                continue;
                            }
                            let prof = if r_lat <= r_core {
                                1.0
                            } else {
                                let t = ((r_halo - r_lat) / (r_halo - r_core)).clamp(0.0, 1.0);
                                t * t * (3.0 - 2.0 * t)
                            };
                            let h_req = peak_req * prof;
                            if h_cur < h_req {
                                w_verts[i] = w_verts[i].add(nn.scale(h_req - h_cur));
                                any_pushed = true;
                                pushed_verts[i] = true;
                            }
                        }
                    }
                }

                // Convert pushed world positions back to local space and update the cage in place.
                if any_pushed {
                    let inv_t = garment.transform.inverse();
                    let mut local_moves: Vec<(usize, Vec3)> = Vec::new();
                    for i in 0..nv {
                        let d_w = w_verts[i].sub(orig_w[i]);
                        if d_w.length_sq() > 1e-14 {
                            let new_local = inv_t.transform_point(w_verts[i]);
                            let d_local = new_local.sub(cage.poly.verts[i]);
                            local_moves.push((i, d_local));
                        }
                    }
                    if !local_moves.is_empty() {
                        working_garment = move_part_points(&working_garment, &local_moves)?;
                    }
                }
            }
        }

        let mesh_name = working_garment
            .name
            .clone()
            .unwrap_or_else(|| "garment".to_string());
        let gmesh = working_garment.build_mesh(mesh_name.clone(), mesh_name);
        let n_tris = gmesh.triangles.len();

        let mut tri_joints = Vec::with_capacity(n_tris);
        let mut tri_weights = Vec::with_capacity(n_tris);

        if let Primitive::Cage(ref cage) = working_garment.primitive {
            if working_garment.deforms.is_empty() && cage.tri_verts.len() == n_tris {
                let flipped = working_garment.transform.is_reflected();
                let mut vert_cache: HashMap<usize, ([u16; 4], [f32; 4])> = HashMap::new();
                for (ti, tri) in gmesh.triangles.iter().enumerate() {
                    let raw_tv = cage.tri_verts[ti];
                    let tv = if flipped {
                        [raw_tv[0], raw_tv[2], raw_tv[1]]
                    } else {
                        raw_tv
                    };
                    let mut tj = [[0u16; 4]; 3];
                    let mut tw = [[0.0f32; 4]; 3];
                    for c in 0..3 {
                        let gv = tv[c];
                        let was_pushed = pushed_verts.get(gv).copied().unwrap_or(false);
                        let (j4, w4) = *vert_cache.entry(gv).or_insert_with(|| {
                            // Explicit caller anchors ALWAYS win over automatic push-out sampling!
                            if let Some(amap) = anchors {
                                if let Some(&(bpts, bw)) = amap.get(&gv) {
                                    return self.blend_anchor_weights(bpts, bw);
                                }
                            }
                            if let Some(Some(sw)) = pushed_skin.get(gv) {
                                *sw
                            } else if was_pushed {
                                // Pushed over anatomy without an explicit anchor: bind barycentrically
                                // to the target surface underneath!
                                self.sample_at(tri.v[c])
                            } else if let Some(pmap) = point_map {
                                if let Some(&bp) = pmap.get(&gv) {
                                    self.body_point_skin[bp]
                                } else {
                                    self.sample_at(tri.v[c])
                                }
                            } else {
                                self.sample_at(tri.v[c])
                            }
                        });
                        tj[c] = j4;
                        tw[c] = w4;
                    }
                    tri_joints.push(tj);
                    tri_weights.push(tw);
                }
            } else {
                for tri in &gmesh.triangles {
                    let mut tj = [[0u16; 4]; 3];
                    let mut tw = [[0.0f32; 4]; 3];
                    for c in 0..3 {
                        let (j4, w4) = self.sample_at(tri.v[c]);
                        tj[c] = j4;
                        tw[c] = w4;
                    }
                    tri_joints.push(tj);
                    tri_weights.push(tw);
                }
            }
        } else {
            // Quantized position cache avoids re-querying shared garment vertices.
            let mut pos_cache: HashMap<(i64, i64, i64), ([u16; 4], [f32; 4])> =
                HashMap::with_capacity(n_tris);
            for tri in &gmesh.triangles {
                let mut tj = [[0u16; 4]; 3];
                let mut tw = [[0.0f32; 4]; 3];
                for c in 0..3 {
                    let v = tri.v[c];
                    let key = (
                        (v.x * 1e6).round() as i64,
                        (v.y * 1e6).round() as i64,
                        (v.z * 1e6).round() as i64,
                    );
                    let (j4, w4) = *pos_cache.entry(key).or_insert_with(|| self.sample_at(v));
                    tj[c] = j4;
                    tw[c] = w4;
                }
                tri_joints.push(tj);
                tri_weights.push(tw);
            }
        }

        let cs = Arc::new(CageSkinWeights {
            bone_names: self.bone_names.clone(),
            tri_joints,
            tri_weights,
        });
        let mut out = working_garment;
        out.game.follow_skin = Some(cs);
        out.skin_binding = Some(SkinBinding::Auto {
            bones: deform_names,
            cards: false,
        });
        Ok(out)
    }
}

/// Bind a garment `Part` to `skel` by transferring skin weights from `body`'s surface (either by
/// explicit `_POINT` `point_map` or by closest-point barycentric transfer on the body mesh).
pub fn bind_follow_skin_part(
    body: &Part,
    skel: &Skeleton,
    garment: &Part,
    point_map: Option<&HashMap<usize, usize>>,
) -> Result<Part, String> {
    bind_follow_skin_part_with_options(body, skel, garment, point_map, None, None)
}

/// Bind a garment `Part` to `skel` with optional explicit barycentric triangle `anchors`,
/// optional single-point `point_map`, and bind-time outward skin push-out (`clearance_m`, default
/// garment median clearance >= 1.5 mm) so one garment fits both `anatomy=False` and `anatomy=True`.
pub fn bind_follow_skin_part_with_options(
    body: &Part,
    skel: &Skeleton,
    garment: &Part,
    point_map: Option<&HashMap<usize, usize>>,
    anchors: Option<&HashMap<usize, ([usize; 3], [f64; 3])>>,
    clearance_m: Option<f64>,
) -> Result<Part, String> {
    let xfer = BodyWeightTransfer::from_body(body)?;
    xfer.bind_part(skel, garment, point_map, anchors, clearance_m)
}

/// Bind every `Part` inside a `Group` by transferring skin weights from `body`'s surface.
pub fn bind_follow_skin_group(
    body: &Part,
    skel: &Skeleton,
    group: &Group,
    point_map: Option<&HashMap<usize, usize>>,
) -> Result<Group, String> {
    bind_follow_skin_group_with_options(body, skel, group, point_map, None, None)
}

/// Bind every `Part` inside a `Group` with optional explicit barycentric `anchors` and bind-time
/// outward skin push-out (`clearance_m`).
pub fn bind_follow_skin_group_with_options(
    body: &Part,
    skel: &Skeleton,
    group: &Group,
    point_map: Option<&HashMap<usize, usize>>,
    anchors: Option<&HashMap<usize, ([usize; 3], [f64; 3])>>,
    clearance_m: Option<f64>,
) -> Result<Group, String> {
    let xfer = BodyWeightTransfer::from_body(body)?;
    fn walk(
        xfer: &BodyWeightTransfer,
        skel: &Skeleton,
        g: &Group,
        point_map: Option<&HashMap<usize, usize>>,
        anchors: Option<&HashMap<usize, ([usize; 3], [f64; 3])>>,
        clearance_m: Option<f64>,
    ) -> Result<Group, String> {
        let mut out = g.clone();
        let mut new_children = Vec::with_capacity(g.children.len());
        for child in &g.children {
            match child {
                SceneNode::Part(p) => {
                    new_children.push(SceneNode::Part(xfer.bind_part(
                        skel,
                        p,
                        point_map,
                        anchors,
                        clearance_m,
                    )?));
                }
                SceneNode::Group(sub) => {
                    new_children.push(SceneNode::Group(walk(
                        xfer,
                        skel,
                        sub,
                        point_map,
                        anchors,
                        clearance_m,
                    )?));
                }
                other => new_children.push(other.clone()),
            }
        }
        out.children = new_children;
        Ok(out)
    }
    walk(&xfer, skel, group, point_map, anchors, clearance_m)
}

// ---------------------------------------------------------------------------
// Stage 4d Item 2: Nipples & Areolae (skin-tone colours, age/sex sizing,
// conformal closed-lens surface mesh with style-aware raised vs flat form)
// ---------------------------------------------------------------------------

/// Derive natural skin-tone-adapted `(areola_color, nipple_color)`:
/// slightly darker than skin, with stronger darkening & warm rose shift on lighter skin.
fn derive_nipple_colors(skin: &Color) -> (Color, Color) {
    let r = (skin.r as f64) / 255.0;
    let g = (skin.g as f64) / 255.0;
    let b = (skin.b as f64) / 255.0;
    let lum = (0.2126 * r + 0.7152 * g + 0.0722 * b).clamp(0.0, 1.0);

    let to_col = |rr: f64, gg: f64, bb: f64| -> Color {
        let ru = (rr.clamp(0.015, 1.0) * 255.0).round() as u8;
        let gu = (gg.clamp(0.012, 1.0) * 255.0).round() as u8;
        let bu = (bb.clamp(0.010, 1.0) * 255.0).round() as u8;
        Color::parse(&format!("#{ru:02x}{gu:02x}{bu:02x}")).expect("valid derived hex")
    };

    let dark_a = 0.20 + 0.16 * lum;
    let areola = to_col(
        r * (1.0 - 0.78 * dark_a),
        g * (1.0 - 1.12 * dark_a),
        b * (1.0 - 1.18 * dark_a),
    );
    let dark_n = dark_a + 0.09 + 0.05 * lum;
    let nipple = to_col(
        r * (1.0 - 0.82 * dark_n),
        g * (1.0 - 1.16 * dark_n),
        b * (1.0 - 1.22 * dark_n),
    );
    (areola, nipple)
}

/// Compute nipple/areola sizing, colours, report metadata, and adult garment-clearance domes.
fn compute_nipple_plan(
    params: &PersonParams,
    sv: &[Vec3],
    sf: &[Vec<usize>],
    stature_m: f64,
) -> (
    Option<NippleReport>,
    Option<Arc<NippleMeshSpec>>,
    Vec<(Vec3, Vec3, f64, f64)>,
) {
    // Skip on explicit-hunch reference parity path (`!auto_age`) so 8-person ccgen.build parity stays
    // 0.0000 mm with single-primitive output, and skip on adults with `anatomy=False`.
    if !params.auto_age || !params.anatomy {
        return (None, None, Vec::new());
    }
    if sv.len() <= 821 {
        return (None, None, Vec::new());
    }

    let skin_col = params
        .material
        .as_ref()
        .and_then(|m| m.tint.clone())
        .unwrap_or_else(|| params.color.clone());
    let (def_areola, def_nipple) = derive_nipple_colors(&skin_col);
    let k_h = (stature_m / 1.65).clamp(0.42, 1.30);

    // Adult (`age >= 18`, `anatomy=True`), both sexes; men get smaller default areola & nipple.
    let is_male = params.sex.is_male();
    // Stage 4e: a dial left unset grows with the breast, faster at large sizes (areola 39 mm at
    // bust 0.5, 42 at 1, 51 at 2, 63 at 3); a dial that was given is taken as it stands.
    let u = if is_male {
        0.0
    } else {
        crate::person_bust::BustSpec::for_levers(true, params.auto_age, &params.levers)
            .map_or(0.0, |s| (s.bust - 0.5).clamp(0.0, 2.5))
    };
    let grow = |unset: bool, a: f64, b: f64| if unset { 1.0 + a * u + b * u * u } else { 1.0 };
    let g_areola = grow(params.nipple_auto[0], 0.16, 0.035);
    let g_nipple = grow(params.nipple_auto[1], 0.10, 0.02);
    let g_proj = grow(params.nipple_auto[2], 0.08, 0.0);
    // The nipple rides down the lower pole as the breast grows heavy: 4 mm at bust 2, 10 mm at 3.
    let site_drop = 0.010 * ((u - 0.5) / 2.0).clamp(0.0, 1.0).powf(1.3) * k_h;
    let (a_d0, a_d1, n_d0, n_d1, p_0, p_1) = if is_male {
        // Male diameters (mm -> m): areola 14..30 mm (0.5 -> 22 mm), nipple 4.5..9.5 mm (0.5 -> 7.0 mm),
        // projection 0.8..4.8 mm (0.5 -> 2.8 mm).
        (0.014, 0.030, 0.0045, 0.0095, 0.0008, 0.0048)
    } else {
        // Female diameters: areola 22..56 mm (0.5 -> 39 mm), nipple 6.5..15.5 mm (0.5 -> 11.0 mm),
        // projection 1.5..8.5 mm (0.5 -> 5.0 mm).
        (0.022, 0.056, 0.0065, 0.0155, 0.0015, 0.0085)
    };
    let areola_diam = ((a_d0 + (a_d1 - a_d0) * params.areola_size) * k_h * g_areola).max(0.008);
    let nipple_diam = if let Some(ratio) = params.nipple_ratio {
        // `nipple_ratio` sets nipple diameter directly as a proportion of areola diameter;
        // `nipple_size` (default 0.5 -> 1.0x) still scales gently on top when both are set.
        let size_mult = (0.5 + params.nipple_size).clamp(0.35, 3.0);
        (areola_diam * ratio * size_mult).clamp(0.0025, areola_diam * 0.90)
    } else {
        ((n_d0 + (n_d1 - n_d0) * params.nipple_size) * k_h * g_nipple).clamp(0.0025, areola_diam * 0.88)
    };
    let nipple_proj = ((p_0 + (p_1 - p_0) * params.nipple_projection) * k_h * g_proj).max(0.0004);

    let areola_col = params.areola_color.clone().unwrap_or(def_areola);
    let nipple_col = params.nipple_color.clone().unwrap_or(def_nipple);

    let report = NippleReport {
        areola_size: round4(params.areola_size),
        nipple_size: round4(params.nipple_size),
        nipple_projection: round4(params.nipple_projection),
        nipple_ratio: params.nipple_ratio.map(round4),
        areola_diameter_mm: round4(areola_diam * 1000.0),
        nipple_diameter_mm: round4(nipple_diam * 1000.0),
        nipple_projection_mm: round4(nipple_proj * 1000.0),
        site_drop_mm: round4(site_drop * 1000.0),
        areola_color: areola_col.hex.clone(),
        nipple_color: nipple_col.hex.clone(),
    };
    let spec = Arc::new(NippleMeshSpec {
        areola_radius_m: 0.5 * areola_diam,
        nipple_radius_m: 0.5 * nipple_diam,
        nipple_projection_m: nipple_proj,
        areola_color: areola_col,
        nipple_color: nipple_col,
        skin_color: skin_col,
        site_drop_m: site_drop,
    });

    // Compute smooth surface normals at canonical nipple vertices [17, 19] (L) & [818, 820] (R)
    // to record adult raised nipple domes for `follow_skin` garment clearance.
    let mut vn = vec![Vec3::ZERO; sv.len()];
    for f in sf {
        if f.len() < 3 {
            continue;
        }
        let a = sv[f[0]];
        let b = sv[f[1]];
        let c = sv[f[2]];
        let fn_v = b.sub(a).cross(c.sub(a));
        for &vi in f {
            vn[vi] = vn[vi].add(fn_v);
        }
    }
    let site_of = |i0: usize, i1: usize| -> (Vec3, Vec3) {
        let c = sv[i0].add(sv[i1]).scale(0.5);
        let n_raw = vn[i0].add(vn[i1]);
        let l = n_raw.length();
        let n = if l > 1e-12 {
            n_raw.scale(1.0 / l)
        } else {
            Vec3::new(0.0, 0.0, 1.0)
        };
        (c, n)
    };
    // Stage 4e: the dome sits where the nipple does, `site_drop` down the skin from the apex.
    let dropped = |(c, n): (Vec3, Vec3)| -> (Vec3, Vec3) {
        if site_drop <= 1e-6 {
            return (c, n);
        }
        let down = Vec3::new(0.0, -1.0, 0.0);
        let along = down.sub(n.scale(down.dot(n)));
        let al = along.length();
        if al < 1e-6 {
            return (c, n);
        }
        let q = c.add(along.scale(site_drop / al));
        let mut best = (f64::INFINITY, 0usize);
        for (i, p) in sv.iter().enumerate() {
            let d2 = p.sub(q).length_sq();
            if d2 < best.0 && vn[i].dot(n) > 0.0 {
                best = (d2, i);
            }
        }
        let j = best.1;
        let l = vn[j].length();
        if !best.0.is_finite() || l < 1e-12 {
            return (q, n);
        }
        let nj = vn[j].scale(1.0 / l);
        (q.sub(nj.scale(q.sub(sv[j]).dot(nj))), nj)
    };
    let (cl, nl) = dropped(site_of(17, 19));
    let (cr, nr) = dropped(site_of(818, 820));
    let domes = vec![
        (cl, nl, spec.nipple_radius_m, spec.nipple_projection_m),
        (cr, nr, spec.nipple_radius_m, spec.nipple_projection_m),
    ];
    (Some(report), Some(spec), domes)
}

/// Append conformal circular nipple & areola `PartMesh`es for every person body mesh in the scene
/// once the target `StyleKind` is known (`realistic`/`painted`/`neutral` get raised 3D adult form;
/// `toon`/`flat` get flat colour shape with zero outline; `< 18` gets fixed flat simple mark).
pub fn append_person_nipple_meshes(
    meshes: &mut Vec<PartMesh>,
    root_nodes: &mut Vec<MeshNode>,
    style: StyleKind,
) {
    let raised_style = matches!(
        style,
        StyleKind::Realistic | StyleKind::Painted | StyleKind::Neutral
    );
    let mut additions: Vec<(String, PartMesh)> = Vec::new();
    for body_pm in meshes.iter() {
        let Some(ref spec) = body_pm.person_nipple_spec else {
            continue;
        };
        let soft_edge = matches!(style, StyleKind::Realistic);
        if let Some(nip_pm) = build_person_nipple_part_mesh(body_pm, spec, raised_style, soft_edge) {
            additions.push((nip_pm.name.clone(), nip_pm));
        }
    }
    for (name, pm) in additions {
        let mesh_index = meshes.len();
        meshes.push(pm);
        root_nodes.push(MeshNode::Part {
            name,
            mesh_index,
            joint: None,
        });
    }
}

fn build_person_nipple_part_mesh(
    body_pm: &PartMesh,
    spec: &NippleMeshSpec,
    raised_style: bool,
    soft_edge: bool,
) -> Option<PartMesh> {
    if body_pm.triangles.is_empty() || body_pm.tri_point_ids.len() != body_pm.triangles.len() {
        return None;
    }

    // Locate canonical world-space positions & smooth normals of cage nipple vertices
    // [17, 19] (left) and [818, 820] (right) directly from `body_pm.tri_point_ids`.
    const SITE_IDS: [[u32; 2]; 2] = [[17, 19], [818, 820]];
    let mut site_pos = [[Vec3::ZERO; 2]; 2];
    let mut site_nrm = [[Vec3::ZERO; 2]; 2];
    let mut site_cnt = [[0usize; 2]; 2];
    for (ti, tpids) in body_pm.tri_point_ids.iter().enumerate() {
        let tri = &body_pm.triangles[ti];
        for c in 0..3 {
            let pid = tpids[c];
            for si in 0..2 {
                for ki in 0..2 {
                    if pid == SITE_IDS[si][ki] {
                        site_pos[si][ki] = site_pos[si][ki].add(tri.v[c]);
                        site_nrm[si][ki] = site_nrm[si][ki].add(tri.v_normals[c]);
                        site_cnt[si][ki] += 1;
                    }
                }
            }
        }
    }
    let mut sites: [(Vec3, Vec3); 2] = [(Vec3::ZERO, Vec3::new(0.0, 0.0, 1.0)); 2];
    for si in 0..2 {
        if site_cnt[si][0] == 0 || site_cnt[si][1] == 0 {
            return None;
        }
        let p0 = site_pos[si][0].scale(1.0 / (site_cnt[si][0] as f64));
        let p1 = site_pos[si][1].scale(1.0 / (site_cnt[si][1] as f64));
        let n_sum = site_nrm[si][0].add(site_nrm[si][1]);
        let nl = n_sum.length();
        let n = if nl > 1e-12 {
            n_sum.scale(1.0 / nl)
        } else {
            Vec3::new(0.0, 0.0, 1.0)
        };
        sites[si] = (p0.add(p1).scale(0.5), n);
    }

    let raised = raised_style && spec.nipple_projection_m > 1e-4;
    let r_a = spec.areola_radius_m.max(0.002);
    let r_n = spec.nipple_radius_m.clamp(0.001, r_a * 0.88);
    let proj = if raised { spec.nipple_projection_m } else { 0.0 };
    // Stage 4e: in realistic the areola has no drawn outline. Its colour fades into the skin's
    // over the outer rings (a colour per corner that multiplies the areola material's own).
    let soft = soft_edge && raised;
    let fade_lin: [f32; 3] = {
        let a = spec.areola_color.to_linear_rgb();
        let k = spec.skin_color.to_linear_rgb();
        [k[0] / a[0].max(1e-4), k[1] / a[1].max(1e-4), k[2] / a[2].max(1e-4)]
    };

    // A segment every 4.5 mm round the rim or so: a wide areola on a full breast needs more than
    // a small one, or the skin shows through between its points.
    let r_rim = if soft { 1.10 * r_a } else { r_a };
    let n_seg: usize = (((std::f64::consts::TAU * r_rim / 0.0045).ceil() as usize + 3) / 4 * 4).clamp(24, 48);
    let mut out_tris: Vec<Triangle> = Vec::new();
    let mut out_tri_mats: Vec<Option<usize>> = Vec::new();
    let mut out_tri_joints: Vec<[[u16; 4]; 3]> = Vec::new();
    let mut out_tri_weights: Vec<[[f32; 4]; 3]> = Vec::new();
    let n_morphs = body_pm.morph_targets.len();
    let mut out_morph_pos: Vec<Vec<[Vec3; 3]>> = (0..n_morphs).map(|_| Vec::new()).collect();
    let mut out_morph_nrm: Vec<Vec<[Vec3; 3]>> = (0..n_morphs).map(|_| Vec::new()).collect();

    let body_skin = body_pm.skin_data.as_ref();

    for &(center, norm) in &sites {
        // Local orthonormal frame `(tan_u, tan_v, norm)` around nipple apex.
        let up_ref = if norm.y.abs() < 0.92 {
            Vec3::new(0.0, 1.0, 0.0)
        } else {
            Vec3::new(1.0, 0.0, 0.0)
        };
        let tan_u = up_ref.cross(norm).normalize();
        let tan_v = norm.cross(tan_u).normalize();

        // Gather nearby chest triangles of `body_pm` whose normal agrees with the chest wall.
        let search_r2 = (r_a * 2.6 + 0.025).powi(2);
        let local_tris: Vec<usize> = body_pm
            .triangles
            .iter()
            .enumerate()
            .filter_map(|(ti, t)| {
                let tc = t.v[0].add(t.v[1]).add(t.v[2]).scale(1.0 / 3.0);
                if tc.sub(center).length_sq() <= search_r2 && t.normal.dot(norm) > 0.15 {
                    Some(ti)
                } else {
                    None
                }
            })
            .collect();
        if local_tris.is_empty() {
            return None;
        }

        // Project a 2D polar offset `(u, v)` in the tangent plane cleanly onto the curved chest
        // surface, returning `(surf_pt, surf_norm, joints, weights, morph_pos_deltas)`.
        let project_uv = |u: f64, v: f64| -> (Vec3, Vec3, [u16; 4], [f32; 4], Vec<Vec3>) {
            let query = center.add(tan_u.scale(u)).add(tan_v.scale(v - spec.site_drop_m));
            let mut best_d2 = f64::INFINITY;
            let mut best_ti = local_tris[0];
            let mut best_q = query;
            let mut best_bary = [1.0, 0.0, 0.0];
            for &ti in &local_tris {
                let tv = body_pm.triangles[ti].v;
                let (q, bary) = closest_point_on_tri(query, tv[0], tv[1], tv[2]);
                let d2 = q.sub(query).length_sq();
                if d2 < best_d2 {
                    best_d2 = d2;
                    best_ti = ti;
                    best_q = q;
                    best_bary = bary;
                }
            }
            let tri = &body_pm.triangles[best_ti];
            let vn_raw = tri.v_normals[0]
                .scale(best_bary[0])
                .add(tri.v_normals[1].scale(best_bary[1]))
                .add(tri.v_normals[2].scale(best_bary[2]));
            let vnl = vn_raw.length();
            let sn = if vnl > 1e-12 {
                vn_raw.scale(1.0 / vnl)
            } else {
                norm
            };
            let (js, ws) = if let Some(sd) = body_skin {
                let mut acc: Vec<(usize, f64)> = Vec::with_capacity(8);
                for c in 0..3 {
                    let bw = best_bary[c];
                    if bw <= 1e-9 {
                        continue;
                    }
                    let tj = sd.tri_joints[best_ti][c];
                    let tw = sd.tri_weights[best_ti][c];
                    for s in 0..4 {
                        let w = (tw[s] as f64) * bw;
                        if w <= 1e-9 {
                            continue;
                        }
                        let b = tj[s] as usize;
                        if let Some(e) = acc.iter_mut().find(|(eb, _)| *eb == b) {
                            e.1 += w;
                        } else {
                            acc.push((b, w));
                        }
                    }
                }
                prune_weights(&mut acc);
                pack4(&acc)
            } else {
                ([0u16; 4], [1.0f32, 0.0, 0.0, 0.0])
            };
            let mut mds = Vec::with_capacity(n_morphs);
            for mt in &body_pm.morph_targets {
                let d3 = mt.tri_pos_deltas[best_ti];
                mds.push(
                    d3[0]
                        .scale(best_bary[0])
                        .add(d3[1].scale(best_bary[1]))
                        .add(d3[2].scale(best_bary[2])),
                );
            }
            (best_q, sn, js, ws, mds)
        };

        // Concentric ring profile `(radius_m, lift_along_normal_m, use_nipple_mat_inside)`:
        // Ring 0 is the rim. Every ring that lies on the skin rides the same small height over
        // it (about half a millimetre, which clears any chord dip over a tightly curved apex).
        // Stage 4e: the patch is the front skin only, floating at that one height out to its
        // rim. (It used to be a closed lens, with a side wall and a back inside the body. Those
        // hidden faces baked black, in texture charts of their own beside the front's, and at
        // the size an areola is drawn they bled a dark line round every areola and chest mark;
        // a rim tucked under the skin drew a line of its own on the side away from the light.)
        let ring_specs: Vec<(f64, f64, usize)> = if soft {
            let areola_mound = (0.00045 * (proj / 0.0045).clamp(0.4, 1.4)).min(0.0010);
            // A wide areola's chords dip further under a coarse, tightly curved skin: it rides
            // higher, by up to a third of a millimetre at 60 mm across.
            let wide = 0.00035 * ((r_a - 0.019) / 0.012).clamp(0.0, 1.0);
            vec![
                (1.10 * r_a, 0.00044 + wide, 0),
                (0.97 * r_a, 0.00044 + wide, 0),
                (0.84 * r_a + 0.16 * r_n, 0.00048 + wide + 0.20 * areola_mound, 0),
                (0.60 * r_a + 0.40 * r_n, 0.00050 + wide + 0.45 * areola_mound, 0),
                (0.38 * r_a + 0.62 * r_n, 0.00052 + 0.5 * wide + 0.68 * areola_mound, 0),
                (r_n, 0.00056 + areola_mound, 1),
                (0.88 * r_n, 0.00060 + areola_mound + 0.42 * proj, 1),
                (0.65 * r_n, 0.00060 + areola_mound + 0.84 * proj, 1),
                (0.32 * r_n, 0.00060 + areola_mound + 0.98 * proj, 1),
            ]
        } else if raised {
            // Smooth, organically domed adult areola + raised rounded nipple (painted/neutral).
            let areola_mound = (0.00045 * (proj / 0.0045).clamp(0.4, 1.4)).min(0.0010);
            vec![
                (r_a, 0.00044, 0),
                (0.72 * r_a + 0.28 * r_n, 0.00048 + 0.30 * areola_mound, 0),
                (0.38 * r_a + 0.62 * r_n, 0.00052 + 0.68 * areola_mound, 0),
                (r_n, 0.00056 + areola_mound, 1),
                (0.88 * r_n, 0.00060 + areola_mound + 0.42 * proj, 1),
                (0.65 * r_n, 0.00060 + areola_mound + 0.84 * proj, 1),
                (0.32 * r_n, 0.00060 + areola_mound + 0.98 * proj, 1),
            ]
        } else {
            // Flat colour shape (toon/flat): crisp areola ring + inner nipple circle, zero raised bump.
            vec![
                (r_a, 0.00044, 0),
                (0.70 * r_a + 0.30 * r_n, 0.00048, 0),
                (0.35 * r_a + 0.65 * r_n, 0.00052, 0),
                (r_n, 0.00056, 1),
                (0.50 * r_n, 0.00058, 1),
            ]
        };
        let apex_lift = if raised {
            let areola_mound = (0.00045 * (proj / 0.0045).clamp(0.4, 1.4)).min(0.0010);
            0.00060 + areola_mound + proj
        } else {
            0.00060
        };
        let apex_mat = 1;

        // Build vertex pool for this nipple site:
        // [0..ring_specs.len()*n_seg] = rings, [front_apex].
        let n_rings = ring_specs.len();
        let n_v = n_rings * n_seg + 1;
        let front_apex_vi = n_rings * n_seg;
        let mut verts = vec![Vec3::ZERO; n_v];
        // UVs are in metres, as the atlas reads them (they were the unit square: each areola
        // took the texels of a 0.9 m disc and left the body's skin coarse). Three times the
        // skin's density keeps the edge and the nipple sharp close up.
        const PATCH_TEXELS: f64 = 3.0;
        let mut v_uv = vec![[0.5_f64, 0.5_f64]; n_v];
        let mut v_joints = vec![[0u16; 4]; n_v];
        let mut v_weights = vec![[1.0f32, 0.0, 0.0, 0.0]; n_v];
        let mut v_morphs: Vec<Vec<Vec3>> = vec![Vec::new(); n_v];
        let mut v_skin_n = vec![Vec3::ZERO; n_v];
        // Share of the areola's own colour at each point (0 at the soft edge: the skin's colour).
        let mut v_tone = vec![1.0_f32; n_v];
        // The rings past the nipple's base stand on its dome.
        let n_dome_from = ring_specs.iter().position(|r| r.2 == 1).map_or(usize::MAX, |i| i + 1);

        // Anchor the nipple dome center once so raised nipple rings lift straight along apex `norm`
        // (smooth symmetric dome) while areola rings conform tightly to the curved breast surface.
        let (c_surf, c_nrm, c_js, c_ws, c_mds) = project_uv(0.0, 0.0);
        // The dome stands on the skin where the nipple is, square to it.
        let dome_u = up_ref.cross(c_nrm).normalize();
        let dome_v = c_nrm.cross(dome_u).normalize();
        for (ri, &(rad, lift, _)) in ring_specs.iter().enumerate() {
            let on_dome = raised && ri >= n_dome_from;
            let tone = if soft { [0.0, 0.35, 0.8, 1.0][ri.min(3)] } else { 1.0 };
            for si in 0..n_seg {
                let ang = 2.0 * std::f64::consts::PI * (si as f64) / (n_seg as f64);
                let (sa, ca) = ang.sin_cos();
                let u = rad * ca;
                let v = rad * sa;
                let vi = ri * n_seg + si;
                let (q, sn, js, ws, mds) = if on_dome {
                    let base = c_surf.add(dome_u.scale(u)).add(dome_v.scale(v));
                    (base, c_nrm, c_js, c_ws, c_mds.clone())
                } else {
                    project_uv(u, v)
                };
                verts[vi] = q.add(sn.scale(lift));
                v_skin_n[vi] = sn;
                v_tone[vi] = tone;
                v_uv[vi] = [0.5 + PATCH_TEXELS * u, 0.5 + PATCH_TEXELS * v];
                v_joints[vi] = js;
                v_weights[vi] = ws;
                v_morphs[vi] = mds;
            }
        }
        verts[front_apex_vi] = c_surf.add(c_nrm.scale(apex_lift));
        v_skin_n[front_apex_vi] = c_nrm;
        v_uv[front_apex_vi] = [0.5, 0.5];
        v_joints[front_apex_vi] = c_js;
        v_weights[front_apex_vi] = c_ws;
        v_morphs[front_apex_vi] = c_mds;

        // Assemble indexed triangles: `(a, b, c, mat_idx)`.
        let mut local_faces: Vec<(usize, usize, usize, usize)> = Vec::new();
        // Consecutive ring strips (`ri -> ri + 1`).
        for ri in 0..(n_rings - 1) {
            let mat_i = ring_specs[ri].2;
            for si in 0..n_seg {
                let s1 = (si + 1) % n_seg;
                let a = ri * n_seg + si;
                let b = ri * n_seg + s1;
                let c = (ri + 1) * n_seg + s1;
                let d = (ri + 1) * n_seg + si;
                local_faces.push((a, b, c, mat_i));
                local_faces.push((a, c, d, mat_i));
            }
        }
        // Front apex cap fan.
        let top_ring = (n_rings - 1) * n_seg;
        for si in 0..n_seg {
            let s1 = (si + 1) % n_seg;
            local_faces.push((top_ring + si, top_ring + s1, front_apex_vi, apex_mat));
        }

        // Smooth area-weighted vertex normals.
        let mut smooth_n = vec![Vec3::ZERO; n_v];
        for &(a, b, c, _) in &local_faces {
            let fn_v = verts[b].sub(verts[a]).cross(verts[c].sub(verts[a]));
            smooth_n[a] = smooth_n[a].add(fn_v);
            smooth_n[b] = smooth_n[b].add(fn_v);
            smooth_n[c] = smooth_n[c].add(fn_v);
        }
        // Stage 4e: where the patch lies flat on the skin it takes the skin's normals: the whole
        // of a flat mark (toon and flat), and the rim of a raised one. Its own rim
        // normals leaned outward and shaded a flat mark as a button.
        let n_skin_rings = if !raised { n_rings } else { 1 };
        for vi in 0..n_v {
            let l = smooth_n[vi].length();
            let lies_flat = !raised || vi < n_skin_rings * n_seg;
            smooth_n[vi] = if lies_flat && v_skin_n[vi].length() > 1e-9 {
                v_skin_n[vi]
            } else if l > 1e-15 {
                smooth_n[vi].scale(1.0 / l)
            } else {
                c_nrm
            };
        }

        for (a, b, c, mat_i) in local_faces {
            let va = verts[a];
            let vb = verts[b];
            let vc = verts[c];
            let cross = vb.sub(va).cross(vc.sub(va));
            let cl = cross.length();
            if cl <= 1e-15 {
                continue;
            }
            let f_norm = cross.scale(1.0 / cl);
            let v_normals = [smooth_n[a], smooth_n[b], smooth_n[c]];
            out_tris.push(Triangle {
                v: [va, vb, vc],
                normal: f_norm,
                v_normals,
                color_idx: mat_i,
                vertex_colors: (soft && mat_i == 0).then(|| {
                    let col = |vi: usize| -> [f32; 3] {
                        let t = v_tone[vi];
                        [0, 1, 2].map(|ch| fade_lin[ch] + (1.0 - fade_lin[ch]) * t)
                    };
                    [col(a), col(b), col(c)]
                }),
                uv: [v_uv[a], v_uv[b], v_uv[c]],
                texture_idx: None,
                chip_role: crate::scene::ChipRole::None,
            });
            out_tri_mats.push(Some(mat_i));
            out_tri_joints.push([v_joints[a], v_joints[b], v_joints[c]]);
            out_tri_weights.push([v_weights[a], v_weights[b], v_weights[c]]);
            for mi in 0..n_morphs {
                out_morph_pos[mi].push([v_morphs[a][mi], v_morphs[b][mi], v_morphs[c][mi]]);
                out_morph_nrm[mi].push([Vec3::ZERO; 3]);
            }
        }
    }

    if out_tris.is_empty() {
        return None;
    }

    let pts: Vec<Vec3> = out_tris.iter().flat_map(|t| t.v).collect();
    let bounds = Aabb::from_points(&pts);
    let areola_mat = MaterialSpec::new(
        BaseMaterial::Skin,
        Some(spec.areola_color.clone()),
        None,
        None,
        0.0,
        0.0,
        1.0,
        0,
    )
    .expect("valid areola skin material");
    let (colors, materials) = {
        let nipple_mat = MaterialSpec::new(
            BaseMaterial::Skin,
            Some(spec.nipple_color.clone()),
            None,
            None,
            0.0,
            0.0,
            1.0,
            0,
        )
        .expect("valid nipple skin material");
        (
            vec![spec.areola_color.clone(), spec.nipple_color.clone()],
            vec![areola_mat, nipple_mat],
        )
    };
    let skin_data = body_skin.map(|sd| PartSkinData {
        skeleton_index: sd.skeleton_index,
        binding: sd.binding.clone(),
        tri_joints: out_tri_joints,
        tri_weights: out_tri_weights,
    });
    let morph_targets: Vec<ResolvedMorphTarget> = body_pm
        .morph_targets
        .iter()
        .enumerate()
        .map(|(mi, mt)| ResolvedMorphTarget {
            name: mt.name.clone(),
            tri_pos_deltas: Arc::new(out_morph_pos[mi].clone()),
            tri_norm_deltas: Arc::new(out_morph_nrm[mi].clone()),
            max_displacement_m: mt.max_displacement_m,
        })
        .collect();

    let name = format!("{}_nipples", body_pm.name);
    let path = format!("{}_nipples", body_pm.path);
    Some(PartMesh {
        name,
        path,
        colors: colors.clone(),
        palette_colors: colors,
        textures: Vec::new(),
        materials,
        tri_material: out_tri_mats,
        copy_signature: 0,
        from_copy_op: false,
        is_mirrored_copy: false,
        texels: crate::texels::TexelOpts::default(),
        bounds,
        triangles: out_tris,
        is_smooth: true,
        crease_deg: 60.0,
        pinch_points: Vec::new(),
        curved_info: Vec::new(),
        skin_data,
        detail_tag: DetailTag::Main,
        outline: OutlineOverride::Off,
        glow: None,
        needs_general_unwrap: false,
        is_displaced: false,
        split_volume_ratio: None,
        bake_source: None,
        tri_cover_blend: Vec::new(),
        cover_shell_meta: None,
        decals: Vec::new(),
        soft_covers: Vec::new(),
        stains: Vec::new(),
        soft_meta: None,
        gradient_spec: None,
        part_kind: PartKind::Cage,
        part_transform: body_pm.part_transform,
        source_id: 0,
        library_tag: 0,
        collision_override: None,
        morph_targets,
        merged_covers: None,
        tri_point_ids: Vec::new(),
        tri_body_point_ids: Vec::new(),
        head_tri_mask: Vec::new(),
        person_nipple_spec: None,
        person_face_spec: None,
        joint_offsets: BTreeMap::new(),
    })
}
