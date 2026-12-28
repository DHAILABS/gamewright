//! Slice 63: Apparel fit report and garment layering (`p.fit`, `over=`, `garment_pokes_through`).
//!
//! Kept in its own module so slice 61's ongoing `person.rs` / `person_rules.rs` work merges
//! cleanly. Provides:
//! - Deterministic, fast pose-by-pose garment fit measurement at rest and across every clip:
//!   - `points_inside` (count & share) against the body and against each `over=` layer beneath
//!   - deepest penetration (mm) with exact `regions=` region name, clip, frame, and world point
//!   - per-region clearance distribution (min, median, p95 in mm)
//!   - the groin rule (`anatomy=True`): garment points inside the smooth genital envelope and
//!     genital vertices outside a groin-covering garment (must stay 0 in every frame)
//!   - optional `skin_between_points` check (`edge_midpoints_and_centroids`)
//! - Layering (`bind_apparel_part` / `bind_apparel_group` with `over=`): pushes outer garment
//!   vertices outside the inner garment(s) and body at bind time, transfers deformation weights
//!   from the inner layer(s) (falling back to the body where uncovered), and handles both
//!   `Primitive::Cage` and meshwright's own primitives (`cloth`, `loft`, `sweep`, `tube`, etc.).
//! - Asset check integration (`apply_apparel_fit_checks`, `join_clusters_by_apparel_layers`):
//!   populates `report["apparel"]`, reports timing via `check.apparel_fit_ms` (forwarded into
//!   `report["timings_ms"]["apparel_fit"]` so `report["apparel"]` is byte-deterministic), and
//!   emits `garment_pokes_through` when any point penetrates beyond the 0.5 mm contact tolerance.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::anim::{
    compute_skeleton_world_poses_moved, evaluate_clip_moves, evaluate_clip_pose, Clip,
};
use crate::checks::{CheckOutput, ClusterInfo, ReportIssue};
use crate::math::{Aabb, RigidTransform, Vec3};
use crate::person::{
    bind_follow_skin_part_with_options, move_part_points, CageSkinWeights, PersonDetail,
    PersonReport, PersonSex,
};
use crate::person_data::{anatomy_data, body_data};
use crate::rig::{SkinBinding, SkinMatrix, Skeleton};
use crate::scene::{Asset, Group, Part, PartMesh, Primitive, SceneMesh, SceneNode, Triangle};

/// Contact within 0.5 mm is not a fault (brief §1).
pub const CONTACT_TOLERANCE_M: f64 = 0.0005;

const VEC3_Y: Vec3 = Vec3 {
    x: 0.0,
    y: 1.0,
    z: 0.0,
};

/// Sampling policy description recorded in every fit report.
pub const SAMPLING_POLICY: &str = "keyframes + 12 Hz (deduplicated identical poses)";

/// Three fixed non-axis-aligned unit ray directions for robust 3-ray parity inside/outside tests.
const PARITY_DIRS: [Vec3; 3] = [
    Vec3 {
        x: 0.9130315219853121,
        y: 0.2711906964875867,
        z: 0.3046786209115855,
    },
    Vec3 {
        x: -0.3112627351748802,
        y: 0.8920599562027848,
        z: 0.3276347727481124,
    },
    Vec3 {
        x: 0.2641098477488097,
        y: -0.3512904416210945,
        z: 0.8982432933202863,
    },
];

// =========================================================================
// Public metadata & serializable report structs
// =========================================================================

/// Slice 63 round 2 (item 7) & round 4 (item 16): seat declaration tying a rigid attachment to
/// a supporting surface (optionally storing the seat `Part`s so standalone `p.fit` probes both sides).
#[derive(Debug, Clone)]
pub struct AttachmentSeatSpec {
    pub seat_part: String,
    pub seat_parts: Vec<Part>,
    pub anchor_m: Option<[f64; 3]>,
    pub seat_point_m: Option<[f64; 3]>,
}

impl PartialEq for AttachmentSeatSpec {
    fn eq(&self, other: &Self) -> bool {
        self.seat_part == other.seat_part
            && self.anchor_m == other.anchor_m
            && self.seat_point_m == other.seat_point_m
    }
}

/// Slice 63 round 2 (item 6): open-panel coverage specification (body regions or `_BODY_POINT` IDs
/// that must stay on `side` (`"inside"` or `"outside"`) of an open sheet within its boundary).
#[derive(Debug, Clone, PartialEq)]
pub struct PanelCoverSpec {
    pub covers: Vec<String>,
    pub cover_body_points: Vec<u32>,
    pub side: String,
}

/// Slice 63 round 2 (item 4) & round 4 (item 15): options controlling
/// `p.bind(..., follow_skin=True, regions=..., push=..., push_limit=...)`.
#[derive(Debug, Clone)]
pub struct ApparelBindOptions {
    /// Allowed body region names / aliases (empty = all body regions, round 1 default).
    pub regions: Vec<String>,
    /// Whether push-out moves vertices outside skin/layers (false = weights only, 0 vertices moved).
    pub push: bool,
    /// Slice 63 round 4 (item 15): per-panel or per-region push limits in mm
    /// (keys may match outer part name, outer material region name, body region/alias, or `"default"`/`"*"`).
    pub push_limit: BTreeMap<String, f64>,
}

impl Default for ApparelBindOptions {
    fn default() -> Self {
        Self {
            regions: Vec::new(),
            push: true,
            push_limit: BTreeMap::new(),
        }
    }
}

/// Slice 63 round 2 (item 4): where the largest bind-time push-out move occurred.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PushMoveWhere {
    pub region: String,
    pub point_m: [f64; 3],
    /// Slice 63 round 4 (item 15): `"body"`, `"genital_envelope"`, or inner layer name that caused this push.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub against: Option<String>,
    /// Slice 63 round 4 (item 15): face index on the inner layer (or body) that caused this push.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause_face: Option<usize>,
    /// Slice 63 round 4 (item 15): point on the inner layer (or body) that caused this push.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause_point_m: Option<[f64; 3]>,
}

/// Slice 63 round 4 (item 15): one bind-time push-out move clipped by `push_limit=`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PushClipEvent {
    /// Panel or region key whose limit applied (e.g. `"coat_hem"`, `"upperarm_r"`, `"default"`).
    pub panel: String,
    pub limit_mm: f64,
    pub requested_mm: f64,
    pub applied_mm: f64,
    pub outer_vertex: usize,
    pub outer_point_m: [f64; 3],
    /// `"body"`, `"genital_envelope"`, or inner layer name (e.g. `"tunic"`, `"shift"`).
    pub against: String,
    pub cause_region: String,
    /// Triangle face index on the inner layer (or body) that caused the push.
    pub cause_face: usize,
    /// Point on the inner layer (or body) that caused the push.
    pub cause_point_m: [f64; 3],
}

/// Slice 63 round 2 (item 4) & round 4 (item 15): per-part bind-time push-out report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BindPushReport {
    pub part: String,
    pub push_enabled: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub regions: Vec<String>,
    pub total_vertices: usize,
    pub vertices_moved: usize,
    pub max_move_mm: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_move_where: Option<PushMoveWhere>,
    /// Slice 63 round 4 (item 15): configured push limits per panel/region in mm.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub limits_mm: BTreeMap<String, f64>,
    /// Slice 63 round 4 (item 15): count of vertices clipped by `push_limit=`.
    #[serde(default)]
    pub clipped_count: usize,
    /// Slice 63 round 4 (item 15): largest unclipped push requested before `push_limit=` (mm).
    #[serde(default)]
    pub max_unclipped_mm: f64,
    /// Slice 63 round 4 (item 15): every clipped move with outer point and inner/body cause point & face.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clipped: Vec<PushClipEvent>,
}

/// Slice 68 round 2 (item 1): hide-mask policy configured on `p.bind(..., hides=...)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HideMaskSpec {
    /// Default: automatic for rigid and stiff parts, disabled for cloth.
    Auto,
    /// Explicitly enabled (`hides=True`), covering body and covered bound parts.
    All,
    /// Explicitly enabled (`hides=[regions]`), limiting body coverage to the named regions.
    Regions(Vec<String>),
    /// Explicitly disabled (`hides=False`).
    Disabled,
}

/// Metadata attached to `PartGameMeta::apparel_over` when a garment is bound on a person.
#[derive(Debug, Clone)]
pub struct ApparelLayerMeta {
    /// Ordered names of inner garments passed to `over=` (innermost -> outermost).
    pub over_names: Vec<String>,
    /// Bound inner garment `Part`s (used by `p.fit(coat)` without requiring `over=` again).
    pub over_parts: Vec<Part>,
    /// Slice 63 round 2 (item 2): named GLB wearable mesh (from the part or group passed to `p.bind`).
    pub wearable_mesh: Option<String>,
    /// Slice 63 round 2 (item 7): optional attachment anchor/seat declaration on a supporting surface.
    pub attachment: Option<AttachmentSeatSpec>,
    /// Slice 63 round 2 (item 6): optional open-panel coverage declaration (`covers=`, `side=`).
    pub panel_cover: Option<PanelCoverSpec>,
    /// Slice 63 round 2 (item 4): per-part bind-time push-out statistics.
    pub push_report: Option<BindPushReport>,
    /// Slice 68 round 2 (item 1): hide-mask policy (`None` behaves as `HideMaskSpec::Auto`).
    pub hide_spec: Option<HideMaskSpec>,
}

impl PartialEq for ApparelLayerMeta {
    fn eq(&self, other: &Self) -> bool {
        self.over_names == other.over_names
            && self.wearable_mesh == other.wearable_mesh
            && self.attachment == other.attachment
            && self.panel_cover == other.panel_cover
            && self.push_report == other.push_report
            && self.hide_spec == other.hide_spec
    }
}

/// Tag a `Part` with its wearable GLB mesh name (preserving any existing metadata).
pub fn tag_wearable_part(part: &Part, mesh_name: &str) -> Part {
    let mut out = part.clone();
    let (over_names, over_parts, attachment, panel_cover, push_report, hide_spec) =
        match out.game.apparel_over.as_deref() {
            Some(m) => (
                m.over_names.clone(),
                m.over_parts.clone(),
                m.attachment.clone(),
                m.panel_cover.clone(),
                m.push_report.clone(),
                m.hide_spec.clone(),
            ),
            None => (Vec::new(), Vec::new(), None, None, None, None),
        };
    out.game.apparel_over = Some(Arc::new(ApparelLayerMeta {
        over_names,
        over_parts,
        wearable_mesh: Some(mesh_name.to_string()),
        attachment,
        panel_cover,
        push_report,
        hide_spec,
    }));
    out
}

/// Tag every `Part` inside a `Group` (recursively) with the same wearable GLB mesh name.
pub fn tag_wearable_group(group: &Group, mesh_name: &str) -> Group {
    let mut out = group.clone();
    out.children = group
        .children
        .iter()
        .map(|c| match c {
            SceneNode::Part(p) => SceneNode::Part(tag_wearable_part(p, mesh_name)),
            SceneNode::Group(g) => SceneNode::Group(tag_wearable_group(g, mesh_name)),
            other => other.clone(),
        })
        .collect();
    out
}

/// Tag a `Part` with an attachment seat on a supporting surface (preserving existing metadata).
pub fn tag_attachment_part(
    part: &Part,
    seat_part: &str,
    seat_parts: &[Part],
    anchor_m: Option<[f64; 3]>,
    seat_point_m: Option<[f64; 3]>,
) -> Part {
    let mut out = part.clone();
    let (over_names, over_parts, wearable_mesh, panel_cover, push_report, hide_spec) =
        match out.game.apparel_over.as_deref() {
            Some(m) => (
                m.over_names.clone(),
                m.over_parts.clone(),
                m.wearable_mesh.clone(),
                m.panel_cover.clone(),
                m.push_report.clone(),
                m.hide_spec.clone(),
            ),
            None => (Vec::new(), Vec::new(), out.name.clone(), None, None, None),
        };
    out.game.apparel_over = Some(Arc::new(ApparelLayerMeta {
        over_names,
        over_parts,
        wearable_mesh,
        attachment: Some(AttachmentSeatSpec {
            seat_part: seat_part.to_string(),
            seat_parts: seat_parts.to_vec(),
            anchor_m,
            seat_point_m,
        }),
        panel_cover,
        push_report,
        hide_spec,
    }));
    out
}

/// Tag every `Part` inside a `Group` (recursively) with an attachment seat.
pub fn tag_attachment_group(
    group: &Group,
    seat_part: &str,
    seat_parts: &[Part],
    anchor_m: Option<[f64; 3]>,
    seat_point_m: Option<[f64; 3]>,
) -> Group {
    let mut out = group.clone();
    out.children = group
        .children
        .iter()
        .map(|c| match c {
            SceneNode::Part(p) => {
                SceneNode::Part(tag_attachment_part(p, seat_part, seat_parts, anchor_m, seat_point_m))
            }
            SceneNode::Group(g) => {
                SceneNode::Group(tag_attachment_group(g, seat_part, seat_parts, anchor_m, seat_point_m))
            }
            other => other.clone(),
        })
        .collect();
    out
}

/// Tag a `Part` with open-panel coverage rules (`covers=`, `side=`).
pub fn tag_panel_cover_part(
    part: &Part,
    covers: &[String],
    cover_body_points: &[u32],
    side: &str,
) -> Part {
    let mut out = part.clone();
    let (over_names, over_parts, wearable_mesh, attachment, push_report, hide_spec) =
        match out.game.apparel_over.as_deref() {
            Some(m) => (
                m.over_names.clone(),
                m.over_parts.clone(),
                m.wearable_mesh.clone(),
                m.attachment.clone(),
                m.push_report.clone(),
                m.hide_spec.clone(),
            ),
            None => (Vec::new(), Vec::new(), out.name.clone(), None, None, None),
        };
    out.game.apparel_over = Some(Arc::new(ApparelLayerMeta {
        over_names,
        over_parts,
        wearable_mesh,
        attachment,
        panel_cover: Some(PanelCoverSpec {
            covers: covers.to_vec(),
            cover_body_points: cover_body_points.to_vec(),
            side: side.to_string(),
        }),
        push_report,
        hide_spec,
    }));
    out
}

fn set_push_report_part(part: &mut Part, report: BindPushReport) {
    let (over_names, over_parts, wearable_mesh, attachment, panel_cover, hide_spec) =
        match part.game.apparel_over.as_deref() {
            Some(m) => (
                m.over_names.clone(),
                m.over_parts.clone(),
                m.wearable_mesh.clone(),
                m.attachment.clone(),
                m.panel_cover.clone(),
                m.hide_spec.clone(),
            ),
            None => (Vec::new(), Vec::new(), part.name.clone(), None, None, None),
        };
    part.game.apparel_over = Some(Arc::new(ApparelLayerMeta {
        over_names,
        over_parts,
        wearable_mesh,
        attachment,
        panel_cover,
        push_report: Some(report),
        hide_spec,
    }));
}

/// Tag a `Part` with its hide-mask policy (`p.bind(..., hides=...)`), preserving existing metadata.
pub fn tag_hide_mask_part(part: &Part, spec: HideMaskSpec) -> Part {
    let mut out = part.clone();
    let (over_names, over_parts, wearable_mesh, attachment, panel_cover, push_report) =
        match out.game.apparel_over.as_deref() {
            Some(m) => (
                m.over_names.clone(),
                m.over_parts.clone(),
                m.wearable_mesh.clone(),
                m.attachment.clone(),
                m.panel_cover.clone(),
                m.push_report.clone(),
            ),
            None => (Vec::new(), Vec::new(), out.name.clone(), None, None, None),
        };
    out.game.apparel_over = Some(Arc::new(ApparelLayerMeta {
        over_names,
        over_parts,
        wearable_mesh,
        attachment,
        panel_cover,
        push_report,
        hide_spec: Some(spec),
    }));
    out
}

/// Tag every `Part` inside a `Group` (recursively) with its hide-mask policy.
pub fn tag_hide_mask_group(group: &Group, spec: &HideMaskSpec) -> Group {
    let mut out = group.clone();
    out.children = group
        .children
        .iter()
        .map(|c| match c {
            SceneNode::Part(p) => SceneNode::Part(tag_hide_mask_part(p, spec.clone())),
            SceneNode::Group(g) => SceneNode::Group(tag_hide_mask_group(g, spec)),
            other => other.clone(),
        })
        .collect();
    out
}

/// Tag every `Part` inside a `Group` with open-panel coverage rules.
pub fn tag_panel_cover_group(
    group: &Group,
    covers: &[String],
    cover_body_points: &[u32],
    side: &str,
) -> Group {
    let mut out = group.clone();
    out.children = group
        .children
        .iter()
        .map(|c| match c {
            SceneNode::Part(p) => {
                SceneNode::Part(tag_panel_cover_part(p, covers, cover_body_points, side))
            }
            SceneNode::Group(g) => {
                SceneNode::Group(tag_panel_cover_group(g, covers, cover_body_points, side))
            }
            other => other.clone(),
        })
        .collect();
    out
}

/// Slice 63 round 2 (item 5): distortion reported apart from coverage for rigid and stiff parts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartDistortionReport {
    pub part: String,
    /// `"rigid"` (metal/brooches/buckles/wood/stone/glass), `"stiff"` (leather), or `"cloth"`.
    pub kind: String,
    /// True when all vertices of this part follow a single bone rigidly (`follow_skin=False` on one bone).
    pub single_bone: bool,
    /// For rigid parts: largest change in pairwise distance between any two points (mm).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_bend_mm: Option<f64>,
    /// For stiff/cloth parts: largest edge length change as a share of rest length (0.05 = 5%).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_edge_stretch_share: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_edge_stretch_pct: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rest_mm: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub posed_mm: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub point_pair: Option<[usize; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edge: Option<[usize; 2]>,
    pub warns: bool,
}

/// Slice 63 round 4 (item 16): exact triangle + barycentric coordinates on one side of a seat.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SeatSurfaceBinding {
    pub part: String,
    pub triangle: usize,
    pub vertices: [usize; 3],
    pub barycentric: [f64; 3],
    pub rest_point_m: [f64; 3],
}

/// Slice 63 round 4 (item 16): anchor-to-seat separation at one key of one clip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SeatKeySample {
    pub key: usize,
    pub time_s: f64,
    pub separation_mm: f64,
    pub slip_mm: f64,
    pub anchor_point_m: [f64; 3],
    pub seat_point_m: [f64; 3],
}

/// Slice 63 round 4 (item 16): per-clip seat separation time series and peak slip key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipSeatSeries {
    pub keys_checked: usize,
    pub peak_slip_mm: f64,
    pub peak_key: usize,
    pub peak_time_s: f64,
    pub samples: Vec<SeatKeySample>,
}

/// Slice 63 round 2 (item 7) & round 4 (item 16): seat slip report for a rigid attachment bound
/// with a seat on a supporting surface (e.g. pouch/buckle on belt, pin on cloak, knife sheath).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AttachmentSeatReport {
    pub part: String,
    pub seat: String,
    pub max_slip_mm: f64,
    pub rest_distance_mm: f64,
    pub posed_distance_mm: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame: Option<usize>,
    pub anchor_point_m: [f64; 3],
    pub seat_point_m: [f64; 3],
    pub warns: bool,
    /// Slice 63 round 4 (item 16): exact triangle + barycentric coordinates on the attachment side.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attachment_binding: Option<SeatSurfaceBinding>,
    /// Slice 63 round 4 (item 16): exact triangle + barycentric coordinates on the seat side.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seat_binding: Option<SeatSurfaceBinding>,
    /// Slice 63 round 4 (item 16): peak slip key index in `clip.keys`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak_key: Option<usize>,
    /// Slice 63 round 4 (item 16): time in seconds of `peak_key`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak_time_s: Option<f64>,
    /// Slice 63 round 4 (item 16): per-clip separation time series at every key of each clip.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub by_clip: BTreeMap<String, ClipSeatSeries>,
}

/// Slice 63 round 2 (item 6): per-clip open-panel crossing summary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipPanelCoverage {
    pub frames_checked: usize,
    pub crossings_count: usize,
    pub beyond_edge_count: usize,
    pub deepest_mm: f64,
    pub crossing_body_point_ids: Vec<u32>,
    pub crossing_body_point_names: Vec<String>,
    pub crossings: Vec<OutsideBodyPoint>,
}

/// Slice 63 round 2 (item 6): open-panel coverage report (crossings within boundary vs beyond edge).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenPanelCoverageReport {
    pub part: String,
    pub covers: Vec<String>,
    pub side: String,
    pub target_body_points: usize,
    pub crossings_count: usize,
    pub beyond_edge_count: usize,
    pub deepest_mm: f64,
    pub crossing_body_point_ids: Vec<u32>,
    pub crossing_body_point_names: Vec<String>,
    pub crossings: Vec<OutsideBodyPoint>,
    pub by_clip: BTreeMap<String, ClipPanelCoverage>,
}

/// Slice 63 round 3 (item 12): fingerprint schema version.
pub const FIT_FINGERPRINT_VERSION: u32 = 1;

/// Slice 63 round 3 (item 12): cheap deterministic fingerprints allowing export to verify that
/// body, skeleton, garment, inner layers, and individual clips are unchanged before reusing fit data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FitFingerprint {
    pub version: u32,
    pub body: String,
    pub skeleton: String,
    pub garment: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub layers: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub clips: BTreeMap<String, String>,
}

/// Slice 63 round 3 (item 12): summary of cached fit reuse vs refit during export (present only
/// when pre-computed fit reports were passed via `mw.asset(..., fit=...)`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FitCacheSummary {
    pub reused_parts: Vec<String>,
    pub refitted_parts: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub reused_clips: BTreeMap<String, Vec<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub refitted_clips: BTreeMap<String, Vec<String>>,
}

/// Slice 63 round 4 (item 17): lowest sole vertex height above ground (`y = 0`) for one side
/// (bare or dressed, left or right) at a single keyframe or rest pose.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SoleGroundPoint {
    /// Signed height above ground (`y = 0`) in mm (negative = penetration, positive = hover).
    pub height_mm: f64,
    /// Penetration depth below ground in mm (`(-height_mm).max(0.0)`).
    pub penetration_mm: f64,
    /// Hover gap above ground in mm (`height_mm.max(0.0)`).
    pub hover_mm: f64,
    /// Part/mesh name (`"body"` for bare foot, or shoe / sole-trim part name).
    pub part: String,
    /// Vertex index (`_BODY_POINT` for bare foot when available, else welded vertex index).
    pub vertex: usize,
    /// Readable named vertex (e.g. `"foot_l:412"` or `"turnshoe_left:sole_trim:v18"`).
    pub vertex_name: String,
    /// World-space coordinates (m) at this key.
    pub point_m: [f64; 3],
}

/// Slice 63 round 4 (item 17): bare and dressed sole heights (left & right) at one clip key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroundKeyRow {
    pub key: usize,
    pub time_s: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bare_left: Option<SoleGroundPoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bare_right: Option<SoleGroundPoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dressed_left: Option<SoleGroundPoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dressed_right: Option<SoleGroundPoint>,
    /// Signed bare heights `[left_mm, right_mm]`.
    pub bare_left_right_mm: [Option<f64>; 2],
    /// Signed dressed heights `[left_mm, right_mm]`.
    pub dressed_left_right_mm: [Option<f64>; 2],
    /// Extra dip contributed by footwear beyond the bare foot at this key (`max(0, bare - dressed)`).
    pub shoe_dip_contribution_mm: f64,
}

/// Slice 63 round 4 (item 17): compact per-key row for `report["ground_mm_left_right"]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroundLeftRightRow {
    pub key: usize,
    pub time_s: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bare_left_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bare_right_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dressed_left_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dressed_right_mm: Option<f64>,
    /// Effective signed ground height for left foot (dressed if present, else bare).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_mm: Option<f64>,
    /// Effective signed ground height for right foot (dressed if present, else bare).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bare_left_vertex: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bare_right_vertex: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dressed_left_vertex: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dressed_right_vertex: Option<String>,
}

/// Slice 63 round 4 (item 17): per-clip ground summary for bare and dressed soles.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipGroundReport {
    pub keys_checked: usize,
    /// Lowest signed height across bare soles in this clip (negative = penetration, positive = hover).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bare_lowest_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bare_lowest_key: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bare_lowest_side: Option<String>,
    /// Minimum hover gap above ground across bare soles in this clip (`bare_lowest_mm.max(0.0)`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bare_gap_mm: Option<f64>,
    /// Lowest signed height across dressed soles in this clip (negative = penetration, positive = hover).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dressed_lowest_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dressed_lowest_key: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dressed_lowest_side: Option<String>,
    /// Minimum hover gap above ground across dressed soles in this clip (`dressed_lowest_mm.max(0.0)`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dressed_gap_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dressed_left_lowest_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dressed_left_gap_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dressed_right_lowest_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dressed_right_gap_mm: Option<f64>,
    /// Maximum extra dip below the bare foot contributed by the shoe (`bare - dressed`).
    pub max_shoe_dip_contribution_mm: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_shoe_dip_key: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_shoe_dip_side: Option<String>,
    pub by_key: Vec<GroundKeyRow>,
}

/// Slice 63 round 4 (item 17): full ground check for shoes (bare vs dressed soles, L & R,
/// lowest penetration and positive hover gap, named vertices including sole trim).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShoeGroundReport {
    pub dressed_parts_left: Vec<String>,
    pub dressed_parts_right: Vec<String>,
    pub rest: GroundKeyRow,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bare_lowest_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bare_lowest_clip: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bare_lowest_key: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bare_lowest_side: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bare_gap_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dressed_lowest_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dressed_lowest_clip: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dressed_lowest_key: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dressed_lowest_side: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dressed_gap_mm: Option<f64>,
    pub max_shoe_dip_contribution_mm: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_shoe_dip_clip: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_shoe_dip_key: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_shoe_dip_side: Option<String>,
    pub by_clip: BTreeMap<String, ClipGroundReport>,
    pub ground_mm_left_right: BTreeMap<String, Vec<GroundLeftRightRow>>,
}

/// Top-level `report["apparel"]` block on assets with bound wearables.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApparelReport {
    pub fit: Vec<GarmentFitReport>,
    /// Slice 63 round 2 (item 5): per-part distortion (rigid bending & stiff leather stretch).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub distortion: Vec<PartDistortionReport>,
    /// Slice 63 round 2 (item 7): per-attachment seat slip reports.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<AttachmentSeatReport>,
    /// Slice 63 round 2 (item 6): per-panel open-sheet coverage reports.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub coverage: Vec<OpenPanelCoverageReport>,
    /// Slice 63 round 2 (item 4): per-part bind-time push-out statistics.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub push: Vec<BindPushReport>,
    /// Slice 63 round 3 (item 12): cache reuse vs refit summary when `fit=` was passed to `mw.asset`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit_cache: Option<FitCacheSummary>,
    /// Slice 63 round 4 (item 17): bare vs dressed sole ground check (absent when no footwear is worn).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground: Option<ShoeGroundReport>,
    /// Slice 63 round 4 (item 17): per-clip, per-key L/R ground rows (mirrors `report["ground_mm_left_right"]`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ground_mm_left_right: BTreeMap<String, Vec<GroundLeftRightRow>>,
    /// Slice 68 round 2 (item 1): per-part hidden triangle count (body + covered bound parts).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub hidden_triangles: BTreeMap<String, usize>,
}

/// Exact location of a deepest penetration event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeepestWhere {
    pub region: String,
    pub clip: String,
    pub frame: usize,
    pub time_s: f64,
    pub against: String,
    pub point_m: [f64; 3],
    /// Slice 63 round 2: nearest `_BODY_POINT` ID when `against` is `"body"` or `"genital_envelope"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_point_id: Option<u32>,
    /// Slice 63 round 2: readable name (`"<region>:<_BODY_POINT>"`) of the nearest body point.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_point_name: Option<String>,
}

/// Slice 63 round 2: one named `_BODY_POINT` that pokes outside a garment or violates the groin envelope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutsideBodyPoint {
    pub id: u32,
    pub name: String,
    pub region: String,
    pub depth_mm: f64,
    pub clip: String,
    pub frame: usize,
}

/// Slice 63 round 3 (item 11): single-frame peak count of garment points simultaneously inside.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorstSimultaneous {
    pub points_inside: usize,
    pub clip: String,
    pub frame: usize,
    pub time_s: f64,
}

/// Slice 63 round 3 (item 11): per-inner-layer fit counts within a single clip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipLayerFit {
    pub layer: String,
    pub points_inside: usize,
    pub worst_simultaneous: WorstSimultaneous,
    pub deepest_mm: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deepest_where: Option<DeepestWhere>,
}

/// Slice 63 round 2 & round 3 (item 11): per-clip fit breakdown for one garment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipFitReport {
    pub frames_checked: usize,
    pub points_inside: usize,
    /// Slice 63 round 3 (item 11): garment points inside body alone in this clip (union).
    #[serde(default)]
    pub body_points_inside: usize,
    /// Slice 63 round 3 (item 11): worst single-frame simultaneous count (body or any layer) in this clip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worst_simultaneous: Option<WorstSimultaneous>,
    /// Slice 63 round 3 (item 11): worst single-frame simultaneous count against body in this clip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_worst_simultaneous: Option<WorstSimultaneous>,
    /// Slice 63 round 3 (item 11): per-inner-layer counts and worst simultaneous frame in this clip.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub against_layers: Vec<ClipLayerFit>,
    pub deepest_mm: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deepest_where: Option<DeepestWhere>,
    pub outside_body_point_ids: Vec<u32>,
    pub outside_body_point_names: Vec<String>,
    pub outside_body_points: Vec<OutsideBodyPoint>,
    pub groin_violations: Vec<OutsideBodyPoint>,
}

/// Per-region signed clearance summary in millimetres (negative = inside).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegionClearance {
    pub min_mm: f64,
    pub median_mm: f64,
    pub p95_mm: f64,
    pub points: usize,
}

/// Groin-rule assessment (anatomy on: garment points inside the smooth genital envelope &
/// genital vertices poking outside a groin-covering garment).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroinFitReport {
    pub covers_groin: bool,
    pub anatomy: bool,
    pub points_inside: usize,
    pub genital_points_outside: usize,
    pub deepest_mm: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worst_clip: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worst_frame: Option<usize>,
    /// Slice 63 round 2: `_BODY_POINT` IDs involved in groin envelope violations.
    #[serde(default)]
    pub outside_body_point_ids: Vec<u32>,
    /// Slice 63 round 2: readable `<region>:<_BODY_POINT>` names for groin envelope violations.
    #[serde(default)]
    pub outside_body_point_names: Vec<String>,
    /// Slice 63 round 2: per-point groin violation details.
    #[serde(default)]
    pub violations: Vec<OutsideBodyPoint>,
}

/// Fit numbers measured against one target surface (the body or one inner garment layer).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayerFitDetail {
    pub points_inside: usize,
    pub share_inside: f64,
    pub deepest_mm: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deepest_where: Option<DeepestWhere>,
    /// Slice 63 round 3 (item 11): peak single-frame simultaneous count against body with clip and frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worst_simultaneous: Option<WorstSimultaneous>,
    pub clearance_by_region: BTreeMap<String, RegionClearance>,
}

/// Fit numbers measured against a named inner garment layer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayerFitEntry {
    pub layer: String,
    pub points_inside: usize,
    pub share_inside: f64,
    pub deepest_mm: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deepest_where: Option<DeepestWhere>,
    /// Slice 63 round 3 (item 11): peak single-frame simultaneous count against this layer with clip and frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worst_simultaneous: Option<WorstSimultaneous>,
    pub clearance_by_region: BTreeMap<String, RegionClearance>,
}

/// Optional check for skin poking through between coarse garment vertices (triangle chords).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkinBetweenPointsReport {
    pub method: String,
    pub samples_inside: usize,
    pub deepest_mm: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame: Option<usize>,
}

/// Complete fit report for one garment (appears in `report["apparel"]["fit"]` and `p.fit(...)`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GarmentFitReport {
    pub garment: String,
    pub layer_order: Vec<String>,
    pub over: Vec<String>,
    pub total_points: usize,
    pub frames_checked: usize,
    pub sampling: String,
    pub points_inside: usize,
    /// Slice 63 round 3 (item 11): rest pose count on its own (matches `by_clip["rest"]["points_inside"]`).
    #[serde(default)]
    pub rest_points_inside: usize,
    /// Slice 63 round 3 (item 11): peak single-frame simultaneous count (body or any inner layer) with clip and frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worst_simultaneous: Option<WorstSimultaneous>,
    pub share_inside: f64,
    pub deepest_mm: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deepest_where: Option<DeepestWhere>,
    pub groin: GroinFitReport,
    pub clearance_by_region: BTreeMap<String, RegionClearance>,
    pub against_body: LayerFitDetail,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub against_layers: Vec<LayerFitEntry>,
    pub skin_between_points: SkinBetweenPointsReport,
    /// Slice 63 round 2: unique `_BODY_POINT` IDs poking outside this garment across all frames.
    #[serde(default)]
    pub outside_body_point_ids: Vec<u32>,
    /// Slice 63 round 2: canonical `<region>:<_BODY_POINT>` names poking outside across all frames.
    #[serde(default)]
    pub outside_body_point_names: Vec<String>,
    /// Slice 63 round 2: detailed per-point records for outside `_BODY_POINT`s.
    #[serde(default)]
    pub outside_body_points: Vec<OutsideBodyPoint>,
    /// Slice 63 round 2: per-clip breakdown (`"rest"` + each clip name).
    #[serde(default)]
    pub by_clip: BTreeMap<String, ClipFitReport>,
    /// Slice 63 round 2 (item 6): open-panel coverage report when `covers=` is supplied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel_coverage: Option<OpenPanelCoverageReport>,
    /// Slice 63 round 2 (item 4): bind-time push-out statistics for this garment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push: Option<BindPushReport>,
    /// Slice 63 round 4 (item 16): moving seat probe (two triangles + barycentrics + key-by-key separation).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seat: Option<AttachmentSeatReport>,
    /// Slice 63 round 4 (item 17): bare vs dressed sole ground check (populated for footwear/sole parts).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground: Option<ShoeGroundReport>,
    /// Slice 63 round 4 (item 17): per-clip, per-key L/R ground rows (populated for footwear/sole parts).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ground_mm_left_right: BTreeMap<String, Vec<GroundLeftRightRow>>,
    /// Slice 63 round 3 (item 12): cheap fingerprints of body, skeleton, garment, layers, and clips.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<FitFingerprint>,
    /// Slice 68 item 2: per-morph-key fit at weight 1 (points inside & deepest point with region).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub by_key: BTreeMap<String, crate::apparel_keys::KeyFitReport>,
    /// Slice 68 round 2 (item 1): triangles hidden by this part across body and other bound parts.
    #[serde(default)]
    pub hidden_triangles: usize,
}

// =========================================================================
// Cheap deterministic FNV-1a fingerprinting for fit report reuse (Item 12)
// =========================================================================

struct Fnv64(u64);

impl Fnv64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;

    #[inline]
    fn new() -> Self {
        Self(Self::OFFSET)
    }

    #[inline]
    fn write_bytes(&mut self, bytes: &[u8]) {
        let mut h = self.0;
        for &b in bytes {
            h ^= b as u64;
            h = h.wrapping_mul(Self::PRIME);
        }
        self.0 = h;
    }

    #[inline]
    fn write_u64(&mut self, v: u64) {
        self.write_bytes(&v.to_le_bytes());
    }

    #[inline]
    fn write_i64(&mut self, v: i64) {
        self.write_bytes(&v.to_le_bytes());
    }

    #[inline]
    fn write_u32(&mut self, v: u32) {
        self.write_bytes(&v.to_le_bytes());
    }

    #[inline]
    fn write_str(&mut self, s: &str) {
        self.write_u64(s.len() as u64);
        self.write_bytes(s.as_bytes());
    }

    #[inline]
    fn write_q6(&mut self, v: f64) {
        self.write_i64((v * 1e6).round() as i64);
    }

    #[inline]
    fn write_vec3(&mut self, v: Vec3) {
        self.write_q6(v.x);
        self.write_q6(v.y);
        self.write_q6(v.z);
    }

    #[inline]
    fn finish_hex(self) -> String {
        format!("{:016x}", self.0)
    }
}

fn fingerprint_part_mesh(pm: &PartMesh, person_report: Option<&PersonReport>) -> String {
    let mut h = Fnv64::new();
    h.write_u64(pm.triangles.len() as u64);
    for tri in &pm.triangles {
        h.write_vec3(tri.v[0]);
        h.write_vec3(tri.v[1]);
        h.write_vec3(tri.v[2]);
    }
    h.write_u64(pm.tri_body_point_ids.len() as u64);
    for bp in &pm.tri_body_point_ids {
        h.write_u32(bp[0]);
        h.write_u32(bp[1]);
        h.write_u32(bp[2]);
    }
    if let Some(ref sd) = pm.skin_data {
        h.write_u64(1);
        h.write_u64(sd.tri_joints.len() as u64);
        for tj in &sd.tri_joints {
            for c in 0..3 {
                for s in 0..4 {
                    h.write_u32(tj[c][s] as u32);
                }
            }
        }
        h.write_u64(sd.tri_weights.len() as u64);
        for tw in &sd.tri_weights {
            for c in 0..3 {
                for s in 0..4 {
                    h.write_i64(((tw[c][s] as f64) * 1e5).round() as i64);
                }
            }
        }
    } else {
        h.write_u64(0);
    }
    if let Some(pr) = person_report {
        h.write_u64(1);
        h.write_str(&pr.sex);
        h.write_str(&pr.detail);
        h.write_u64(u64::from(pr.anatomy));
        h.write_u64(pr.body_point_count as u64);
        h.write_u64(pr.genital_envelope_pts.len() as u64);
        for &ep in &pr.genital_envelope_pts {
            h.write_vec3(ep);
        }
        if let Some(anc) = pr.genital_envelope_anchor {
            h.write_u64(1);
            h.write_vec3(anc);
        } else {
            h.write_u64(0);
        }
    } else {
        h.write_u64(0);
    }
    h.finish_hex()
}

fn fingerprint_skeleton(skel: Option<&Skeleton>) -> String {
    let Some(s) = skel else {
        return "none".to_string();
    };
    let mut h = Fnv64::new();
    h.write_u64(s.bones.len() as u64);
    for b in &s.bones {
        h.write_str(&b.name);
        match b.parent {
            Some(ref p) => {
                h.write_u64(1);
                h.write_str(p);
            }
            None => h.write_u64(0),
        }
        h.write_vec3(b.head);
        h.write_vec3(b.tail);
    }
    h.finish_hex()
}

fn fingerprint_clip(clip: &Clip) -> String {
    let mut h = Fnv64::new();
    h.write_str(&clip.name);
    h.write_q6(clip.seconds);
    h.write_u64(u64::from(clip.loop_clip));
    h.write_u64(u64::from(clip.ground_fit));
    h.write_u64(clip.keys.len() as u64);
    for (t, pose) in &clip.keys {
        h.write_q6(*t);
        h.write_u64(pose.rotations.len() as u64);
        for (bn, q) in &pose.rotations {
            h.write_str(bn);
            h.write_q6(q.x);
            h.write_q6(q.y);
            h.write_q6(q.z);
            h.write_q6(q.w);
        }
        h.write_u64(pose.moves.len() as u64);
        for (bn, m) in &pose.moves {
            h.write_str(bn);
            h.write_vec3(*m);
        }
    }
    h.write_u64(clip.morphs.len() as u64);
    for (mn, track) in &clip.morphs {
        h.write_str(mn);
        h.write_u64(track.len() as u64);
        for &(t, w) in track {
            h.write_q6(t);
            h.write_q6(w);
        }
    }
    h.finish_hex()
}

// =========================================================================
// Small deterministic math & geometry helpers
// =========================================================================

#[inline]
fn round4(v: f64) -> f64 {
    let r = (v * 10_000.0).round() / 10_000.0;
    if r == 0.0 { 0.0 } else { r }
}

#[inline]
fn round3(v: f64) -> f64 {
    let r = (v * 1_000.0).round() / 1_000.0;
    if r == 0.0 { 0.0 } else { r }
}

#[inline]
fn canon_edge(a: usize, b: usize) -> (usize, usize) {
    if a < b { (a, b) } else { (b, a) }
}

#[inline]
pub(crate) fn quant_key(p: Vec3) -> (i64, i64, i64) {
    (
        (p.x * 1e6).round() as i64,
        (p.y * 1e6).round() as i64,
        (p.z * 1e6).round() as i64,
    )
}

/// Closest point and barycentric weights `(w0, w1, w2)` on triangle `(a, b, c)` to `p`.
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

/// Möller–Trumbore ray-triangle intersection (returns `t > 0` along unit ray `orig + t * dir`).
#[inline]
fn ray_tri_intersect(orig: Vec3, dir: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Option<f64> {
    let e1 = b.sub(a);
    let e2 = c.sub(a);
    let pvec = dir.cross(e2);
    let det = e1.dot(pvec);
    if det.abs() < 1e-11 {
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
    if t > 1e-8 { Some(t) } else { None }
}

fn prune_weights(acc: &mut Vec<(usize, f64)>) {
    acc.retain(|&(_, w)| w > 1e-6);
    acc.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    acc.truncate(4);
    let sum: f64 = acc.iter().map(|(_, w)| *w).sum();
    if sum > 1e-12 {
        for (_, w) in acc.iter_mut() {
            *w /= sum;
        }
    }
}

fn pack4(acc: &[(usize, f64)]) -> ([u16; 4], [f32; 4]) {
    let mut js = [0u16; 4];
    let mut ws = [0.0f32; 4];
    let mut sum = 0.0f32;
    for (i, &(b, w)) in acc.iter().take(4).enumerate() {
        js[i] = b as u16;
        let wf = w as f32;
        ws[i] = wf;
        sum += wf;
    }
    if sum > 0.0 {
        ws[0] += 1.0 - sum;
    } else {
        ws[0] = 1.0;
    }
    (js, ws)
}

fn deform_bones(skel: &Skeleton) -> Vec<String> {
    skel.bones
        .iter()
        .filter(|b| b.name != "Root")
        .map(|b| b.name.clone())
        .collect()
}

fn percentile_sorted(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    if sorted.len() == 1 {
        return sorted[0];
    }
    let pos = p.clamp(0.0, 1.0) * ((sorted.len() - 1) as f64);
    let lo = pos.floor() as usize;
    let hi = (lo + 1).min(sorted.len() - 1);
    let frac = pos - (lo as f64);
    sorted[lo] + (sorted[hi] - sorted[lo]) * frac
}

// =========================================================================
// Cached Catmull-Clark surface-point -> `regions=` name table
// =========================================================================

fn catmull_clark_region_step(
    point_regions: &[String],
    faces: &[Vec<usize>],
) -> (Vec<String>, Vec<Vec<usize>>) {
    let nv = point_regions.len();
    let nf = faces.len();
    let mut edge_to_id: HashMap<(usize, usize), usize> = HashMap::with_capacity(nf * 3);
    let mut edges: Vec<(usize, usize)> = Vec::with_capacity(nf * 2);

    for f in faces {
        let m = f.len();
        for k in 0..m {
            let ek = canon_edge(f[k], f[(k + 1) % m]);
            edge_to_id.entry(ek).or_insert_with(|| {
                let id = edges.len();
                edges.push(ek);
                id
            });
        }
    }

    let ne = edges.len();
    let mut out_regs = Vec::with_capacity(nv + ne + nf);
    // 1. Old vertices keep their region.
    out_regs.extend_from_slice(point_regions);
    // 2. Edge points inherit deterministically from endpoint u (or penis if both penis).
    for &(u, v) in &edges {
        let ru = &point_regions[u];
        let rv = &point_regions[v];
        if ru == rv {
            out_regs.push(ru.clone());
        } else if ru == "penis" || rv == "penis" {
            out_regs.push("penis".to_string());
        } else {
            out_regs.push(ru.clone());
        }
    }
    // 3. Face points take the majority region of their corners.
    for f in faces {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for &v in f {
            *counts.entry(point_regions[v].as_str()).or_insert(0) += 1;
        }
        let best = counts
            .into_iter()
            .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(a.0)))
            .map(|(r, _)| r.to_string())
            .unwrap_or_else(|| "torso".to_string());
        out_regs.push(best);
    }

    let edge_base = nv;
    let face_base = nv + ne;
    let mut new_faces = Vec::with_capacity(nf * 4);
    for (fi, f) in faces.iter().enumerate() {
        let m = f.len();
        for k in 0..m {
            let u = f[k];
            let v_next = f[(k + 1) % m];
            let v_prev = f[(k + m - 1) % m];
            let e_curr = edge_to_id[&canon_edge(u, v_next)];
            let e_prev = edge_to_id[&canon_edge(v_prev, u)];
            new_faces.push(vec![u, edge_base + e_curr, face_base + fi, edge_base + e_prev]);
        }
    }
    (out_regs, new_faces)
}

/// Build (and cache) the exact `regions=` name for every subdivided surface point index
/// (`_POINT` order) for `(sex, anatomy, levels)`.
fn surface_point_regions(sex: PersonSex, anatomy: bool, levels: usize) -> &'static [String] {
    static CACHE: OnceLock<HashMap<(u8, bool, usize), Vec<String>>> = OnceLock::new();
    let map = CACHE.get_or_init(|| {
        let data = body_data();
        let adata = anatomy_data();
        let mut m = HashMap::new();
        for &s in &[PersonSex::Male, PersonSex::Female] {
            let s_key = match s {
                PersonSex::Male => 0u8,
                PersonSex::Female => 1u8,
            };
            let ht = crate::person_head::head_topo();
            for &anat in &[false, true] {
                let mut cage_faces: Vec<Vec<usize>> = if anat {
                    let patch = match s {
                        PersonSex::Male => &adata.male,
                        PersonSex::Female => &adata.female,
                    };
                    let mut fs = Vec::with_capacity(ht.body_faces.len() + patch.gen_faces.len());
                    fs.extend_from_slice(&ht.body_faces);
                    for f in &patch.gen_faces {
                        fs.push(
                            f.iter()
                                .map(|&v| if v >= data.n_verts { v + ht.gen_offset } else { v })
                                .collect(),
                        );
                    }
                    fs
                } else {
                    let mut fs = Vec::with_capacity(ht.body_faces.len() + ht.smooth_cap_faces.len());
                    fs.extend_from_slice(&ht.body_faces);
                    fs.extend_from_slice(&ht.smooth_cap_faces);
                    fs
                };
                let n_cage = if anat {
                    match s {
                        PersonSex::Male => adata.male.n_total + ht.gen_offset,
                        PersonSex::Female => adata.female.n_total + ht.gen_offset,
                    }
                } else {
                    ht.n_body_verts
                };

                // Assign every cage point a valid `INDIVIDUAL_REGION_NAMES` region name,
                // refining `torso` with soft mass maps (breast/chest/belly/buttock) and `penis`.
                let mut regs: Vec<String> = Vec::with_capacity(n_cage);
                let mass_keys: &[&str] = match s {
                    PersonSex::Female => &["breast_l", "breast_r", "belly", "buttock_l", "buttock_r"],
                    PersonSex::Male => &["chest_l", "chest_r", "belly", "buttock_l", "buttock_r"],
                };
                for i in 0..n_cage {
                    if i < ht.n_body_verts {
                        let base = data.region_names[ht.point_region[i] as usize].as_str();
                        if base == "torso" && i < data.n_verts {
                            let mut best_k: Option<&str> = None;
                            let mut best_w = 0.35_f64;
                            for &mk in mass_keys {
                                if let Some(weights) = data.mass_maps.get(mk) {
                                    let w = weights.get(i).copied().unwrap_or(0.0);
                                    if w > best_w {
                                        best_w = w;
                                        best_k = Some(mk);
                                    }
                                }
                            }
                            regs.push(best_k.unwrap_or("torso").to_string());
                        } else {
                            regs.push(base.to_string());
                        }
                    } else if s == PersonSex::Male {
                        regs.push("penis".to_string());
                    } else {
                        regs.push("torso".to_string());
                    }
                }
                if anat && s == PersonSex::Male && adata.reused_point < regs.len() {
                    regs[adata.reused_point] = "penis".to_string();
                }

                let mut cur_regs = regs;
                for lv in 0..=2usize {
                    m.insert((s_key, anat, lv), cur_regs.clone());
                    if lv < 2 {
                        let (nr, nf) = catmull_clark_region_step(&cur_regs, &cage_faces);
                        cur_regs = nr;
                        cage_faces = nf;
                    }
                }
            }
        }
        m
    });

    let s_key = match sex {
        PersonSex::Male => 0u8,
        PersonSex::Female => 1u8,
    };
    let lv = levels.min(2);
    map.get(&(s_key, anatomy, lv))
        .map(|v| v.as_slice())
        .unwrap_or(&[])
}

fn detail_to_levels(detail: &str) -> usize {
    match PersonDetail::parse(detail) {
        Ok(PersonDetail::Low) => 0,
        Ok(PersonDetail::Medium) => 1,
        Ok(PersonDetail::High) => 2,
        Err(_) => 1,
    }
}

// =========================================================================
// Fast flat spatial grid for posed meshes (closed body OR open garment layer)
// =========================================================================

pub(crate) struct TriSpatialGrid {
    cell_size: f64,
    inv_cell: f64,
    pub(crate) bounds: Aabb,
    cells: HashMap<(i32, i32, i32), Vec<usize>>,
    pub(crate) tris: Vec<[Vec3; 3]>,
    tri_normals: Vec<Vec3>,
    tri_vnormals: Vec<[Vec3; 3]>,
    tri_edge_normals: Vec<[Vec3; 3]>,
    tri_is_boundary: Vec<[bool; 3]>,
}

impl TriSpatialGrid {
    pub(crate) fn build(
        verts: &[Vec3],
        tris_idx: &[[usize; 3]],
        cell_size: f64,
    ) -> Self {
        let nv = verts.len();
        let nt = tris_idx.len();
        let inv_cell = 1.0 / cell_size;

        let mut tris = Vec::with_capacity(nt);
        let mut tri_normals = Vec::with_capacity(nt);
        let mut vert_n_acc = vec![Vec3::ZERO; nv];
        let mut edge_normals: HashMap<(usize, usize), (Vec3, usize)> =
            HashMap::with_capacity(nt * 2);

        let mut min_p = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
        let mut max_p = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        let mut cells: HashMap<(i32, i32, i32), Vec<usize>> = HashMap::with_capacity(nt);

        for (ti, &[i0, i1, i2]) in tris_idx.iter().enumerate() {
            let v0 = verts[i0];
            let v1 = verts[i1];
            let v2 = verts[i2];
            let e01 = v1.sub(v0);
            let e02 = v2.sub(v0);
            let cross = e01.cross(e02);
            let cl = cross.length();
            let f_norm = if cl > 1e-18 {
                cross.scale(1.0 / cl)
            } else {
                VEC3_Y
            };
            tris.push([v0, v1, v2]);
            tri_normals.push(f_norm);

            // Angle-weighted vertex pseudo-normals (Baerentzen & Aanaes 2005).
            let a0 = angle_between(v1.sub(v0), v2.sub(v0));
            let a1 = angle_between(v2.sub(v1), v0.sub(v1));
            let a2 = angle_between(v0.sub(v2), v1.sub(v2));
            vert_n_acc[i0] = vert_n_acc[i0].add(f_norm.scale(a0));
            vert_n_acc[i1] = vert_n_acc[i1].add(f_norm.scale(a1));
            vert_n_acc[i2] = vert_n_acc[i2].add(f_norm.scale(a2));

            for &(u, v) in &[(i0, i1), (i1, i2), (i2, i0)] {
                let e = edge_normals.entry(canon_edge(u, v)).or_insert((Vec3::ZERO, 0));
                e.0 = e.0.add(f_norm);
                e.1 += 1;
            }

            let tmin_x = v0.x.min(v1.x).min(v2.x);
            let tmin_y = v0.y.min(v1.y).min(v2.y);
            let tmin_z = v0.z.min(v1.z).min(v2.z);
            let tmax_x = v0.x.max(v1.x).max(v2.x);
            let tmax_y = v0.y.max(v1.y).max(v2.y);
            let tmax_z = v0.z.max(v1.z).max(v2.z);

            min_p.x = min_p.x.min(tmin_x);
            min_p.y = min_p.y.min(tmin_y);
            min_p.z = min_p.z.min(tmin_z);
            max_p.x = max_p.x.max(tmax_x);
            max_p.y = max_p.y.max(tmax_y);
            max_p.z = max_p.z.max(tmax_z);

            let cx0 = (tmin_x * inv_cell).floor() as i32;
            let cx1 = (tmax_x * inv_cell).floor() as i32;
            let cy0 = (tmin_y * inv_cell).floor() as i32;
            let cy1 = (tmax_y * inv_cell).floor() as i32;
            let cz0 = (tmin_z * inv_cell).floor() as i32;
            let cz1 = (tmax_z * inv_cell).floor() as i32;
            for cx in cx0..=cx1 {
                for cy in cy0..=cy1 {
                    for cz in cz0..=cz1 {
                        cells.entry((cx, cy, cz)).or_default().push(ti);
                    }
                }
            }
        }

        let vnorms: Vec<Vec3> = vert_n_acc
            .into_iter()
            .map(|n| {
                let l = n.length();
                if l > 1e-12 { n.scale(1.0 / l) } else { VEC3_Y }
            })
            .collect();

        let mut tri_vnormals = Vec::with_capacity(nt);
        let mut tri_edge_normals = Vec::with_capacity(nt);
        let mut tri_is_boundary = Vec::with_capacity(nt);
        for (ti, &[i0, i1, i2]) in tris_idx.iter().enumerate() {
            tri_vnormals.push([vnorms[i0], vnorms[i1], vnorms[i2]]);
            let mut en = [tri_normals[ti]; 3];
            let mut bd = [false; 3];
            for (ei, &(u, v)) in [(i0, i1), (i1, i2), (i2, i0)].iter().enumerate() {
                if let Some(&(sum_n, cnt)) = edge_normals.get(&canon_edge(u, v)) {
                    let l = sum_n.length();
                    if l > 1e-12 {
                        en[ei] = sum_n.scale(1.0 / l);
                    }
                    bd[ei] = cnt <= 1;
                }
            }
            tri_edge_normals.push(en);
            tri_is_boundary.push(bd);
        }

        let bounds = if nt == 0 {
            Aabb::from_points(&[Vec3::ZERO])
        } else {
            Aabb { min: min_p, max: max_p }
        };

        Self {
            cell_size,
            inv_cell,
            bounds,
            cells,
            tris,
            tri_normals,
            tri_vnormals,
            tri_edge_normals,
            tri_is_boundary,
        }
    }

    /// Nearest point on the mesh: returns `(tri_idx, closest_pt, pseudo_normal, bary, dist, on_boundary)`.
    pub(crate) fn closest(&self, p: Vec3) -> (usize, Vec3, Vec3, [f64; 3], f64, bool) {
        if self.tris.is_empty() {
            return (0, p, VEC3_Y, [1.0, 0.0, 0.0], f64::INFINITY, true);
        }
        let gx = (p.x * self.inv_cell).floor() as i32;
        let gy = (p.y * self.inv_cell).floor() as i32;
        let gz = (p.z * self.inv_cell).floor() as i32;

        let mut best_d2 = f64::INFINITY;
        let mut best_ti = 0usize;
        let mut best_q = p;
        let mut best_bary = [1.0, 0.0, 0.0];
        let mut found = false;

        for r in 0..=5i32 {
            let min_shell = if r <= 1 {
                0.0
            } else {
                ((r - 1) as f64) * self.cell_size
            };
            if found && best_d2 <= min_shell * min_shell {
                break;
            }
            for dx in -r..=r {
                for dy in -r..=r {
                    for dz in -r..=r {
                        if r > 0 && dx.abs() != r && dy.abs() != r && dz.abs() != r {
                            continue;
                        }
                        if let Some(bucket) = self.cells.get(&(gx + dx, gy + dy, gz + dz)) {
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

        // Exact angle-weighted pseudo-normal for the closest feature (vertex / edge / face).
        const EPS: f64 = 1e-5;
        let [u, v, w] = best_bary;
        let (n_pseudo, on_boundary) = if u > 1.0 - EPS {
            let bd = self.tri_is_boundary[best_ti][0] || self.tri_is_boundary[best_ti][2];
            (self.tri_vnormals[best_ti][0], bd)
        } else if v > 1.0 - EPS {
            let bd = self.tri_is_boundary[best_ti][0] || self.tri_is_boundary[best_ti][1];
            (self.tri_vnormals[best_ti][1], bd)
        } else if w > 1.0 - EPS {
            let bd = self.tri_is_boundary[best_ti][1] || self.tri_is_boundary[best_ti][2];
            (self.tri_vnormals[best_ti][2], bd)
        } else if w < EPS {
            (self.tri_edge_normals[best_ti][0], self.tri_is_boundary[best_ti][0])
        } else if u < EPS {
            (self.tri_edge_normals[best_ti][1], self.tri_is_boundary[best_ti][1])
        } else if v < EPS {
            (self.tri_edge_normals[best_ti][2], self.tri_is_boundary[best_ti][2])
        } else {
            (self.tri_normals[best_ti], false)
        };

        (best_ti, best_q, n_pseudo, best_bary, best_d2.sqrt(), on_boundary)
    }

    /// Cast a ray `(orig, unit_dir)` up to `max_t` via 3D DDA traversal, returning all unique
    /// hit distances `(t, tri_idx, dot(tri_normal, dir))` sorted by ascending `t`.
    pub(crate) fn ray_hits(&self, orig: Vec3, dir: Vec3, max_t: f64) -> Vec<(f64, usize, f64)> {
        let mut hits: Vec<(f64, usize, f64)> = Vec::new();
        if self.tris.is_empty() || max_t <= 0.0 {
            return hits;
        }
        // Quick ray-AABB slab clip against mesh bounds.
        let mut t_enter = 0.0_f64;
        let mut t_exit = max_t;
        let o_arr = [orig.x, orig.y, orig.z];
        let d_arr = [dir.x, dir.y, dir.z];
        let bmin = [self.bounds.min.x - 1e-4, self.bounds.min.y - 1e-4, self.bounds.min.z - 1e-4];
        let bmax = [self.bounds.max.x + 1e-4, self.bounds.max.y + 1e-4, self.bounds.max.z + 1e-4];
        for a in 0..3 {
            if d_arr[a].abs() < 1e-12 {
                if o_arr[a] < bmin[a] || o_arr[a] > bmax[a] {
                    return hits;
                }
            } else {
                let inv = 1.0 / d_arr[a];
                let mut t0 = (bmin[a] - o_arr[a]) * inv;
                let mut t1 = (bmax[a] - o_arr[a]) * inv;
                if t0 > t1 {
                    std::mem::swap(&mut t0, &mut t1);
                }
                t_enter = t_enter.max(t0);
                t_exit = t_exit.min(t1);
                if t_enter > t_exit {
                    return hits;
                }
            }
        }

        // 3D Amanatides-Woo DDA stepping across cells from t_enter to t_exit.
        let start = orig.add(dir.scale(t_enter));
        let mut cx = (start.x * self.inv_cell).floor() as i32;
        let mut cy = (start.y * self.inv_cell).floor() as i32;
        let mut cz = (start.z * self.inv_cell).floor() as i32;

        let step_x = if dir.x > 0.0 { 1 } else if dir.x < 0.0 { -1 } else { 0 };
        let step_y = if dir.y > 0.0 { 1 } else if dir.y < 0.0 { -1 } else { 0 };
        let step_z = if dir.z > 0.0 { 1 } else if dir.z < 0.0 { -1 } else { 0 };

        let t_delta_x = if step_x != 0 { (self.cell_size / dir.x).abs() } else { f64::INFINITY };
        let t_delta_y = if step_y != 0 { (self.cell_size / dir.y).abs() } else { f64::INFINITY };
        let t_delta_z = if step_z != 0 { (self.cell_size / dir.z).abs() } else { f64::INFINITY };

        let next_bound = |c: i32, step: i32, o: f64, d: f64| -> f64 {
            if step == 0 {
                return f64::INFINITY;
            }
            let edge = if step > 0 { (c + 1) as f64 * self.cell_size } else { c as f64 * self.cell_size };
            (edge - o) / d
        };
        let mut t_max_x = next_bound(cx, step_x, orig.x, dir.x);
        let mut t_max_y = next_bound(cy, step_y, orig.y, dir.y);
        let mut t_max_z = next_bound(cz, step_z, orig.z, dir.z);

        let mut seen: BTreeSet<usize> = BTreeSet::new();
        let max_steps = 512usize;
        let mut t_cur = t_enter;
        for _ in 0..max_steps {
            if let Some(bucket) = self.cells.get(&(cx, cy, cz)) {
                for &ti in bucket {
                    if !seen.insert(ti) {
                        continue;
                    }
                    let t = self.tris[ti];
                    if let Some(th) = ray_tri_intersect(orig, dir, t[0], t[1], t[2]) {
                        if th <= max_t + 1e-7 {
                            hits.push((th, ti, self.tri_normals[ti].dot(dir)));
                        }
                    }
                }
            }
            if t_cur > t_exit {
                break;
            }
            if t_max_x <= t_max_y && t_max_x <= t_max_z {
                t_cur = t_max_x;
                t_max_x += t_delta_x;
                cx += step_x;
            } else if t_max_y <= t_max_z {
                t_cur = t_max_y;
                t_max_y += t_delta_y;
                cy += step_y;
            } else {
                t_cur = t_max_z;
                t_max_z += t_delta_z;
                cz += step_z;
            }
        }

        hits.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        // Deduplicate shared-edge hits at virtually the same distance & same normal sign.
        let mut dedup: Vec<(f64, usize, f64)> = Vec::with_capacity(hits.len());
        for h in hits {
            if dedup.last().is_none_or(|prev| (h.0 - prev.0).abs() > 1e-5 || (h.2 * prev.2) < 0.0) {
                dedup.push(h);
            }
        }
        dedup
    }

    /// Robust 3-direction odd-even ray parity test on a closed watertight mesh.
    fn is_inside_closed(&self, p: Vec3) -> bool {
        if p.x < self.bounds.min.x - 1e-4
            || p.x > self.bounds.max.x + 1e-4
            || p.y < self.bounds.min.y - 1e-4
            || p.y > self.bounds.max.y + 1e-4
            || p.z < self.bounds.min.z - 1e-4
            || p.z > self.bounds.max.z + 1e-4
        {
            return false;
        }
        let max_t = self.bounds.max.sub(self.bounds.min).length() + 0.1;
        let mut votes = 0usize;
        for &dir in &PARITY_DIRS {
            let hits = self.ray_hits(p, dir, max_t);
            // Count signed exits - entries (or odd total crossings): for an outward-oriented
            // closed manifold (even with a closed interior mouth shell), odd total crossings
            // AND `exits > entries` both identify interior points cleanly.
            let mut exits = 0usize;
            let mut entries = 0usize;
            for &(_, _, nd) in &hits {
                if nd > 0.0 {
                    exits += 1;
                } else {
                    entries += 1;
                }
            }
            if exits > entries {
                votes += 1;
            }
        }
        votes >= 2
    }

    /// Exact signed clearance of `p` to a closed body mesh: negative = inside, positive = outside.
    /// Returns `(tri_idx, closest_pt, outward_normal, bary, signed_dist_m)`.
    pub(crate) fn signed_distance_closed(&self, p: Vec3) -> (usize, Vec3, Vec3, [f64; 3], f64) {
        let (ti, q, n_pseudo, bary, dist, _) = self.closest(p);
        let sd_pseudo = p.sub(q).dot(n_pseudo);
        // Angle-weighted pseudo-normal (`n_pseudo`) is exact for closed manifolds (Bærentzen &
        // Aanæs 2005); reserve 3-ray parity confirmation for `sd_pseudo < 0.2 mm` so a point
        // strictly outside its closest body surface (e.g. +3.9 mm outside the torso) is
        // never sign-flipped to `-3.9 mm inside torso` if a swinging arm clips nearby.
        let inside = if dist < 0.08 && sd_pseudo < 0.0002 {
            self.is_inside_closed(p)
        } else {
            sd_pseudo < 0.0
        };
        let signed = if inside { -dist } else { dist };
        (ti, q, n_pseudo, bary, signed)
    }
}

#[inline]
fn angle_between(a: Vec3, b: Vec3) -> f64 {
    let la = a.length();
    let lb = b.length();
    if la < 1e-15 || lb < 1e-15 {
        return 0.0;
    }
    (a.dot(b) / (la * lb)).clamp(-1.0, 1.0).acos()
}

// =========================================================================
// Welded skinned mesh representation for fast per-frame LBS evaluation
// =========================================================================

pub(crate) struct WeldedSkinnedMesh {
    pub(crate) rest_verts: Vec<Vec3>,
    joints: Vec<[u16; 4]>,
    weights: Vec<[f32; 4]>,
    pub(crate) tris: Vec<[usize; 3]>,
    /// Original triangle index in `PartMesh::triangles` for each welded triangle.
    pub(crate) orig_tri_idx: Vec<usize>,
    /// Optional per-triangle region name index (for body mesh).
    pub(crate) tri_region: Vec<String>,
    /// Slice 63 round 2: optional per-vertex `_BODY_POINT` ID (for body mesh).
    pub(crate) vert_body_point_id: Vec<Option<u32>>,
    /// Slice 63 round 2: optional per-vertex region name (for body mesh).
    vert_region: Vec<String>,
    /// Slice 63 round 4: optional per-vertex material/region label (for dressed footwear / sole trim).
    vert_material_label: Vec<Option<String>>,
    /// Optional per-vertex genital flag (for body mesh with `anatomy=True`).
    is_genital_vert: Vec<bool>,
    /// True if mesh has skin weights bound to a skeleton.
    has_skin: bool,
}

impl WeldedSkinnedMesh {
    pub(crate) fn from_part_mesh(
        pm: &PartMesh,
        person_report: Option<&PersonReport>,
    ) -> Self {
        let mut vert_map: HashMap<(i64, i64, i64), usize> =
            HashMap::with_capacity(pm.triangles.len());
        let mut rest_verts: Vec<Vec3> = Vec::with_capacity(pm.triangles.len());
        let mut joints: Vec<[u16; 4]> = Vec::new();
        let mut weights: Vec<[f32; 4]> = Vec::new();
        let mut vert_body_point_id: Vec<Option<u32>> = Vec::new();
        let mut vert_region: Vec<String> = Vec::new();
        let mut vert_material_label: Vec<Option<String>> = Vec::new();
        let mut is_genital_vert: Vec<bool> = Vec::new();
        let mut tris: Vec<[usize; 3]> = Vec::with_capacity(pm.triangles.len());
        let mut orig_tri_idx: Vec<usize> = Vec::with_capacity(pm.triangles.len());
        let mut tri_region: Vec<String> = Vec::new();

        let has_skin = pm.skin_data.is_some();

        let region_lut: Option<&'static [String]> = person_report.and_then(|pr| {
            let sex = PersonSex::parse(&pr.sex).ok()?;
            let lv = detail_to_levels(&pr.detail);
            Some(surface_point_regions(sex, pr.anatomy, lv))
        });
        let bpc = person_report.map_or(usize::MAX, |pr| pr.body_point_count);
        let anat_on = person_report.is_some_and(|pr| pr.anatomy);

        for (ti, tri) in pm.triangles.iter().enumerate() {
            let mut idx = [0usize; 3];
            for c in 0..3 {
                let p = tri.v[c];
                let key = quant_key(p);
                let vi = *vert_map.entry(key).or_insert_with(|| {
                    let id = rest_verts.len();
                    rest_verts.push(p);
                    if let Some(ref sd) = pm.skin_data {
                        if ti < sd.tri_joints.len() {
                            joints.push(sd.tri_joints[ti][c]);
                            weights.push(sd.tri_weights[ti][c]);
                        } else {
                            joints.push([0; 4]);
                            weights.push([1.0, 0.0, 0.0, 0.0]);
                        }
                    } else {
                        joints.push([0; 4]);
                        weights.push([1.0, 0.0, 0.0, 0.0]);
                    }
                    let bp_opt = pm.tri_body_point_ids.get(ti).map(|bp| bp[c]);
                    vert_body_point_id.push(bp_opt);
                    let vreg = region_lut
                        .and_then(|lut| {
                            pm.tri_point_ids
                                .get(ti)
                                .and_then(|pids| lut.get(pids[c] as usize))
                                .cloned()
                        })
                        .unwrap_or_else(|| "torso".to_string());
                    vert_region.push(vreg);
                    let mat_label = pm
                        .tri_material
                        .get(ti)
                        .and_then(|opt| *opt)
                        .and_then(|mi| pm.materials.get(mi))
                        .map(|m| m.name.clone().unwrap_or_else(|| m.base.as_str().to_string()));
                    vert_material_label.push(mat_label);
                    let gen_flag = anat_on && bp_opt.is_some_and(|bp| (bp as usize) >= bpc);
                    is_genital_vert.push(gen_flag);
                    id
                });
                idx[c] = vi;
            }
            if idx[0] != idx[1] && idx[1] != idx[2] && idx[2] != idx[0] {
                tris.push(idx);
                orig_tri_idx.push(ti);
                if let Some(lut) = region_lut {
                    let reg = if let Some(&pids) = pm.tri_point_ids.get(ti) {
                        // Prefer exact point_id lookup from Catmull-Clark region LUT.
                        let r0 = lut.get(pids[0] as usize).map(|s| s.as_str()).unwrap_or("torso");
                        let r1 = lut.get(pids[1] as usize).map(|s| s.as_str()).unwrap_or("torso");
                        let r2 = lut.get(pids[2] as usize).map(|s| s.as_str()).unwrap_or("torso");
                        if r1 == r2 { r1 } else { r0 }.to_string()
                    } else {
                        "torso".to_string()
                    };
                    tri_region.push(reg);
                }
            }
        }

        Self {
            rest_verts,
            joints,
            weights,
            tris,
            orig_tri_idx,
            tri_region,
            vert_body_point_id,
            vert_region,
            vert_material_label,
            is_genital_vert,
            has_skin,
        }
    }

    fn pose_verts(&self, skin_mats: Option<&[SkinMatrix]>) -> Vec<Vec3> {
        if !self.has_skin {
            return self.rest_verts.clone();
        }
        let Some(mats) = skin_mats else {
            return self.rest_verts.clone();
        };
        let mut out = Vec::with_capacity(self.rest_verts.len());
        for i in 0..self.rest_verts.len() {
            let v = self.rest_verts[i];
            let js = self.joints[i];
            let ws = self.weights[i];
            let mut acc = Vec3::ZERO;
            for s in 0..4 {
                let w = ws[s] as f64;
                if w > 0.0 {
                    let bi = (js[s] as usize).min(mats.len().saturating_sub(1));
                    acc = acc.add(mats[bi].transform_point(v).scale(w));
                }
            }
            out.push(acc);
        }
        out
    }

    /// Filter triangles to outer-facing surface relative to the body (handles both single-sided
    /// shells and double-sided thickened `mw.cloth` garments).
    pub(crate) fn outer_tris_against_body(&self, body_grid: &TriSpatialGrid) -> Vec<[usize; 3]> {
        if self.tris.is_empty() {
            return Vec::new();
        }
        let mut pos_count = 0usize;
        let mut neg_count = 0usize;
        let mut dots = Vec::with_capacity(self.tris.len());
        for &[i0, i1, i2] in &self.tris {
            let v0 = self.rest_verts[i0];
            let v1 = self.rest_verts[i1];
            let v2 = self.rest_verts[i2];
            let cen = v0.add(v1).add(v2).scale(1.0 / 3.0);
            let fn_v = v1.sub(v0).cross(v2.sub(v0));
            let fl = fn_v.length();
            let f_norm = if fl > 1e-18 { fn_v.scale(1.0 / fl) } else { VEC3_Y };
            let (_, _, n_body, _, _, _) = body_grid.closest(cen);
            let d = f_norm.dot(n_body);
            dots.push(d);
            if d >= 0.15 {
                pos_count += 1;
            } else if d <= -0.15 {
                neg_count += 1;
            }
        }
        // Double-sided thickened shell (e.g. `mw.cloth`): both outward and inward faces exist in
        // roughly equal counts (~35-65%). Keep only the outward-facing sheet!
        let total = self.tris.len();
        if pos_count * 4 >= total && neg_count * 4 >= total {
            let mut out = Vec::with_capacity(pos_count);
            for (ti, &t) in self.tris.iter().enumerate() {
                if dots[ti] > -0.05 {
                    out.push(t);
                }
            }
            if !out.is_empty() {
                return out;
            }
        }
        // Single-sided shell: orient consistently outward relative to body.
        let flip = neg_count > pos_count;
        self.tris
            .iter()
            .map(|&[a, b, c]| if flip { [a, c, b] } else { [a, b, c] })
            .collect()
    }
}

// =========================================================================
// Open-layer inside/outside & clearance query
// =========================================================================

/// Test a garment vertex `p` against an inner layer's outer-facing `layer_grid` using the body's
/// closest point `q_body` (with outward normal `n_body`) for unambiguous inward/outward orientation.
///
/// Returns `Some((signed_dist_m, closest_pt, layer_out_normal, hit_tri_idx, hit_bary))` if `p`
/// actually covers or penetrates `layer_grid` (not past an open hem/cuff), else `None`.
pub(crate) fn query_point_against_layer(
    p: Vec3,
    q_body: Vec3,
    n_body: Vec3,
    body_sd: f64,
    layer_grid: &TriSpatialGrid,
) -> Option<(f64, Vec3, Vec3, usize, [f64; 3])> {
    if layer_grid.tris.is_empty() {
        return None;
    }
    // Quick AABB rejection (12 cm pad around inner layer).
    const PAD: f64 = 0.12;
    if p.x < layer_grid.bounds.min.x - PAD
        || p.x > layer_grid.bounds.max.x + PAD
        || p.y < layer_grid.bounds.min.y - PAD
        || p.y > layer_grid.bounds.max.y + PAD
        || p.z < layer_grid.bounds.min.z - PAD
        || p.z > layer_grid.bounds.max.z + PAD
    {
        return None;
    }

    let (cl_ti, q_l, n_l, cl_bary, dist_l, on_boundary) = layer_grid.closest(p);
    if dist_l > PAD {
        return None;
    }

    // Ray from body surface `q_body` outward through `p` (or along `n_body` if `p` is inside body).
    let rel_pb = p.sub(q_body);
    let pb_len = rel_pb.length();
    let (ray_orig, ray_dir, t_p) = if body_sd > 0.0005 {
        if pb_len > 1e-7 {
            (q_body.sub(rel_pb.scale(0.005 / pb_len)), rel_pb.scale(1.0 / pb_len), pb_len + 0.005)
        } else {
            (q_body.sub(n_body.scale(0.005)), n_body, 0.005)
        }
    } else {
        let along = rel_pb.dot(n_body);
        (q_body.sub(n_body.scale(0.020)), n_body, 0.020 + along)
    };

    let hits = layer_grid.ray_hits(ray_orig, ray_dir, t_p + 0.12);
    // Walk hits in ascending distance order; stop at the first inward-facing entry (`nd < -0.05`)
    // so a ray crossing an armpit or inner-thigh air gap into another body part never confuses
    // the far side of another limb/torso for the local layer!
    let mut best_layer_hit: Option<(f64, usize)> = None;
    for &(th, ti, nd) in &hits {
        if th > t_p + 0.12 {
            break;
        }
        if nd < -0.05 {
            break;
        }
        if nd > 0.05 {
            if best_layer_hit.is_none_or(|(pt, _)| th > pt) {
                best_layer_hit = Some((th, ti));
            }
        }
    }

    if let Some((t_layer, hit_ti)) = best_layer_hit {
        let hit_pt = ray_orig.add(ray_dir.scale(t_layer));
        let ht = layer_grid.tris[hit_ti];
        let (_, hit_bary) = closest_point_on_tri(hit_pt, ht[0], ht[1], ht[2]);
        let hit_n = layer_grid.tri_normals[hit_ti];
        if t_layer > t_p + 1e-6 {
            let local_sd = p.sub(q_l).dot(n_l);
            // If `p` sits strictly on the outward side of its closest point `q_l` on the same
            // outward-facing sheet (`hit_n · n_l > 0.35`), a grazing ray from an adjacent bare
            // limb (e.g. a swinging forearm) cannot flip `p` to "inside" — `p` is outside!
            if local_sd > CONTACT_TOLERANCE_M
                && local_sd >= 0.60 * dist_l
                && hit_n.dot(n_l) > 0.35
            {
                return Some((local_sd, q_l, n_l, cl_ti, cl_bary));
            }
            // For cross-air-gap rays (`dist_l > 1.2 cm`, e.g. right leg shooting across air into
            // left leg), reject if `p` sits strictly outside the near wall
            // (`local_sd > 2 mm` or `n_l · ray_dir < -0.15`). Tight armpit creases (`dist_l <= 1.2 cm`)
            // are kept so bind-time push-out always clears close inner sleeves.
            if dist_l > 0.012 && (local_sd > 0.002 || n_l.dot(ray_dir) < -0.15) {
                return None;
            }
            if hit_pt.sub(p).length() > dist_l * 2.0 + 0.020 {
                return None;
            }
            // The nearest place on the layer is an edge or corner where the layer is folded onto
            // itself (its faces there point opposite ways, so the pseudo-normal is their
            // leftover and says nothing about sides), further off than a crease: no reading.
            // (A one-year-old's lifted trouser cuff crumples at the ankle in walk; from the
            // other shin, 75 mm away, that fold read as "75 mm inside the other leg".)
            if dist_l > 0.012 && n_l.dot(layer_grid.tri_normals[cl_ti]) < 0.5 {
                return None;
            }
            // Ray exits inner layer AFTER passing `p` -> `p` is strictly INSIDE inner layer!
            let pen = dist_l.min(t_layer - t_p);
            return Some((-pen, hit_pt, hit_n, hit_ti, hit_bary));
        } else {
            // Ray passed inner layer BEFORE reaching `p` -> `p` is cleanly OUTSIDE inner layer!
            return Some((dist_l, hit_pt, hit_n, hit_ti, hit_bary));
        }
    }

    // Bare-limb hijack recovery: if the normal ray from `q_body` stopped at an inward entry
    // (`best_layer_hit == None`) because `q_body` landed on an adjacent bare hanging arm/hand
    // OUTSIDE a sleeveless torso layer (`n_body · n_l < 0.05` and `p` sits outside `q_l`),
    // report the true outward clearance from `q_l` so bind-time skin transfer stays locked to the
    // inner torso layer instead of grabbing the bare arm!
    let along_l = p.sub(q_l).dot(n_l);
    if body_sd > 0.0
        && dist_l < 0.05
        && along_l > -CONTACT_TOLERANCE_M
        && (n_body.dot(n_l) < 0.05 || (pb_len > 1e-6 && rel_pb.dot(n_l) < 0.15 * pb_len))
    {
        return Some((along_l.max(0.0), q_l, n_l, cl_ti, cl_bary));
    }

    // Fallback when ray grazed near a grazing fold: only count non-boundary interior triangles
    // directly under `p` within 6 cm whose normal agrees with the body's local outward normal.
    if !on_boundary && dist_l < 0.06 && n_l.dot(n_body) > 0.35 {
        let sd_l = p.sub(q_l).dot(n_l);
        // Ensure `(p - q_l)` is predominantly normal (not shooting sideways past a hem).
        if sd_l.abs() >= 0.45 * dist_l {
            return Some((sd_l, q_l, n_l, cl_ti, cl_bary));
        }
    }
    None
}

// =========================================================================
// Frame sampling for clips (deterministic + pose-deduplicated)
// =========================================================================

struct SampledFrame {
    clip_name: String,
    frame_idx: usize,
    time_s: f64,
    skin_mats: Option<Vec<SkinMatrix>>,
}

fn mats_nearly_equal(a: &[SkinMatrix], b: &[SkinMatrix]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    for (ma, mb) in a.iter().zip(b.iter()) {
        if ma.translation.sub(mb.translation).length_sq() > 1e-12 {
            return false;
        }
        for r in 0..3 {
            for c in 0..3 {
                if (ma.linear.m[r][c] - mb.linear.m[r][c]).abs() > 1e-7 {
                    return false;
                }
            }
        }
    }
    true
}

fn build_sampled_frames(skel: Option<&Skeleton>, clips: &[Clip]) -> Vec<SampledFrame> {
    let mut frames = vec![SampledFrame {
        clip_name: "rest".to_string(),
        frame_idx: 0,
        time_s: 0.0,
        skin_mats: None,
    }];
    let Some(sk) = skel else {
        return frames;
    };
    for clip in clips {
        let dur = clip.seconds.max(0.0);
        let mut times: Vec<f64> = Vec::new();
        for &(kt, _) in &clip.keys {
            times.push(kt.clamp(0.0, dur));
        }
        if dur > 1e-6 {
            let n_steps = ((dur * 12.0).ceil() as usize).clamp(8, 24);
            for s in 0..=n_steps {
                times.push(dur * (s as f64) / (n_steps as f64));
            }
        } else {
            times.push(0.0);
        }
        times.sort_by(|a, b| a.total_cmp(b));
        let mut dedup_t: Vec<f64> = Vec::with_capacity(times.len());
        for t in times {
            if dedup_t.last().is_none_or(|&pt| (t - pt).abs() > 1e-4) {
                dedup_t.push(t);
            }
        }

        let mut prev_mats: Option<Vec<SkinMatrix>> = None;
        for (fi, &t) in dedup_t.iter().enumerate() {
            let (rots, _) = evaluate_clip_pose(clip, sk, t);
            let moves = evaluate_clip_moves(clip, sk, t);
            let (_, _, mats) = compute_skeleton_world_poses_moved(sk, &rots, &moves);
            if prev_mats
                .as_ref()
                .is_some_and(|pm| mats_nearly_equal(pm, &mats))
            {
                continue;
            }
            prev_mats = Some(mats.clone());
            frames.push(SampledFrame {
                clip_name: clip.name.clone(),
                frame_idx: fi,
                time_s: round4(t),
                skin_mats: Some(mats),
            });
        }
    }
    frames
}

// =========================================================================
// Groin envelope helper (rest + posed frames)
// =========================================================================

struct GroinEnvelopeTracker {
    anatomy: bool,
    hips_bone_idx: usize,
    anchor_rest: Option<Vec3>,
    /// Envelope points (genital_envelope_pts + crotch_anchors reconstructed) bound to body bones.
    env_rest: Vec<Vec3>,
    env_joints: Vec<[u16; 4]>,
    env_weights: Vec<[f32; 4]>,
    /// Indices into `body_mesh.rest_verts` of actual genital mesh vertices (`_BODY_POINT >= bpc`).
    genital_vert_indices: Vec<usize>,
}

impl GroinEnvelopeTracker {
    fn new(
        pr: Option<&PersonReport>,
        skel: Option<&Skeleton>,
        body_welded: &WeldedSkinnedMesh,
        body_grid_rest: &TriSpatialGrid,
    ) -> Self {
        let anatomy = pr.is_some_and(|r| r.anatomy);
        let hips_bone_idx = skel
            .and_then(|s| s.bone_index("Hips"))
            .unwrap_or(0);
        if !anatomy {
            return Self {
                anatomy: false,
                hips_bone_idx,
                anchor_rest: None,
                env_rest: Vec::new(),
                env_joints: Vec::new(),
                env_weights: Vec::new(),
                genital_vert_indices: Vec::new(),
            };
        }

        let genital_vert_indices: Vec<usize> = body_welded
            .is_genital_vert
            .iter()
            .enumerate()
            .filter_map(|(i, &g)| if g { Some(i) } else { None })
            .collect();

        let env_pts: Vec<Vec3> = pr
            .map(|r| r.genital_envelope_pts.clone())
            .unwrap_or_default();
        let anchor_rest = pr.and_then(|r| r.genital_envelope_anchor).or_else(|| {
            if genital_vert_indices.is_empty() {
                None
            } else {
                let mut gy_max = f64::NEG_INFINITY;
                let mut gz_min = f64::INFINITY;
                for &vi in &genital_vert_indices {
                    let p = body_welded.rest_verts[vi];
                    gy_max = gy_max.max(p.y);
                    gz_min = gz_min.min(p.z);
                }
                Some(Vec3::new(0.0, gy_max + 0.040, gz_min - 0.060))
            }
        });

        let mut env_joints = Vec::with_capacity(env_pts.len());
        let mut env_weights = Vec::with_capacity(env_pts.len());
        for &ep in &env_pts {
            let (ti, _, _, bary, _, _) = body_grid_rest.closest(ep);
            let tri = body_welded.tris[ti];
            let mut acc: Vec<(usize, f64)> = Vec::with_capacity(8);
            for c in 0..3 {
                let bw = bary[c];
                if bw <= 1e-9 {
                    continue;
                }
                let js = body_welded.joints[tri[c]];
                let ws = body_welded.weights[tri[c]];
                for s in 0..4 {
                    let w = (ws[s] as f64) * bw;
                    if w <= 1e-9 {
                        continue;
                    }
                    let b = js[s] as usize;
                    if let Some(e) = acc.iter_mut().find(|(eb, _)| *eb == b) {
                        e.1 += w;
                    } else {
                        acc.push((b, w));
                    }
                }
            }
            prune_weights(&mut acc);
            let (j4, w4) = pack4(&acc);
            env_joints.push(j4);
            env_weights.push(w4);
        }

        Self {
            anatomy,
            hips_bone_idx,
            anchor_rest,
            env_rest: env_pts,
            env_joints,
            env_weights,
            genital_vert_indices,
        }
    }

    fn pose_envelope(
        &self,
        body_posed: &[Vec3],
        skin_mats: Option<&[SkinMatrix]>,
    ) -> (Vec3, Vec<Vec3>, Vec<Vec3>) {
        let hips_mat = skin_mats
            .and_then(|ms| ms.get(self.hips_bone_idx))
            .copied()
            .unwrap_or(SkinMatrix::IDENTITY);

        let anchor = self
            .anchor_rest
            .map(|a| {
                // `genital_envelope_anchor` encodes `(x_half, y_anc, z_anc)` in slice 61's person.rs!
                hips_mat.transform_point(Vec3::new(0.0, a.y, a.z))
            })
            .unwrap_or(Vec3::ZERO);

        let mut gen_posed = Vec::with_capacity(self.genital_vert_indices.len());
        for &vi in &self.genital_vert_indices {
            gen_posed.push(body_posed[vi]);
        }

        let mut env_posed = Vec::with_capacity(self.env_rest.len());
        if let Some(mats) = skin_mats {
            for i in 0..self.env_rest.len() {
                let p = self.env_rest[i];
                let js = self.env_joints[i];
                let ws = self.env_weights[i];
                let mut acc = Vec3::ZERO;
                for s in 0..4 {
                    let w = ws[s] as f64;
                    if w > 0.0 {
                        let bi = (js[s] as usize).min(mats.len().saturating_sub(1));
                        acc = acc.add(mats[bi].transform_point(p).scale(w));
                    }
                }
                env_posed.push(acc);
            }
        } else {
            env_posed.extend_from_slice(&self.env_rest);
        }

        (anchor, env_posed, gen_posed)
    }

    /// Check whether a garment covers the groin in the rest pose.
    fn garment_covers_groin(&self, garment_grid_rest: &TriSpatialGrid, body_rest: &[Vec3]) -> bool {
        if !self.anatomy || self.genital_vert_indices.is_empty() {
            return false;
        }
        let (anchor, _, gen_pts) = self.pose_envelope(body_rest, None);
        if gen_pts.is_empty() {
            return false;
        }
        // Sample up to 64 evenly-spaced genital points and cast rays from `anchor` through them.
        // A groin-covering garment must span both sides of the midline (`x < 0` and `x > 0`) and
        // cover at least 50% of genital rays (so a single-leg trouser tube grazing one side does
        // not falsely claim to cover the entire groin).
        let step = (gen_pts.len() / 64).max(1);
        let mut tested = 0usize;
        let mut hit_count = 0usize;
        let mut hit_left = 0usize;
        let mut hit_right = 0usize;
        for &gp in gen_pts.iter().step_by(step) {
            let rel = gp.sub(anchor);
            let dist = rel.length();
            if dist < 1e-5 {
                continue;
            }
            tested += 1;
            let dir = rel.scale(1.0 / dist);
            let hits = garment_grid_rest.ray_hits(anchor, dir, dist + 0.18);
            if !hits.is_empty() {
                hit_count += 1;
                if gp.x >= 0.0 {
                    hit_left += 1;
                }
                if gp.x <= 0.0 {
                    hit_right += 1;
                }
            }
        }
        tested > 0 && hit_count * 2 >= tested && hit_left > 0 && hit_right > 0
    }

    /// Check groin violations on one posed frame for a groin-covering garment.
    /// Returns `(garment_verts_inside_env_with_mm, genital_body_verts_outside_with_mm, deepest_mm, worst_pt, worst_body_vert)`.
    fn check_frame(
        &self,
        body_posed: &[Vec3],
        skin_mats: Option<&[SkinMatrix]>,
        garment_verts: &[Vec3],
        garment_tris: &[[usize; 3]],
        garment_grid: &TriSpatialGrid,
    ) -> (Vec<(usize, f64, Vec3)>, Vec<(usize, f64)>, f64, Option<Vec3>, Option<usize>) {
        let mut g_inside: Vec<(usize, f64, Vec3)> = Vec::new();
        let mut gen_outside: Vec<(usize, f64)> = Vec::new();
        let mut deepest_m = 0.0_f64;
        let mut worst_pt: Option<Vec3> = None;
        let mut worst_bvi: Option<usize> = None;

        if !self.anatomy || self.genital_vert_indices.is_empty() {
            return (g_inside, gen_outside, 0.0, None, None);
        }
        let (anchor, env_pts, gen_pts) = self.pose_envelope(body_posed, skin_mats);
        let hips_mat = skin_mats
            .and_then(|ms| ms.get(self.hips_bone_idx))
            .copied()
            .unwrap_or(SkinMatrix::IDENTITY);
        let hips_inv_rot = hips_mat.linear.transpose();

        // 1. Check posed genital points poking OUTSIDE the garment along rays from `anchor`.
        // (Exact analogue of slice 61's ray-cast genital test.)
        for (gi, &gp) in gen_pts.iter().enumerate() {
            let rel = gp.sub(anchor);
            let dist = rel.length();
            if dist < 1e-5 {
                continue;
            }
            let dir = rel.scale(1.0 / dist);
            let hits = garment_grid.ray_hits(anchor, dir, dist + 0.15);
            if hits.is_empty() {
                continue;
            }
            // Outermost garment hit along the ray from `anchor` through this genital point.
            let outer_t = hits.last().map_or(-1.0, |h| h.0);
            if outer_t > 0.01 {
                let poke = dist - outer_t;
                if poke > CONTACT_TOLERANCE_M {
                    let bvi = self.genital_vert_indices[gi];
                    gen_outside.push((bvi, poke * 1000.0));
                    if poke > deepest_m {
                        deepest_m = poke;
                        worst_pt = Some(gp);
                        worst_bvi = Some(bvi);
                    }
                }
            }
        }

        // Compute outward garment vertex normals in this frame (oriented away from `anchor` on
        // average across front-groin faces) so we check ONLY front/bottom groin-pouch vertices
        // against the anterior sagittal envelope, never rear perineum or medial inner-thigh faces.
        let nv = garment_verts.len();
        let mut gn_acc = vec![Vec3::ZERO; nv];
        for &[a, b, c] in garment_tris {
            let fn_v = garment_verts[b]
                .sub(garment_verts[a])
                .cross(garment_verts[c].sub(garment_verts[a]));
            gn_acc[a] = gn_acc[a].add(fn_v);
            gn_acc[b] = gn_acc[b].add(fn_v);
            gn_acc[c] = gn_acc[c].add(fn_v);
        }
        let mut align_acc = 0.0_f64;
        for i in 0..nv {
            let l = gn_acc[i].length();
            if l > 1e-12 {
                gn_acc[i] = gn_acc[i].scale(1.0 / l);
                let u = garment_verts[i].sub(anchor);
                let ul = u.length();
                if ul > 1e-6 && ul < 0.30 {
                    align_acc += gn_acc[i].dot(u.scale(1.0 / ul));
                }
            }
        }
        if align_acc < 0.0 {
            for n in &mut gn_acc {
                *n = n.scale(-1.0);
            }
        }

        // 2. Check outward-facing front/groin garment vertices sitting INSIDE the smooth genital
        //    envelope (sagittal frame rotated into hips-local coordinates).
        let ref_pts: &[Vec3] = if !env_pts.is_empty() { &env_pts } else { &gen_pts };
        if !ref_pts.is_empty() {
            let mut ex_min = f64::INFINITY;
            let mut ex_max = f64::NEG_INFINITY;
            let mut ey_min = f64::INFINITY;
            let mut ey_max = f64::NEG_INFINITY;
            let mut ez_min = f64::INFINITY;
            let mut ez_max = f64::NEG_INFINITY;
            let mut ref_local: Vec<(f64, f64, f64)> = Vec::with_capacity(ref_pts.len());
            for &ep in ref_pts {
                let lp = hips_inv_rot.mul_vec(ep.sub(anchor));
                let r = lp.y.hypot(lp.z);
                let th = lp.y.atan2(lp.z);
                ref_local.push((lp.x, r, th));
                ex_min = ex_min.min(lp.x);
                ex_max = ex_max.max(lp.x);
                ey_min = ey_min.min(lp.y);
                ey_max = ey_max.max(lp.y);
                ez_min = ez_min.min(lp.z);
                ez_max = ez_max.max(lp.z);
            }
            let ez_mid = 0.5 * (ez_min + ez_max);

            let sig_x = 0.010_f64;
            let sig_th = 0.050_f64;
            for (vi, &gv) in garment_verts.iter().enumerate() {
                let rel_w = gv.sub(anchor);
                let lp = hips_inv_rot.mul_vec(rel_w);
                // Restrict to the actual envelope X/Y/front-Z bounds so curved hip/pelvis edges
                // outside the genital envelope never sample a steeper central bulge.
                if lp.x < ex_min
                    || lp.x > ex_max
                    || lp.y < ey_min
                    || lp.y > ey_max
                    || lp.z < ez_mid - 0.015
                    || lp.z > ez_max + 0.008
                {
                    continue;
                }
                // Only front/inferior groin-covering faces (never rear thigh/glute or sideways inner-thigh walls).
                let ln = hips_inv_rot.mul_vec(gn_acc[vi]);
                let gr = lp.y.hypot(lp.z);
                if gr < 1e-6 {
                    continue;
                }
                let rad_dot = (ln.y * lp.y + ln.z * lp.z) / gr;
                if ln.z < 0.15 || rad_dot < 0.25 {
                    continue;
                }
                let gth = lp.y.atan2(lp.z);
                // Gaussian-weighted local envelope radius interpolation (eliminates dome-slope
                // overhang artifacts that a raw `max(er)` disc causes at curved margins).
                let mut w_sum = 0.0_f64;
                let mut r_acc = 0.0_f64;
                let mut has_left = false;
                let mut has_right = false;
                for &(ex, er, eth) in &ref_local {
                    let dx = (lp.x - ex) / sig_x;
                    if dx.abs() > 2.2 {
                        continue;
                    }
                    let mut dth = gth - eth;
                    if dth > std::f64::consts::PI {
                        dth -= 2.0 * std::f64::consts::PI;
                    } else if dth < -std::f64::consts::PI {
                        dth += 2.0 * std::f64::consts::PI;
                    }
                    let dt = dth / sig_th;
                    let d2 = dx * dx + dt * dt;
                    if d2 < 4.0 {
                        let w = (-0.5 * d2).exp();
                        w_sum += w;
                        r_acc += w * er;
                        if ex <= lp.x + 1e-4 {
                            has_left = true;
                        }
                        if ex >= lp.x - 1e-4 {
                            has_right = true;
                        }
                    }
                }
                if w_sum >= 0.25 && has_left && has_right {
                    let env_r = r_acc / w_sum;
                    let pen = env_r - gr;
                    if pen > CONTACT_TOLERANCE_M {
                        g_inside.push((vi, pen * 1000.0, gv));
                        if pen > deepest_m {
                            deepest_m = pen;
                            worst_pt = Some(gv);
                            // Nearest genital vertex for reporting its `_BODY_POINT` ID.
                            let mut best_g_d2 = f64::INFINITY;
                            for (gi, &gp) in gen_pts.iter().enumerate() {
                                let d2 = gp.sub(gv).length_sq();
                                if d2 < best_g_d2 {
                                    best_g_d2 = d2;
                                    worst_bvi = Some(self.genital_vert_indices[gi]);
                                }
                            }
                        }
                    }
                }
            }
        }

        (g_inside, gen_outside, deepest_m * 1000.0, worst_pt, worst_bvi)
    }
}

// =========================================================================
// Core fit measurement engine (shared by `p.fit(...)` and `run_checks`)
// =========================================================================

fn build_region_clearance_map(
    per_vert_min_mm: &[f64],
    per_vert_region: &[String],
    per_vert_active: &[bool],
) -> BTreeMap<String, RegionClearance> {
    let mut by_reg: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for i in 0..per_vert_min_mm.len() {
        if !per_vert_active[i] || !per_vert_min_mm[i].is_finite() {
            continue;
        }
        by_reg
            .entry(per_vert_region[i].clone())
            .or_default()
            .push(per_vert_min_mm[i]);
    }
    let mut out = BTreeMap::new();
    for (reg, mut vals) in by_reg {
        vals.sort_by(|a, b| a.total_cmp(b));
        let n = vals.len();
        out.insert(
            reg,
            RegionClearance {
                min_mm: round3(vals[0]),
                median_mm: round3(percentile_sorted(&vals, 0.50)),
                p95_mm: round3(percentile_sorted(&vals, 0.95)),
                points: n,
            },
        );
    }
    out
}

/// Evaluate fit for one garment mesh against the body mesh and any inner layer meshes across
/// `frames` (rest + clip frames), streaming per-frame spatial grids so peak memory stays O(1)
/// in frame count.
#[allow(clippy::too_many_arguments)]
fn measure_garment_fit_core(
    garment_name: &str,
    over_names: &[String],
    body_welded: &WeldedSkinnedMesh,
    garment_welded: &WeldedSkinnedMesh,
    inner_layers: &[(String, &WeldedSkinnedMesh, Vec<[usize; 3]>)],
    person_report: Option<&PersonReport>,
    skel: Option<&Skeleton>,
    frames: &[SampledFrame],
    body_grid_rest: &TriSpatialGrid,
) -> GarmentFitReport {
    let nv = garment_welded.rest_verts.len();
    let n_layers = inner_layers.len();

    let groin_tracker = GroinEnvelopeTracker::new(
        person_report,
        skel,
        body_welded,
        body_grid_rest,
    );

    let mut body_inside_flags = vec![false; nv];
    let mut body_min_mm = vec![f64::INFINITY; nv];
    let mut vert_region_rest = vec!["torso".to_string(); nv];
    let mut body_deepest_mm = 0.0_f64;
    let mut body_deepest_where: Option<DeepestWhere> = None;

    let mut layer_inside_flags: Vec<Vec<bool>> = vec![vec![false; nv]; n_layers];
    let mut layer_min_mm: Vec<Vec<f64>> = vec![vec![f64::INFINITY; nv]; n_layers];
    let mut layer_active: Vec<Vec<bool>> = vec![vec![false; nv]; n_layers];
    let mut layer_deepest_mm: Vec<f64> = vec![0.0; n_layers];
    let mut layer_deepest_where: Vec<Option<DeepestWhere>> = vec![None; n_layers];

    // Combined effective clearance (min across body and any covering inner layer).
    let mut eff_inside_flags = vec![false; nv];
    let mut eff_min_mm = vec![f64::INFINITY; nv];
    let mut rest_sd_body = vec![0.0_f64; nv];
    let mut rest_tri_bary: Vec<(usize, [f64; 3])> = vec![(0, [1.0, 0.0, 0.0]); nv];
    let mut rest_norm_dot = vec![0.0_f64; nv];
    let mut norm_sign = 1.0_f64;
    let mut is_single_sided = false;

    // Groin accumulators.
    let mut groin_covers = false;
    let mut groin_vert_inside = vec![false; nv];
    let mut groin_gen_outside_set: BTreeSet<usize> = BTreeSet::new();
    let mut groin_deepest_mm = 0.0_f64;
    let mut groin_worst_clip: Option<String> = None;
    let mut groin_worst_frame: Option<usize> = None;
    let mut groin_worst_pt: Option<Vec3> = None;
    let mut groin_worst_bvi: Option<usize> = None;
    let mut groin_violations_map: BTreeMap<u32, OutsideBodyPoint> = BTreeMap::new();

    // Slice 63 round 2 & round 3 (item 11): per-clip accumulators, simultaneous frame peaks,
    // and outside `_BODY_POINT` tracking.
    struct ClipAcc {
        frames_checked: usize,
        vert_inside: Vec<bool>,
        body_vert_inside: Vec<bool>,
        layer_vert_inside: Vec<Vec<bool>>,
        worst_sim: WorstSimultaneous,
        body_worst_sim: WorstSimultaneous,
        layer_worst_sim: Vec<WorstSimultaneous>,
        layer_deepest_mm: Vec<f64>,
        layer_deepest_where: Vec<Option<DeepestWhere>>,
        deepest_mm: f64,
        deepest_where: Option<DeepestWhere>,
        outside_bps: BTreeMap<u32, OutsideBodyPoint>,
        groin_violations: BTreeMap<u32, OutsideBodyPoint>,
    }
    let mut clip_accs: BTreeMap<String, ClipAcc> = BTreeMap::new();
    let mut all_outside_bps: BTreeMap<u32, OutsideBodyPoint> = BTreeMap::new();

    let mut eff_worst_sim = WorstSimultaneous {
        points_inside: 0,
        clip: "rest".to_string(),
        frame: 0,
        time_s: 0.0,
    };
    let mut body_worst_sim = WorstSimultaneous {
        points_inside: 0,
        clip: "rest".to_string(),
        frame: 0,
        time_s: 0.0,
    };
    let mut layer_worst_sim: Vec<WorstSimultaneous> = (0..n_layers)
        .map(|_| WorstSimultaneous {
            points_inside: 0,
            clip: "rest".to_string(),
            frame: 0,
            time_s: 0.0,
        })
        .collect();

    let outer_tris = garment_welded.outer_tris_against_body(body_grid_rest);
    let n_body_verts = body_welded.rest_verts.len();
    let mut body_covered_at_rest = vec![false; n_body_verts];

    let record_bp = |map: &mut BTreeMap<u32, OutsideBodyPoint>,
                     bp_id: u32,
                     reg: &str,
                     depth_mm: f64,
                     clip: &str,
                     frame_idx: usize| {
        let d = round3(depth_mm);
        let entry = map.entry(bp_id).or_insert_with(|| OutsideBodyPoint {
            id: bp_id,
            name: format!("{reg}:{bp_id}"),
            region: reg.to_string(),
            depth_mm: d,
            clip: clip.to_string(),
            frame: frame_idx,
        });
        if d > entry.depth_mm {
            entry.depth_mm = d;
            entry.clip = clip.to_string();
            entry.frame = frame_idx;
        }
    };

    // Optional skin-between-points check (triangle centroids & edge midpoints).
    let mut chord_inside_count = 0usize;
    let mut chord_deepest_mm = 0.0_f64;
    let mut chord_region: Option<String> = None;
    let mut chord_clip: Option<String> = None;
    let mut chord_frame: Option<usize> = None;

    for (fi, frame) in frames.iter().enumerate() {
        let clip_acc = clip_accs
            .entry(frame.clip_name.clone())
            .or_insert_with(|| ClipAcc {
                frames_checked: 0,
                vert_inside: vec![false; nv],
                body_vert_inside: vec![false; nv],
                layer_vert_inside: vec![vec![false; nv]; n_layers],
                worst_sim: WorstSimultaneous {
                    points_inside: 0,
                    clip: frame.clip_name.clone(),
                    frame: frame.frame_idx,
                    time_s: frame.time_s,
                },
                body_worst_sim: WorstSimultaneous {
                    points_inside: 0,
                    clip: frame.clip_name.clone(),
                    frame: frame.frame_idx,
                    time_s: frame.time_s,
                },
                layer_worst_sim: (0..n_layers)
                    .map(|_| WorstSimultaneous {
                        points_inside: 0,
                        clip: frame.clip_name.clone(),
                        frame: frame.frame_idx,
                        time_s: frame.time_s,
                    })
                    .collect(),
                layer_deepest_mm: vec![0.0; n_layers],
                layer_deepest_where: vec![None; n_layers],
                deepest_mm: 0.0,
                deepest_where: None,
                outside_bps: BTreeMap::new(),
                groin_violations: BTreeMap::new(),
            });
        clip_acc.frames_checked += 1;

        let mut frame_body_cnt = 0usize;
        let mut frame_eff_cnt = 0usize;
        let mut frame_layer_cnt = vec![0usize; n_layers];

        let g_verts = garment_welded.pose_verts(frame.skin_mats.as_deref());
        // Stream posed body & inner-layer spatial grids one frame at a time (rest reuses `body_grid_rest`).
        let posed_bv_owned;
        let posed_bg_owned;
        let (b_verts, b_grid): (&[Vec3], &TriSpatialGrid) = if fi == 0 && frame.skin_mats.is_none() {
            (&body_welded.rest_verts, body_grid_rest)
        } else {
            posed_bv_owned = body_welded.pose_verts(frame.skin_mats.as_deref());
            posed_bg_owned = TriSpatialGrid::build(&posed_bv_owned, &body_welded.tris, 0.045);
            (&posed_bv_owned, &posed_bg_owned)
        };
        let mut frame_layer_grids: Vec<TriSpatialGrid> = Vec::with_capacity(n_layers);
        for (_, lw, l_outer) in inner_layers {
            let lv = lw.pose_verts(frame.skin_mats.as_deref());
            frame_layer_grids.push(TriSpatialGrid::build(&lv, l_outer, 0.045));
        }

        // Compute smooth vertex normals for the posed garment (oriented outward on rest frame).
        let mut g_norms = vec![Vec3::ZERO; nv];
        for &[a, b, c] in &garment_welded.tris {
            let fn_v = g_verts[b].sub(g_verts[a]).cross(g_verts[c].sub(g_verts[a]));
            g_norms[a] = g_norms[a].add(fn_v);
            g_norms[b] = g_norms[b].add(fn_v);
            g_norms[c] = g_norms[c].add(fn_v);
        }
        for n in &mut g_norms {
            let l = n.length();
            if l > 1e-12 {
                *n = n.scale(norm_sign / l);
            }
        }

        let mut frame_sd_body = vec![0.0_f64; nv];
        let mut rest_body_norms: Vec<Vec3> = if fi == 0 {
            vec![Vec3::ZERO; nv]
        } else {
            Vec::new()
        };

        for i in 0..nv {
            let p = g_verts[i];
            let (b_ti, q_b, n_b, b_bary, sd_b) = b_grid.signed_distance_closed(p);
            frame_sd_body[i] = sd_b;
            let sd_b_mm = sd_b * 1000.0;
            let reg = body_welded
                .tri_region
                .get(b_ti)
                .map(|s| s.as_str())
                .unwrap_or("torso");
            if fi == 0 {
                vert_region_rest[i] = reg.to_string();
                rest_sd_body[i] = sd_b;
                rest_tri_bary[i] = (b_ti, b_bary);
                rest_body_norms[i] = n_b;
            }
            // In posed motion frames (`fi > 0`), distinguish true garment poke-through (skin under
            // the garment poking through) from:
            //   (a) an opposite-wall skin fold pinch (e.g. bare inner upper arm closing an armpit
            //       gap onto a torso garment that faced outward with the chest at rest),
            //   (b) a crease fold where the vertex is still cleanly outside its own home skin
            //       triangle (`dot(p - q_home, n_home) >= 2 mm`) while another skin patch >= 12 mm
            //       away along the body folds against it, or
            //   (c) a differently-skinned limb brushing a garment surface bound to another bone
            //       (measured by L1 bone-weight divergence >= 0.28).
            // Never applied at rest (`fi == 0`) or to vertices already inside at rest.
            let is_cross_limb_graze = if fi > 0
                && sd_b < -CONTACT_TOLERANCE_M
                && rest_sd_body[i] > 0.0
                && garment_welded.has_skin
                && body_welded.has_skin
            {
                let g_dot_b = g_norms[i].dot(n_b);
                let opposite_fold_wall = g_norms[i].length_sq() > 0.25
                    && ((is_single_sided && g_dot_b < 0.15)
                        || (rest_norm_dot[i] > 0.35 && g_dot_b < 0.15)
                        || (rest_norm_dot[i] > 0.55 && g_dot_b < rest_norm_dot[i] - 0.35));
                let home_still_clear = {
                    let (hti, hb) = rest_tri_bary[i];
                    let ht = body_welded.tris[hti];
                    let q_home = b_verts[ht[0]]
                        .scale(hb[0])
                        .add(b_verts[ht[1]].scale(hb[1]))
                        .add(b_verts[ht[2]].scale(hb[2]));
                    let fn_h = b_verts[ht[1]]
                        .sub(b_verts[ht[0]])
                        .cross(b_verts[ht[2]].sub(b_verts[ht[0]]));
                    let fn_len = fn_h.length();
                    if fn_len > 1e-12 {
                        let n_home = fn_h.scale(1.0 / fn_len);
                        let sd_home = p.sub(q_home).dot(n_home);
                        sd_home >= 0.002 && q_b.sub(q_home).length() >= 0.012
                    } else {
                        false
                    }
                };
                if opposite_fold_wall || home_still_clear {
                    true
                } else {
                    let btri = body_welded.tris[b_ti];
                    let mut b_acc: [(u16, f64); 12] = [(0, 0.0); 12];
                    let mut b_len = 0usize;
                    for c in 0..3 {
                        let bw = b_bary[c];
                        if bw <= 1e-9 {
                            continue;
                        }
                        let js = body_welded.joints[btri[c]];
                        let ws = body_welded.weights[btri[c]];
                        for s in 0..4 {
                            let w = (ws[s] as f64) * bw;
                            if w <= 1e-6 {
                                continue;
                            }
                            let b = js[s];
                            if let Some(pos) = b_acc[..b_len].iter().position(|&(eb, _)| eb == b) {
                                b_acc[pos].1 += w;
                            } else if b_len < b_acc.len() {
                                b_acc[b_len] = (b, w);
                                b_len += 1;
                            }
                        }
                    }
                    let g_js = garment_welded.joints[i];
                    let g_ws = garment_welded.weights[i];
                    // L1 distance between normalized bone-weight vectors of garment vertex and hit body tri:
                    // `L1 = sum_b |w_g(b) - w_b(b)|` in `[0, 2]`.
                    let mut l1 = 0.0_f64;
                    for &(b, wb) in &b_acc[..b_len] {
                        let mut wg = 0.0_f64;
                        for s in 0..4 {
                            if g_ws[s] > 1e-6 && g_js[s] == b {
                                wg += g_ws[s] as f64;
                            }
                        }
                        l1 += (wg - wb).abs();
                    }
                    for s in 0..4 {
                        let wg = g_ws[s] as f64;
                        if wg > 1e-6 {
                            let b = g_js[s];
                            if !b_acc[..b_len].iter().any(|&(eb, _)| eb == b) {
                                l1 += wg;
                            }
                        }
                    }
                    l1 >= 0.28
                }
            } else {
                false
            };

            let mut vert_eff_in_frame = false;
            if !is_cross_limb_graze {
                if sd_b_mm < body_min_mm[i] {
                    body_min_mm[i] = sd_b_mm;
                }
                if sd_b_mm < eff_min_mm[i] {
                    eff_min_mm[i] = sd_b_mm;
                }
                if sd_b < -CONTACT_TOLERANCE_M {
                    body_inside_flags[i] = true;
                    eff_inside_flags[i] = true;
                    clip_acc.vert_inside[i] = true;
                    clip_acc.body_vert_inside[i] = true;
                    frame_body_cnt += 1;
                    vert_eff_in_frame = true;
                    let depth_mm = -sd_b_mm;
                    let btri = body_welded.tris[b_ti];
                    let best_c = if b_bary[1] >= b_bary[0] && b_bary[1] >= b_bary[2] {
                        1
                    } else if b_bary[2] >= b_bary[0] {
                        2
                    } else {
                        0
                    };
                    let best_bvi = btri[best_c];
                    let best_bp_id = body_welded.vert_body_point_id.get(best_bvi).copied().flatten();
                    let best_vreg = body_welded
                        .vert_region
                        .get(best_bvi)
                        .map(|s| s.as_str())
                        .unwrap_or(reg);
                    let best_bp_name = best_bp_id.map(|id| format!("{best_vreg}:{id}"));
                    for c in 0..3 {
                        if c == best_c || b_bary[c] >= 0.20 {
                            let cvi = btri[c];
                            if let Some(bp_id) = body_welded.vert_body_point_id.get(cvi).copied().flatten() {
                                let creg = body_welded
                                    .vert_region
                                    .get(cvi)
                                    .map(|s| s.as_str())
                                    .unwrap_or(reg);
                                record_bp(&mut all_outside_bps, bp_id, creg, depth_mm, &frame.clip_name, frame.frame_idx);
                                record_bp(&mut clip_acc.outside_bps, bp_id, creg, depth_mm, &frame.clip_name, frame.frame_idx);
                            }
                        }
                    }
                    let dw = DeepestWhere {
                        region: reg.to_string(),
                        clip: frame.clip_name.clone(),
                        frame: frame.frame_idx,
                        time_s: frame.time_s,
                        against: "body".to_string(),
                        point_m: [round4(p.x), round4(p.y), round4(p.z)],
                        body_point_id: best_bp_id,
                        body_point_name: best_bp_name,
                    };
                    if depth_mm > clip_acc.deepest_mm {
                        clip_acc.deepest_mm = depth_mm;
                        clip_acc.deepest_where = Some(dw.clone());
                    }
                    if depth_mm > body_deepest_mm {
                        body_deepest_mm = depth_mm;
                        body_deepest_where = Some(dw);
                    }
                }
            }

            // Check against each inner layer beneath this garment.
            for li in 0..n_layers {
                let l_grid = &frame_layer_grids[li];
                if let Some((sd_l, _, _, _, _)) = query_point_against_layer(p, q_b, n_b, sd_b, l_grid) {
                    layer_active[li][i] = true;
                    let sd_l_mm = sd_l * 1000.0;
                    if sd_l_mm < layer_min_mm[li][i] {
                        layer_min_mm[li][i] = sd_l_mm;
                    }
                    if sd_l_mm < eff_min_mm[i] {
                        eff_min_mm[i] = sd_l_mm;
                    }
                    if sd_l < -CONTACT_TOLERANCE_M {
                        layer_inside_flags[li][i] = true;
                        eff_inside_flags[i] = true;
                        clip_acc.vert_inside[i] = true;
                        clip_acc.layer_vert_inside[li][i] = true;
                        frame_layer_cnt[li] += 1;
                        vert_eff_in_frame = true;
                        let depth_mm = -sd_l_mm;
                        let dw = DeepestWhere {
                            region: reg.to_string(),
                            clip: frame.clip_name.clone(),
                            frame: frame.frame_idx,
                            time_s: frame.time_s,
                            against: inner_layers[li].0.clone(),
                            point_m: [round4(p.x), round4(p.y), round4(p.z)],
                            body_point_id: None,
                            body_point_name: None,
                        };
                        if depth_mm > clip_acc.deepest_mm {
                            clip_acc.deepest_mm = depth_mm;
                            clip_acc.deepest_where = Some(dw.clone());
                        }
                        if depth_mm > clip_acc.layer_deepest_mm[li] {
                            clip_acc.layer_deepest_mm[li] = depth_mm;
                            clip_acc.layer_deepest_where[li] = Some(dw.clone());
                        }
                        if depth_mm > layer_deepest_mm[li] {
                            layer_deepest_mm[li] = depth_mm;
                            layer_deepest_where[li] = Some(dw);
                        }
                    }
                }
            }
            if vert_eff_in_frame {
                frame_eff_cnt += 1;
            }
        }

        // Update single-frame simultaneous peak counts (body, overall, and each inner layer).
        if frame_eff_cnt > clip_acc.worst_sim.points_inside {
            clip_acc.worst_sim = WorstSimultaneous {
                points_inside: frame_eff_cnt,
                clip: frame.clip_name.clone(),
                frame: frame.frame_idx,
                time_s: frame.time_s,
            };
        }
        if frame_eff_cnt > eff_worst_sim.points_inside {
            eff_worst_sim = WorstSimultaneous {
                points_inside: frame_eff_cnt,
                clip: frame.clip_name.clone(),
                frame: frame.frame_idx,
                time_s: frame.time_s,
            };
        }
        if frame_body_cnt > clip_acc.body_worst_sim.points_inside {
            clip_acc.body_worst_sim = WorstSimultaneous {
                points_inside: frame_body_cnt,
                clip: frame.clip_name.clone(),
                frame: frame.frame_idx,
                time_s: frame.time_s,
            };
        }
        if frame_body_cnt > body_worst_sim.points_inside {
            body_worst_sim = WorstSimultaneous {
                points_inside: frame_body_cnt,
                clip: frame.clip_name.clone(),
                frame: frame.frame_idx,
                time_s: frame.time_s,
            };
        }
        for li in 0..n_layers {
            if frame_layer_cnt[li] > clip_acc.layer_worst_sim[li].points_inside {
                clip_acc.layer_worst_sim[li] = WorstSimultaneous {
                    points_inside: frame_layer_cnt[li],
                    clip: frame.clip_name.clone(),
                    frame: frame.frame_idx,
                    time_s: frame.time_s,
                };
            }
            if frame_layer_cnt[li] > layer_worst_sim[li].points_inside {
                layer_worst_sim[li] = WorstSimultaneous {
                    points_inside: frame_layer_cnt[li],
                    clip: frame.clip_name.clone(),
                    frame: frame.frame_idx,
                    time_s: frame.time_s,
                };
            }
        }

        if fi == 0 {
            let align_sum: f64 = (0..nv)
                .map(|i| g_norms[i].dot(rest_body_norms[i]))
                .sum();
            if align_sum < 0.0 {
                norm_sign = -1.0;
                for n in &mut g_norms {
                    *n = n.scale(-1.0);
                }
            }
            let mut outward_cnt = 0usize;
            for i in 0..nv {
                let d = g_norms[i].dot(rest_body_norms[i]);
                rest_norm_dot[i] = d;
                if d > 0.0 {
                    outward_cnt += 1;
                }
            }
            is_single_sided = nv > 0 && outward_cnt * 100 >= 75 * nv;
        }

        // Source B (Slice 63 round 2): detect body `_BODY_POINT` vertices poking strictly outside
        // the outer-facing garment sheet (catches body points poking between coarse garment verts).
        if !outer_tris.is_empty() && !body_welded.vert_body_point_id.is_empty() {
            let outer_grid = TriSpatialGrid::build(&g_verts, &outer_tris, 0.04);
            let mut b_norms = vec![Vec3::ZERO; n_body_verts];
            for &[a, b, c] in &body_welded.tris {
                let fn_v = b_verts[b].sub(b_verts[a]).cross(b_verts[c].sub(b_verts[a]));
                b_norms[a] = b_norms[a].add(fn_v);
                b_norms[b] = b_norms[b].add(fn_v);
                b_norms[c] = b_norms[c].add(fn_v);
            }
            for n in &mut b_norms {
                let l = n.length();
                if l > 1e-12 {
                    *n = n.scale(1.0 / l);
                }
            }
            const BPAD: f64 = 0.045;
            for bvi in 0..n_body_verts {
                let bv = b_verts[bvi];
                if bv.x < outer_grid.bounds.min.x - BPAD
                    || bv.x > outer_grid.bounds.max.x + BPAD
                    || bv.y < outer_grid.bounds.min.y - BPAD
                    || bv.y > outer_grid.bounds.max.y + BPAD
                    || bv.z < outer_grid.bounds.min.z - BPAD
                    || bv.z > outer_grid.bounds.max.z + BPAD
                {
                    continue;
                }
                let nb = b_norms[bvi];
                if nb.length_sq() < 0.25 {
                    continue;
                }
                if fi == 0 {
                    let out_hits = outer_grid.ray_hits(bv.sub(nb.scale(0.002)), nb, 0.085);
                    if out_hits.iter().any(|&(_, _, nd)| nd > 0.25) {
                        body_covered_at_rest[bvi] = true;
                    }
                }
                let (g_ti, q_g, n_g, g_bary, dist_g, on_boundary) = outer_grid.closest(bv);
                if dist_g > BPAD || on_boundary || n_g.dot(nb) < 0.40 {
                    continue;
                }
                let out_dist = bv.sub(q_g).dot(n_g);
                if out_dist <= CONTACT_TOLERANCE_M {
                    continue;
                }
                // Confirm with an inward ray along `-nb`: genuine poke-through hits the outward-facing
                // garment sheet right behind `bv`.
                let in_dir = nb.scale(-1.0);
                let in_hits = outer_grid.ray_hits(bv.add(nb.scale(0.0002)), in_dir, BPAD);
                let confirmed = in_hits
                    .iter()
                    .find(|&&(th, _, _)| th > 0.0007)
                    .is_some_and(|&(th, _, nd)| nd < -0.30 && th <= out_dist * 2.5 + 0.008);
                if !confirmed {
                    continue;
                }
                if fi > 0 && !body_covered_at_rest[bvi] && garment_welded.has_skin && body_welded.has_skin {
                    let gtri = outer_tris[g_ti];
                    let mut g_acc: [(u16, f64); 12] = [(0, 0.0); 12];
                    let mut g_len = 0usize;
                    for c in 0..3 {
                        let gw = g_bary[c];
                        if gw <= 1e-9 {
                            continue;
                        }
                        let js = garment_welded.joints[gtri[c]];
                        let ws = garment_welded.weights[gtri[c]];
                        for s in 0..4 {
                            let w = (ws[s] as f64) * gw;
                            if w <= 1e-6 {
                                continue;
                            }
                            let b = js[s];
                            if let Some(pos) = g_acc[..g_len].iter().position(|&(eb, _)| eb == b) {
                                g_acc[pos].1 += w;
                            } else if g_len < g_acc.len() {
                                g_acc[g_len] = (b, w);
                                g_len += 1;
                            }
                        }
                    }
                    let b_js = body_welded.joints[bvi];
                    let b_ws = body_welded.weights[bvi];
                    let mut l1 = 0.0_f64;
                    for &(b, wg) in &g_acc[..g_len] {
                        let mut wb = 0.0_f64;
                        for s in 0..4 {
                            if b_ws[s] > 1e-6 && b_js[s] == b {
                                wb += b_ws[s] as f64;
                            }
                        }
                        l1 += (wb - wg).abs();
                    }
                    for s in 0..4 {
                        let wb = b_ws[s] as f64;
                        if wb > 1e-6 && !g_acc[..g_len].iter().any(|&(eb, _)| eb == b_js[s]) {
                            l1 += wb;
                        }
                    }
                    if l1 >= 0.35 {
                        continue;
                    }
                }
                if fi == 0 {
                    body_covered_at_rest[bvi] = true;
                }
                if let Some(bp_id) = body_welded.vert_body_point_id[bvi] {
                    let vreg = body_welded
                        .vert_region
                        .get(bvi)
                        .map(|s| s.as_str())
                        .unwrap_or("torso");
                    let d_mm = out_dist * 1000.0;
                    record_bp(&mut all_outside_bps, bp_id, vreg, d_mm, &frame.clip_name, frame.frame_idx);
                    record_bp(&mut clip_acc.outside_bps, bp_id, vreg, d_mm, &frame.clip_name, frame.frame_idx);
                }
            }
        }

        // Groin check (anatomy=True).
        if groin_tracker.anatomy {
            let g_grid = if fi == 0 || groin_covers {
                Some(TriSpatialGrid::build(&g_verts, &garment_welded.tris, 0.04))
            } else {
                None
            };
            if fi == 0 {
                if let Some(ref gg) = g_grid {
                    groin_covers = groin_tracker.garment_covers_groin(gg, b_verts);
                }
            }
            if groin_covers {
                if let Some(ref gg) = g_grid {
                    let (g_in, gen_out, g_depth, g_pt, g_wbvi) = groin_tracker.check_frame(
                        b_verts,
                        frame.skin_mats.as_deref(),
                        &g_verts,
                        &garment_welded.tris,
                        gg,
                    );
                    for (vi, pen_mm, gv) in g_in {
                        groin_vert_inside[vi] = true;
                        // Nearest genital body vertex for `_BODY_POINT` reporting.
                        let mut best_bvi_opt: Option<usize> = None;
                        let mut best_d2 = f64::INFINITY;
                        for &gbvi in &groin_tracker.genital_vert_indices {
                            let d2 = b_verts[gbvi].sub(gv).length_sq();
                            if d2 < best_d2 {
                                best_d2 = d2;
                                best_bvi_opt = Some(gbvi);
                            }
                        }
                        if let Some(gbvi) = best_bvi_opt {
                            if let Some(bp_id) = body_welded.vert_body_point_id.get(gbvi).copied().flatten() {
                                let greg = body_welded
                                    .vert_region
                                    .get(gbvi)
                                    .map(|s| s.as_str())
                                    .unwrap_or("penis");
                                record_bp(&mut groin_violations_map, bp_id, greg, pen_mm, &frame.clip_name, frame.frame_idx);
                                record_bp(&mut clip_acc.groin_violations, bp_id, greg, pen_mm, &frame.clip_name, frame.frame_idx);
                            }
                        }
                    }
                    for (gbvi, poke_mm) in gen_out {
                        groin_gen_outside_set.insert(gbvi);
                        if let Some(bp_id) = body_welded.vert_body_point_id.get(gbvi).copied().flatten() {
                            let greg = body_welded
                                .vert_region
                                .get(gbvi)
                                .map(|s| s.as_str())
                                .unwrap_or("penis");
                            record_bp(&mut groin_violations_map, bp_id, greg, poke_mm, &frame.clip_name, frame.frame_idx);
                            record_bp(&mut clip_acc.groin_violations, bp_id, greg, poke_mm, &frame.clip_name, frame.frame_idx);
                            record_bp(&mut all_outside_bps, bp_id, greg, poke_mm, &frame.clip_name, frame.frame_idx);
                            record_bp(&mut clip_acc.outside_bps, bp_id, greg, poke_mm, &frame.clip_name, frame.frame_idx);
                        }
                    }
                    if g_depth > groin_deepest_mm {
                        groin_deepest_mm = g_depth;
                        groin_worst_clip = Some(frame.clip_name.clone());
                        groin_worst_frame = Some(frame.frame_idx);
                        groin_worst_pt = g_pt;
                        groin_worst_bvi = g_wbvi;
                    }
                }
            }
        }

        // Optional skin-between-points check: triangle centroid + 3 edge midpoints on triangles
        // close to the body (< 18 mm).
        let mut frame_chord_hits = 0usize;
        for &[i0, i1, i2] in &garment_welded.tris {
            if frame_sd_body[i0] > 0.018 && frame_sd_body[i1] > 0.018 && frame_sd_body[i2] > 0.018 {
                continue;
            }
            let v0 = g_verts[i0];
            let v1 = g_verts[i1];
            let v2 = g_verts[i2];
            let samples = [
                v0.add(v1).add(v2).scale(1.0 / 3.0),
                v0.add(v1).scale(0.5),
                v1.add(v2).scale(0.5),
                v2.add(v0).scale(0.5),
            ];
            for sp in samples {
                let (b_ti, _, _, _, sd_s) = b_grid.signed_distance_closed(sp);
                if sd_s < -CONTACT_TOLERANCE_M {
                    frame_chord_hits += 1;
                    let d_mm = -sd_s * 1000.0;
                    if d_mm > chord_deepest_mm {
                        chord_deepest_mm = d_mm;
                        chord_region = Some(
                            body_welded
                                .tri_region
                                .get(b_ti)
                                .cloned()
                                .unwrap_or_else(|| "torso".to_string()),
                        );
                        chord_clip = Some(frame.clip_name.clone());
                        chord_frame = Some(frame.frame_idx);
                    }
                }
            }
        }
        if frame_chord_hits > chord_inside_count {
            chord_inside_count = frame_chord_hits;
        }
    }

    let all_active = vec![true; nv];
    let body_points_inside = body_inside_flags.iter().filter(|&&b| b).count();
    let body_share = if nv > 0 {
        round4((body_points_inside as f64) / (nv as f64))
    } else {
        0.0
    };
    let against_body = LayerFitDetail {
        points_inside: body_points_inside,
        share_inside: body_share,
        deepest_mm: round3(body_deepest_mm),
        deepest_where: body_deepest_where.clone(),
        worst_simultaneous: Some(body_worst_sim),
        clearance_by_region: build_region_clearance_map(&body_min_mm, &vert_region_rest, &all_active),
    };

    let mut against_layers = Vec::with_capacity(n_layers);
    let mut overall_deepest_mm = body_deepest_mm;
    let mut overall_deepest_where = body_deepest_where;

    for li in 0..n_layers {
        let l_cnt = layer_inside_flags[li].iter().filter(|&&b| b).count();
        let l_share = if nv > 0 {
            round4((l_cnt as f64) / (nv as f64))
        } else {
            0.0
        };
        if layer_deepest_mm[li] > overall_deepest_mm {
            overall_deepest_mm = layer_deepest_mm[li];
            overall_deepest_where = layer_deepest_where[li].clone();
        }
        against_layers.push(LayerFitEntry {
            layer: inner_layers[li].0.clone(),
            points_inside: l_cnt,
            share_inside: l_share,
            deepest_mm: round3(layer_deepest_mm[li]),
            deepest_where: layer_deepest_where[li].clone(),
            worst_simultaneous: Some(layer_worst_sim[li].clone()),
            clearance_by_region: build_region_clearance_map(
                &layer_min_mm[li],
                &vert_region_rest,
                &layer_active[li],
            ),
        });
    }

    let groin_pts_in = groin_vert_inside.iter().filter(|&&b| b).count();
    let groin_gen_out = groin_gen_outside_set.len();
    if (groin_pts_in > 0 || groin_gen_out > 0) && groin_deepest_mm > overall_deepest_mm {
        overall_deepest_mm = groin_deepest_mm;
        let reg_name = if person_report.is_some_and(|r| r.sex == "male") {
            "penis".to_string()
        } else {
            "torso".to_string()
        };
        let g_bp_id = groin_worst_bvi
            .and_then(|bvi| body_welded.vert_body_point_id.get(bvi).copied().flatten());
        let g_bp_name = g_bp_id.map(|id| format!("{reg_name}:{id}"));
        overall_deepest_where = Some(DeepestWhere {
            region: reg_name,
            clip: groin_worst_clip.clone().unwrap_or_else(|| "rest".to_string()),
            frame: groin_worst_frame.unwrap_or(0),
            time_s: 0.0,
            against: "genital_envelope".to_string(),
            point_m: groin_worst_pt
                .map(|p| [round4(p.x), round4(p.y), round4(p.z)])
                .unwrap_or([0.0, 0.0, 0.0]),
            body_point_id: g_bp_id,
            body_point_name: g_bp_name,
        });
    }

    let total_inside = eff_inside_flags.iter().filter(|&&b| b).count();
    let total_share = if nv > 0 {
        round4((total_inside as f64) / (nv as f64))
    } else {
        0.0
    };

    let mut layer_order = Vec::with_capacity(over_names.len() + 2);
    layer_order.push("body".to_string());
    for n in over_names {
        if !layer_order.contains(n) {
            layer_order.push(n.clone());
        }
    }
    if !layer_order.iter().any(|n| n == garment_name) {
        layer_order.push(garment_name.to_string());
    }

    let outside_body_point_ids: Vec<u32> = all_outside_bps.keys().copied().collect();
    let outside_body_point_names: Vec<String> =
        all_outside_bps.values().map(|e| e.name.clone()).collect();
    let outside_body_points: Vec<OutsideBodyPoint> = all_outside_bps.into_values().collect();

    let groin_bp_ids: Vec<u32> = groin_violations_map.keys().copied().collect();
    let groin_bp_names: Vec<String> = groin_violations_map
        .values()
        .map(|e| e.name.clone())
        .collect();
    let groin_violations: Vec<OutsideBodyPoint> = groin_violations_map.into_values().collect();

    let by_clip: BTreeMap<String, ClipFitReport> = clip_accs
        .into_iter()
        .map(|(cname, acc)| {
            let pts_in = acc.vert_inside.iter().filter(|&&b| b).count();
            let body_pts_in = acc.body_vert_inside.iter().filter(|&&b| b).count();
            let clip_layers: Vec<ClipLayerFit> = (0..n_layers)
                .map(|li| ClipLayerFit {
                    layer: inner_layers[li].0.clone(),
                    points_inside: acc.layer_vert_inside[li].iter().filter(|&&b| b).count(),
                    worst_simultaneous: acc.layer_worst_sim[li].clone(),
                    deepest_mm: round3(acc.layer_deepest_mm[li]),
                    deepest_where: acc.layer_deepest_where[li].clone(),
                })
                .collect();
            let c_ids: Vec<u32> = acc.outside_bps.keys().copied().collect();
            let c_names: Vec<String> = acc.outside_bps.values().map(|e| e.name.clone()).collect();
            let c_pts: Vec<OutsideBodyPoint> = acc.outside_bps.into_values().collect();
            let c_groin: Vec<OutsideBodyPoint> = acc.groin_violations.into_values().collect();
            (
                cname,
                ClipFitReport {
                    frames_checked: acc.frames_checked,
                    points_inside: pts_in,
                    body_points_inside: body_pts_in,
                    worst_simultaneous: Some(acc.worst_sim),
                    body_worst_simultaneous: Some(acc.body_worst_sim),
                    against_layers: clip_layers,
                    deepest_mm: round3(acc.deepest_mm),
                    deepest_where: acc.deepest_where,
                    outside_body_point_ids: c_ids,
                    outside_body_point_names: c_names,
                    outside_body_points: c_pts,
                    groin_violations: c_groin,
                },
            )
        })
        .collect();
    let rest_points_inside = by_clip.get("rest").map_or(0, |c| c.points_inside);

    GarmentFitReport {
        garment: garment_name.to_string(),
        layer_order,
        over: over_names.to_vec(),
        total_points: nv,
        frames_checked: frames.len(),
        sampling: SAMPLING_POLICY.to_string(),
        points_inside: total_inside,
        rest_points_inside,
        worst_simultaneous: Some(eff_worst_sim),
        share_inside: total_share,
        deepest_mm: round3(overall_deepest_mm),
        deepest_where: overall_deepest_where,
        groin: GroinFitReport {
            covers_groin: groin_covers,
            anatomy: groin_tracker.anatomy,
            points_inside: groin_pts_in,
            genital_points_outside: groin_gen_out,
            deepest_mm: round3(groin_deepest_mm),
            worst_clip: if groin_pts_in > 0 || groin_gen_out > 0 {
                groin_worst_clip
            } else {
                None
            },
            worst_frame: if groin_pts_in > 0 || groin_gen_out > 0 {
                groin_worst_frame
            } else {
                None
            },
            outside_body_point_ids: groin_bp_ids,
            outside_body_point_names: groin_bp_names,
            violations: groin_violations,
        },
        clearance_by_region: build_region_clearance_map(&eff_min_mm, &vert_region_rest, &all_active),
        against_body,
        against_layers,
        skin_between_points: SkinBetweenPointsReport {
            method: "edge_midpoints_and_centroids".to_string(),
            samples_inside: chord_inside_count,
            deepest_mm: round3(chord_deepest_mm),
            region: if chord_inside_count > 0 { chord_region } else { None },
            clip: if chord_inside_count > 0 { chord_clip } else { None },
            frame: if chord_inside_count > 0 { chord_frame } else { None },
        },
        outside_body_point_ids,
        outside_body_point_names,
        outside_body_points,
        by_clip,
        panel_coverage: None,
        push: None,
        seat: None,
        ground: None,
        ground_mm_left_right: BTreeMap::new(),
        fingerprint: None,
        by_key: BTreeMap::new(),
        hidden_triangles: 0,
    }
}

// =========================================================================
// Shared body-region / `_BODY_POINT` selector & open-panel coverage (Items 4 & 6)
// =========================================================================

/// Resolve a list of region names / group aliases (e.g. `"back"`, `"shoulders"`, `"torso"`,
/// `"pelvis"`, `"thighs"`, `"arms"`, `"hands"`, `"feet"`, `"shoulder_l"`) and/or explicit
/// `_BODY_POINT` IDs into a boolean mask over `body_welded.rest_verts`.
pub(crate) fn resolve_body_vert_mask(
    body_welded: &WeldedSkinnedMesh,
    skel: Option<&Skeleton>,
    selectors: &[String],
    explicit_bps: &[u32],
) -> Vec<bool> {
    let n = body_welded.rest_verts.len();
    let mut mask = vec![false; n];
    if selectors.is_empty() && explicit_bps.is_empty() {
        return mask;
    }

    let mut b_norms = vec![Vec3::ZERO; n];
    for &[a, b, c] in &body_welded.tris {
        let fn_v = body_welded.rest_verts[b]
            .sub(body_welded.rest_verts[a])
            .cross(body_welded.rest_verts[c].sub(body_welded.rest_verts[a]));
        b_norms[a] = b_norms[a].add(fn_v);
        b_norms[b] = b_norms[b].add(fn_v);
        b_norms[c] = b_norms[c].add(fn_v);
    }
    for vn in &mut b_norms {
        let l = vn.length();
        if l > 1e-12 {
            *vn = vn.scale(1.0 / l);
        }
    }

    let mut y_min = f64::INFINITY;
    let mut y_max = f64::NEG_INFINITY;
    for &v in &body_welded.rest_verts {
        y_min = y_min.min(v.y);
        y_max = y_max.max(v.y);
    }
    let h = (y_max - y_min).max(0.5);
    let bone_y = |name: &str, frac: f64| -> f64 {
        skel.and_then(|s| s.bones.iter().find(|b| b.name == name))
            .map(|b| b.head.y)
            .unwrap_or(y_min + frac * h)
    };
    let bone_abs_x = |name: &str, frac: f64| -> f64 {
        skel.and_then(|s| s.bones.iter().find(|b| b.name == name))
            .map(|b| b.head.x.abs())
            .unwrap_or(frac * h)
    };
    let sh_y = bone_y("LeftUpperArm", 0.81);
    let sh_x = bone_abs_x("LeftUpperArm", 0.11);
    let pel_y = bone_y("Hips", 0.52);
    let hip_y = bone_y("LeftUpperLeg", 0.49);
    let ankle_y = bone_y("LeftFoot", 0.055);

    let bp_set: BTreeSet<u32> = explicit_bps.iter().copied().collect();
    let sel_lower: Vec<String> = selectors.iter().map(|s| s.trim().to_ascii_lowercase()).collect();

    for i in 0..n {
        if !bp_set.is_empty()
            && body_welded
                .vert_body_point_id
                .get(i)
                .copied()
                .flatten()
                .is_some_and(|bp| bp_set.contains(&bp))
        {
            mask[i] = true;
            continue;
        }
        let v = body_welded.rest_verts[i];
        let vn = b_norms[i];
        let reg = body_welded
            .vert_region
            .get(i)
            .map(|s| s.as_str())
            .unwrap_or("torso");

        for s in &sel_lower {
            let hit = match s.as_str() {
                "all" | "body" => true,
                "torso" => matches!(
                    reg,
                    "torso" | "belly" | "chest_l" | "chest_r" | "breast_l" | "breast_r" | "buttock_l" | "buttock_r"
                ),
                "back" => {
                    matches!(reg, "torso" | "buttock_l" | "buttock_r") && vn.z < -0.15
                }
                "front" | "chest" => {
                    matches!(reg, "torso" | "belly" | "chest_l" | "chest_r" | "breast_l" | "breast_r")
                        && vn.z > 0.15
                }
                "shoulders" | "shoulder" => {
                    matches!(reg, "torso" | "upperarm_l" | "upperarm_r")
                        && v.y >= sh_y - 0.055 * h
                        && v.x.abs() <= sh_x + 0.045 * h
                }
                "shoulder_l" => {
                    matches!(reg, "torso" | "upperarm_l")
                        && v.y >= sh_y - 0.055 * h
                        && v.x > 0.02 * h
                        && v.x <= sh_x + 0.045 * h
                }
                "shoulder_r" => {
                    matches!(reg, "torso" | "upperarm_r")
                        && v.y >= sh_y - 0.055 * h
                        && v.x < -0.02 * h
                        && v.x >= -(sh_x + 0.045 * h)
                }
                "pelvis" | "hips" => {
                    matches!(reg, "buttock_l" | "buttock_r" | "penis")
                        || body_welded.is_genital_vert.get(i).copied().unwrap_or(false)
                        || (matches!(reg, "torso" | "belly") && v.y <= pel_y + 0.07 * h)
                        || (matches!(reg, "thigh_l" | "thigh_r") && v.y >= hip_y - 0.04 * h)
                }
                "groin" | "genitals" => {
                    reg == "penis" || body_welded.is_genital_vert.get(i).copied().unwrap_or(false)
                }
                "waist" => {
                    matches!(reg, "torso" | "belly")
                        && v.y >= pel_y - 0.02 * h
                        && v.y <= pel_y + 0.14 * h
                }
                "breasts" | "breast" => matches!(reg, "breast_l" | "breast_r"),
                "buttocks" | "buttock" => matches!(reg, "buttock_l" | "buttock_r"),
                "thighs" | "thigh" => matches!(reg, "thigh_l" | "thigh_r"),
                "shins" | "shin" | "calves" | "calf" => matches!(reg, "shin_l" | "shin_r"),
                "ankles" | "ankle" => {
                    matches!(reg, "shin_l" | "shin_r") && v.y <= ankle_y + 0.08 * h
                }
                "legs" | "leg" => matches!(reg, "thigh_l" | "thigh_r" | "shin_l" | "shin_r"),
                "feet" | "foot" => reg == "foot_l" || reg == "foot_r" || reg.starts_with("toe"),
                "foot_l" => reg == "foot_l" || (reg.starts_with("toe") && reg.ends_with("_l")),
                "foot_r" => reg == "foot_r" || (reg.starts_with("toe") && reg.ends_with("_r")),
                "arms" | "arm" => matches!(reg, "upperarm_l" | "upperarm_r" | "forearm_l" | "forearm_r"),
                "upperarms" | "upperarm" => matches!(reg, "upperarm_l" | "upperarm_r"),
                "forearms" | "forearm" => matches!(reg, "forearm_l" | "forearm_r"),
                "hands" | "hand" => reg == "hand_l" || reg == "hand_r" || reg.starts_with("finger"),
                "hand_l" => reg == "hand_l" || (reg.starts_with("finger") && reg.ends_with("_l")),
                "hand_r" => reg == "hand_r" || (reg.starts_with("finger") && reg.ends_with("_r")),
                "head" => matches!(reg, "head" | "jaw" | "nose" | "mouth" | "ear_l" | "ear_r"),
                "ears" | "ear" => matches!(reg, "ear_l" | "ear_r"),
                other => reg == other,
            };
            if hit {
                mask[i] = true;
                break;
            }
        }
    }
    mask
}

/// Evaluate open-panel coverage (Item 6): check which covered body points cross to the wrong side
/// of the open sheet within its interior boundary, keeping points that pass beyond its perimeter
/// edge cleanly apart.
fn measure_open_panel_coverage(
    part_name: &str,
    spec: &PanelCoverSpec,
    body_welded: &WeldedSkinnedMesh,
    garment_welded: &WeldedSkinnedMesh,
    skel: Option<&Skeleton>,
    frames: &[SampledFrame],
    body_grid_rest: &TriSpatialGrid,
) -> OpenPanelCoverageReport {
    let target_mask = resolve_body_vert_mask(
        body_welded,
        skel,
        &spec.covers,
        &spec.cover_body_points,
    );
    let target_indices: Vec<usize> = target_mask
        .iter()
        .enumerate()
        .filter_map(|(i, &m)| if m { Some(i) } else { None })
        .collect();
    let want_inside = spec.side.trim().to_ascii_lowercase() != "outside";
    let outer_tris = garment_welded.outer_tris_against_body(body_grid_rest);

    struct ClipCovAcc {
        frames_checked: usize,
        crossings: BTreeMap<u32, OutsideBodyPoint>,
        beyond_edge: BTreeSet<u32>,
        deepest_mm: f64,
    }
    let mut clip_accs: BTreeMap<String, ClipCovAcc> = BTreeMap::new();
    let mut all_crossings: BTreeMap<u32, OutsideBodyPoint> = BTreeMap::new();
    let mut all_beyond: BTreeSet<u32> = BTreeSet::new();
    let mut deepest_mm = 0.0_f64;

    if !outer_tris.is_empty() && !target_indices.is_empty() {
        for (fi, frame) in frames.iter().enumerate() {
            let acc = clip_accs
                .entry(frame.clip_name.clone())
                .or_insert_with(|| ClipCovAcc {
                    frames_checked: 0,
                    crossings: BTreeMap::new(),
                    beyond_edge: BTreeSet::new(),
                    deepest_mm: 0.0,
                });
            acc.frames_checked += 1;

            let g_verts = garment_welded.pose_verts(frame.skin_mats.as_deref());
            let panel_grid = TriSpatialGrid::build(&g_verts, &outer_tris, 0.04);
            let b_verts_owned;
            let b_verts: &[Vec3] = if fi == 0 && frame.skin_mats.is_none() {
                &body_welded.rest_verts
            } else {
                b_verts_owned = body_welded.pose_verts(frame.skin_mats.as_deref());
                &b_verts_owned
            };
            const EDGE_PAD: f64 = 0.085;

            for &bvi in &target_indices {
                let bv = b_verts[bvi];
                let bp_id = body_welded
                    .vert_body_point_id
                    .get(bvi)
                    .copied()
                    .flatten()
                    .unwrap_or(bvi as u32);
                if bv.x < panel_grid.bounds.min.x - EDGE_PAD
                    || bv.x > panel_grid.bounds.max.x + EDGE_PAD
                    || bv.y < panel_grid.bounds.min.y - EDGE_PAD
                    || bv.y > panel_grid.bounds.max.y + EDGE_PAD
                    || bv.z < panel_grid.bounds.min.z - EDGE_PAD
                    || bv.z > panel_grid.bounds.max.z + EDGE_PAD
                {
                    acc.beyond_edge.insert(bp_id);
                    all_beyond.insert(bp_id);
                    continue;
                }
                let (_, q_g, n_g, _, dist_g, on_boundary) = panel_grid.closest(bv);
                let sd = bv.sub(q_g).dot(n_g);
                if on_boundary || dist_g > EDGE_PAD || sd.abs() < 0.55 * dist_g {
                    acc.beyond_edge.insert(bp_id);
                    all_beyond.insert(bp_id);
                    continue;
                }
                let wrong_depth = if want_inside { sd } else { -sd };
                if wrong_depth > CONTACT_TOLERANCE_M {
                    let ray_dir = if want_inside { n_g.scale(-1.0) } else { n_g };
                    let orig = bv.sub(ray_dir.scale(0.0002));
                    let hits = panel_grid.ray_hits(orig, ray_dir, wrong_depth + 0.012);
                    let confirmed = hits
                        .iter()
                        .any(|&(th, _, _)| th > 0.0004 && (th - wrong_depth).abs() <= 0.008);
                    if !confirmed {
                        continue;
                    }
                    let d_mm = round3(wrong_depth * 1000.0);
                    let vreg = body_welded
                        .vert_region
                        .get(bvi)
                        .map(|s| s.as_str())
                        .unwrap_or("torso");
                    let name = format!("{vreg}:{bp_id}");
                    if d_mm > deepest_mm {
                        deepest_mm = d_mm;
                    }
                    if d_mm > acc.deepest_mm {
                        acc.deepest_mm = d_mm;
                    }
                    let rec = OutsideBodyPoint {
                        id: bp_id,
                        name,
                        region: vreg.to_string(),
                        depth_mm: d_mm,
                        clip: frame.clip_name.clone(),
                        frame: frame.frame_idx,
                    };
                    let e_all = all_crossings.entry(bp_id).or_insert_with(|| rec.clone());
                    if d_mm > e_all.depth_mm {
                        *e_all = rec.clone();
                    }
                    let e_clip = acc.crossings.entry(bp_id).or_insert(rec.clone());
                    if d_mm > e_clip.depth_mm {
                        *e_clip = rec;
                    }
                }
            }
        }
    }

    let crossing_body_point_ids: Vec<u32> = all_crossings.keys().copied().collect();
    let crossing_body_point_names: Vec<String> =
        all_crossings.values().map(|e| e.name.clone()).collect();
    let crossings: Vec<OutsideBodyPoint> = all_crossings.into_values().collect();
    let by_clip: BTreeMap<String, ClipPanelCoverage> = clip_accs
        .into_iter()
        .map(|(cname, acc)| {
            let ids: Vec<u32> = acc.crossings.keys().copied().collect();
            let names: Vec<String> = acc.crossings.values().map(|e| e.name.clone()).collect();
            let list: Vec<OutsideBodyPoint> = acc.crossings.into_values().collect();
            (
                cname,
                ClipPanelCoverage {
                    frames_checked: acc.frames_checked,
                    crossings_count: list.len(),
                    beyond_edge_count: acc.beyond_edge.len(),
                    deepest_mm: round3(acc.deepest_mm),
                    crossing_body_point_ids: ids,
                    crossing_body_point_names: names,
                    crossings: list,
                },
            )
        })
        .collect();

    OpenPanelCoverageReport {
        part: part_name.to_string(),
        covers: spec.covers.clone(),
        side: if want_inside {
            "inside".to_string()
        } else {
            "outside".to_string()
        },
        target_body_points: target_indices.len(),
        crossings_count: crossings.len(),
        beyond_edge_count: all_beyond.len(),
        deepest_mm: round3(deepest_mm),
        crossing_body_point_ids,
        crossing_body_point_names,
        crossings,
        by_clip,
    }
}

// =========================================================================
// Public standalone `p.fit(garment, clips=..., over=...)` entry point
// =========================================================================

/// Measure fit for a single garment `Part` against a person `body` + `skel` (and optional `over`
/// inner layers and `clips`), returning the exact same `GarmentFitReport` schema that
/// `report["apparel"]["fit"]` emits.
pub fn evaluate_garment_fit(
    body: &Part,
    skel: &Skeleton,
    garment: &Part,
    over: &[Part],
    clips: &[Clip],
) -> Result<(GarmentFitReport, f64), String> {
    evaluate_garment_fit_with_cover(body, skel, garment, over, clips, None)
}

pub fn evaluate_garment_fit_with_cover(
    body: &Part,
    skel: &Skeleton,
    garment: &Part,
    over: &[Part],
    clips: &[Clip],
    panel_cover: Option<&PanelCoverSpec>,
) -> Result<(GarmentFitReport, f64), String> {
    evaluate_garment_fit_full(body, skel, garment, over, clips, panel_cover, None)
}

/// Full standalone `p.fit(...)` entry point supporting `over=`, `clips=`, open-panel `covers=`/`side=`,
/// and moving-seat probing (`seat=`/`anchor=`/`seat_point=`, Item 16).
pub fn evaluate_garment_fit_full(
    body: &Part,
    skel: &Skeleton,
    garment: &Part,
    over: &[Part],
    clips: &[Clip],
    panel_cover: Option<&PanelCoverSpec>,
    seat_override: Option<&AttachmentSeatSpec>,
) -> Result<(GarmentFitReport, f64), String> {
    let t0 = Instant::now();
    let person_report: Option<PersonReport> = match &body.primitive {
        Primitive::Cage(cage) => cage.person_meta.as_deref().cloned(),
        _ => None,
    };

    // Determine effective inner layers: explicit `over` wins; else use stored `garment.game.apparel_over`.
    let (eff_over_parts, eff_over_names): (Vec<Part>, Vec<String>) = if !over.is_empty() {
        let names = over
            .iter()
            .enumerate()
            .map(|(i, p)| p.name.clone().unwrap_or_else(|| format!("layer_{i}")))
            .collect();
        (over.to_vec(), names)
    } else if let Some(ref meta) = garment.game.apparel_over {
        (meta.over_parts.clone(), meta.over_names.clone())
    } else {
        (Vec::new(), Vec::new())
    };

    // Effective seat spec: explicit `seat=` on `p.fit` wins; else stored `garment.game.apparel_over.attachment`.
    let eff_seat: Option<AttachmentSeatSpec> = seat_override.cloned().or_else(|| {
        garment
            .game
            .apparel_over
            .as_deref()
            .and_then(|m| m.attachment.clone())
    });

    // Build a temporary minimal Asset + SceneMesh so skin weights resolve identically to full builds.
    let body_name = body.name.clone().unwrap_or_else(|| "person_body".to_string());
    let g_name = garment.name.clone().unwrap_or_else(|| "garment".to_string());

    let mut children: Vec<SceneNode> = Vec::with_capacity(eff_over_parts.len() + 4);
    children.push(SceneNode::Skeleton(skel.clone()));
    children.push(SceneNode::Part(body.clone()));
    let mut added_names: BTreeSet<String> = BTreeSet::new();
    added_names.insert(body_name.clone());
    for (i, lp) in eff_over_parts.iter().enumerate() {
        let mut lcopy = lp.clone();
        if lcopy.name.is_none() {
            lcopy.name = Some(eff_over_names[i].clone());
        }
        if let Some(ref n) = lcopy.name {
            added_names.insert(n.clone());
        }
        children.push(SceneNode::Part(lcopy));
    }
    let mut seat_mesh_names: Vec<String> = Vec::new();
    if let Some(ref sp) = eff_seat {
        if sp.seat_parts.is_empty() {
            seat_mesh_names.push(sp.seat_part.clone());
        } else {
            for (si, spart) in sp.seat_parts.iter().enumerate() {
                let sname = spart
                    .name
                    .clone()
                    .unwrap_or_else(|| format!("{}_seat_{si}", sp.seat_part));
                seat_mesh_names.push(sname.clone());
                if !added_names.contains(&sname) && sname != g_name {
                    let mut scopy = spart.clone();
                    scopy.name = Some(sname.clone());
                    added_names.insert(sname);
                    children.push(SceneNode::Part(scopy));
                }
            }
        }
    }
    let mut gcopy = garment.clone();
    if gcopy.name.is_none() {
        gcopy.name = Some(g_name.clone());
    }
    children.push(SceneNode::Part(gcopy));

    let temp_asset = Asset::new("fit_eval".to_string(), children, None, None)?
        .with_style(crate::style::StyleKind::Neutral)
        .with_clips(clips.to_vec())?;

    let scene = temp_asset.build_scene_mesh();
    let body_pm = scene
        .meshes
        .iter()
        .find(|m| m.name == body_name)
        .or_else(|| scene.meshes.first())
        .ok_or_else(|| "fit: body mesh missing".to_string())?;
    let garment_pm = scene
        .meshes
        .iter()
        .rev()
        .find(|m| m.name == g_name)
        .ok_or_else(|| "fit: garment mesh missing".to_string())?;

    let body_welded = WeldedSkinnedMesh::from_part_mesh(body_pm, person_report.as_ref());
    let garment_welded = WeldedSkinnedMesh::from_part_mesh(garment_pm, None);
    let skel_ref = scene.skeletons.first().unwrap_or(skel);
    let frames = build_sampled_frames(Some(skel_ref), clips);
    let body_grid_rest = TriSpatialGrid::build(&body_welded.rest_verts, &body_welded.tris, 0.045);

    let mut inner_welded_list: Vec<(String, WeldedSkinnedMesh, Vec<[usize; 3]>)> =
        Vec::with_capacity(eff_over_names.len());
    let mut layer_fps: BTreeMap<String, String> = BTreeMap::new();
    for lname in &eff_over_names {
        if let Some(lpm) = scene.meshes.iter().find(|m| m.name == *lname) {
            layer_fps.insert(lname.clone(), fingerprint_part_mesh(lpm, None));
            let lw = WeldedSkinnedMesh::from_part_mesh(lpm, None);
            let outer_tris = lw.outer_tris_against_body(&body_grid_rest);
            inner_welded_list.push((lname.clone(), lw, outer_tris));
        }
    }

    let inner_refs: Vec<(String, &WeldedSkinnedMesh, Vec<[usize; 3]>)> = inner_welded_list
        .iter()
        .map(|(n, w, ot)| (n.clone(), w, ot.clone()))
        .collect();

    let mut report = measure_garment_fit_core(
        &g_name,
        &eff_over_names,
        &body_welded,
        &garment_welded,
        &inner_refs,
        person_report.as_ref(),
        Some(skel_ref),
        &frames,
        &body_grid_rest,
    );
    let body_mesh_idx_opt = scene.meshes.iter().position(|m| m.name == body_name);
    let garment_mesh_idx_opt = scene.meshes.iter().position(|m| m.name == g_name);
    if let Some(gmi) = garment_mesh_idx_opt {
        report.hidden_triangles = crate::hide_mask::hidden_triangle_count_for_part(&scene, gmi);
    }
    if !body_pm.morph_targets.is_empty() && !garment_pm.morph_targets.is_empty() {
        let inner_key_refs: Vec<(String, &PartMesh, &WeldedSkinnedMesh, Vec<[usize; 3]>)> =
            inner_welded_list
                .iter()
                .filter_map(|(n, w, ot)| {
                    scene
                        .meshes
                        .iter()
                        .find(|m| m.name == *n)
                        .map(|lpm| (n.clone(), lpm, w, ot.clone()))
                })
                .collect();
        let hidden_body = body_mesh_idx_opt
            .map(|bmi| crate::hide_mask::hidden_tri_mask_for_mesh(&scene, bmi))
            .unwrap_or_default();
        let hidden_garment = garment_mesh_idx_opt
            .map(|gmi| crate::hide_mask::hidden_tri_mask_for_mesh(&scene, gmi));
        let mut key_grid_cache: HashMap<String, TriSpatialGrid> = HashMap::new();
        report.by_key = crate::apparel_keys::compute_garment_key_fit(
            body_pm,
            &body_welded,
            &body_grid_rest,
            garment_pm,
            &garment_welded,
            &inner_key_refs,
            &hidden_body,
            hidden_garment.as_deref(),
            &mut key_grid_cache,
        );
    }
    let eff_cover = panel_cover.or_else(|| {
        garment
            .game
            .apparel_over
            .as_deref()
            .and_then(|m| m.panel_cover.as_ref())
    });
    if let Some(cov_spec) = eff_cover {
        report.panel_coverage = Some(measure_open_panel_coverage(
            &g_name,
            cov_spec,
            &body_welded,
            &garment_welded,
            Some(skel_ref),
            &frames,
            &body_grid_rest,
        ));
    }
    report.push = garment
        .game
        .apparel_over
        .as_deref()
        .and_then(|m| m.push_report.clone());
    // Slice 63 round 4 (item 16): moving seat probe in standalone `p.fit(...)`.
    if let Some(ref sp) = eff_seat {
        let seat_pm_opt = if sp.seat_part == "body" || sp.seat_part == body_name {
            Some(body_pm)
        } else {
            seat_mesh_names
                .iter()
                .find_map(|sn| scene.meshes.iter().find(|m| m.name == *sn))
                .or_else(|| scene.meshes.iter().find(|m| m.name == sp.seat_part))
        };
        if let Some(seat_pm) = seat_pm_opt {
            let seat_w = WeldedSkinnedMesh::from_part_mesh(seat_pm, None);
            report.seat = measure_attachment_slip(
                &g_name,
                sp,
                &garment_welded,
                &seat_w,
                Some(skel_ref),
                clips,
                &frames,
            );
        }
    }
    // Slice 63 round 4 (item 17): bare vs dressed sole ground check for footwear / sole trim.
    let g_wearable_name = garment
        .game
        .apparel_over
        .as_deref()
        .and_then(|m| m.wearable_mesh.as_deref());
    if is_footwear_part_mesh(garment_pm, g_wearable_name, &garment_welded, Some(skel_ref)) {
        let g_rep = measure_shoe_ground_check(
            &body_welded,
            &[(garment_pm, g_wearable_name, &garment_welded)],
            Some(skel_ref),
            clips,
        );
        report.ground_mm_left_right = g_rep.ground_mm_left_right.clone();
        report.ground = Some(g_rep);
    }
    let mut clip_fps: BTreeMap<String, String> = BTreeMap::new();
    for c in clips {
        clip_fps.insert(c.name.clone(), fingerprint_clip(c));
    }
    report.fingerprint = Some(FitFingerprint {
        version: FIT_FINGERPRINT_VERSION,
        body: fingerprint_part_mesh(body_pm, person_report.as_ref()),
        skeleton: fingerprint_skeleton(Some(skel_ref)),
        garment: fingerprint_part_mesh(garment_pm, None),
        layers: layer_fps,
        clips: clip_fps,
    });
    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
    Ok((report, elapsed_ms))
}

// =========================================================================
// Asset build check integration (`run_checks` & `floating_parts` cluster join)
// =========================================================================

struct FollowSkinPartInfo {
    name: String,
    over_names: Vec<String>,
}

fn collect_person_and_garments(asset: &Asset) -> (Option<(String, PersonReport)>, Vec<FollowSkinPartInfo>) {
    let mut person_body: Option<(String, PersonReport)> = None;
    let mut garments: Vec<FollowSkinPartInfo> = Vec::new();
    fn walk(
        nodes: &[SceneNode],
        person_body: &mut Option<(String, PersonReport)>,
        garments: &mut Vec<FollowSkinPartInfo>,
    ) {
        for n in nodes {
            match n {
                SceneNode::Part(p) => {
                    if let Primitive::Cage(ref cage) = p.primitive {
                        if let Some(ref meta) = cage.person_meta {
                            if person_body.is_none() {
                                let bname = p.name.clone().unwrap_or_else(|| "person_body".to_string());
                                *person_body = Some((bname, (**meta).clone()));
                            }
                        }
                    }
                    if p.game.follow_skin.is_some() {
                        if let Some(ref gname) = p.name {
                            let over_names = p
                                .game
                                .apparel_over
                                .as_ref()
                                .map(|m| m.over_names.clone())
                                .unwrap_or_default();
                            garments.push(FollowSkinPartInfo {
                                name: gname.clone(),
                                over_names,
                            });
                        }
                    }
                }
                SceneNode::Group(g) => walk(&g.children, person_body, garments),
                _ => {}
            }
        }
    }
    walk(&asset.children, &mut person_body, &mut garments);
    (person_body, garments)
}

/// Merge `floating_parts` contact clusters for layered garments bound with `over=...` when the
/// outer garment sits within 25 mm of its inner layer(s) (extending slice 61's body-only join).
pub fn join_clusters_by_apparel_layers(
    asset: &Asset,
    scene: &SceneMesh,
    clusters: Vec<ClusterInfo>,
) -> Vec<ClusterInfo> {
    if clusters.len() <= 1 {
        return clusters;
    }
    let (_, garments) = collect_person_and_garments(asset);
    let layered: Vec<&FollowSkinPartInfo> = garments
        .iter()
        .filter(|g| !g.over_names.is_empty())
        .collect();
    if layered.is_empty() {
        return clusters;
    }

    const MAX_LAYER_GAP_M: f64 = 0.030;
    let gap_sq = MAX_LAYER_GAP_M * MAX_LAYER_GAP_M;
    let name_to_mesh: HashMap<&str, &PartMesh> = scene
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

    for g in layered {
        let Some(&g_ci) = part_to_cluster.get(g.name.as_str()) else {
            continue;
        };
        let Some(&g_mesh) = name_to_mesh.get(g.name.as_str()) else {
            continue;
        };
        for inner_name in &g.over_names {
            let Some(&i_ci) = part_to_cluster.get(inner_name.as_str()) else {
                continue;
            };
            let ra = find_root(&mut parent, g_ci);
            let rb = find_root(&mut parent, i_ci);
            if ra == rb {
                continue;
            }
            let Some(&i_mesh) = name_to_mesh.get(inner_name.as_str()) else {
                continue;
            };
            // Quick AABB gap check.
            let dx = (g_mesh.bounds.min.x - i_mesh.bounds.max.x)
                .max(i_mesh.bounds.min.x - g_mesh.bounds.max.x)
                .max(0.0);
            let dy = (g_mesh.bounds.min.y - i_mesh.bounds.max.y)
                .max(i_mesh.bounds.min.y - g_mesh.bounds.max.y)
                .max(0.0);
            let dz = (g_mesh.bounds.min.z - i_mesh.bounds.max.z)
                .max(i_mesh.bounds.min.z - g_mesh.bounds.max.z)
                .max(0.0);
            if dx * dx + dy * dy + dz * dz > gap_sq {
                continue;
            }
            // Sample vertices of outer garment against inner garment triangles.
            let step_g = (g_mesh.triangles.len() / 200).max(1);
            let step_i = (i_mesh.triangles.len() / 400).max(1);
            let mut close = false;
            'outer: for tg in g_mesh.triangles.iter().step_by(step_g) {
                let p = tg.v[0];
                for ti in i_mesh.triangles.iter().step_by(step_i) {
                    let (q, _) = closest_point_on_tri(p, ti.v[0], ti.v[1], ti.v[2]);
                    if q.sub(p).length_sq() <= gap_sq {
                        close = true;
                        break 'outer;
                    }
                }
            }
            if close {
                parent[ra] = rb;
            }
        }
    }

    let mut merged: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    for (ci, cl) in clusters.iter().enumerate() {
        let r = find_root(&mut parent, ci);
        merged.entry(r).or_default().extend(cl.parts.iter().cloned());
    }
    if merged.len() == nc {
        return clusters;
    }
    let mut out: Vec<ClusterInfo> = merged
        .into_values()
        .map(|mut parts| {
            parts.sort();
            ClusterInfo {
                parts,
                nearest_cluster_distance_m: 0.0,
            }
        })
        .collect();
    out.sort_by(|a, b| b.parts.len().cmp(&a.parts.len()).then_with(|| a.parts.cmp(&b.parts)));
    out
}

/// Classify a wearable part's material stiffness for Item 5 distortion reporting.
pub(crate) fn classify_part_stiffness(pm: &PartMesh) -> &'static str {
    use crate::material::BaseMaterial;
    let mut has_rigid = false;
    let mut has_stiff = false;
    let mut has_cloth = false;
    for mat in &pm.materials {
        match mat.base {
            BaseMaterial::CastIron
            | BaseMaterial::Steel
            | BaseMaterial::Brass
            | BaseMaterial::Copper
            | BaseMaterial::Granite
            | BaseMaterial::Sandstone
            | BaseMaterial::Limestone
            | BaseMaterial::Slate
            | BaseMaterial::Brick
            | BaseMaterial::Terracotta
            | BaseMaterial::GlazedCeramic
            | BaseMaterial::Glass
            | BaseMaterial::FrostedGlass
            | BaseMaterial::Oak
            | BaseMaterial::Pine
            | BaseMaterial::WeatheredWood
            | BaseMaterial::Bark => has_rigid = true,
            BaseMaterial::Leather => has_stiff = true,
            BaseMaterial::Cloth
            | BaseMaterial::Linen
            | BaseMaterial::Silk
            | BaseMaterial::Wool
            | BaseMaterial::Canvas
            | BaseMaterial::Burlap => has_cloth = true,
            _ => {}
        }
    }
    if has_rigid {
        return "rigid";
    }
    if has_stiff {
        return "stiff";
    }
    if has_cloth {
        return "cloth";
    }
    let low = pm.name.to_ascii_lowercase();
    if low.contains("brooch")
        || low.contains("buckle")
        || low.contains("clasp")
        || low.contains("pin")
        || low.contains("ring")
        || low.contains("blade")
        || low.contains("knife")
        || low.contains("metal")
    {
        return "rigid";
    }
    if low.contains("leather")
        || low.contains("boot")
        || low.contains("shoe")
        || low.contains("belt")
        || low.contains("strap")
        || low.contains("sheath")
        || low.contains("pouch")
    {
        return "stiff";
    }
    "cloth"
}

fn is_single_bone_skinned(welded: &WeldedSkinnedMesh) -> bool {
    if !welded.has_skin || welded.joints.is_empty() {
        return false;
    }
    let first = welded.joints[0][0];
    for i in 0..welded.joints.len() {
        let j = welded.joints[i];
        let w = welded.weights[i];
        let mut active_bone: Option<u16> = None;
        for s in 0..4 {
            if w[s] > 1e-4 {
                if let Some(prev) = active_bone {
                    if prev != j[s] {
                        return false;
                    }
                } else {
                    active_bone = Some(j[s]);
                }
            }
        }
        if active_bone != Some(first) {
            return false;
        }
    }
    true
}

/// Measure rigid bending (max pairwise distance delta in mm) or stiff/cloth edge stretch
/// (max fractional edge length change) from dressed rest pose across all sampled clip frames.
fn measure_part_distortion(
    pm: &PartMesh,
    welded: &WeldedSkinnedMesh,
    frames: &[SampledFrame],
) -> PartDistortionReport {
    let kind = classify_part_stiffness(pm);
    let single_bone = is_single_bone_skinned(welded);
    let nv = welded.rest_verts.len();

    if single_bone || nv < 2 || frames.len() <= 1 {
        return if kind == "rigid" {
            PartDistortionReport {
                part: pm.name.clone(),
                kind: kind.to_string(),
                single_bone,
                max_bend_mm: Some(0.0),
                max_edge_stretch_share: None,
                max_edge_stretch_pct: None,
                rest_mm: None,
                posed_mm: None,
                clip: None,
                frame: None,
                point_pair: None,
                edge: None,
                warns: false,
            }
        } else {
            PartDistortionReport {
                part: pm.name.clone(),
                kind: kind.to_string(),
                single_bone,
                max_bend_mm: None,
                max_edge_stretch_share: Some(0.0),
                max_edge_stretch_pct: Some(0.0),
                rest_mm: None,
                posed_mm: None,
                clip: None,
                frame: None,
                point_pair: None,
                edge: None,
                warns: false,
            }
        };
    }

    if kind == "rigid" {
        // Sample vertex subset deterministically when nv > 256; check all pairs for nv <= 256.
        let sample_idx: Vec<usize> = if nv <= 256 {
            (0..nv).collect()
        } else {
            let mut chosen: BTreeSet<usize> = BTreeSet::new();
            let dirs = [
                Vec3::new(1.0, 0.0, 0.0), Vec3::new(-1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, -1.0, 0.0),
                Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 0.0, -1.0),
                Vec3::new(1.0, 1.0, 0.0), Vec3::new(-1.0, 1.0, 0.0),
                Vec3::new(1.0, 0.0, 1.0), Vec3::new(-1.0, 0.0, 1.0),
                Vec3::new(0.0, 1.0, 1.0), Vec3::new(0.0, -1.0, 1.0),
                Vec3::new(1.0, 1.0, 1.0), Vec3::new(-1.0, -1.0, -1.0),
            ];
            for d in dirs {
                if let Some((best_i, _)) = welded
                    .rest_verts
                    .iter()
                    .enumerate()
                    .max_by(|(_, a), (_, b)| a.dot(d).total_cmp(&b.dot(d)))
                {
                    chosen.insert(best_i);
                }
            }
            let step = (nv / 220).max(1);
            for i in (0..nv).step_by(step) {
                chosen.insert(i);
            }
            chosen.into_iter().collect()
        };
        let ns = sample_idx.len();
        let mut rest_dists: Vec<f64> = Vec::with_capacity(ns * ns.saturating_sub(1) / 2);
        for a in 0..ns {
            let pa = welded.rest_verts[sample_idx[a]];
            for b in (a + 1)..ns {
                rest_dists.push(pa.sub(welded.rest_verts[sample_idx[b]]).length());
            }
        }
        let mut max_bend_m = 0.0_f64;
        let mut worst_pair: Option<[usize; 2]> = None;
        let mut worst_clip: Option<String> = None;
        let mut worst_frame: Option<usize> = None;
        let mut worst_rest_m = 0.0_f64;
        let mut worst_posed_m = 0.0_f64;

        for fr in frames.iter().skip(1) {
            let posed = welded.pose_verts(fr.skin_mats.as_deref());
            let mut k = 0usize;
            for a in 0..ns {
                let ia = sample_idx[a];
                let pa = posed[ia];
                for b in (a + 1)..ns {
                    let ib = sample_idx[b];
                    let d_now = pa.sub(posed[ib]).length();
                    let d0 = rest_dists[k];
                    k += 1;
                    let delta = (d_now - d0).abs();
                    if delta > max_bend_m {
                        max_bend_m = delta;
                        worst_pair = Some([ia, ib]);
                        worst_clip = Some(fr.clip_name.clone());
                        worst_frame = Some(fr.frame_idx);
                        worst_rest_m = d0;
                        worst_posed_m = d_now;
                    }
                }
            }
        }
        let max_bend_mm = round3(max_bend_m * 1000.0);
        let warns = max_bend_mm > 0.5;
        return PartDistortionReport {
            part: pm.name.clone(),
            kind: kind.to_string(),
            single_bone: false,
            max_bend_mm: Some(max_bend_mm),
            max_edge_stretch_share: None,
            max_edge_stretch_pct: None,
            rest_mm: worst_pair.map(|_| round3(worst_rest_m * 1000.0)),
            posed_mm: worst_pair.map(|_| round3(worst_posed_m * 1000.0)),
            clip: worst_clip,
            frame: worst_frame,
            point_pair: worst_pair,
            edge: None,
            warns,
        };
    }

    // Stiff (leather) or cloth: measure largest edge length change as a share of rest length.
    let mut edge_set: BTreeSet<(usize, usize)> = BTreeSet::new();
    for &[a, b, c] in &welded.tris {
        edge_set.insert(canon_edge(a, b));
        edge_set.insert(canon_edge(b, c));
        edge_set.insert(canon_edge(c, a));
    }
    let edges: Vec<(usize, usize, f64)> = edge_set
        .into_iter()
        .filter_map(|(u, v)| {
            let l0 = welded.rest_verts[u].sub(welded.rest_verts[v]).length();
            if l0 > 1e-5 { Some((u, v, l0)) } else { None }
        })
        .collect();

    let mut max_share = 0.0_f64;
    let mut worst_edge: Option<[usize; 2]> = None;
    let mut worst_clip: Option<String> = None;
    let mut worst_frame: Option<usize> = None;
    let mut worst_rest_m = 0.0_f64;
    let mut worst_posed_m = 0.0_f64;

    for fr in frames.iter().skip(1) {
        let posed = welded.pose_verts(fr.skin_mats.as_deref());
        for &(u, v, l0) in &edges {
            let l1 = posed[u].sub(posed[v]).length();
            let share = (l1 - l0).abs() / l0;
            if share > max_share {
                max_share = share;
                worst_edge = Some([u, v]);
                worst_clip = Some(fr.clip_name.clone());
                worst_frame = Some(fr.frame_idx);
                worst_rest_m = l0;
                worst_posed_m = l1;
            }
        }
    }
    let max_share_r = round4(max_share);
    let max_pct_r = round3(max_share * 100.0);
    let warns = kind == "stiff" && max_share > 0.05;
    PartDistortionReport {
        part: pm.name.clone(),
        kind: kind.to_string(),
        single_bone: false,
        max_bend_mm: None,
        max_edge_stretch_share: Some(max_share_r),
        max_edge_stretch_pct: Some(max_pct_r),
        rest_mm: worst_edge.map(|_| round3(worst_rest_m * 1000.0)),
        posed_mm: worst_edge.map(|_| round3(worst_posed_m * 1000.0)),
        clip: worst_clip,
        frame: worst_frame,
        point_pair: None,
        edge: worst_edge,
        warns,
    }
}

fn collect_attachment_specs(asset: &Asset) -> Vec<(String, AttachmentSeatSpec)> {
    fn walk(nodes: &[SceneNode], out: &mut Vec<(String, AttachmentSeatSpec)>) {
        for n in nodes {
            match n {
                SceneNode::Part(p) => {
                    if let Some(spec) = p
                        .game
                        .apparel_over
                        .as_deref()
                        .and_then(|m| m.attachment.clone())
                    {
                        let name = p.name.clone().unwrap_or_else(|| "attachment".to_string());
                        out.push((name, spec));
                    }
                }
                SceneNode::Group(g) => walk(&g.children, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(&asset.children, &mut out);
    out
}

fn eval_tri_bary_posed(
    welded: &WeldedSkinnedMesh,
    posed: &[Vec3],
    ti: usize,
    bary: [f64; 3],
) -> Vec3 {
    let [a, b, c] = welded.tris[ti];
    posed[a]
        .scale(bary[0])
        .add(posed[b].scale(bary[1]))
        .add(posed[c].scale(bary[2]))
}

/// Measure the largest change in distance between an attachment's anchor and its seat on a
/// supporting surface across every key of every clip and all sampled frames (warns > 3.0 mm),
/// returning exact triangle + barycentric bindings on both sides and the per-key separation series.
fn measure_attachment_slip(
    att_name: &str,
    spec: &AttachmentSeatSpec,
    att_welded: &WeldedSkinnedMesh,
    seat_welded: &WeldedSkinnedMesh,
    skel: Option<&Skeleton>,
    clips: &[Clip],
    frames: &[SampledFrame],
) -> Option<AttachmentSeatReport> {
    if att_welded.tris.is_empty() || seat_welded.tris.is_empty() {
        return None;
    }
    let att_grid = TriSpatialGrid::build(&att_welded.rest_verts, &att_welded.tris, 0.03);
    let seat_grid = TriSpatialGrid::build(&seat_welded.rest_verts, &seat_welded.tris, 0.03);

    let (a_ti, a_bary, anchor_rest) = if let Some(am) = spec.anchor_m {
        let pt = Vec3::new(am[0], am[1], am[2]);
        let (ti, q, _, bary, _, _) = att_grid.closest(pt);
        (ti, bary, q)
    } else {
        // Pick the attachment vertex closest to the seat surface at rest.
        let mut best_vi = 0usize;
        let mut best_d = f64::INFINITY;
        for (vi, &v) in att_welded.rest_verts.iter().enumerate() {
            let (_, _, _, _, d, _) = seat_grid.closest(v);
            if d < best_d {
                best_d = d;
                best_vi = vi;
            }
        }
        let v = att_welded.rest_verts[best_vi];
        let (ti, q, _, bary, _, _) = att_grid.closest(v);
        (ti, bary, q)
    };

    let seat_query = spec
        .seat_point_m
        .map(|s| Vec3::new(s[0], s[1], s[2]))
        .unwrap_or(anchor_rest);
    let (s_ti, seat_rest, _, s_bary, _, _) = seat_grid.closest(seat_query);
    let rest_dist_m = anchor_rest.sub(seat_rest).length();

    let attachment_binding = SeatSurfaceBinding {
        part: att_name.to_string(),
        triangle: att_welded.orig_tri_idx.get(a_ti).copied().unwrap_or(a_ti),
        vertices: att_welded.tris[a_ti],
        barycentric: [round4(a_bary[0]), round4(a_bary[1]), round4(a_bary[2])],
        rest_point_m: [round4(anchor_rest.x), round4(anchor_rest.y), round4(anchor_rest.z)],
    };
    let seat_binding = SeatSurfaceBinding {
        part: spec.seat_part.clone(),
        triangle: seat_welded.orig_tri_idx.get(s_ti).copied().unwrap_or(s_ti),
        vertices: seat_welded.tris[s_ti],
        barycentric: [round4(s_bary[0]), round4(s_bary[1]), round4(s_bary[2])],
        rest_point_m: [round4(seat_rest.x), round4(seat_rest.y), round4(seat_rest.z)],
    };

    let mut max_slip_m = 0.0_f64;
    let mut worst_posed_m = rest_dist_m;
    let mut worst_clip: Option<String> = None;
    let mut worst_frame: Option<usize> = None;
    let mut worst_anchor = anchor_rest;
    let mut worst_seat = seat_rest;

    // 1. Exact key-by-key time series for every clip (Item 16).
    let mut by_clip: BTreeMap<String, ClipSeatSeries> = BTreeMap::new();
    let mut peak_key_slip_m = -1.0_f64;
    let mut peak_key_opt: Option<usize> = None;
    let mut peak_time_opt: Option<f64> = None;
    let mut peak_key_clip: Option<String> = None;

    if let Some(sk) = skel {
        for clip in clips {
            let key_times: Vec<f64> = if clip.keys.is_empty() {
                vec![0.0]
            } else {
                clip.keys.iter().map(|&(t, _)| t).collect()
            };
            let mut samples: Vec<SeatKeySample> = Vec::with_capacity(key_times.len());
            let mut c_peak_slip_m = -1.0_f64;
            let mut c_peak_key = 0usize;
            let mut c_peak_time = key_times.first().copied().unwrap_or(0.0);

            for (ki, &t) in key_times.iter().enumerate() {
                let (rots, _) = evaluate_clip_pose(clip, sk, t);
                let moves = evaluate_clip_moves(clip, sk, t);
                let (_, _, mats) = compute_skeleton_world_poses_moved(sk, &rots, &moves);
                let a_posed_v = att_welded.pose_verts(Some(&mats));
                let s_posed_v = seat_welded.pose_verts(Some(&mats));
                let a_pt = eval_tri_bary_posed(att_welded, &a_posed_v, a_ti, a_bary);
                let s_pt = eval_tri_bary_posed(seat_welded, &s_posed_v, s_ti, s_bary);
                let d_now = a_pt.sub(s_pt).length();
                let slip = (d_now - rest_dist_m).abs();
                if slip > c_peak_slip_m {
                    c_peak_slip_m = slip;
                    c_peak_key = ki;
                    c_peak_time = t;
                }
                if slip > peak_key_slip_m {
                    peak_key_slip_m = slip;
                    peak_key_opt = Some(ki);
                    peak_time_opt = Some(round4(t));
                    peak_key_clip = Some(clip.name.clone());
                }
                if slip > max_slip_m {
                    max_slip_m = slip;
                    worst_posed_m = d_now;
                    worst_clip = Some(clip.name.clone());
                    worst_frame = Some(ki);
                    worst_anchor = a_pt;
                    worst_seat = s_pt;
                }
                samples.push(SeatKeySample {
                    key: ki,
                    time_s: round4(t),
                    separation_mm: round3(d_now * 1000.0),
                    slip_mm: round3(slip * 1000.0),
                    anchor_point_m: [round4(a_pt.x), round4(a_pt.y), round4(a_pt.z)],
                    seat_point_m: [round4(s_pt.x), round4(s_pt.y), round4(s_pt.z)],
                });
            }
            by_clip.insert(
                clip.name.clone(),
                ClipSeatSeries {
                    keys_checked: samples.len(),
                    peak_slip_mm: round3(c_peak_slip_m.max(0.0) * 1000.0),
                    peak_key: c_peak_key,
                    peak_time_s: round4(c_peak_time),
                    samples,
                },
            );
        }
    }

    // 2. Also sweep sampled intermediate frames so mid-keyframe slip never escapes `max_slip_mm` / `warns`.
    for fr in frames.iter().skip(1) {
        let a_posed_v = att_welded.pose_verts(fr.skin_mats.as_deref());
        let s_posed_v = seat_welded.pose_verts(fr.skin_mats.as_deref());
        let a_pt = eval_tri_bary_posed(att_welded, &a_posed_v, a_ti, a_bary);
        let s_pt = eval_tri_bary_posed(seat_welded, &s_posed_v, s_ti, s_bary);
        let d_now = a_pt.sub(s_pt).length();
        let slip = (d_now - rest_dist_m).abs();
        if slip > max_slip_m {
            max_slip_m = slip;
            worst_posed_m = d_now;
            worst_clip = Some(fr.clip_name.clone());
            worst_frame = Some(fr.frame_idx);
            worst_anchor = a_pt;
            worst_seat = s_pt;
        }
    }
    if worst_clip.is_none() {
        worst_clip = peak_key_clip;
    }

    let max_slip_mm = round3(max_slip_m * 1000.0);
    let warns = max_slip_mm > 3.0;
    Some(AttachmentSeatReport {
        part: att_name.to_string(),
        seat: spec.seat_part.clone(),
        max_slip_mm,
        rest_distance_mm: round3(rest_dist_m * 1000.0),
        posed_distance_mm: round3(worst_posed_m * 1000.0),
        clip: worst_clip,
        frame: worst_frame,
        anchor_point_m: [round4(worst_anchor.x), round4(worst_anchor.y), round4(worst_anchor.z)],
        seat_point_m: [round4(worst_seat.x), round4(worst_seat.y), round4(worst_seat.z)],
        warns,
        attachment_binding: Some(attachment_binding),
        seat_binding: Some(seat_binding),
        peak_key: peak_key_opt,
        peak_time_s: peak_time_opt,
        by_clip,
    })
}

// =========================================================================
// Slice 63 round 4 (item 17): ground check for shoes (bare vs dressed soles)
// =========================================================================

fn foot_bone_indices(skel: Option<&Skeleton>) -> (Vec<u16>, Vec<u16>, f64, f64) {
    let mut left_bones: Vec<u16> = Vec::new();
    let mut right_bones: Vec<u16> = Vec::new();
    let mut ankle_y = 0.08_f64;
    let mut left_x_sign = 1.0_f64;
    if let Some(sk) = skel {
        let mut ys = Vec::new();
        for (bi, b) in sk.bones.iter().enumerate() {
            let low = b.name.to_ascii_lowercase();
            let is_foot = low.contains("foot") || low.contains("toe");
            if !is_foot {
                continue;
            }
            if low.contains("left") || low.ends_with("_l") {
                left_bones.push(bi as u16);
                if low.contains("foot") && !low.contains("toe") {
                    ys.push(b.head.y);
                    if b.head.x.abs() > 1e-4 {
                        left_x_sign = if b.head.x >= 0.0 { 1.0 } else { -1.0 };
                    }
                }
            } else if low.contains("right") || low.ends_with("_r") {
                right_bones.push(bi as u16);
                if low.contains("foot") && !low.contains("toe") {
                    ys.push(b.head.y);
                }
            }
        }
        if !ys.is_empty() {
            ankle_y = ys.iter().sum::<f64>() / (ys.len() as f64);
        }
    }
    (left_bones, right_bones, ankle_y.max(0.03), left_x_sign)
}

fn has_footwear_token(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    for tok in [
        "shoe",
        "boot",
        "sole",
        "sandal",
        "slipper",
        "clog",
        "footwear",
        "moccasin",
        "turnshoe",
        "welt",
        "heel",
        "toe_cap",
        "toecap",
        "vamp",
        "outsole",
        "insole",
    ] {
        if low.contains(tok) {
            return true;
        }
    }
    false
}

/// Detect whether a non-body skinned mesh is footwear, a sole, or sole trim.
fn is_footwear_part_mesh(
    pm: &PartMesh,
    wearable_name: Option<&str>,
    welded: &WeldedSkinnedMesh,
    skel: Option<&Skeleton>,
) -> bool {
    if welded.rest_verts.is_empty() {
        return false;
    }
    let (left_bones, right_bones, ankle_y, _) = foot_bone_indices(skel);
    let min_y = welded
        .rest_verts
        .iter()
        .map(|v| v.y)
        .fold(f64::INFINITY, f64::min);

    if has_footwear_token(&pm.name)
        || wearable_name.is_some_and(has_footwear_token)
        || pm
            .materials
            .iter()
            .any(|m| m.name.as_deref().is_some_and(has_footwear_token))
    {
        return true;
    }
    let low_name = pm.name.to_ascii_lowercase();
    if (low_name.contains("trim")
        || pm
            .materials
            .iter()
            .any(|m| m.name.as_deref().is_some_and(|n| n.to_ascii_lowercase().contains("trim"))))
        && min_y <= ankle_y + 0.035
    {
        return true;
    }
    // Geometric + skin-weight fallback: sits in the foot zone and is predominantly weighted to Foot/Toes.
    if welded.has_skin && min_y <= ankle_y * 0.90 {
        let mut low_count = 0usize;
        let mut foot_weighted = 0usize;
        for (vi, v) in welded.rest_verts.iter().enumerate() {
            if v.y > ankle_y + 0.025 {
                continue;
            }
            low_count += 1;
            let js = welded.joints[vi];
            let ws = welded.weights[vi];
            let mut fw = 0.0_f32;
            for s in 0..4 {
                if left_bones.contains(&js[s]) || right_bones.contains(&js[s]) {
                    fw += ws[s];
                }
            }
            if fw >= 0.45 {
                foot_weighted += 1;
            }
        }
        if low_count > 0 && foot_weighted * 2 >= low_count {
            return true;
        }
    }
    false
}

fn explicit_side_hint(name: &str) -> Option<bool> {
    let low = name.to_ascii_lowercase();
    let has_l = low.contains("left") || low.ends_with("_l") || low.contains("_l_");
    let has_r = low.contains("right") || low.ends_with("_r") || low.contains("_r_");
    match (has_l, has_r) {
        (true, false) => Some(true),
        (false, true) => Some(false),
        _ => None,
    }
}

fn pose_single_vert(
    welded: &WeldedSkinnedMesh,
    vi: usize,
    mats: Option<&[SkinMatrix]>,
) -> Vec3 {
    let v = welded.rest_verts[vi];
    if !welded.has_skin {
        return v;
    }
    let Some(ms) = mats else {
        return v;
    };
    let js = welded.joints[vi];
    let ws = welded.weights[vi];
    let mut acc = Vec3::ZERO;
    for s in 0..4 {
        let w = ws[s] as f64;
        if w > 0.0 {
            let bi = (js[s] as usize).min(ms.len().saturating_sub(1));
            acc = acc.add(ms[bi].transform_point(v).scale(w));
        }
    }
    acc
}

fn make_sole_point(
    y_m: f64,
    p: Vec3,
    part: String,
    vertex: usize,
    vertex_name: String,
) -> SoleGroundPoint {
    let h_mm = round3(y_m * 1000.0);
    SoleGroundPoint {
        height_mm: h_mm,
        penetration_mm: round3((-y_m).max(0.0) * 1000.0),
        hover_mm: round3(y_m.max(0.0) * 1000.0),
        part,
        vertex,
        vertex_name,
        point_m: [round4(p.x), round4(p.y), round4(p.z)],
    }
}

/// Measure bare vs dressed sole ground heights (L & R, named vertices, penetration + hover gap)
/// at rest and at every key of every clip.
fn measure_shoe_ground_check(
    body_welded: &WeldedSkinnedMesh,
    footwear: &[(&PartMesh, Option<&str>, &WeldedSkinnedMesh)],
    skel: Option<&Skeleton>,
    clips: &[Clip],
) -> ShoeGroundReport {
    let (left_bones, right_bones, ankle_y, left_x_sign) = foot_bone_indices(skel);

    // 1. Collect bare sole vertex indices (left & right).
    let mut bare_l: Vec<usize> = Vec::new();
    let mut bare_r: Vec<usize> = Vec::new();
    for (vi, reg) in body_welded.vert_region.iter().enumerate() {
        let r = reg.as_str();
        if r == "foot_l" || (r.starts_with("toe") && r.ends_with("_l")) {
            bare_l.push(vi);
        } else if r == "foot_r" || (r.starts_with("toe") && r.ends_with("_r")) {
            bare_r.push(vi);
        }
    }
    if bare_l.is_empty() && bare_r.is_empty() {
        for (vi, v) in body_welded.rest_verts.iter().enumerate() {
            if v.y <= ankle_y {
                if v.x * left_x_sign >= 0.0 {
                    bare_l.push(vi);
                } else {
                    bare_r.push(vi);
                }
            }
        }
    }

    // 2. Collect dressed sole vertex indices per footwear mesh (split into L & R, including sole trim).
    struct DressedSideVerts<'a> {
        part_name: String,
        welded: &'a WeldedSkinnedMesh,
        verts: Vec<usize>,
    }
    let mut dressed_l: Vec<DressedSideVerts<'_>> = Vec::new();
    let mut dressed_r: Vec<DressedSideVerts<'_>> = Vec::new();
    let mut dressed_parts_left: Vec<String> = Vec::new();
    let mut dressed_parts_right: Vec<String> = Vec::new();

    for &(pm, wearable_name, fw) in footwear {
        let side_hint = explicit_side_hint(&pm.name)
            .or_else(|| wearable_name.and_then(explicit_side_hint));
        let mut lv: Vec<usize> = Vec::new();
        let mut rv: Vec<usize> = Vec::new();
        for (vi, v) in fw.rest_verts.iter().enumerate() {
            let is_left = if let Some(h) = side_hint {
                h
            } else if fw.has_skin {
                let js = fw.joints[vi];
                let ws = fw.weights[vi];
                let mut lw = 0.0_f32;
                let mut rw = 0.0_f32;
                for s in 0..4 {
                    if left_bones.contains(&js[s]) {
                        lw += ws[s];
                    }
                    if right_bones.contains(&js[s]) {
                        rw += ws[s];
                    }
                }
                if (lw - rw).abs() > 0.05 {
                    lw >= rw
                } else {
                    v.x * left_x_sign >= 0.0
                }
            } else {
                v.x * left_x_sign >= 0.0
            };
            if is_left {
                lv.push(vi);
            } else {
                rv.push(vi);
            }
        }
        if !lv.is_empty() {
            dressed_parts_left.push(pm.name.clone());
            dressed_l.push(DressedSideVerts {
                part_name: pm.name.clone(),
                welded: fw,
                verts: lv,
            });
        }
        if !rv.is_empty() {
            dressed_parts_right.push(pm.name.clone());
            dressed_r.push(DressedSideVerts {
                part_name: pm.name.clone(),
                welded: fw,
                verts: rv,
            });
        }
    }

    let eval_bare = |indices: &[usize], mats: Option<&[SkinMatrix]>| -> Option<SoleGroundPoint> {
        let mut best: Option<(f64, Vec3, usize)> = None;
        for &vi in indices {
            let p = pose_single_vert(body_welded, vi, mats);
            if best.is_none_or(|(by, _, _)| p.y < by) {
                best = Some((p.y, p, vi));
            }
        }
        best.map(|(y, p, vi)| {
            let reg = body_welded
                .vert_region
                .get(vi)
                .map(|s| s.as_str())
                .unwrap_or("foot");
            let (vid, vname) = match body_welded.vert_body_point_id.get(vi).copied().flatten() {
                Some(bp) => (bp as usize, format!("{reg}:{bp}")),
                None => (vi, format!("{reg}:v{vi}")),
            };
            make_sole_point(y, p, "body".to_string(), vid, vname)
        })
    };

    let eval_dressed =
        |groups: &[DressedSideVerts<'_>], mats: Option<&[SkinMatrix]>| -> Option<SoleGroundPoint> {
            let mut best: Option<(f64, Vec3, &str, &WeldedSkinnedMesh, usize)> = None;
            for g in groups {
                for &vi in &g.verts {
                    let p = pose_single_vert(g.welded, vi, mats);
                    if best.is_none_or(|(by, _, _, _, _)| p.y < by) {
                        best = Some((p.y, p, g.part_name.as_str(), g.welded, vi));
                    }
                }
            }
            best.map(|(y, p, pname, fw, vi)| {
                let vname = match fw.vert_material_label.get(vi).and_then(|o| o.as_deref()) {
                    Some(mat) if !mat.is_empty() => format!("{pname}:{mat}:v{vi}"),
                    _ => format!("{pname}:v{vi}"),
                };
                make_sole_point(y, p, pname.to_string(), vi, vname)
            })
        };

    let eval_row = |key: usize, time_s: f64, mats: Option<&[SkinMatrix]>| -> (GroundKeyRow, GroundLeftRightRow) {
        let bl = eval_bare(&bare_l, mats);
        let br = eval_bare(&bare_r, mats);
        let dl = eval_dressed(&dressed_l, mats);
        let dr = eval_dressed(&dressed_r, mats);
        let mut dip_contrib = 0.0_f64;
        if let (Some(b), Some(d)) = (&bl, &dl) {
            dip_contrib = dip_contrib.max((b.height_mm - d.height_mm).max(0.0));
        }
        if let (Some(b), Some(d)) = (&br, &dr) {
            dip_contrib = dip_contrib.max((b.height_mm - d.height_mm).max(0.0));
        }
        let bl_mm = bl.as_ref().map(|p| p.height_mm);
        let br_mm = br.as_ref().map(|p| p.height_mm);
        let dl_mm = dl.as_ref().map(|p| p.height_mm);
        let dr_mm = dr.as_ref().map(|p| p.height_mm);
        let lr_row = GroundLeftRightRow {
            key,
            time_s: round4(time_s),
            bare_left_mm: bl_mm,
            bare_right_mm: br_mm,
            dressed_left_mm: dl_mm,
            dressed_right_mm: dr_mm,
            left_mm: dl_mm.or(bl_mm),
            right_mm: dr_mm.or(br_mm),
            bare_left_vertex: bl.as_ref().map(|p| p.vertex_name.clone()),
            bare_right_vertex: br.as_ref().map(|p| p.vertex_name.clone()),
            dressed_left_vertex: dl.as_ref().map(|p| p.vertex_name.clone()),
            dressed_right_vertex: dr.as_ref().map(|p| p.vertex_name.clone()),
        };
        let key_row = GroundKeyRow {
            key,
            time_s: round4(time_s),
            bare_left: bl,
            bare_right: br,
            dressed_left: dl,
            dressed_right: dr,
            bare_left_right_mm: [bl_mm, br_mm],
            dressed_left_right_mm: [dl_mm, dr_mm],
            shoe_dip_contribution_mm: round3(dip_contrib),
        };
        (key_row, lr_row)
    };

    let (rest_row, rest_lr) = eval_row(0, 0.0, None);
    let mut ground_mm_left_right: BTreeMap<String, Vec<GroundLeftRightRow>> = BTreeMap::new();
    ground_mm_left_right.insert("rest".to_string(), vec![rest_lr]);

    let mut by_clip: BTreeMap<String, ClipGroundReport> = BTreeMap::new();
    let mut ov_bare_low: Option<(f64, String, usize, String)> = None;
    let mut ov_dressed_low: Option<(f64, String, usize, String)> = None;
    let mut ov_dip: (f64, Option<String>, Option<usize>, Option<String>) = (0.0, None, None, None);

    let update_low = |cur: &mut Option<(f64, String, usize, String)>,
                      val: f64,
                      clip_n: &str,
                      ki: usize,
                      side: &str| {
        if cur.as_ref().is_none_or(|(best, _, _, _)| val < *best) {
            *cur = Some((val, clip_n.to_string(), ki, side.to_string()));
        }
    };

    if let Some(sk) = skel {
        for clip in clips {
            let key_times: Vec<f64> = if clip.keys.is_empty() {
                vec![0.0]
            } else {
                clip.keys.iter().map(|&(t, _)| t).collect()
            };
            let mut key_rows: Vec<GroundKeyRow> = Vec::with_capacity(key_times.len());
            let mut lr_rows: Vec<GroundLeftRightRow> = Vec::with_capacity(key_times.len());

            let mut c_bare_low: Option<(f64, usize, String)> = None;
            let mut c_dressed_low: Option<(f64, usize, String)> = None;
            let mut c_dl_low: Option<f64> = None;
            let mut c_dr_low: Option<f64> = None;
            let mut c_dip: (f64, Option<usize>, Option<String>) = (0.0, None, None);

            for (ki, &t) in key_times.iter().enumerate() {
                let (rots, _) = evaluate_clip_pose(clip, sk, t);
                let moves = evaluate_clip_moves(clip, sk, t);
                let (_, _, mats) = compute_skeleton_world_poses_moved(sk, &rots, &moves);
                let (krow, lrow) = eval_row(ki, t, Some(&mats));

                for (side, opt_pt) in [("left", &krow.bare_left), ("right", &krow.bare_right)] {
                    if let Some(pt) = opt_pt {
                        if c_bare_low.as_ref().is_none_or(|(b, _, _)| pt.height_mm < *b) {
                            c_bare_low = Some((pt.height_mm, ki, side.to_string()));
                        }
                        update_low(&mut ov_bare_low, pt.height_mm, &clip.name, ki, side);
                    }
                }
                for (side, opt_b, opt_d) in [
                    ("left", &krow.bare_left, &krow.dressed_left),
                    ("right", &krow.bare_right, &krow.dressed_right),
                ] {
                    if let Some(dp) = opt_d {
                        if c_dressed_low.as_ref().is_none_or(|(b, _, _)| dp.height_mm < *b) {
                            c_dressed_low = Some((dp.height_mm, ki, side.to_string()));
                        }
                        if side == "left" {
                            c_dl_low = Some(c_dl_low.map_or(dp.height_mm, |v| v.min(dp.height_mm)));
                        } else {
                            c_dr_low = Some(c_dr_low.map_or(dp.height_mm, |v| v.min(dp.height_mm)));
                        }
                        update_low(&mut ov_dressed_low, dp.height_mm, &clip.name, ki, side);
                        if let Some(bp) = opt_b {
                            let contrib = round3((bp.height_mm - dp.height_mm).max(0.0));
                            if contrib > c_dip.0 {
                                c_dip = (contrib, Some(ki), Some(side.to_string()));
                            }
                            if contrib > ov_dip.0 {
                                ov_dip = (
                                    contrib,
                                    Some(clip.name.clone()),
                                    Some(ki),
                                    Some(side.to_string()),
                                );
                            }
                        }
                    }
                }

                key_rows.push(krow);
                lr_rows.push(lrow);
            }

            ground_mm_left_right.insert(clip.name.clone(), lr_rows);
            by_clip.insert(
                clip.name.clone(),
                ClipGroundReport {
                    keys_checked: key_rows.len(),
                    bare_lowest_mm: c_bare_low.as_ref().map(|x| x.0),
                    bare_lowest_key: c_bare_low.as_ref().map(|x| x.1),
                    bare_lowest_side: c_bare_low.as_ref().map(|x| x.2.clone()),
                    bare_gap_mm: c_bare_low.as_ref().map(|x| round3(x.0.max(0.0))),
                    dressed_lowest_mm: c_dressed_low.as_ref().map(|x| x.0),
                    dressed_lowest_key: c_dressed_low.as_ref().map(|x| x.1),
                    dressed_lowest_side: c_dressed_low.as_ref().map(|x| x.2.clone()),
                    dressed_gap_mm: c_dressed_low.as_ref().map(|x| round3(x.0.max(0.0))),
                    dressed_left_lowest_mm: c_dl_low,
                    dressed_left_gap_mm: c_dl_low.map(|v| round3(v.max(0.0))),
                    dressed_right_lowest_mm: c_dr_low,
                    dressed_right_gap_mm: c_dr_low.map(|v| round3(v.max(0.0))),
                    max_shoe_dip_contribution_mm: c_dip.0,
                    max_shoe_dip_key: c_dip.1,
                    max_shoe_dip_side: c_dip.2,
                    by_key: key_rows,
                },
            );
        }
    }

    // Fallback to rest pose summary when no clips were supplied.
    if clips.is_empty() {
        for (side, opt_pt) in [("left", &rest_row.bare_left), ("right", &rest_row.bare_right)] {
            if let Some(pt) = opt_pt {
                update_low(&mut ov_bare_low, pt.height_mm, "rest", 0, side);
            }
        }
        for (side, opt_b, opt_d) in [
            ("left", &rest_row.bare_left, &rest_row.dressed_left),
            ("right", &rest_row.bare_right, &rest_row.dressed_right),
        ] {
            if let Some(dp) = opt_d {
                update_low(&mut ov_dressed_low, dp.height_mm, "rest", 0, side);
                if let Some(bp) = opt_b {
                    let contrib = round3((bp.height_mm - dp.height_mm).max(0.0));
                    if contrib > ov_dip.0 {
                        ov_dip = (contrib, Some("rest".to_string()), Some(0), Some(side.to_string()));
                    }
                }
            }
        }
    }

    ShoeGroundReport {
        dressed_parts_left,
        dressed_parts_right,
        rest: rest_row,
        bare_lowest_mm: ov_bare_low.as_ref().map(|x| x.0),
        bare_lowest_clip: ov_bare_low.as_ref().map(|x| x.1.clone()),
        bare_lowest_key: ov_bare_low.as_ref().map(|x| x.2),
        bare_lowest_side: ov_bare_low.as_ref().map(|x| x.3.clone()),
        bare_gap_mm: ov_bare_low.as_ref().map(|x| round3(x.0.max(0.0))),
        dressed_lowest_mm: ov_dressed_low.as_ref().map(|x| x.0),
        dressed_lowest_clip: ov_dressed_low.as_ref().map(|x| x.1.clone()),
        dressed_lowest_key: ov_dressed_low.as_ref().map(|x| x.2),
        dressed_lowest_side: ov_dressed_low.as_ref().map(|x| x.3.clone()),
        dressed_gap_mm: ov_dressed_low.as_ref().map(|x| round3(x.0.max(0.0))),
        max_shoe_dip_contribution_mm: ov_dip.0,
        max_shoe_dip_clip: ov_dip.1,
        max_shoe_dip_key: ov_dip.2,
        max_shoe_dip_side: ov_dip.3,
        by_clip,
        ground_mm_left_right,
    }
}

fn find_matching_cached_report<'a>(
    cached_list: &'a [GarmentFitReport],
    gname: &str,
    cur_fp_body: &str,
    cur_fp_skel: &str,
    cur_fp_garment: &str,
    cur_fp_layers: &BTreeMap<String, String>,
) -> Option<&'a GarmentFitReport> {
    let matches_fp = |r: &GarmentFitReport| -> bool {
        let Some(ref fp) = r.fingerprint else {
            return false;
        };
        fp.version == FIT_FINGERPRINT_VERSION
            && fp.body == cur_fp_body
            && fp.skeleton == cur_fp_skel
            && fp.garment == cur_fp_garment
            && &fp.layers == cur_fp_layers
    };
    cached_list
        .iter()
        .find(|r| r.garment == gname && matches_fp(r))
        .or_else(|| cached_list.iter().find(|r| matches_fp(r)))
}

/// Re-aggregate a `GarmentFitReport` from a strict subset of its cached clips (valid when at most
/// one kept clip has `points_inside > 0`, guaranteeing an exact union without posing any frame).
fn subset_cached_report(
    cached: &GarmentFitReport,
    gname: &str,
    kept_clip_names: &[String],
    cur_clip_fps: &BTreeMap<String, String>,
) -> GarmentFitReport {
    let mut out = cached.clone();
    out.garment = gname.to_string();
    let mut kept_keys: Vec<String> = Vec::with_capacity(kept_clip_names.len() + 1);
    kept_keys.push("rest".to_string());
    for cn in kept_clip_names {
        if cn != "rest" && !kept_keys.contains(cn) {
            kept_keys.push(cn.clone());
        }
    }

    let mut new_by_clip: BTreeMap<String, ClipFitReport> = BTreeMap::new();
    let mut frames_checked = 0usize;
    let mut points_inside = 0usize;
    let mut body_points_inside = 0usize;
    let mut deepest_mm = 0.0_f64;
    let mut deepest_where: Option<DeepestWhere> = None;
    let mut worst_sim = WorstSimultaneous {
        points_inside: 0,
        clip: "rest".to_string(),
        frame: 0,
        time_s: 0.0,
    };
    let mut body_worst_sim = WorstSimultaneous {
        points_inside: 0,
        clip: "rest".to_string(),
        frame: 0,
        time_s: 0.0,
    };
    let mut all_bps: BTreeMap<u32, OutsideBodyPoint> = BTreeMap::new();
    let mut all_groin: BTreeMap<u32, OutsideBodyPoint> = BTreeMap::new();
    let mut layer_acc: Vec<(usize, f64, Option<DeepestWhere>, WorstSimultaneous)> = out
        .against_layers
        .iter()
        .map(|_| {
            (
                0usize,
                0.0_f64,
                None,
                WorstSimultaneous {
                    points_inside: 0,
                    clip: "rest".to_string(),
                    frame: 0,
                    time_s: 0.0,
                },
            )
        })
        .collect();

    for k in &kept_keys {
        if let Some(ce) = cached.by_clip.get(k) {
            frames_checked += ce.frames_checked;
            points_inside = points_inside.max(ce.points_inside);
            body_points_inside = body_points_inside.max(ce.body_points_inside);
            if ce.deepest_mm > deepest_mm {
                deepest_mm = ce.deepest_mm;
                deepest_where = ce.deepest_where.clone();
            }
            if let Some(ref ws) = ce.worst_simultaneous {
                if ws.points_inside > worst_sim.points_inside {
                    worst_sim = ws.clone();
                }
            }
            if let Some(ref bws) = ce.body_worst_simultaneous {
                if bws.points_inside > body_worst_sim.points_inside {
                    body_worst_sim = bws.clone();
                }
            }
            for bp in &ce.outside_body_points {
                let e = all_bps.entry(bp.id).or_insert_with(|| bp.clone());
                if bp.depth_mm > e.depth_mm {
                    *e = bp.clone();
                }
            }
            for gv in &ce.groin_violations {
                let e = all_groin.entry(gv.id).or_insert_with(|| gv.clone());
                if gv.depth_mm > e.depth_mm {
                    *e = gv.clone();
                }
            }
            for (li, cl) in ce.against_layers.iter().enumerate() {
                if let Some(acc) = layer_acc.get_mut(li) {
                    acc.0 = acc.0.max(cl.points_inside);
                    if cl.deepest_mm > acc.1 {
                        acc.1 = cl.deepest_mm;
                        acc.2 = cl.deepest_where.clone();
                    }
                    if cl.worst_simultaneous.points_inside > acc.3.points_inside {
                        acc.3 = cl.worst_simultaneous.clone();
                    }
                }
            }
            new_by_clip.insert(k.clone(), ce.clone());
        }
    }

    let nv = out.total_points;
    out.frames_checked = frames_checked;
    out.points_inside = points_inside;
    out.rest_points_inside = new_by_clip.get("rest").map_or(0, |c| c.points_inside);
    out.worst_simultaneous = Some(worst_sim);
    out.share_inside = if nv > 0 { round4((points_inside as f64) / (nv as f64)) } else { 0.0 };
    out.deepest_mm = round3(deepest_mm);
    out.deepest_where = deepest_where;
    out.against_body.points_inside = body_points_inside;
    out.against_body.share_inside = if nv > 0 {
        round4((body_points_inside as f64) / (nv as f64))
    } else {
        0.0
    };
    out.against_body.worst_simultaneous = Some(body_worst_sim);
    if body_points_inside == 0 {
        out.against_body.deepest_mm = 0.0;
        out.against_body.deepest_where = None;
    }
    for (li, le) in out.against_layers.iter_mut().enumerate() {
        if let Some((l_in, l_deep, l_where, l_ws)) = layer_acc.get(li) {
            le.points_inside = *l_in;
            le.share_inside = if nv > 0 { round4((*l_in as f64) / (nv as f64)) } else { 0.0 };
            le.deepest_mm = round3(*l_deep);
            le.deepest_where = l_where.clone();
            le.worst_simultaneous = Some(l_ws.clone());
        }
    }
    if all_groin.is_empty() {
        out.groin.points_inside = 0;
        out.groin.genital_points_outside = 0;
        out.groin.deepest_mm = 0.0;
        out.groin.worst_clip = None;
        out.groin.worst_frame = None;
        out.groin.outside_body_point_ids.clear();
        out.groin.outside_body_point_names.clear();
        out.groin.violations.clear();
    } else {
        let worst_g = all_groin
            .values()
            .max_by(|a, b| a.depth_mm.total_cmp(&b.depth_mm))
            .cloned();
        out.groin.outside_body_point_ids = all_groin.keys().copied().collect();
        out.groin.outside_body_point_names = all_groin.values().map(|v| v.name.clone()).collect();
        out.groin.violations = all_groin.into_values().collect();
        if let Some(wg) = worst_g {
            out.groin.deepest_mm = wg.depth_mm;
            out.groin.worst_clip = Some(wg.clip);
            out.groin.worst_frame = Some(wg.frame);
        }
    }
    out.outside_body_point_ids = all_bps.keys().copied().collect();
    out.outside_body_point_names = all_bps.values().map(|v| v.name.clone()).collect();
    out.outside_body_points = all_bps.into_values().collect();
    out.by_clip = new_by_clip;
    if let Some(ref mut fp) = out.fingerprint {
        fp.clips = cur_clip_fps.clone();
    }
    out
}

/// Merge freshly-evaluated dirty clips (`fresh`, which always includes `"rest"`) with unchanged
/// cached clip entries (`reused_clip_names` from `cached`), updating all summary fields & fingerprints.
fn merge_cached_and_fresh_report(
    fresh: GarmentFitReport,
    cached: &GarmentFitReport,
    reused_clip_names: &[String],
    cur_clip_fps: &BTreeMap<String, String>,
) -> GarmentFitReport {
    let mut out = fresh;
    for cn in reused_clip_names {
        if let Some(ce) = cached.by_clip.get(cn) {
            out.by_clip.insert(cn.clone(), ce.clone());
        }
    }

    let mut frames_checked = 0usize;
    let mut deepest_mm = out.deepest_mm;
    let mut deepest_where = out.deepest_where.clone();
    let mut worst_sim = out.worst_simultaneous.clone().unwrap_or(WorstSimultaneous {
        points_inside: 0,
        clip: "rest".to_string(),
        frame: 0,
        time_s: 0.0,
    });
    let mut body_worst_sim = out
        .against_body
        .worst_simultaneous
        .clone()
        .unwrap_or(WorstSimultaneous {
            points_inside: 0,
            clip: "rest".to_string(),
            frame: 0,
            time_s: 0.0,
        });
    let mut all_bps: BTreeMap<u32, OutsideBodyPoint> = BTreeMap::new();
    let mut all_groin: BTreeMap<u32, OutsideBodyPoint> = BTreeMap::new();

    for ce in out.by_clip.values() {
        frames_checked += ce.frames_checked;
        if ce.points_inside > out.points_inside {
            out.points_inside = ce.points_inside;
        }
        if ce.body_points_inside > out.against_body.points_inside {
            out.against_body.points_inside = ce.body_points_inside;
        }
        if ce.deepest_mm > deepest_mm {
            deepest_mm = ce.deepest_mm;
            deepest_where = ce.deepest_where.clone();
        }
        if let Some(ref ws) = ce.worst_simultaneous {
            if ws.points_inside > worst_sim.points_inside {
                worst_sim = ws.clone();
            }
        }
        if let Some(ref bws) = ce.body_worst_simultaneous {
            if bws.points_inside > body_worst_sim.points_inside {
                body_worst_sim = bws.clone();
            }
        }
        for bp in &ce.outside_body_points {
            let e = all_bps.entry(bp.id).or_insert_with(|| bp.clone());
            if bp.depth_mm > e.depth_mm {
                *e = bp.clone();
            }
        }
        for gv in &ce.groin_violations {
            let e = all_groin.entry(gv.id).or_insert_with(|| gv.clone());
            if gv.depth_mm > e.depth_mm {
                *e = gv.clone();
            }
        }
        for (li, cl) in ce.against_layers.iter().enumerate() {
            if let Some(le) = out.against_layers.get_mut(li) {
                if cl.points_inside > le.points_inside {
                    le.points_inside = cl.points_inside;
                }
                if cl.deepest_mm > le.deepest_mm {
                    le.deepest_mm = round3(cl.deepest_mm);
                    le.deepest_where = cl.deepest_where.clone();
                }
                if le
                    .worst_simultaneous
                    .as_ref()
                    .is_none_or(|cur| cl.worst_simultaneous.points_inside > cur.points_inside)
                {
                    le.worst_simultaneous = Some(cl.worst_simultaneous.clone());
                }
            }
        }
    }

    let nv = out.total_points;
    out.frames_checked = frames_checked;
    out.share_inside = if nv > 0 { round4((out.points_inside as f64) / (nv as f64)) } else { 0.0 };
    out.against_body.share_inside = if nv > 0 {
        round4((out.against_body.points_inside as f64) / (nv as f64))
    } else {
        0.0
    };
    for le in &mut out.against_layers {
        le.share_inside = if nv > 0 { round4((le.points_inside as f64) / (nv as f64)) } else { 0.0 };
    }
    out.deepest_mm = round3(deepest_mm);
    out.deepest_where = deepest_where;
    out.worst_simultaneous = Some(worst_sim);
    out.against_body.worst_simultaneous = Some(body_worst_sim);
    out.outside_body_point_ids = all_bps.keys().copied().collect();
    out.outside_body_point_names = all_bps.values().map(|v| v.name.clone()).collect();
    out.outside_body_points = all_bps.into_values().collect();
    if !all_groin.is_empty() {
        let worst_g = all_groin
            .values()
            .max_by(|a, b| a.depth_mm.total_cmp(&b.depth_mm))
            .cloned();
        out.groin.outside_body_point_ids = all_groin.keys().copied().collect();
        out.groin.outside_body_point_names = all_groin.values().map(|v| v.name.clone()).collect();
        out.groin.violations = all_groin.into_values().collect();
        if let Some(wg) = worst_g {
            if wg.depth_mm > out.groin.deepest_mm {
                out.groin.deepest_mm = wg.depth_mm;
                out.groin.worst_clip = Some(wg.clip);
                out.groin.worst_frame = Some(wg.frame);
            }
        }
    }
    if let Some(ref mut fp) = out.fingerprint {
        fp.clips = cur_clip_fps.clone();
    }
    out
}

/// Run apparel fit checks on every `follow_skin` garment in `asset` / `scene`, attaching
/// `check.apparel`, `check.apparel_fit_ms`, and emitting `garment_pokes_through`,
/// `rigid_part_bends`, `stiff_part_stretches`, and `attachment_slips` warnings.
///
/// Slice 63 round 3 (item 12): when `asset.cached_apparel_fits` contains fit reports from
/// `p.fit(...)`, verifies cheap fingerprints and skips fit work for unchanged garments and clips,
/// refitting only what changed and keeping peak memory O(1) in frame count via streaming grids.
pub fn apply_apparel_fit_checks(check: &mut CheckOutput, asset: &Asset, scene: &SceneMesh) {
    let (person_opt, garments) = collect_person_and_garments(asset);
    let Some((body_name, person_report)) = person_opt else {
        return;
    };
    let Some(body_pm) = scene.meshes.iter().find(|m| m.name == body_name) else {
        return;
    };
    let body_skel_idx = body_pm.skin_data.as_ref().map(|sd| sd.skeleton_index);
    let nipple_name = format!("{body_name}_nipples");

    // Collect all non-body skinned parts on the person's skeleton for distortion checks
    // (includes both `follow_skin=True` garments and single-bone rigid accessories).
    let extra_skinned_indices: Vec<usize> = scene
        .meshes
        .iter()
        .enumerate()
        .filter_map(|(mi, pm)| {
            if pm.name == body_name || pm.name == nipple_name || !pm.tri_body_point_ids.is_empty() {
                return None;
            }
            let sd = pm.skin_data.as_ref()?;
            if body_skel_idx.is_none_or(|bsi| sd.skeleton_index == bsi) {
                Some(mi)
            } else {
                None
            }
        })
        .collect();

    if garments.is_empty() && extra_skinned_indices.is_empty() {
        return;
    }

    let t0 = Instant::now();
    let skel = body_pm
        .skin_data
        .as_ref()
        .and_then(|sd| scene.skeletons.get(sd.skeleton_index))
        .or_else(|| scene.skeletons.first());

    // Cheap fingerprints computed directly from `scene.meshes` & `asset.clips` (< 1 ms, ~0 MB).
    let has_cache_input = !asset.cached_apparel_fits.is_empty();
    let cur_fp_body = fingerprint_part_mesh(body_pm, Some(&person_report));
    let cur_fp_skel = fingerprint_skeleton(skel);
    let mut cur_clip_fps: BTreeMap<String, String> = BTreeMap::new();
    for c in &asset.clips {
        cur_clip_fps.insert(c.name.clone(), fingerprint_clip(c));
    }

    // Collect active garment mesh indices and cheap per-garment fingerprints.
    struct ActiveGarment {
        orig_gi: usize,
        name: String,
        mesh_idx: usize,
        fp_garment: String,
        fp_layers: BTreeMap<String, String>,
    }
    let mut active_garments: Vec<ActiveGarment> = Vec::with_capacity(garments.len());
    let mut name_to_mesh_idx: HashMap<String, usize> = HashMap::new();
    for (mi, pm) in scene.meshes.iter().enumerate() {
        name_to_mesh_idx.entry(pm.name.clone()).or_insert(mi);
    }
    let mut part_fp_cache: HashMap<usize, String> = HashMap::new();
    for (gi, ginfo) in garments.iter().enumerate() {
        let Some(&mi) = name_to_mesh_idx.get(&ginfo.name) else {
            continue;
        };
        let fp_g = part_fp_cache
            .entry(mi)
            .or_insert_with(|| fingerprint_part_mesh(&scene.meshes[mi], None))
            .clone();
        let mut fp_layers = BTreeMap::new();
        for oname in &ginfo.over_names {
            if let Some(&lmi) = name_to_mesh_idx.get(oname) {
                let fp_l = part_fp_cache
                    .entry(lmi)
                    .or_insert_with(|| fingerprint_part_mesh(&scene.meshes[lmi], None))
                    .clone();
                fp_layers.insert(oname.clone(), fp_l);
            }
        }
        active_garments.push(ActiveGarment {
            orig_gi: gi,
            name: ginfo.name.clone(),
            mesh_idx: mi,
            fp_garment: fp_g,
            fp_layers,
        });
    }

    // Plan cache hits vs partial refits vs full refits BEFORE building any WeldedSkinnedMesh or
    // TriSpatialGrid!
    enum GarmentPlan<'a> {
        ReuseExact(&'a GarmentFitReport),
        ReuseSubset(&'a GarmentFitReport, Vec<String>),
        PartialRefit {
            cached: &'a GarmentFitReport,
            reused_clips: Vec<String>,
            dirty_clips: Vec<Clip>,
        },
        FullRefit,
    }

    let mut plans: Vec<GarmentPlan<'_>> = Vec::with_capacity(active_garments.len());
    let mut any_needs_body_fit = false;
    let mut cache_reused_parts: Vec<String> = Vec::new();
    let mut cache_refitted_parts: Vec<String> = Vec::new();
    let mut cache_reused_clips: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut cache_refitted_clips: BTreeMap<String, Vec<String>> = BTreeMap::new();

    for ag in &active_garments {
        let cached_opt = if has_cache_input {
            find_matching_cached_report(
                &asset.cached_apparel_fits,
                &ag.name,
                &cur_fp_body,
                &cur_fp_skel,
                &ag.fp_garment,
                &ag.fp_layers,
            )
        } else {
            None
        };
        let Some(cached) = cached_opt else {
            any_needs_body_fit = true;
            if has_cache_input {
                cache_refitted_parts.push(ag.name.clone());
                let mut all_c = vec!["rest".to_string()];
                all_c.extend(asset.clips.iter().map(|c| c.name.clone()));
                cache_refitted_clips.insert(ag.name.clone(), all_c);
            }
            plans.push(GarmentPlan::FullRefit);
            continue;
        };

        let cached_fp = cached.fingerprint.as_ref().unwrap();
        let has_rest = cached.by_clip.contains_key("rest");
        let mut matched_clips: Vec<String> = Vec::new();
        let mut dirty_clips: Vec<Clip> = Vec::new();
        for c in &asset.clips {
            if cached_fp.clips.get(&c.name).is_some_and(|h| h == &cur_clip_fps[&c.name])
                && cached.by_clip.contains_key(&c.name)
            {
                matched_clips.push(c.name.clone());
            } else {
                dirty_clips.push(c.clone());
            }
        }

        if has_rest && dirty_clips.is_empty() && cached_fp.clips.len() == cur_clip_fps.len() {
            cache_reused_parts.push(ag.name.clone());
            let mut rc = vec!["rest".to_string()];
            rc.extend(matched_clips.iter().cloned());
            cache_reused_clips.insert(ag.name.clone(), rc);
            plans.push(GarmentPlan::ReuseExact(cached));
        } else if has_rest && dirty_clips.is_empty() {
            // Strict subset of cached clips: exact when <= 1 kept entry has `points_inside > 0`.
            let non_zero_kept = std::iter::once("rest")
                .chain(matched_clips.iter().map(|s| s.as_str()))
                .filter(|k| cached.by_clip.get(*k).is_some_and(|ce| ce.points_inside > 0))
                .count();
            if non_zero_kept <= 1 {
                cache_reused_parts.push(ag.name.clone());
                let mut rc = vec!["rest".to_string()];
                rc.extend(matched_clips.iter().cloned());
                cache_reused_clips.insert(ag.name.clone(), rc);
                plans.push(GarmentPlan::ReuseSubset(cached, matched_clips));
            } else {
                any_needs_body_fit = true;
                cache_refitted_parts.push(ag.name.clone());
                let mut all_c = vec!["rest".to_string()];
                all_c.extend(asset.clips.iter().map(|c| c.name.clone()));
                cache_refitted_clips.insert(ag.name.clone(), all_c);
                plans.push(GarmentPlan::FullRefit);
            }
        } else if has_rest && !matched_clips.is_empty() {
            // Partial clip reuse: keep all unchanged passing cached clips; evaluate only dirty clips
            // (plus any failing cached clip so union `points_inside` stays 100% exact).
            let mut reusable_clean: Vec<String> = Vec::new();
            let mut extra_dirty: Vec<Clip> = dirty_clips;
            for cn in &matched_clips {
                let is_clean = cached.by_clip.get(cn).is_some_and(|ce| ce.points_inside == 0);
                if is_clean {
                    reusable_clean.push(cn.clone());
                } else if let Some(c) = asset.clips.iter().find(|cl| cl.name == *cn) {
                    extra_dirty.push(c.clone());
                }
            }
            if !reusable_clean.is_empty() {
                any_needs_body_fit = true;
                cache_refitted_parts.push(ag.name.clone());
                cache_reused_clips.insert(ag.name.clone(), reusable_clean.clone());
                let mut refit_c = vec!["rest".to_string()];
                refit_c.extend(extra_dirty.iter().map(|c| c.name.clone()));
                cache_refitted_clips.insert(ag.name.clone(), refit_c);
                plans.push(GarmentPlan::PartialRefit {
                    cached,
                    reused_clips: reusable_clean,
                    dirty_clips: extra_dirty,
                });
            } else {
                any_needs_body_fit = true;
                cache_refitted_parts.push(ag.name.clone());
                let mut all_c = vec!["rest".to_string()];
                all_c.extend(asset.clips.iter().map(|c| c.name.clone()));
                cache_refitted_clips.insert(ag.name.clone(), all_c);
                plans.push(GarmentPlan::FullRefit);
            }
        } else {
            any_needs_body_fit = true;
            if has_cache_input {
                cache_refitted_parts.push(ag.name.clone());
                let mut all_c = vec!["rest".to_string()];
                all_c.extend(asset.clips.iter().map(|c| c.name.clone()));
                cache_refitted_clips.insert(ag.name.clone(), all_c);
            }
            plans.push(GarmentPlan::FullRefit);
        }
    }

    // Check whether any undeclared garment pair actually needs overlap checking (2+ garments that
    // are neither sibling wearable panels nor `over=` each other, AND whose rest AABBs overlap).
    let mut undeclared_pairs: Vec<(usize, usize)> = Vec::new();
    if active_garments.len() >= 2 {
        for i in 0..active_garments.len() {
            for j in (i + 1)..active_garments.len() {
                let wm_i = scene.wearable_meshes.get(&active_garments[i].mesh_idx);
                let wm_j = scene.wearable_meshes.get(&active_garments[j].mesh_idx);
                if wm_i.is_some() && wm_i == wm_j {
                    continue;
                }
                let over_i = &garments[active_garments[i].orig_gi].over_names;
                let over_j = &garments[active_garments[j].orig_gi].over_names;
                if over_i.iter().any(|n| n == &active_garments[j].name)
                    || over_j.iter().any(|n| n == &active_garments[i].name)
                {
                    continue;
                }
                let bi = &scene.meshes[active_garments[i].mesh_idx].bounds;
                let bj = &scene.meshes[active_garments[j].mesh_idx].bounds;
                if bi.max.x < bj.min.x - 0.01
                    || bj.max.x < bi.min.x - 0.01
                    || bi.max.y < bj.min.y - 0.01
                    || bj.max.y < bi.min.y - 0.01
                    || bi.max.z < bj.min.z - 0.01
                    || bj.max.z < bi.min.z - 0.01
                {
                    continue;
                }
                undeclared_pairs.push((i, j));
            }
        }
    }

    // Collect open-panel coverage specs upfront so we know whether any uncached coverage needs body.
    fn collect_panel_cover_specs(nodes: &[SceneNode], out: &mut Vec<(String, PanelCoverSpec)>) {
        for n in nodes {
            match n {
                SceneNode::Part(p) => {
                    if let Some(spec) = p
                        .game
                        .apparel_over
                        .as_deref()
                        .and_then(|m| m.panel_cover.clone())
                    {
                        let name = p.name.clone().unwrap_or_else(|| "panel".to_string());
                        out.push((name, spec));
                    }
                }
                SceneNode::Group(g) => collect_panel_cover_specs(&g.children, out),
                _ => {}
            }
        }
    }
    let mut cov_specs = Vec::new();
    collect_panel_cover_specs(&asset.children, &mut cov_specs);

    // Lazily build `body_welded` + `body_grid_rest` ONLY when at least one uncached fit,
    // overlapping undeclared pair, or uncached panel coverage actually needs the body surface!
    let mut body_cache: Option<(WeldedSkinnedMesh, TriSpatialGrid)> = None;
    fn get_body<'a>(
        cache: &'a mut Option<(WeldedSkinnedMesh, TriSpatialGrid)>,
        body_pm: &PartMesh,
        person_report: &PersonReport,
    ) -> &'a (WeldedSkinnedMesh, TriSpatialGrid) {
        cache.get_or_insert_with(|| {
            let bw = WeldedSkinnedMesh::from_part_mesh(body_pm, Some(person_report));
            let bg = TriSpatialGrid::build(&bw.rest_verts, &bw.tris, 0.045);
            (bw, bg)
        })
    }

    let frames = build_sampled_frames(skel, &asset.clips);

    // Lazily weld garments on demand (cached garments skip welding for fit completely!).
    let mut welded_by_mesh: HashMap<usize, WeldedSkinnedMesh> = HashMap::new();
    let mut outer_tris_by_mesh: HashMap<usize, Vec<[usize; 3]>> = HashMap::new();

    if any_needs_body_fit || !undeclared_pairs.is_empty() {
        let _ = get_body(&mut body_cache, body_pm, &person_report);
    }

    let mut fit_reports: Vec<GarmentFitReport> = Vec::with_capacity(active_garments.len());

    for (idx, ag) in active_garments.iter().enumerate() {
        match &plans[idx] {
            GarmentPlan::ReuseExact(cached) => {
                let mut rep = (*cached).clone();
                rep.garment = ag.name.clone();
                fit_reports.push(rep);
            }
            GarmentPlan::ReuseSubset(cached, matched) => {
                fit_reports.push(subset_cached_report(cached, &ag.name, matched, &cur_clip_fps));
            }
            GarmentPlan::PartialRefit {
                cached,
                reused_clips,
                dirty_clips,
            } => {
                let (body_welded, body_grid_rest) = get_body(&mut body_cache, body_pm, &person_report);
                let over_names = &garments[ag.orig_gi].over_names;
                welded_by_mesh
                    .entry(ag.mesh_idx)
                    .or_insert_with(|| WeldedSkinnedMesh::from_part_mesh(&scene.meshes[ag.mesh_idx], None));
                let mut inner_owned: Vec<(String, usize)> = Vec::new();
                for oname in over_names {
                    if let Some(&lmi) = name_to_mesh_idx.get(oname) {
                        if lmi != ag.mesh_idx {
                            let lw = welded_by_mesh
                                .entry(lmi)
                                .or_insert_with(|| WeldedSkinnedMesh::from_part_mesh(&scene.meshes[lmi], None));
                            outer_tris_by_mesh
                                .entry(lmi)
                                .or_insert_with(|| lw.outer_tris_against_body(body_grid_rest));
                            inner_owned.push((oname.clone(), lmi));
                        }
                    }
                }
                let gw = &welded_by_mesh[&ag.mesh_idx];
                let inner_refs: Vec<(String, &WeldedSkinnedMesh, Vec<[usize; 3]>)> = inner_owned
                    .iter()
                    .map(|(n, lmi)| (n.clone(), &welded_by_mesh[lmi], outer_tris_by_mesh[lmi].clone()))
                    .collect();
                let partial_frames = build_sampled_frames(skel, dirty_clips);
                let mut fresh = measure_garment_fit_core(
                    &ag.name,
                    over_names,
                    body_welded,
                    gw,
                    &inner_refs,
                    Some(&person_report),
                    skel,
                    &partial_frames,
                    body_grid_rest,
                );
                fresh.fingerprint = Some(FitFingerprint {
                    version: FIT_FINGERPRINT_VERSION,
                    body: cur_fp_body.clone(),
                    skeleton: cur_fp_skel.clone(),
                    garment: ag.fp_garment.clone(),
                    layers: ag.fp_layers.clone(),
                    clips: cur_clip_fps.clone(),
                });
                fit_reports.push(merge_cached_and_fresh_report(
                    fresh,
                    cached,
                    reused_clips,
                    &cur_clip_fps,
                ));
            }
            GarmentPlan::FullRefit => {
                let (body_welded, body_grid_rest) = get_body(&mut body_cache, body_pm, &person_report);
                let over_names = &garments[ag.orig_gi].over_names;
                welded_by_mesh
                    .entry(ag.mesh_idx)
                    .or_insert_with(|| WeldedSkinnedMesh::from_part_mesh(&scene.meshes[ag.mesh_idx], None));
                let mut inner_owned: Vec<(String, usize)> = Vec::new();
                for oname in over_names {
                    if let Some(&lmi) = name_to_mesh_idx.get(oname) {
                        if lmi != ag.mesh_idx {
                            let lw = welded_by_mesh
                                .entry(lmi)
                                .or_insert_with(|| WeldedSkinnedMesh::from_part_mesh(&scene.meshes[lmi], None));
                            outer_tris_by_mesh
                                .entry(lmi)
                                .or_insert_with(|| lw.outer_tris_against_body(body_grid_rest));
                            inner_owned.push((oname.clone(), lmi));
                        }
                    }
                }
                let gw = &welded_by_mesh[&ag.mesh_idx];
                let inner_refs: Vec<(String, &WeldedSkinnedMesh, Vec<[usize; 3]>)> = inner_owned
                    .iter()
                    .map(|(n, lmi)| (n.clone(), &welded_by_mesh[lmi], outer_tris_by_mesh[lmi].clone()))
                    .collect();
                let mut rep = measure_garment_fit_core(
                    &ag.name,
                    over_names,
                    body_welded,
                    gw,
                    &inner_refs,
                    Some(&person_report),
                    skel,
                    &frames,
                    body_grid_rest,
                );
                rep.fingerprint = Some(FitFingerprint {
                    version: FIT_FINGERPRINT_VERSION,
                    body: cur_fp_body.clone(),
                    skeleton: cur_fp_skel.clone(),
                    garment: ag.fp_garment.clone(),
                    layers: ag.fp_layers.clone(),
                    clips: cur_clip_fps.clone(),
                });
                fit_reports.push(rep);
            }
        }
    }

    // Slice 68 item 2 & round 2 item 1: populate `hidden_triangles` and per-key weight-1 fit
    // (`by_key`, counting only unhidden points) on every active garment carrying body morphs.
    let body_mesh_idx_opt = scene.meshes.iter().position(|m| m.name == body_name);
    let hidden_body_tris: Vec<bool> = body_mesh_idx_opt
        .map(|bmi| crate::hide_mask::hidden_tri_mask_for_mesh(scene, bmi))
        .unwrap_or_default();
    let mut hidden_triangles_by_part: BTreeMap<String, usize> = BTreeMap::new();
    for (&c_mi, entries) in &scene.hide_masks {
        let cnt: usize = entries.iter().map(|(_, ts)| ts.len()).sum();
        if cnt > 0 {
            let pname = scene
                .wearable_meshes
                .get(&c_mi)
                .cloned()
                .unwrap_or_else(|| scene.meshes[c_mi].name.clone());
            *hidden_triangles_by_part.entry(pname).or_insert(0) += cnt;
        }
    }
    for (idx, ag) in active_garments.iter().enumerate() {
        fit_reports[idx].hidden_triangles =
            crate::hide_mask::hidden_triangle_count_for_part(scene, ag.mesh_idx);
    }
    if !body_pm.morph_targets.is_empty() {
        let mut body_key_grids: HashMap<String, TriSpatialGrid> = HashMap::new();
        for (idx, ag) in active_garments.iter().enumerate() {
            let g_pm = &scene.meshes[ag.mesh_idx];
            if g_pm.morph_targets.is_empty() || !fit_reports[idx].by_key.is_empty() {
                continue;
            }
            let (body_welded, body_grid_rest) = get_body(&mut body_cache, body_pm, &person_report);
            welded_by_mesh
                .entry(ag.mesh_idx)
                .or_insert_with(|| WeldedSkinnedMesh::from_part_mesh(g_pm, None));
            let over_names = &garments[ag.orig_gi].over_names;
            let mut inner_owned: Vec<(String, usize)> = Vec::new();
            for oname in over_names {
                if let Some(&lmi) = name_to_mesh_idx.get(oname) {
                    if lmi != ag.mesh_idx {
                        let lw = welded_by_mesh
                            .entry(lmi)
                            .or_insert_with(|| WeldedSkinnedMesh::from_part_mesh(&scene.meshes[lmi], None));
                        outer_tris_by_mesh
                            .entry(lmi)
                            .or_insert_with(|| lw.outer_tris_against_body(body_grid_rest));
                        inner_owned.push((oname.clone(), lmi));
                    }
                }
            }
            let gw = &welded_by_mesh[&ag.mesh_idx];
            let inner_key_refs: Vec<(String, &PartMesh, &WeldedSkinnedMesh, Vec<[usize; 3]>)> =
                inner_owned
                    .iter()
                    .map(|(n, lmi)| {
                        (
                            n.clone(),
                            &scene.meshes[*lmi],
                            &welded_by_mesh[lmi],
                            outer_tris_by_mesh[lmi].clone(),
                        )
                    })
                    .collect();
            let hidden_garment = crate::hide_mask::hidden_tri_mask_for_mesh(scene, ag.mesh_idx);
            fit_reports[idx].by_key = crate::apparel_keys::compute_garment_key_fit(
                body_pm,
                body_welded,
                body_grid_rest,
                g_pm,
                gw,
                &inner_key_refs,
                &hidden_body_tris,
                Some(&hidden_garment),
                &mut body_key_grids,
            );
        }
    }

    // Check undeclared pairwise overlaps between `follow_skin` garments with overlapping rest AABBs
    // (streaming per-frame spatial grids so peak memory stays tiny).
    if !undeclared_pairs.is_empty() {
        let (body_welded, body_grid_rest) = get_body(&mut body_cache, body_pm, &person_report);
        for &(i, j) in &undeclared_pairs {
            let mi = active_garments[i].mesh_idx;
            let mj = active_garments[j].mesh_idx;
            let name_i = &active_garments[i].name;
            let name_j = &active_garments[j].name;
            for &m in &[mi, mj] {
                let w = welded_by_mesh
                    .entry(m)
                    .or_insert_with(|| WeldedSkinnedMesh::from_part_mesh(&scene.meshes[m], None));
                outer_tris_by_mesh
                    .entry(m)
                    .or_insert_with(|| w.outer_tris_against_body(body_grid_rest));
            }
            let wi = &welded_by_mesh[&mi];
            let wj = &welded_by_mesh[&mj];
            let oi = &outer_tris_by_mesh[&mi];
            let oj = &outer_tris_by_mesh[&mj];

            let (j_in_i, j_out_i, j_deep_mm, j_where, j_worst_sim) = measure_pair_penetration(
                wj,
                wi,
                oi,
                body_welded,
                body_grid_rest,
                name_i,
                &frames,
            );
            let (i_in_j, i_out_j, _i_deep_mm, _i_where, _i_worst_sim) = measure_pair_penetration(
                wi,
                wj,
                oj,
                body_welded,
                body_grid_rest,
                name_j,
                &frames,
            );

            let nv_i = wi.rest_verts.len().max(1);
            let nv_j = wj.rest_verts.len().max(1);
            let major_shared_coverage = (j_in_i + j_out_i) * 100 >= 15 * nv_j
                || (i_in_j + i_out_j) * 100 >= 15 * nv_i;
            let major_mutual_crossing =
                i_in_j * 100 >= 5 * nv_i && j_in_i * 100 >= 5 * nv_j;
            let fault = (major_shared_coverage && j_in_i > 0) || major_mutual_crossing;
            if !fault {
                continue;
            }
            let (outer_idx, inner_name, pts_in, deep_mm, where_opt) =
                (j, name_i.clone(), j_in_i, j_deep_mm, j_where);

            let rep = &mut fit_reports[outer_idx];
            let nv = rep.total_points.max(1);
            rep.against_layers.push(LayerFitEntry {
                layer: inner_name,
                points_inside: pts_in,
                share_inside: round4((pts_in as f64) / (nv as f64)),
                deepest_mm: round3(deep_mm),
                deepest_where: where_opt.clone(),
                worst_simultaneous: Some(j_worst_sim.clone()),
                clearance_by_region: BTreeMap::new(),
            });
            if rep
                .worst_simultaneous
                .as_ref()
                .is_none_or(|cur| j_worst_sim.points_inside > cur.points_inside)
            {
                rep.worst_simultaneous = Some(j_worst_sim);
            }
            rep.points_inside = rep.points_inside.max(pts_in);
            rep.share_inside = round4((rep.points_inside as f64) / (nv as f64));
            if deep_mm > rep.deepest_mm {
                rep.deepest_mm = round3(deep_mm);
                rep.deepest_where = where_opt;
            }
        }
    }

    // Emit `garment_pokes_through` warning (class "defect") for every garment with points inside
    // (> 0.5 mm) or groin violation (works identically for fresh AND reused cached reports!).
    for rep in &fit_reports {
        let has_groin_fault =
            rep.groin.anatomy && (rep.groin.points_inside > 0 || rep.groin.genital_points_outside > 0);
        if rep.points_inside == 0 && !has_groin_fault {
            continue;
        }
        let where_info = rep.deepest_where.as_ref();
        let region = where_info
            .map(|w| w.region.clone())
            .unwrap_or_else(|| "torso".to_string());
        let clip = where_info
            .map(|w| w.clip.clone())
            .or_else(|| rep.groin.worst_clip.clone())
            .unwrap_or_else(|| "rest".to_string());
        let frame = where_info
            .map(|w| w.frame)
            .or(rep.groin.worst_frame)
            .unwrap_or(0);
        let time_s = where_info.map(|w| w.time_s).unwrap_or(0.0);
        let against = where_info
            .map(|w| w.against.clone())
            .unwrap_or_else(|| "body".to_string());
        let depth_mm = rep.deepest_mm.max(rep.groin.deepest_mm);

        let pct = rep.share_inside * 100.0;
        let msg = if has_groin_fault && rep.points_inside == 0 {
            format!(
                "Garment '{}' violates the groin envelope ({} garment point(s) inside, {} genital point(s) outside), deepest {:.2} mm in region '{}' (clip '{}', frame {}).",
                rep.garment,
                rep.groin.points_inside,
                rep.groin.genital_points_outside,
                depth_mm,
                region,
                clip,
                frame
            )
        } else {
            format!(
                "Garment '{}' pokes through {} at {} point(s) ({:.1}%), deepest {:.2} mm in region '{}' (clip '{}', frame {} at {:.3}s).",
                rep.garment,
                if against == "body" { "the body".to_string() } else { format!("'{}'", against) },
                rep.points_inside,
                pct,
                depth_mm,
                region,
                clip,
                frame,
                time_s
            )
        };
        let mut issue = ReportIssue::new("garment_pokes_through", msg);
        issue.part = Some(rep.garment.clone());
        issue.clip = Some(clip);
        issue.time_s = Some(time_s);
        issue.distance_m = Some(round4(depth_mm / 1000.0));
        issue.point_m = where_info.map(|w| w.point_m);
        issue.region = Some(region);
        issue.depth_mm = Some(round3(depth_mm));
        issue.against = Some(against);
        issue.issue_class = Some("defect".to_string());
        check.warnings.push(issue);
    }

    // Slice 63 round 2 (item 5): distortion checks (rigid bending & stiff leather stretch)
    // across all non-body skinned parts on the person's skeleton.
    let mut distortion_reports: Vec<PartDistortionReport> =
        Vec::with_capacity(extra_skinned_indices.len());
    for &mi in &extra_skinned_indices {
        let pm = &scene.meshes[mi];
        let d_rep = if let Some(w) = welded_by_mesh.get(&mi) {
            measure_part_distortion(pm, w, &frames)
        } else {
            let welded = WeldedSkinnedMesh::from_part_mesh(pm, None);
            measure_part_distortion(pm, &welded, &frames)
        };
        if d_rep.warns {
            if d_rep.kind == "rigid" {
                let bend_mm = d_rep.max_bend_mm.unwrap_or(0.0);
                let clip_s = d_rep.clip.clone().unwrap_or_else(|| "rest".to_string());
                let frame_i = d_rep.frame.unwrap_or(0);
                let pair = d_rep.point_pair.unwrap_or([0, 0]);
                let msg = format!(
                    "Rigid part '{}' bends by {:.2} mm (> 0.50 mm) between points [{}, {}] in clip '{}' frame {}.",
                    d_rep.part, bend_mm, pair[0], pair[1], clip_s, frame_i
                );
                let mut issue = ReportIssue::new("rigid_part_bends", msg);
                issue.part = Some(d_rep.part.clone());
                issue.clip = Some(clip_s);
                issue.distance_m = Some(round4(bend_mm / 1000.0));
                issue.depth_mm = Some(bend_mm);
                issue.issue_class = Some("defect".to_string());
                check.warnings.push(issue);
            } else if d_rep.kind == "stiff" {
                let pct = d_rep.max_edge_stretch_pct.unwrap_or(0.0);
                let clip_s = d_rep.clip.clone().unwrap_or_else(|| "rest".to_string());
                let frame_i = d_rep.frame.unwrap_or(0);
                let edge = d_rep.edge.unwrap_or([0, 0]);
                let msg = format!(
                    "Stiff part '{}' stretches by {:.2}% (> 5.0%) on edge [{}, {}] in clip '{}' frame {}.",
                    d_rep.part, pct, edge[0], edge[1], clip_s, frame_i
                );
                let mut issue = ReportIssue::new("stiff_part_stretches", msg);
                issue.part = Some(d_rep.part.clone());
                issue.clip = Some(clip_s);
                issue.issue_class = Some("defect".to_string());
                check.warnings.push(issue);
            }
        }
        distortion_reports.push(d_rep);
    }

    // Slice 63 round 2 (item 7): attachment seat slip checks (warns > 3.0 mm).
    let att_specs = collect_attachment_specs(asset);
    let mut attachment_reports: Vec<AttachmentSeatReport> = Vec::with_capacity(att_specs.len());
    for (att_name, spec) in &att_specs {
        let Some(att_pm) = scene.meshes.iter().find(|m| m.name == *att_name) else {
            continue;
        };
        let seat_pm_opt = if spec.seat_part == "body" || spec.seat_part == body_name {
            Some(body_pm)
        } else {
            scene.meshes.iter().enumerate().find_map(|(mi, m)| {
                if m.name == spec.seat_part
                    || scene.wearable_meshes.get(&mi).map(|s| s.as_str()) == Some(spec.seat_part.as_str())
                {
                    Some(m)
                } else {
                    None
                }
            })
        };
        let Some(seat_pm) = seat_pm_opt else {
            continue;
        };
        let att_w = WeldedSkinnedMesh::from_part_mesh(att_pm, None);
        let seat_w = WeldedSkinnedMesh::from_part_mesh(seat_pm, None);
        if let Some(arep) = measure_attachment_slip(
            att_name,
            spec,
            &att_w,
            &seat_w,
            skel,
            &asset.clips,
            &frames,
        ) {
            if arep.warns {
                let clip_s = arep.clip.clone().unwrap_or_else(|| "rest".to_string());
                let frame_i = arep.frame.unwrap_or(0);
                let msg = format!(
                    "Attachment '{}' slips {:.2} mm (> 3.00 mm) off seat '{}' in clip '{}' frame {}.",
                    arep.part, arep.max_slip_mm, arep.seat, clip_s, frame_i
                );
                let mut issue = ReportIssue::new("attachment_slips", msg);
                issue.part = Some(arep.part.clone());
                issue.against = Some(arep.seat.clone());
                issue.clip = Some(clip_s);
                issue.distance_m = Some(round4(arep.max_slip_mm / 1000.0));
                issue.depth_mm = Some(arep.max_slip_mm);
                issue.point_m = Some(arep.anchor_point_m);
                issue.issue_class = Some("defect".to_string());
                check.warnings.push(issue);
            }
            for fr in &mut fit_reports {
                if fr.garment == arep.part {
                    fr.seat = Some(arep.clone());
                }
            }
            attachment_reports.push(arep);
        }
    }

    // Slice 63 round 2 (item 6): open-panel coverage checks for any part tagged with `covers=`
    // (reusing cached `panel_coverage` on an exact full hit when spec matches).
    let mut coverage_reports: Vec<OpenPanelCoverageReport> = Vec::new();
    for (pname, spec) in &cov_specs {
        if let Some(reused_cov) = fit_reports.iter().enumerate().find_map(|(idx, fr)| {
            if fr.garment == *pname && matches!(plans[idx], GarmentPlan::ReuseExact(_)) {
                fr.panel_coverage.as_ref().filter(|pc| {
                    pc.covers == spec.covers
                        && pc.side.eq_ignore_ascii_case(&spec.side)
                })
            } else {
                None
            }
        }) {
            coverage_reports.push(reused_cov.clone());
            continue;
        }
        let Some(pm) = scene.meshes.iter().find(|m| m.name == *pname) else {
            continue;
        };
        let (body_welded, body_grid_rest) = get_body(&mut body_cache, body_pm, &person_report);
        let gw = WeldedSkinnedMesh::from_part_mesh(pm, None);
        let crep = measure_open_panel_coverage(
            pname,
            spec,
            body_welded,
            &gw,
            skel,
            &frames,
            body_grid_rest,
        );
        coverage_reports.push(crep);
    }

    // Slice 63 round 2 (item 4): collect per-part bind-time push-out reports.
    let mut push_reports: Vec<BindPushReport> = Vec::new();
    fn collect_push_reports(nodes: &[SceneNode], out: &mut Vec<BindPushReport>) {
        for n in nodes {
            match n {
                SceneNode::Part(p) => {
                    if let Some(pr) = p
                        .game
                        .apparel_over
                        .as_deref()
                        .and_then(|m| m.push_report.clone())
                    {
                        out.push(pr);
                    }
                }
                SceneNode::Group(g) => collect_push_reports(&g.children, out),
                _ => {}
            }
        }
    }
    collect_push_reports(&asset.children, &mut push_reports);
    let push_by_name: HashMap<String, BindPushReport> = push_reports
        .iter()
        .map(|pr| (pr.part.clone(), pr.clone()))
        .collect();
    for fr in &mut fit_reports {
        if let Some(pr) = push_by_name.get(&fr.garment) {
            fr.push = Some(pr.clone());
        }
    }

    let fit_cache = if has_cache_input {
        Some(FitCacheSummary {
            reused_parts: cache_reused_parts,
            refitted_parts: cache_refitted_parts,
            reused_clips: cache_reused_clips,
            refitted_clips: cache_refitted_clips,
        })
    } else {
        None
    };

    // Slice 63 round 4 (item 17): ground check for shoes (bare vs dressed soles, L & R, sole trim included).
    let mut footwear_entries: Vec<(usize, Option<&str>)> = Vec::new();
    for &mi in &extra_skinned_indices {
        let pm = &scene.meshes[mi];
        let wname = scene.wearable_meshes.get(&mi).map(|s| s.as_str());
        let fw = welded_by_mesh
            .entry(mi)
            .or_insert_with(|| WeldedSkinnedMesh::from_part_mesh(pm, None));
        if is_footwear_part_mesh(pm, wname, fw, skel) {
            footwear_entries.push((mi, wname));
        }
    }
    let (ground_report, ground_lr_map) = if !footwear_entries.is_empty() {
        let (body_welded, _) = get_body(&mut body_cache, body_pm, &person_report);
        let fw_refs: Vec<(&PartMesh, Option<&str>, &WeldedSkinnedMesh)> = footwear_entries
            .iter()
            .map(|&(mi, wname)| (&scene.meshes[mi], wname, &welded_by_mesh[&mi]))
            .collect();
        let gr = measure_shoe_ground_check(body_welded, &fw_refs, skel, &asset.clips);
        let lr = gr.ground_mm_left_right.clone();
        (Some(gr), lr)
    } else {
        (None, BTreeMap::new())
    };
    if let Some(ref gr) = ground_report {
        let fw_names: BTreeSet<&str> = footwear_entries
            .iter()
            .map(|&(mi, _)| scene.meshes[mi].name.as_str())
            .collect();
        for fr in &mut fit_reports {
            if fw_names.contains(fr.garment.as_str()) {
                fr.ground = Some(gr.clone());
                fr.ground_mm_left_right = ground_lr_map.clone();
            }
        }
    }

    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
    if let Some(ref mut pr) = check.person {
        pr.fit = fit_reports.clone();
    }
    check.ground_mm_left_right = ground_lr_map.clone();
    check.apparel = Some(ApparelReport {
        fit: fit_reports,
        distortion: distortion_reports,
        attachments: attachment_reports,
        coverage: coverage_reports,
        push: push_reports,
        fit_cache,
        ground: ground_report,
        ground_mm_left_right: ground_lr_map,
        hidden_triangles: hidden_triangles_by_part,
    });
    check.apparel_fit_ms = Some(round4(elapsed_ms));
}

fn measure_pair_penetration(
    outer_welded: &WeldedSkinnedMesh,
    inner_welded: &WeldedSkinnedMesh,
    inner_outer_tris: &[[usize; 3]],
    body_welded: &WeldedSkinnedMesh,
    body_grid_rest: &TriSpatialGrid,
    inner_name: &str,
    frames: &[SampledFrame],
) -> (usize, usize, f64, Option<DeepestWhere>, WorstSimultaneous) {
    let nv = outer_welded.rest_verts.len();
    let mut in_flags = vec![false; nv];
    let mut out_flags = vec![false; nv];
    let mut deepest_mm = 0.0_f64;
    let mut deepest_where: Option<DeepestWhere> = None;
    let mut worst_sim = WorstSimultaneous {
        points_inside: 0,
        clip: "rest".to_string(),
        frame: 0,
        time_s: 0.0,
    };

    for (fi, frame) in frames.iter().enumerate() {
        let gv = outer_welded.pose_verts(frame.skin_mats.as_deref());
        let posed_bg_owned;
        let b_grid: &TriSpatialGrid = if fi == 0 && frame.skin_mats.is_none() {
            body_grid_rest
        } else {
            let bv = body_welded.pose_verts(frame.skin_mats.as_deref());
            posed_bg_owned = TriSpatialGrid::build(&bv, &body_welded.tris, 0.045);
            &posed_bg_owned
        };
        let lv = inner_welded.pose_verts(frame.skin_mats.as_deref());
        let l_grid = TriSpatialGrid::build(&lv, inner_outer_tris, 0.045);
        let mut frame_in = 0usize;
        for i in 0..nv {
            let p = gv[i];
            let (b_ti, q_b, n_b, _, sd_b) = b_grid.signed_distance_closed(p);
            if let Some((sd_l, _, _, _, _)) = query_point_against_layer(p, q_b, n_b, sd_b, &l_grid) {
                if sd_l < -CONTACT_TOLERANCE_M {
                    in_flags[i] = true;
                    frame_in += 1;
                    let d_mm = -sd_l * 1000.0;
                    if d_mm > deepest_mm {
                        deepest_mm = d_mm;
                        let reg = body_welded
                            .tri_region
                            .get(b_ti)
                            .cloned()
                            .unwrap_or_else(|| "torso".to_string());
                        deepest_where = Some(DeepestWhere {
                            region: reg,
                            clip: frame.clip_name.clone(),
                            frame: frame.frame_idx,
                            time_s: frame.time_s,
                            against: inner_name.to_string(),
                            point_m: [round4(p.x), round4(p.y), round4(p.z)],
                            body_point_id: None,
                            body_point_name: None,
                        });
                    }
                } else if sd_l > CONTACT_TOLERANCE_M {
                    out_flags[i] = true;
                }
            }
        }
        if frame_in > worst_sim.points_inside {
            worst_sim = WorstSimultaneous {
                points_inside: frame_in,
                clip: frame.clip_name.clone(),
                frame: frame.frame_idx,
                time_s: frame.time_s,
            };
        }
    }

    (
        in_flags.iter().filter(|&&b| b).count(),
        out_flags.iter().filter(|&&b| b).count(),
        deepest_mm,
        deepest_where,
        worst_sim,
    )
}

// =========================================================================
// Layering & universal `follow_skin` binding (`over=...`, non-cage support)
// =========================================================================

struct LayerSurface {
    grid: TriSpatialGrid,
    tri_joints: Vec<[[u16; 4]; 3]>,
    tri_weights: Vec<[[f32; 4]; 3]>,
    /// Maps each outer-grid triangle index back to the inner layer's original `pm.triangles` face index.
    outer_orig_tri_idx: Vec<usize>,
}

impl LayerSurface {
    fn from_part(
        layer: &Part,
        body_grid: &TriSpatialGrid,
        body_welded: &WeldedSkinnedMesh,
        bone_name_to_idx: &HashMap<String, u16>,
    ) -> Self {
        let lname = layer.name.clone().unwrap_or_else(|| "layer".to_string());
        let pm = layer.build_mesh(lname.clone(), lname);
        let mut vert_map: HashMap<(i64, i64, i64), usize> = HashMap::with_capacity(pm.triangles.len());
        let mut verts: Vec<Vec3> = Vec::with_capacity(pm.triangles.len());
        let mut all_tris: Vec<[usize; 3]> = Vec::with_capacity(pm.triangles.len());
        let mut all_orig_idx: Vec<usize> = Vec::with_capacity(pm.triangles.len());
        let mut all_tj: Vec<[[u16; 4]; 3]> = Vec::with_capacity(pm.triangles.len());
        let mut all_tw: Vec<[[f32; 4]; 3]> = Vec::with_capacity(pm.triangles.len());

        let pre_cs = layer.game.follow_skin.as_ref();
        // Remap `pre_cs.bone_names` indices into `bone_name_to_idx` (body's canonical bone table).
        let cs_remap: Vec<u16> = if let Some(cs) = pre_cs {
            cs.bone_names
                .iter()
                .map(|bn| bone_name_to_idx.get(bn).copied().unwrap_or(0))
                .collect()
        } else {
            Vec::new()
        };

        for (ti, tri) in pm.triangles.iter().enumerate() {
            let mut idx = [0usize; 3];
            let mut tj = [[0u16; 4]; 3];
            let mut tw = [[0.0f32; 4]; 3];
            for c in 0..3 {
                let p = tri.v[c];
                let vi = *vert_map.entry(quant_key(p)).or_insert_with(|| {
                    let id = verts.len();
                    verts.push(p);
                    id
                });
                idx[c] = vi;
                if let Some(cs) = pre_cs {
                    if ti < cs.tri_joints.len() {
                        let raw_j = cs.tri_joints[ti][c];
                        let raw_w = cs.tri_weights[ti][c];
                        for s in 0..4 {
                            let bi = raw_j[s] as usize;
                            tj[c][s] = cs_remap.get(bi).copied().unwrap_or(0);
                            tw[c][s] = raw_w[s];
                        }
                        continue;
                    }
                }
                // Fallback if inner layer was not bound with `follow_skin`: sample body skin weights.
                let (b_ti, _, _, bary, _, _) = body_grid.closest(p);
                let (j4, w4) = sample_welded_skin(body_welded, b_ti, bary);
                tj[c] = j4;
                tw[c] = w4;
            }
            if idx[0] != idx[1] && idx[1] != idx[2] && idx[2] != idx[0] {
                all_tris.push(idx);
                all_orig_idx.push(ti);
                all_tj.push(tj);
                all_tw.push(tw);
            }
        }

        // Filter to outer-facing sheet (handles double-sided `mw.cloth` and single-sided shells).
        let mut pos_cnt = 0usize;
        let mut neg_cnt = 0usize;
        let mut dots = Vec::with_capacity(all_tris.len());
        for &[a, b, c] in &all_tris {
            let v0 = verts[a];
            let v1 = verts[b];
            let v2 = verts[c];
            let cen = v0.add(v1).add(v2).scale(1.0 / 3.0);
            let fn_v = v1.sub(v0).cross(v2.sub(v0));
            let fl = fn_v.length();
            let f_norm = if fl > 1e-18 { fn_v.scale(1.0 / fl) } else { VEC3_Y };
            let (_, _, n_body, _, _, _) = body_grid.closest(cen);
            let d = f_norm.dot(n_body);
            dots.push(d);
            if d >= 0.15 {
                pos_cnt += 1;
            } else if d <= -0.15 {
                neg_cnt += 1;
            }
        }
        let total = all_tris.len();
        let mut outer_tris = Vec::with_capacity(total);
        let mut outer_orig_tri_idx = Vec::with_capacity(total);
        let mut outer_tj = Vec::with_capacity(total);
        let mut outer_tw = Vec::with_capacity(total);
        if total > 0 && pos_cnt * 4 >= total && neg_cnt * 4 >= total {
            for ti in 0..total {
                if dots[ti] > -0.05 {
                    outer_tris.push(all_tris[ti]);
                    outer_orig_tri_idx.push(all_orig_idx[ti]);
                    outer_tj.push(all_tj[ti]);
                    outer_tw.push(all_tw[ti]);
                }
            }
        } else {
            let flip = neg_cnt > pos_cnt;
            for ti in 0..total {
                let mut t = all_tris[ti];
                let mut tj = all_tj[ti];
                let mut tw = all_tw[ti];
                if flip {
                    t.swap(1, 2);
                    tj.swap(1, 2);
                    tw.swap(1, 2);
                }
                outer_tris.push(t);
                outer_orig_tri_idx.push(all_orig_idx[ti]);
                outer_tj.push(tj);
                outer_tw.push(tw);
            }
        }

        let grid = TriSpatialGrid::build(&verts, &outer_tris, 0.045);
        Self {
            grid,
            tri_joints: outer_tj,
            tri_weights: outer_tw,
            outer_orig_tri_idx,
        }
    }

    fn sample_skin_at_tri(&self, ti: usize, bary: [f64; 3]) -> ([u16; 4], [f32; 4]) {
        let mut acc: Vec<(usize, f64)> = Vec::with_capacity(8);
        for c in 0..3 {
            let bw = bary[c];
            if bw <= 1e-9 {
                continue;
            }
            let js = self.tri_joints[ti][c];
            let ws = self.tri_weights[ti][c];
            for s in 0..4 {
                let w = (ws[s] as f64) * bw;
                if w <= 1e-9 {
                    continue;
                }
                let b = js[s] as usize;
                if let Some(e) = acc.iter_mut().find(|(eb, _)| *eb == b) {
                    e.1 += w;
                } else {
                    acc.push((b, w));
                }
            }
        }
        prune_weights(&mut acc);
        pack4(&acc)
    }
}

fn sample_welded_skin(
    welded: &WeldedSkinnedMesh,
    ti: usize,
    bary: [f64; 3],
) -> ([u16; 4], [f32; 4]) {
    let tri = welded.tris[ti];
    let mut acc: Vec<(usize, f64)> = Vec::with_capacity(8);
    for c in 0..3 {
        let bw = bary[c];
        if bw <= 1e-9 {
            continue;
        }
        let js = welded.joints[tri[c]];
        let ws = welded.weights[tri[c]];
        for s in 0..4 {
            let w = (ws[s] as f64) * bw;
            if w <= 1e-9 {
                continue;
            }
            let b = js[s] as usize;
            if let Some(e) = acc.iter_mut().find(|(eb, _)| *eb == b) {
                e.1 += w;
            } else {
                acc.push((b, w));
            }
        }
    }
    prune_weights(&mut acc);
    pack4(&acc)
}

#[derive(Debug, Clone)]
struct PushCause {
    against: String,
    region: String,
    face: usize,
    cause_point_m: Vec3,
}

fn compute_push_report(
    part_name: &str,
    opts: &ApparelBindOptions,
    orig_verts: &[Vec3],
    final_verts: &[Vec3],
    body_welded: &WeldedSkinnedMesh,
    body_grid: &TriSpatialGrid,
    causes: Option<&[Option<PushCause>]>,
    max_unclipped_mm: Option<f64>,
    clipped: Vec<PushClipEvent>,
) -> BindPushReport {
    let mut moved = 0usize;
    let mut max_m = 0.0_f64;
    let mut max_where: Option<PushMoveWhere> = None;
    let n = orig_verts.len().min(final_verts.len());
    for i in 0..n {
        let d = final_verts[i].sub(orig_verts[i]).length();
        if d > 1e-5 {
            moved += 1;
            if d > max_m {
                max_m = d;
                let (b_ti, q_b, _, _, _, _) = body_grid.closest(final_verts[i]);
                let reg = body_welded
                    .tri_region
                    .get(b_ti)
                    .cloned()
                    .unwrap_or_else(|| "torso".to_string());
                let p = final_verts[i];
                let c_opt = causes.and_then(|cs| cs.get(i)).and_then(|c| c.as_ref());
                max_where = Some(PushMoveWhere {
                    region: c_opt.map(|c| c.region.clone()).unwrap_or(reg),
                    point_m: [round4(p.x), round4(p.y), round4(p.z)],
                    against: Some(
                        c_opt
                            .map(|c| c.against.clone())
                            .unwrap_or_else(|| "body".to_string()),
                    ),
                    cause_face: Some(c_opt.map(|c| c.face).unwrap_or(b_ti)),
                    cause_point_m: Some(
                        c_opt
                            .map(|c| {
                                [
                                    round4(c.cause_point_m.x),
                                    round4(c.cause_point_m.y),
                                    round4(c.cause_point_m.z),
                                ]
                            })
                            .unwrap_or([round4(q_b.x), round4(q_b.y), round4(q_b.z)]),
                    ),
                });
            }
        }
    }
    let max_move_mm = round3(max_m * 1000.0);
    let eff_unclipped = round3(max_unclipped_mm.unwrap_or(max_move_mm).max(max_move_mm));
    BindPushReport {
        part: part_name.to_string(),
        push_enabled: opts.push,
        regions: opts.regions.clone(),
        total_vertices: n,
        vertices_moved: moved,
        max_move_mm,
        max_move_where: max_where,
        limits_mm: opts.push_limit.clone(),
        clipped_count: clipped.len(),
        max_unclipped_mm: eff_unclipped,
        clipped,
    }
}

/// Bind a garment `Part` with `follow_skin=True` and optional `over` inner layers (in inner-to-outer
/// order), handling both `Primitive::Cage` and arbitrary meshwright primitives (`cloth`, `loft`,
/// `sweep`, `tube`, etc.).
#[allow(clippy::too_many_arguments)]
pub fn bind_apparel_part(
    body: &Part,
    skel: &Skeleton,
    garment: &Part,
    over: &[Part],
    point_map: Option<&HashMap<usize, usize>>,
    anchors: Option<&HashMap<usize, ([usize; 3], [f64; 3])>>,
    clearance_m: Option<f64>,
) -> Result<Part, String> {
    bind_apparel_part_with_options(
        body,
        skel,
        garment,
        over,
        point_map,
        anchors,
        clearance_m,
        &ApparelBindOptions::default(),
    )
}

/// Bind a garment `Part` with `follow_skin=True`, optional `over=` inner layers, and round-2
/// bind options (`regions=` body-region filter and `push=False` weights-only mode).
#[allow(clippy::too_many_arguments)]
pub fn bind_apparel_part_with_options(
    body: &Part,
    skel: &Skeleton,
    garment: &Part,
    over: &[Part],
    point_map: Option<&HashMap<usize, usize>>,
    anchors: Option<&HashMap<usize, ([usize; 3], [f64; 3])>>,
    clearance_m: Option<f64>,
    opts: &ApparelBindOptions,
) -> Result<Part, String> {
    bind_apparel_part_with_options_inner(
        body,
        skel,
        garment,
        over,
        point_map,
        anchors,
        clearance_m,
        opts,
        true,
    )
}

#[allow(clippy::too_many_arguments)]
fn bind_apparel_part_with_options_inner(
    body: &Part,
    skel: &Skeleton,
    garment: &Part,
    over: &[Part],
    point_map: Option<&HashMap<usize, usize>>,
    anchors: Option<&HashMap<usize, ([usize; 3], [f64; 3])>>,
    clearance_m: Option<f64>,
    opts: &ApparelBindOptions,
    propagate_keys: bool,
) -> Result<Part, String> {
    // Fast path: single-layer Cage garment with default push=True and no `regions=` filter ->
    // delegate to slice 61's exact implementation so every slice 61 test (`0.0000 mm` unmoved
    // band, `anchors=`, `point_map=`, etc.) is bit-identical, with a zero-cost safety net that
    // only moves vertices still strictly inside the closed body.
    if over.is_empty()
        && opts.push
        && opts.regions.is_empty()
        && opts.push_limit.is_empty()
        && garment.deforms.is_empty()
        && matches!(garment.primitive, Primitive::Cage(_))
    {
        let orig_cage_world: Vec<Vec3> = match &garment.primitive {
            Primitive::Cage(c) => c
                .poly
                .verts
                .iter()
                .map(|&v| garment.transform.transform_point(v))
                .collect(),
            _ => Vec::new(),
        };
        let mut bound = bind_follow_skin_part_with_options(
            body,
            skel,
            garment,
            point_map,
            anchors,
            clearance_m,
        )?;
        let person_meta = match &body.primitive {
            Primitive::Cage(bc) => bc.person_meta.as_deref(),
            _ => None,
        };
        let b_name = body.name.clone().unwrap_or_else(|| "person_body".to_string());
        let body_pm = body.build_mesh(b_name.clone(), b_name);
        let body_w = WeldedSkinnedMesh::from_part_mesh(&body_pm, person_meta);
        let b_grid = TriSpatialGrid::build(&body_w.rest_verts, &body_w.tris, 0.045);

        if let Primitive::Cage(ref gcage) = bound.primitive {
            let target_clear = clearance_m.unwrap_or(0.0030).max(0.0015);
            let inv_t = bound.transform.inverse();
            let mut local_moves: Vec<(usize, Vec3)> = Vec::new();
            for (ci, &cv) in gcage.poly.verts.iter().enumerate() {
                let wp = bound.transform.transform_point(cv);
                let (_, q_b, n_b, _, sd_b) = b_grid.signed_distance_closed(wp);
                if sd_b < -CONTACT_TOLERANCE_M {
                    let mut cand = q_b.add(n_b.scale(target_clear + 0.0005));
                    if b_grid.signed_distance_closed(cand).4 < 0.0005 {
                        let rad = Vec3::new(wp.x, 0.0, if wp.z >= 0.0 { wp.z.max(0.05) } else { wp.z.min(-0.05) });
                        let rlen = rad.length();
                        let dir = if rlen > 1e-6 { rad.scale(1.0 / rlen) } else { Vec3::new(0.0, 0.0, 1.0) };
                        let hits = b_grid.ray_hits(wp, dir, 0.25);
                        if let Some(last_hit) = hits.last() {
                            cand = wp.add(dir.scale(last_hit.0 + target_clear + 0.001));
                        } else {
                            for _ in 0..4 {
                                let (_, q2, n2, _, sd2) = b_grid.signed_distance_closed(cand);
                                if sd2 >= 0.0005 {
                                    break;
                                }
                                cand = q2.add(n2.scale(target_clear + 0.001));
                            }
                        }
                    }
                    let new_local = inv_t.transform_point(cand);
                    local_moves.push((ci, new_local.sub(cv)));
                }
            }
            if !local_moves.is_empty() {
                bound = move_part_points(&bound, &local_moves)?;
            }
        }
        let final_cage_world: Vec<Vec3> = match &bound.primitive {
            Primitive::Cage(c) => c
                .poly
                .verts
                .iter()
                .map(|&v| bound.transform.transform_point(v))
                .collect(),
            _ => Vec::new(),
        };
        let wname = bound.name.clone().unwrap_or_else(|| "garment".to_string());
        let mut tagged = tag_wearable_part(&bound, &wname);
        let prep = compute_push_report(
            &wname,
            opts,
            &orig_cage_world,
            &final_cage_world,
            &body_w,
            &b_grid,
            None,
            None,
            Vec::new(),
        );
        set_push_report_part(&mut tagged, prep);
        if propagate_keys {
            crate::apparel_keys::propagate_body_keys_to_part(
                body,
                skel,
                &mut tagged,
                garment,
                over,
                point_map,
                anchors,
                clearance_m,
                opts,
            );
        }
        return Ok(tagged);
    }

    // Validate body is a person cage with cage skin weights.
    let Primitive::Cage(ref body_cage) = body.primitive else {
        return Err("follow_skin: body part must be a person cage".to_string());
    };
    let Some(ref body_cs) = body_cage.cage_skin else {
        return Err("follow_skin: body part is missing cage skin weights".to_string());
    };
    let person_report = body_cage.person_meta.as_deref();
    let bone_names = body_cs.bone_names.clone();
    let bone_name_to_idx: HashMap<String, u16> = bone_names
        .iter()
        .enumerate()
        .map(|(i, n)| (n.clone(), i as u16))
        .collect();

    // Build welded body surface & spatial grid.
    let body_name = body.name.clone().unwrap_or_else(|| "person_body".to_string());
    let mut body_pm = body.build_mesh(body_name.clone(), body_name);
    // Attach body's cage skin weights onto `body_pm` in `bone_names` index space.
    body_pm.skin_data = Some(crate::rig::PartSkinData {
        skeleton_index: 0,
        binding: SkinBinding::Auto {
            bones: deform_bones(skel),
            cards: false,
        },
        tri_joints: body_cs.tri_joints.clone(),
        tri_weights: body_cs.tri_weights.clone(),
    });
    let body_welded = WeldedSkinnedMesh::from_part_mesh(&body_pm, person_report);
    let body_grid = TriSpatialGrid::build(&body_welded.rest_verts, &body_welded.tris, 0.045);

    // Extract genital envelope & nipple domes in world space.
    let env_pts: Vec<Vec3> = person_report
        .map(|r| {
            r.genital_envelope_pts
                .iter()
                .map(|&p| body.transform.transform_point(p))
                .collect()
        })
        .unwrap_or_default();
    let env_anchor: Option<Vec3> = person_report.and_then(|r| {
        r.genital_envelope_anchor
            .map(|a| body.transform.transform_point(Vec3::new(0.0, a.y, a.z)))
    });
    let nipple_domes: Vec<(Vec3, Vec3, f64, f64)> = person_report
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

    // Build inner layer surfaces in `over` order (innermost -> outermost).
    let layer_surfaces: Vec<LayerSurface> = over
        .iter()
        .map(|lp| LayerSurface::from_part(lp, &body_grid, &body_welded, &bone_name_to_idx))
        .collect();
    let over_names: Vec<String> = over
        .iter()
        .enumerate()
        .map(|(i, p)| p.name.clone().unwrap_or_else(|| format!("layer_{i}")))
        .collect();

    // Build garment welded mesh (world space).
    let g_name = garment.name.clone().unwrap_or_else(|| "garment".to_string());
    let g_pm = garment.build_mesh(g_name.clone(), g_name.clone());
    let n_tris = g_pm.triangles.len();

    let mut vert_map: HashMap<(i64, i64, i64), usize> = HashMap::with_capacity(n_tris);
    let mut w_verts: Vec<Vec3> = Vec::with_capacity(n_tris);
    let mut tri_vidx: Vec<[usize; 3]> = Vec::with_capacity(n_tris);
    let mut g_norms_acc: Vec<Vec3> = Vec::with_capacity(n_tris);
    let mut vert_mat_names: Vec<String> = Vec::with_capacity(n_tris);
    for (ti, tri) in g_pm.triangles.iter().enumerate() {
        let mat_name = g_pm
            .tri_material
            .get(ti)
            .and_then(|&mi| mi)
            .and_then(|mi| g_pm.materials.get(mi))
            .and_then(|m| m.name.as_deref())
            .or_else(|| g_pm.colors.get(tri.color_idx).and_then(|c| c.name.as_deref()))
            .or_else(|| {
                g_pm.tri_material
                    .get(ti)
                    .and_then(|&mi| mi)
                    .and_then(|mi| g_pm.materials.get(mi))
                    .map(|m| m.base.as_str())
            })
            .unwrap_or("")
            .to_ascii_lowercase();
        let mut idx = [0usize; 3];
        for c in 0..3 {
            let p = tri.v[c];
            let vi = *vert_map.entry(quant_key(p)).or_insert_with(|| {
                let id = w_verts.len();
                w_verts.push(p);
                g_norms_acc.push(Vec3::ZERO);
                vert_mat_names.push(mat_name.clone());
                id
            });
            idx[c] = vi;
            g_norms_acc[vi] = g_norms_acc[vi].add(tri.normal);
        }
        tri_vidx.push(idx);
    }
    let nv = w_verts.len();
    let orig_w = w_verts.clone();

    let mut adj: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); nv];
    for &[a, b, c] in &tri_vidx {
        if a != b {
            adj[a].insert(b);
            adj[b].insert(a);
        }
        if b != c {
            adj[b].insert(c);
            adj[c].insert(b);
        }
        if c != a {
            adj[c].insert(a);
            adj[a].insert(c);
        }
    }
    let g_norms: Vec<Vec3> = (0..nv)
        .map(|i| {
            let l = g_norms_acc[i].length();
            if l > 1e-12 {
                g_norms_acc[i].scale(1.0 / l)
            } else {
                body_grid.closest(w_verts[i]).2
            }
        })
        .collect();

    // Detect double-sided thin cloth sheet pairs `(inner_vi, outer_vi, thickness)` so pushing an
    // inner cloth sheet carries its paired outer sheet and preserves thickness without inversion.
    let mut cloth_partner: Vec<Option<(usize, f64)>> = vec![None; nv];
    if nv > 0 && nv <= 20_000 {
        let mut cell_verts: HashMap<(i32, i32, i32), Vec<usize>> = HashMap::with_capacity(nv);
        let inv_c = 1.0 / 0.012;
        for (i, &p) in orig_w.iter().enumerate() {
            cell_verts
                .entry((
                    (p.x * inv_c).floor() as i32,
                    (p.y * inv_c).floor() as i32,
                    (p.z * inv_c).floor() as i32,
                ))
                .or_default()
                .push(i);
        }
        for i in 0..nv {
            let p = orig_w[i];
            let ni = g_norms[i];
            let (_, _, nb, _, _, _) = body_grid.closest(p);
            // Only pair inward-facing vertices (`ni · nb < -0.35`) to their outward-facing twin.
            if ni.dot(nb) >= -0.35 {
                continue;
            }
            let cx = (p.x * inv_c).floor() as i32;
            let cy = (p.y * inv_c).floor() as i32;
            let cz = (p.z * inv_c).floor() as i32;
            let mut best_j = None;
            let mut best_d = 0.008_f64;
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        if let Some(bucket) = cell_verts.get(&(cx + dx, cy + dy, cz + dz)) {
                            for &j in bucket {
                                if j == i || g_norms[j].dot(ni) > -0.65 {
                                    continue;
                                }
                                let d = orig_w[j].sub(p).length();
                                if d < best_d && orig_w[j].sub(p).dot(nb) > 0.0 {
                                    best_d = d;
                                    best_j = Some(j);
                                }
                            }
                        }
                    }
                }
            }
            if let Some(j) = best_j {
                cloth_partner[i] = Some((j, best_d));
            }
        }
    }

    let body_clear = clearance_m.unwrap_or(0.0030).max(0.0015);
    let layer_clear = clearance_m.unwrap_or(0.0040).max(0.0015);
    let body_trigger = clearance_m.map_or(0.0012, |c| (c - 0.0002).max(0.0010));
    let layer_trigger = clearance_m.map_or(0.0038, |c| (c - 0.0002).max(0.0010));

    // Slice 63 round 2 (item 4): optional body-region filter (`regions=`) restricting which
    // skin regions may push vertices out or lend skin weights.
    let has_region_filter = !opts.regions.is_empty();
    let allowed_body_verts = if has_region_filter {
        resolve_body_vert_mask(&body_welded, Some(skel), &opts.regions, &[])
    } else {
        Vec::new()
    };
    let mut allowed_tri_flags: Vec<bool> = Vec::new();
    let mut allowed_tri_orig_idx: Vec<usize> = Vec::new();
    let mut allowed_tris: Vec<[usize; 3]> = Vec::new();
    if has_region_filter {
        allowed_tri_flags = Vec::with_capacity(body_welded.tris.len());
        for (ti, &[a, b, c]) in body_welded.tris.iter().enumerate() {
            let cnt = usize::from(allowed_body_verts[a])
                + usize::from(allowed_body_verts[b])
                + usize::from(allowed_body_verts[c]);
            let ok = cnt >= 2;
            allowed_tri_flags.push(ok);
            if ok {
                allowed_tris.push([a, b, c]);
                allowed_tri_orig_idx.push(ti);
            }
        }
    }
    let allowed_body_grid: Option<TriSpatialGrid> = if has_region_filter && !allowed_tris.is_empty() {
        Some(TriSpatialGrid::build(&body_welded.rest_verts, &allowed_tris, 0.045))
    } else {
        None
    };
    let allow_groin = !has_region_filter
        || allowed_body_verts
            .iter()
            .enumerate()
            .any(|(i, &m)| m && body_welded.is_genital_vert.get(i).copied().unwrap_or(false));
    let allow_nipples = !has_region_filter
        || allowed_body_verts.iter().enumerate().any(|(i, &m)| {
            m && matches!(
                body_welded.vert_region.get(i).map(|s| s.as_str()),
                Some("breast_l" | "breast_r" | "chest_l" | "chest_r" | "torso")
            )
        });

    let mut pushed_any = false;
    let mut pushed_verts = vec![false; nv];
    let mut groin_pushed = vec![false; nv];
    let mut push_dirs = vec![Vec3::ZERO; nv];
    let mut push_causes: Vec<Option<PushCause>> = vec![None; nv];
    let mut clipped_events: Vec<PushClipEvent> = Vec::new();
    let mut max_unclipped_mm = 0.0_f64;

    // Precompute sagittal coordinates of genital envelope for fast groin push-out.
    let env_sag: Vec<(f64, f64, f64)> = if let Some(anc) = env_anchor {
        env_pts
            .iter()
            .map(|&ep| {
                let rel = ep.sub(anc);
                (rel.x, rel.y.hypot(rel.z), rel.y.atan2(rel.z))
            })
            .collect()
    } else {
        Vec::new()
    };

    // Pass 1 & Pass 2: Push out vertices (skipped completely when `push=False`).
    if opts.push {
    for i in 0..nv {
        let mut p = w_verts[i];
        let (b_ti, q_b, n_b, _, sd_b) = body_grid.signed_distance_closed(p);
        let mut p_dir = n_b;
        let hit_allowed = !has_region_filter || allowed_tri_flags.get(b_ti).copied().unwrap_or(false);

        // 1a. Body clearance (only from allowed regions when `regions=` is set).
        if hit_allowed && sd_b < body_trigger {
            let mut target_p = q_b.add(n_b.scale(body_clear + 0.0006));
            if n_b.y < -0.65 && q_b.y < 0.008 && target_p.y < -0.0035 {
                target_p.y = -0.0035;
            }
            p = target_p;
            pushed_verts[i] = true;
            pushed_any = true;
            let reg_b = body_welded
                .tri_region
                .get(b_ti)
                .cloned()
                .unwrap_or_else(|| "torso".to_string());
            push_causes[i] = Some(PushCause {
                against: "body".to_string(),
                region: reg_b,
                face: b_ti,
                cause_point_m: q_b,
            });
        }

        // 1b. Genital envelope clearance (anatomy=True).
        if allow_groin {
        if let Some(anc) = env_anchor {
            if !env_sag.is_empty() {
                let rel = p.sub(anc);
                let gr = rel.y.hypot(rel.z);
                let gth = rel.y.atan2(rel.z);
                let mut req_r = 0.0_f64;
                let mut hit = false;
                for &(ex, er, eth) in &env_sag {
                    let dx = (rel.x - ex) / 0.018;
                    let mut dth = gth - eth;
                    if dth > std::f64::consts::PI {
                        dth -= 2.0 * std::f64::consts::PI;
                    } else if dth < -std::f64::consts::PI {
                        dth += 2.0 * std::f64::consts::PI;
                    }
                    let dt = dth / 0.095;
                    if dx * dx + dt * dt < 1.0 {
                        hit = true;
                        req_r = req_r.max(er + body_clear + 0.0010);
                    }
                }
                if hit && gr < req_r {
                    let dir_sag = if gr > 1e-6 {
                        Vec3::new(0.0, rel.y / gr, rel.z / gr)
                    } else {
                        Vec3::new(0.0, -0.25, 0.97)
                    };
                    p = Vec3::new(p.x, anc.y + dir_sag.y * req_r, anc.z + dir_sag.z * req_r);
                    p_dir = dir_sag;
                    pushed_verts[i] = true;
                    groin_pushed[i] = true;
                    pushed_any = true;
                    let reg_g = if person_report.is_some_and(|r| r.sex == "male") {
                        "penis".to_string()
                    } else {
                        "torso".to_string()
                    };
                    push_causes[i] = Some(PushCause {
                        against: "genital_envelope".to_string(),
                        region: reg_g,
                        face: b_ti,
                        cause_point_m: q_b,
                    });
                }
            }
        }
        }

        // 1c. Adult raised nipple dome clearance.
        if allow_nipples {
        for &(nc, nn, nr, nproj) in &nipple_domes {
            if nproj <= 1e-4 {
                continue;
            }
            let r_core = nr + 0.004;
            let r_halo = r_core + 0.018;
            let peak_req = nproj + 0.0006 + body_clear;
            let rel = p.sub(nc);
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
                p = p.add(nn.scale(h_req - h_cur));
                p_dir = nn;
                pushed_verts[i] = true;
                pushed_any = true;
                let reg_n = body_welded
                    .tri_region
                    .get(b_ti)
                    .cloned()
                    .unwrap_or_else(|| "torso".to_string());
                push_causes[i] = Some(PushCause {
                    against: "body".to_string(),
                    region: reg_n,
                    face: b_ti,
                    cause_point_m: nc,
                });
            }
        }
        }

        // 1d. Inner layers `over` (innermost -> outermost).
        // When `regions=` is active, orient layer rays from `allowed_body_grid` so an excluded
        // hanging hand or foot beside a hem/ankle opening never hijacks the layer ray!
        for (li, ls) in layer_surfaces.iter().enumerate() {
            let (qb_now, nb_now, sdb_now) = if let Some(ref ag) = allowed_body_grid {
                let (_, qa, na, _, da, _) = ag.closest(p);
                let sda = if p.sub(qa).dot(na) < 0.0 { -da } else { da };
                (qa, na, sda)
            } else {
                let (_, qb, nb, _, sdb) = body_grid.signed_distance_closed(p);
                (qb, nb, sdb)
            };
            if let Some((sd_l, q_l, n_l, hit_ti, _)) =
                query_point_against_layer(p, qb_now, nb_now, sdb_now, &ls.grid)
            {
                if sd_l < layer_trigger {
                    let push_n = if n_l.dot(nb_now) >= -0.1 { n_l } else { nb_now };
                    let needed = (layer_clear + 0.0008) - sd_l;
                    if needed > 0.0 {
                        let cand = if sd_l < 0.0 {
                            q_l.add(push_n.scale(layer_clear + 0.0008))
                        } else {
                            p.add(push_n.scale(needed))
                        };
                        p = cand;
                        p_dir = push_n;
                        pushed_verts[i] = true;
                        pushed_any = true;
                        let cause_face = ls.outer_orig_tri_idx.get(hit_ti).copied().unwrap_or(hit_ti);
                        let reg_l = body_welded
                            .tri_region
                            .get(b_ti)
                            .cloned()
                            .unwrap_or_else(|| "torso".to_string());
                        push_causes[i] = Some(PushCause {
                            against: over_names[li].clone(),
                            region: reg_l,
                            face: cause_face,
                            cause_point_m: q_l,
                        });
                    }
                }
            }
        }

        w_verts[i] = p;
        push_dirs[i] = p_dir;
    }

    // Pass 2: Chord guard + smooth displacement blending + double-sided cloth sync + final clamp.
    if pushed_any || !layer_surfaces.is_empty() {
        for _ in 0..2 {
            let mut corner_lift = vec![Vec3::ZERO; nv];
            let mut any_chord = false;
            for &[a, b, c] in &tri_vidx {
                let va = w_verts[a];
                let vb = w_verts[b];
                let vc = w_verts[c];
                let samples = [
                    va.add(vb).add(vc).scale(1.0 / 3.0),
                    va.add(vb).scale(0.5),
                    vb.add(vc).scale(0.5),
                    vc.add(va).scale(0.5),
                ];
                for sp in samples {
                    let (b_ti, qb, nb, _, sdb) = body_grid.signed_distance_closed(sp);
                    let sp_allowed = !has_region_filter
                        || allowed_tri_flags.get(b_ti).copied().unwrap_or(false);
                    if sp_allowed && sdb < 0.0008 {
                        let lift = nb.scale((body_clear * 0.65 - sdb).max(0.0));
                        for &ci in &[a, b, c] {
                            let c_allowed = !has_region_filter || {
                                let (cti, _, _, _, _) = body_grid.signed_distance_closed(w_verts[ci]);
                                allowed_tri_flags.get(cti).copied().unwrap_or(false)
                            };
                            if c_allowed && lift.length_sq() > corner_lift[ci].length_sq() {
                                corner_lift[ci] = lift;
                            }
                        }
                        any_chord = true;
                    }
                    let (ql_ref, nl_ref, sdl_ref) = if let Some(ref ag) = allowed_body_grid {
                        let (_, qa, na, _, da, _) = ag.closest(sp);
                        let sda = if sp.sub(qa).dot(na) < 0.0 { -da } else { da };
                        (qa, na, sda)
                    } else {
                        (qb, nb, sdb)
                    };
                    for (li, ls) in layer_surfaces.iter().enumerate() {
                        if let Some((sd_l, q_l, n_l, hit_ti, _)) =
                            query_point_against_layer(sp, ql_ref, nl_ref, sdl_ref, &ls.grid)
                        {
                            if sd_l < 0.0010 {
                                let push_n = if n_l.dot(nl_ref) >= -0.1 { n_l } else { nl_ref };
                                let lift = push_n.scale((layer_clear * 0.65 - sd_l).max(0.0));
                                let cause_face = ls.outer_orig_tri_idx.get(hit_ti).copied().unwrap_or(hit_ti);
                                let reg_l = body_welded
                                    .tri_region
                                    .get(b_ti)
                                    .cloned()
                                    .unwrap_or_else(|| "torso".to_string());
                                for &ci in &[a, b, c] {
                                    if lift.length_sq() > corner_lift[ci].length_sq() {
                                        corner_lift[ci] = lift;
                                        if push_causes[ci].is_none() {
                                            push_causes[ci] = Some(PushCause {
                                                against: over_names[li].clone(),
                                                region: reg_l.clone(),
                                                face: cause_face,
                                                cause_point_m: q_l,
                                            });
                                        }
                                    }
                                }
                                any_chord = true;
                            }
                        }
                    }
                }
            }
            if !any_chord {
                break;
            }
            for i in 0..nv {
                if corner_lift[i].length_sq() > 1e-12 {
                    w_verts[i] = w_verts[i].add(corner_lift[i]);
                    pushed_verts[i] = true;
                    pushed_any = true;
                }
            }
        }
    }

    if pushed_any {
        let pushed_pts: Vec<Vec3> = (0..nv)
            .filter(|&i| pushed_verts[i])
            .map(|i| orig_w[i])
            .collect();
        let zone_r = 0.028_f64;
        let zone_r2 = zone_r * zone_r;
        let mut in_zone = vec![false; nv];
        let mut fade = vec![0.0_f64; nv];
        for i in 0..nv {
            if pushed_verts[i] {
                in_zone[i] = true;
                fade[i] = 1.0;
                continue;
            }
            if has_region_filter {
                // Keep untouched regions' panel cut strictly unchanged!
                continue;
            }
            let mut best_d2 = zone_r2;
            for &hp in &pushed_pts {
                let d2 = orig_w[i].sub(hp).length_sq();
                if d2 < best_d2 {
                    best_d2 = d2;
                }
            }
            if best_d2 < zone_r2 {
                in_zone[i] = true;
                let t = ((zone_r - best_d2.sqrt()) / zone_r).clamp(0.0, 1.0);
                fade[i] = t * t * (3.0 - 2.0 * t);
            }
        }

        let raw_delta: Vec<Vec3> = (0..nv).map(|i| w_verts[i].sub(orig_w[i])).collect();
        let mut delta = raw_delta.clone();
        for _ in 0..6 {
            let prev = delta.clone();
            for i in 0..nv {
                if !in_zone[i] || adj[i].is_empty() {
                    continue;
                }
                let mut acc = Vec3::ZERO;
                for &j in &adj[i] {
                    acc = acc.add(prev[j]);
                }
                let avg = acc.scale(1.0 / (adj[i].len() as f64));
                let step = 0.50 * fade[i];
                let mut blended = prev[i].add(avg.sub(prev[i]).scale(step));
                let pd = push_dirs[i];
                if pd.length_sq() > 1e-6 {
                    let req = raw_delta[i].dot(pd);
                    let cur = blended.dot(pd);
                    if cur < req {
                        blended = blended.add(pd.scale(req - cur));
                    }
                }
                delta[i] = blended;
            }
        }
        for i in 0..nv {
            if in_zone[i] {
                w_verts[i] = orig_w[i].add(delta[i]);
            }
        }

        for i in 0..nv {
            if let Some((outer_j, thick)) = cloth_partner[i] {
                let d_in = w_verts[i].sub(orig_w[i]);
                if d_in.length_sq() > 1e-12 {
                    let (_, _, nb, _, _, _) = body_grid.closest(w_verts[i]);
                    let sep = w_verts[outer_j].sub(w_verts[i]).dot(nb);
                    if sep < thick {
                        w_verts[outer_j] = w_verts[outer_j].add(nb.scale(thick - sep));
                    }
                }
            }
        }

        for _ in 0..3 {
            for i in 0..nv {
                let mut p = w_verts[i];
                let (b_ti, q_b, n_b, _, sd_b) = body_grid.signed_distance_closed(p);
                let hit_allowed = !has_region_filter
                    || allowed_tri_flags.get(b_ti).copied().unwrap_or(false);
                if hit_allowed && sd_b < body_clear {
                    let mut target = q_b.add(n_b.scale(body_clear + 0.0005));
                    if n_b.y < -0.65 && q_b.y < 0.008 && target.y < -0.0035 {
                        target.y = -0.0035;
                    }
                    p = target;
                }
                if allow_groin {
                if let Some(anc) = env_anchor {
                    if !env_sag.is_empty() && groin_pushed[i] {
                        let rel = p.sub(anc);
                        let gr = rel.y.hypot(rel.z);
                        let gth = rel.y.atan2(rel.z);
                        let mut req_r = 0.0_f64;
                        for &(ex, er, eth) in &env_sag {
                            let dx = (rel.x - ex) / 0.018;
                            let mut dth = gth - eth;
                            if dth > std::f64::consts::PI {
                                dth -= 2.0 * std::f64::consts::PI;
                            } else if dth < -std::f64::consts::PI {
                                dth += 2.0 * std::f64::consts::PI;
                            }
                            let dt = dth / 0.095;
                            if dx * dx + dt * dt < 1.0 {
                                req_r = req_r.max(er + body_clear + 0.0008);
                            }
                        }
                        if gr < req_r && gr > 1e-6 {
                            p = Vec3::new(
                                p.x,
                                anc.y + (rel.y / gr) * req_r,
                                anc.z + (rel.z / gr) * req_r,
                            );
                        }
                    }
                }
                }
                for (li, ls) in layer_surfaces.iter().enumerate() {
                    let (qb_now, nb_now, sdb_now) = if let Some(ref ag) = allowed_body_grid {
                        let (_, qa, na, _, da, _) = ag.closest(p);
                        let sda = if p.sub(qa).dot(na) < 0.0 { -da } else { da };
                        (qa, na, sda)
                    } else {
                        let (_, qb, nb, _, sdb) = body_grid.signed_distance_closed(p);
                        (qb, nb, sdb)
                    };
                    if let Some((sd_l, q_l, n_l, hit_ti, _)) =
                        query_point_against_layer(p, qb_now, nb_now, sdb_now, &ls.grid)
                    {
                        if sd_l < layer_clear {
                            let push_n = if n_l.dot(nb_now) >= -0.1 { n_l } else { nb_now };
                            p = if sd_l < 0.0 {
                                q_l.add(push_n.scale(layer_clear + 0.0006))
                            } else {
                                p.add(push_n.scale(layer_clear + 0.0006 - sd_l))
                            };
                            let cause_face = ls.outer_orig_tri_idx.get(hit_ti).copied().unwrap_or(hit_ti);
                            let reg_l = body_welded
                                .tri_region
                                .get(b_ti)
                                .cloned()
                                .unwrap_or_else(|| "torso".to_string());
                            push_causes[i] = Some(PushCause {
                                against: over_names[li].clone(),
                                region: reg_l,
                                face: cause_face,
                                cause_point_m: q_l,
                            });
                        }
                    }
                }
                w_verts[i] = p;
            }
            for i in 0..nv {
                if let Some((outer_j, thick)) = cloth_partner[i] {
                    let (_, _, nb, _, _, _) = body_grid.closest(w_verts[i]);
                    let sep = w_verts[outer_j].sub(w_verts[i]).dot(nb);
                    if sep < thick {
                        w_verts[outer_j] = w_verts[outer_j].add(nb.scale(thick - sep));
                    }
                }
            }
        }
    }

    // Slice 63 round 4 (item 15): apply per-panel / per-region push limits (in mm) and record
    // every clipped move with outer point plus the inner-layer or body point & face that caused it.
    if !opts.push_limit.is_empty() {
        let g_name_low = g_name.to_ascii_lowercase();
        let default_lim: Option<(String, f64)> = opts
            .push_limit
            .iter()
            .find(|(k, _)| {
                let kl = k.trim().to_ascii_lowercase();
                kl == "default" || kl == "*"
            })
            .map(|(k, &v)| (k.clone(), v.max(0.0)));
        let part_lim: Option<(String, f64)> = opts
            .push_limit
            .iter()
            .find(|(k, _)| k.trim().to_ascii_lowercase() == g_name_low)
            .map(|(k, &v)| (k.clone(), v.max(0.0)));

        // Precompute body-region masks for any key in `push_limit` that isn't default/part name.
        let mut region_limit_masks: Vec<(String, f64, Vec<bool>)> = Vec::new();
        for (k, &v) in &opts.push_limit {
            let kl = k.trim().to_ascii_lowercase();
            if kl == "default" || kl == "*" || kl == g_name_low {
                continue;
            }
            let mask = resolve_body_vert_mask(&body_welded, Some(skel), &[kl], &[]);
            if mask.iter().any(|&b| b) {
                region_limit_masks.push((k.clone(), v.max(0.0), mask));
            }
        }
        let mat_limit_map: HashMap<String, (String, f64)> = opts
            .push_limit
            .iter()
            .map(|(k, &v)| (k.trim().to_ascii_lowercase(), (k.clone(), v.max(0.0))))
            .collect();

        for i in 0..nv {
            let raw_delta = w_verts[i].sub(orig_w[i]);
            let raw_len = raw_delta.length();
            let raw_mm = raw_len * 1000.0;
            if raw_mm > max_unclipped_mm {
                max_unclipped_mm = raw_mm;
            }
            if raw_mm <= 1e-4 {
                continue;
            }
            // Priority: 1. outer material region name -> 2. tightest matched body region -> 3. part name -> 4. default/*
            let mut chosen_lim: Option<(String, f64)> = None;
            if let Some(mname) = vert_mat_names.get(i).filter(|s| !s.is_empty()) {
                if let Some(entry) = mat_limit_map.get(mname) {
                    chosen_lim = Some(entry.clone());
                }
            }
            if chosen_lim.is_none() && !region_limit_masks.is_empty() {
                let (b_ti_orig, _, _, _, _, _) = body_grid.closest(orig_w[i]);
                let btri = body_welded.tris[b_ti_orig];
                for (rk, rv, mask) in &region_limit_masks {
                    let hits_reg = usize::from(mask[btri[0]])
                        + usize::from(mask[btri[1]])
                        + usize::from(mask[btri[2]])
                        >= 2;
                    if hits_reg && chosen_lim.as_ref().is_none_or(|(_, cur)| *rv < *cur) {
                        chosen_lim = Some((rk.clone(), *rv));
                    }
                }
            }
            if chosen_lim.is_none() {
                chosen_lim = part_lim.clone().or_else(|| default_lim.clone());
            }

            if let Some((panel_key, limit_mm)) = chosen_lim {
                if raw_mm > limit_mm + 1e-4 {
                    let applied_mm = if limit_mm <= 1e-6 {
                        w_verts[i] = orig_w[i];
                        0.0
                    } else {
                        let scale = (limit_mm / 1000.0) / raw_len;
                        w_verts[i] = orig_w[i].add(raw_delta.scale(scale));
                        limit_mm
                    };
                    let cause = push_causes[i].clone().unwrap_or_else(|| {
                        let (b_ti, q_b, _, _, _, _) = body_grid.closest(orig_w[i]);
                        let reg = body_welded
                            .tri_region
                            .get(b_ti)
                            .cloned()
                            .unwrap_or_else(|| "torso".to_string());
                        PushCause {
                            against: "body".to_string(),
                            region: reg,
                            face: b_ti,
                            cause_point_m: q_b,
                        }
                    });
                    let op = orig_w[i];
                    let cp = cause.cause_point_m;
                    clipped_events.push(PushClipEvent {
                        panel: panel_key,
                        limit_mm: round3(limit_mm),
                        requested_mm: round3(raw_mm),
                        applied_mm: round3(applied_mm),
                        outer_vertex: i,
                        outer_point_m: [round4(op.x), round4(op.y), round4(op.z)],
                        against: cause.against,
                        cause_region: cause.region,
                        cause_face: cause.face,
                        cause_point_m: [round4(cp.x), round4(cp.y), round4(cp.z)],
                    });
                }
            }
        }
        clipped_events.sort_by(|a, b| {
            b.requested_mm
                .total_cmp(&a.requested_mm)
                .then_with(|| a.outer_vertex.cmp(&b.outer_vertex))
        });
    }
    } // end if opts.push

    // Compute coherent organ skin weight (for male anatomy groin-covering garments).
    let organ_skin: Option<([u16; 4], [f32; 4])> = if !env_pts.is_empty() && groin_pushed.iter().any(|&b| b) {
        let mut acc: Vec<(usize, f64)> = Vec::new();
        for &ep in &env_pts {
            let (b_ti, _, _, bary, _, _) = body_grid.closest(ep);
            let (js, ws) = sample_welded_skin(&body_welded, b_ti, bary);
            for s in 0..4 {
                let w = ws[s] as f64;
                if w <= 1e-9 {
                    continue;
                }
                let b = js[s] as usize;
                if let Some(e) = acc.iter_mut().find(|(eb, _)| *eb == b) {
                    e.1 += w;
                } else {
                    acc.push((b, w));
                }
            }
        }
        prune_weights(&mut acc);
        Some(pack4(&acc))
    } else {
        None
    };

    // When `regions=` is active, prune any diffused tail weights from excluded limb bones
    // (e.g. hands, forearms, feet when `regions=["torso", "pelvis", "thighs"]`).
    let allowed_bone_flags: Vec<bool> = if has_region_filter {
        let has_any = |preds: &[&str]| -> bool {
            allowed_body_verts.iter().enumerate().any(|(vi, &m)| {
                m && body_welded
                    .vert_region
                    .get(vi)
                    .is_some_and(|r| preds.iter().any(|p| r == p || r.starts_with(p)))
            })
        };
        let allow_hand = has_any(&["hand_", "finger"]);
        let allow_forearm = has_any(&["forearm_"]);
        let allow_upperarm = has_any(&["upperarm_"]);
        let allow_foot = has_any(&["foot_", "toe"]);
        let allow_shin = has_any(&["shin_"]);
        let allow_head = has_any(&["head", "jaw", "nose", "mouth", "ear_"]);
        bone_names
            .iter()
            .map(|bn| {
                if bn.contains("Hand")
                    || bn.contains("Thumb")
                    || bn.contains("Index")
                    || bn.contains("Middle")
                    || bn.contains("Ring")
                    || bn.contains("Little")
                {
                    allow_hand
                } else if bn.contains("LowerArm") {
                    allow_forearm
                } else if bn.contains("UpperArm") {
                    allow_upperarm
                } else if bn.contains("Foot") || bn.contains("Toes") {
                    allow_foot
                } else if bn.contains("LowerLeg") {
                    allow_shin
                } else if bn == "Head" || bn == "Jaw" || bn.contains("Eye") {
                    allow_head
                } else {
                    true
                }
            })
            .collect()
    } else {
        Vec::new()
    };

    // Transfer skin weights: outermost covering inner layer wins -> deeper layers -> body!
    // Sample directly from the exact ray-hit triangle `hit_ti` so vertices near an armpit or
    // inner-thigh crease never grab weights from a different limb across an air gap.
    let mut vert_skin: Vec<([u16; 4], [f32; 4])> = Vec::with_capacity(nv);
    for i in 0..nv {
        let p = w_verts[i];
        let (b_ti, q_b, n_b, b_bary, sd_b) = body_grid.signed_distance_closed(p);
        let (ql_ref, nl_ref, sdl_ref) = if let Some(ref ag) = allowed_body_grid {
            let (_, qa, na, _, da, _) = ag.closest(p);
            let sda = if p.sub(qa).dot(na) < 0.0 { -da } else { da };
            (qa, na, sda)
        } else {
            (q_b, n_b, sd_b)
        };

        let mut chosen: Option<([u16; 4], [f32; 4])> = None;
        for ls in layer_surfaces.iter().rev() {
            if let Some((sd_l, _, _, hit_ti, hit_bary)) =
                query_point_against_layer(p, ql_ref, nl_ref, sdl_ref, &ls.grid)
            {
                if sd_l < 0.08 {
                    chosen = Some(ls.sample_skin_at_tri(hit_ti, hit_bary));
                    break;
                }
            }
        }
        let mut sw = if let Some(c) = chosen {
            c
        } else if let Some(os) = organ_skin.filter(|_| groin_pushed[i]) {
            os
        } else if let Some(ref ag) = allowed_body_grid {
            let (a_ti, _, _, a_bary, _, _) = ag.closest(p);
            let orig_ti = allowed_tri_orig_idx[a_ti];
            sample_welded_skin(&body_welded, orig_ti, a_bary)
        } else {
            sample_welded_skin(&body_welded, b_ti, b_bary)
        };
        if has_region_filter && !allowed_bone_flags.is_empty() {
            let mut acc: Vec<(usize, f64)> = Vec::with_capacity(4);
            for s in 0..4 {
                let b = sw.0[s] as usize;
                let w = sw.1[s] as f64;
                if w > 1e-9 && allowed_bone_flags.get(b).copied().unwrap_or(true) {
                    acc.push((b, w));
                }
            }
            if !acc.is_empty() {
                prune_weights(&mut acc);
                sw = pack4(&acc);
            }
        }
        vert_skin.push(sw);
    }

    // Lock double-sided cloth partners to identical skin weights so fabric thickness stays rigid.
    for i in 0..nv {
        if let Some((outer_j, _)) = cloth_partner[i] {
            vert_skin[outer_j] = vert_skin[i];
        }
    }

    // Build per-triangle skin weights matching `g_pm.triangles`.
    let mut tri_joints = Vec::with_capacity(n_tris);
    let mut tri_weights = Vec::with_capacity(n_tris);
    for &[a, b, c] in &tri_vidx {
        tri_joints.push([vert_skin[a].0, vert_skin[b].0, vert_skin[c].0]);
        tri_weights.push([vert_skin[a].1, vert_skin[b].1, vert_skin[c].1]);
    }

    // Update garment geometry if any vertex moved.
    let mut working = garment.clone();
    if pushed_any {
        if working.deforms.is_empty() {
            if let Primitive::Cage(ref cage) = working.primitive {
                // Map welded positions back to cage poly vertices.
                let inv_t = working.transform.inverse();
                let mut local_moves: Vec<(usize, Vec3)> = Vec::new();
                for (ci, &cv) in cage.poly.verts.iter().enumerate() {
                    let wp = working.transform.transform_point(cv);
                    if let Some(&vi) = vert_map.get(&quant_key(wp)) {
                        let d_w = w_verts[vi].sub(wp);
                        if d_w.length_sq() > 1e-14 {
                            let new_local = inv_t.transform_point(w_verts[vi]);
                            local_moves.push((ci, new_local.sub(cv)));
                        }
                    }
                }
                if !local_moves.is_empty() {
                    working = move_part_points(&working, &local_moves)?;
                }
            } else {
                working = bake_moved_garment(&working, &g_pm, &tri_vidx, &w_verts);
            }
        } else {
            working = bake_moved_garment(&working, &g_pm, &tri_vidx, &w_verts);
        }
    }

    // Recompute exact per-triangle weights if `move_part_points` changed triangle count (it doesn't,
    // but guard defensively).
    let final_mesh_tris = working.build_mesh(g_name.clone(), g_name).triangles.len();
    if final_mesh_tris != tri_joints.len() {
        return Err(format!(
            "bind_apparel: internal triangle count mismatch ({final_mesh_tris} vs {})",
            tri_joints.len()
        ));
    }

    working.game.follow_skin = Some(Arc::new(CageSkinWeights {
        bone_names,
        tri_joints,
        tri_weights,
    }));
    working.skin_binding = Some(SkinBinding::Auto {
        bones: deform_bones(skel),
        cards: false,
    });
    let wname = working.name.clone().unwrap_or_else(|| "garment".to_string());
    let prev_att = working
        .game
        .apparel_over
        .as_deref()
        .and_then(|m| m.attachment.clone());
    let prev_cov = working
        .game
        .apparel_over
        .as_deref()
        .and_then(|m| m.panel_cover.clone());
    let prev_hide = working
        .game
        .apparel_over
        .as_deref()
        .and_then(|m| m.hide_spec.clone());
    let push_rep = compute_push_report(
        &wname,
        opts,
        &orig_w,
        &w_verts,
        &body_welded,
        &body_grid,
        Some(&push_causes),
        Some(max_unclipped_mm),
        clipped_events,
    );
    working.game.apparel_over = Some(Arc::new(ApparelLayerMeta {
        over_names,
        over_parts: over.to_vec(),
        wearable_mesh: Some(wname),
        attachment: prev_att,
        panel_cover: prev_cov,
        push_report: Some(push_rep),
        hide_spec: prev_hide,
    }));
    // Also lock internal seams within a single multi-piece Part (e.g. merged panels touching within 0.5 mm).
    let mut single_slice = [working];
    synchronize_group_seams(
        std::slice::from_ref(garment),
        &mut single_slice,
        body,
        skel,
        over,
        clearance_m,
        opts,
    )?;
    let mut out_part = single_slice.into_iter().next().unwrap();
    if propagate_keys {
        crate::apparel_keys::propagate_body_keys_to_part(
            body,
            skel,
            &mut out_part,
            garment,
            over,
            point_map,
            anchors,
            clearance_m,
            opts,
        );
    }
    Ok(out_part)
}

/// Write moved world-space vertices into a `Primitive::Baked` part while keeping materials,
/// colours, UVs, and smooth normals clean.
fn bake_moved_garment(
    garment: &Part,
    g_pm: &PartMesh,
    tri_vidx: &[[usize; 3]],
    w_verts: &[Vec3],
) -> Part {
    let nv = w_verts.len();
    let mut vn_acc = vec![Vec3::ZERO; nv];
    let mut face_norms = Vec::with_capacity(g_pm.triangles.len());
    for &[a, b, c] in tri_vidx {
        let fn_v = w_verts[b].sub(w_verts[a]).cross(w_verts[c].sub(w_verts[a]));
        let fl = fn_v.length();
        let n = if fl > 1e-18 { fn_v.scale(1.0 / fl) } else { VEC3_Y };
        face_norms.push(n);
        vn_acc[a] = vn_acc[a].add(n);
        vn_acc[b] = vn_acc[b].add(n);
        vn_acc[c] = vn_acc[c].add(n);
    }
    let smooth_vn: Vec<Vec3> = vn_acc
        .into_iter()
        .map(|n| {
            let l = n.length();
            if l > 1e-12 { n.scale(1.0 / l) } else { VEC3_Y }
        })
        .collect();

    let mut new_tris: Vec<Triangle> = Vec::with_capacity(g_pm.triangles.len());
    for (ti, orig) in g_pm.triangles.iter().enumerate() {
        let [a, b, c] = tri_vidx[ti];
        let f_norm = face_norms[ti];
        let v_normals = if g_pm.is_smooth {
            [smooth_vn[a], smooth_vn[b], smooth_vn[c]]
        } else {
            [f_norm, f_norm, f_norm]
        };
        new_tris.push(Triangle {
            v: [w_verts[a], w_verts[b], w_verts[c]],
            normal: f_norm,
            v_normals,
            color_idx: orig.color_idx,
            vertex_colors: orig.vertex_colors,
            uv: orig.uv,
            texture_idx: orig.texture_idx,
            chip_role: orig.chip_role,
        });
    }

    let mut out = garment.clone();
    out.primitive = Primitive::Baked {
        triangles: new_tris,
        colors: g_pm.colors.clone(),
        palette_colors: g_pm.palette_colors.clone(),
        textures: g_pm.textures.clone(),
        has_baked_smooth: g_pm.is_smooth,
        pinch_points: Vec::new(),
        curved_info: Vec::new(),
    };
    out.transform = RigidTransform::IDENTITY;
    out.deforms.clear();
    out.baked_materials = g_pm.materials.clone();
    out.baked_tri_materials = g_pm.tri_material.clone();
    out
}

/// Synchronize seam/border vertices across all parts in a bound wearable group (and any
/// near-coincident sub-pieces within `SEAM_TOL_M = 1.5 mm` at rest) so push-out moves them
/// together and gives them identical skin weights — preventing seams from opening at rest or
/// during animation.
fn synchronize_group_seams(
    pre_parts: &[Part],
    bound_parts: &mut [Part],
    body: &Part,
    skel: &Skeleton,
    over: &[Part],
    clearance_m: Option<f64>,
    opts: &ApparelBindOptions,
) -> Result<(), String> {
    let allow_pos_move = opts.push;
    if pre_parts.is_empty() || pre_parts.len() != bound_parts.len() {
        return Ok(());
    }
    let Primitive::Cage(ref body_cage) = body.primitive else {
        return Ok(());
    };
    let Some(ref body_cs) = body_cage.cage_skin else {
        return Ok(());
    };
    let bone_names = body_cs.bone_names.clone();
    let bone_name_to_idx: HashMap<String, u16> = bone_names
        .iter()
        .enumerate()
        .map(|(i, n)| (n.clone(), i as u16))
        .collect();

    struct PartSeamData {
        pre_pm: PartMesh,
        pre_verts: Vec<Vec3>,
        tri_vidx: Vec<[usize; 3]>,
        post_verts: Vec<Vec3>,
        vert_skin: Vec<([u16; 4], [f32; 4])>,
        pos_changed: bool,
        skin_changed: bool,
    }

    let mut pdata: Vec<PartSeamData> = Vec::with_capacity(pre_parts.len());
    for (k, pre_p) in pre_parts.iter().enumerate() {
        let pname = pre_p.name.clone().unwrap_or_else(|| format!("part_{k}"));
        let pre_pm = pre_p.build_mesh(pname.clone(), pname.clone());
        let post_pm = bound_parts[k].build_mesh(pname.clone(), pname);
        if pre_pm.triangles.len() != post_pm.triangles.len() || pre_pm.triangles.is_empty() {
            return Ok(());
        }
        let mut vert_map: HashMap<(i64, i64, i64), usize> =
            HashMap::with_capacity(pre_pm.triangles.len());
        let mut pre_verts: Vec<Vec3> = Vec::new();
        let mut post_verts: Vec<Vec3> = Vec::new();
        let mut vert_skin: Vec<([u16; 4], [f32; 4])> = Vec::new();
        let mut tri_vidx: Vec<[usize; 3]> = Vec::with_capacity(pre_pm.triangles.len());

        let cs_opt = bound_parts[k].game.follow_skin.as_deref();
        let cs_remap: Vec<u16> = cs_opt
            .map(|cs| {
                cs.bone_names
                    .iter()
                    .map(|n| bone_name_to_idx.get(n).copied().unwrap_or(0))
                    .collect()
            })
            .unwrap_or_default();

        for (ti, tri) in pre_pm.triangles.iter().enumerate() {
            let mut tv = [0usize; 3];
            for c in 0..3 {
                let rp = tri.v[c];
                let pp = post_pm.triangles[ti].v[c];
                let key = quant_key(rp);
                let vi = *vert_map.entry(key).or_insert_with(|| {
                    let id = pre_verts.len();
                    pre_verts.push(rp);
                    post_verts.push(pp);
                    let sw = if let Some(cs) = cs_opt {
                        if ti < cs.tri_joints.len() {
                            let rj = cs.tri_joints[ti][c];
                            let rw = cs.tri_weights[ti][c];
                            let mj = [
                                cs_remap.get(rj[0] as usize).copied().unwrap_or(0),
                                cs_remap.get(rj[1] as usize).copied().unwrap_or(0),
                                cs_remap.get(rj[2] as usize).copied().unwrap_or(0),
                                cs_remap.get(rj[3] as usize).copied().unwrap_or(0),
                            ];
                            (mj, rw)
                        } else {
                            ([0; 4], [1.0, 0.0, 0.0, 0.0])
                        }
                    } else {
                        ([0; 4], [1.0, 0.0, 0.0, 0.0])
                    };
                    vert_skin.push(sw);
                    id
                });
                tv[c] = vi;
            }
            tri_vidx.push(tv);
        }
        pdata.push(PartSeamData {
            pre_pm,
            pre_verts,
            tri_vidx,
            post_verts,
            vert_skin,
            pos_changed: false,
            skin_changed: false,
        });
    }

    // Flatten global vertex list `(part_idx, local_vi)` and cluster vertices within `SEAM_TOL_M`.
    const SEAM_TOL_M: f64 = 0.0015;
    const SEAM_TOL_SQ: f64 = SEAM_TOL_M * SEAM_TOL_M;
    const CELL: f64 = 0.003;
    let inv_cell = 1.0 / CELL;

    let mut global_ref: Vec<(usize, usize)> = Vec::new();
    let mut cell_map: HashMap<(i32, i32, i32), Vec<usize>> = HashMap::new();
    for (k, pd) in pdata.iter().enumerate() {
        for (vi, &rp) in pd.pre_verts.iter().enumerate() {
            let gid = global_ref.len();
            global_ref.push((k, vi));
            let cx = (rp.x * inv_cell).floor() as i32;
            let cy = (rp.y * inv_cell).floor() as i32;
            let cz = (rp.z * inv_cell).floor() as i32;
            cell_map.entry((cx, cy, cz)).or_default().push(gid);
        }
    }
    let ng = global_ref.len();
    if ng < 2 {
        return Ok(());
    }
    let mut parent: Vec<usize> = (0..ng).collect();
    fn uf_find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }

    for gid in 0..ng {
        let (k1, v1) = global_ref[gid];
        let p1 = pdata[k1].pre_verts[v1];
        let cx = (p1.x * inv_cell).floor() as i32;
        let cy = (p1.y * inv_cell).floor() as i32;
        let cz = (p1.z * inv_cell).floor() as i32;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if let Some(bucket) = cell_map.get(&(cx + dx, cy + dy, cz + dz)) {
                        for &other in bucket {
                            if other <= gid {
                                continue;
                            }
                            let (k2, v2) = global_ref[other];
                            // Only link across different parts, or within same part when coincident
                            // within 0.5 mm (separate pieces inside one part).
                            let tol_sq = if k1 != k2 { SEAM_TOL_SQ } else { 0.0005 * 0.0005 };
                            if p1.sub(pdata[k2].pre_verts[v2]).length_sq() <= tol_sq {
                                let ra = uf_find(&mut parent, gid);
                                let rb = uf_find(&mut parent, other);
                                if ra != rb {
                                    parent[rb] = ra;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    let mut clusters: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for gid in 0..ng {
        let r = uf_find(&mut parent, gid);
        clusters.entry(r).or_default().push(gid);
    }
    let multi_clusters: Vec<Vec<usize>> = clusters
        .into_values()
        .filter(|c| c.len() >= 2)
        .collect();
    if multi_clusters.is_empty() {
        return Ok(());
    }

    // Build body surface grid (plus optional region filter & inner layers) to keep synchronized
    // seam vertices strictly outside allowed skin regions and `over=` layers.
    let person_report = body_cage.person_meta.as_deref();
    let b_name = body.name.clone().unwrap_or_else(|| "person_body".to_string());
    let mut body_pm = body.build_mesh(b_name.clone(), b_name);
    body_pm.skin_data = Some(crate::rig::PartSkinData {
        skeleton_index: 0,
        binding: SkinBinding::Auto {
            bones: deform_bones(skel),
            cards: false,
        },
        tri_joints: body_cs.tri_joints.clone(),
        tri_weights: body_cs.tri_weights.clone(),
    });
    let body_w = WeldedSkinnedMesh::from_part_mesh(&body_pm, person_report);
    let body_grid = TriSpatialGrid::build(&body_w.rest_verts, &body_w.tris, 0.045);
    let has_region_filter = !opts.regions.is_empty();
    let allowed_tri_flags: Vec<bool> = if has_region_filter {
        let mask = resolve_body_vert_mask(&body_w, Some(skel), &opts.regions, &[]);
        body_w
            .tris
            .iter()
            .map(|&[a, b, c]| {
                usize::from(mask[a]) + usize::from(mask[b]) + usize::from(mask[c]) >= 2
            })
            .collect()
    } else {
        Vec::new()
    };
    let layer_surfaces: Vec<LayerSurface> = over
        .iter()
        .map(|lp| LayerSurface::from_part(lp, &body_grid, &body_w, &bone_name_to_idx))
        .collect();
    let target_clear = clearance_m.unwrap_or(0.0025).max(0.0010);
    let layer_clear = clearance_m.unwrap_or(0.0040).max(0.0015);

    for cl in &multi_clusters {
        // Compute consensus displacement: pick the displacement with largest outward magnitude,
        // ensuring every seam member clears allowed skin regions & inner layers along `n_b`.
        let mut cen = Vec3::ZERO;
        for &gid in cl {
            let (k, vi) = global_ref[gid];
            cen = cen.add(pdata[k].pre_verts[vi]);
        }
        cen = cen.scale(1.0 / (cl.len() as f64));
        let (_, _, n_b, _, _, _) = body_grid.closest(cen);

        let mut best_delta = Vec3::ZERO;
        let mut best_mag2 = -1.0_f64;
        let mut max_out_n = f64::NEG_INFINITY;
        for &gid in cl {
            let (k, vi) = global_ref[gid];
            let d = pdata[k].post_verts[vi].sub(pdata[k].pre_verts[vi]);
            let m2 = d.length_sq();
            if m2 > best_mag2 {
                best_mag2 = m2;
                best_delta = d;
            }
            let out_n = d.dot(n_b);
            if out_n > max_out_n {
                max_out_n = out_n;
            }
        }
        if max_out_n.is_finite() {
            let cur_out = best_delta.dot(n_b);
            if max_out_n > cur_out {
                best_delta = best_delta.add(n_b.scale(max_out_n - cur_out));
            }
        }
        // Verify every seam vertex clears allowed skin regions and inner layers with `best_delta`.
        let mut extra_out = 0.0_f64;
        for &gid in cl {
            let (k, vi) = global_ref[gid];
            let cand = pdata[k].pre_verts[vi].add(best_delta);
            let (b_ti, qb, nb, _, sd_b) = body_grid.signed_distance_closed(cand);
            let hit_allowed = !has_region_filter
                || allowed_tri_flags.get(b_ti).copied().unwrap_or(false);
            if hit_allowed && sd_b < target_clear {
                let need = target_clear + 0.0004 - sd_b;
                if need > extra_out {
                    extra_out = need;
                }
            }
            for ls in &layer_surfaces {
                if let Some((sd_l, _, _, _, _)) =
                    query_point_against_layer(cand, qb, nb, sd_b, &ls.grid)
                {
                    if sd_l < layer_clear {
                        let need = layer_clear + 0.0004 - sd_l;
                        if need > extra_out {
                            extra_out = need;
                        }
                    }
                }
            }
        }
        if extra_out > 0.0 {
            best_delta = best_delta.add(n_b.scale(extra_out));
        }
        // Respect configured `push_limit` on seam clusters so seam sync never bypasses a limit.
        if !opts.push_limit.is_empty() {
            let mut min_lim_mm: Option<f64> = None;
            let def_lim = opts
                .push_limit
                .iter()
                .find(|(k, _)| matches!(k.trim().to_ascii_lowercase().as_str(), "default" | "*"))
                .map(|(_, &v)| v.max(0.0));
            for &gid in cl {
                let (k, _) = global_ref[gid];
                let pn = bound_parts[k]
                    .name
                    .as_deref()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let lim = opts
                    .push_limit
                    .iter()
                    .find(|(lk, _)| lk.trim().to_ascii_lowercase() == pn)
                    .map(|(_, &v)| v.max(0.0))
                    .or(def_lim);
                if let Some(lv) = lim {
                    min_lim_mm = Some(min_lim_mm.map_or(lv, |cur| cur.min(lv)));
                }
            }
            if let Some(lim_mm) = min_lim_mm {
                let dlen = best_delta.length();
                let max_m = lim_mm / 1000.0;
                if dlen > max_m + 1e-7 {
                    best_delta = if max_m <= 1e-9 {
                        Vec3::ZERO
                    } else {
                        best_delta.scale(max_m / dlen)
                    };
                }
            }
        }

        // Consensus skin weights: average across seam members and pack to 4 normalized bones.
        let mut acc: Vec<(usize, f64)> = Vec::new();
        for &gid in cl {
            let (k, vi) = global_ref[gid];
            let (js, ws) = pdata[k].vert_skin[vi];
            for s in 0..4 {
                let w = ws[s] as f64;
                if w <= 1e-7 {
                    continue;
                }
                let b = js[s] as usize;
                if let Some(e) = acc.iter_mut().find(|(eb, _)| *eb == b) {
                    e.1 += w;
                } else {
                    acc.push((b, w));
                }
            }
        }
        prune_weights(&mut acc);
        let consensus_skin = pack4(&acc);

        for &gid in cl {
            let (k, vi) = global_ref[gid];
            if allow_pos_move {
                let new_pos = pdata[k].pre_verts[vi].add(best_delta);
                if new_pos.sub(pdata[k].post_verts[vi]).length_sq() > 1e-14 {
                    pdata[k].post_verts[vi] = new_pos;
                    pdata[k].pos_changed = true;
                }
            }
            if pdata[k].vert_skin[vi] != consensus_skin {
                pdata[k].vert_skin[vi] = consensus_skin;
                pdata[k].skin_changed = true;
            }
        }
    }

    // Write synchronized positions & skin weights back to each affected part.
    for (k, pd) in pdata.iter().enumerate() {
        if !pd.pos_changed && !pd.skin_changed {
            continue;
        }
        if pd.pos_changed {
            if bound_parts[k].deforms.is_empty() {
                if let Primitive::Cage(ref cage) = bound_parts[k].primitive {
                    let inv_t = bound_parts[k].transform.inverse();
                    let mut pre_map: HashMap<(i64, i64, i64), usize> = HashMap::new();
                    for (vi, &pv) in pd.pre_verts.iter().enumerate() {
                        pre_map.insert(quant_key(pv), vi);
                    }
                    // Map pre-bind cage verts -> updated post_verts.
                    let mut local_moves: Vec<(usize, Vec3)> = Vec::new();
                    if let Primitive::Cage(ref pre_cage) = pre_parts[k].primitive {
                        for (ci, (&pre_cv, &cur_cv)) in pre_cage
                            .poly
                            .verts
                            .iter()
                            .zip(cage.poly.verts.iter())
                            .enumerate()
                        {
                            let pre_wp = pre_parts[k].transform.transform_point(pre_cv);
                            if let Some(&vi) = pre_map.get(&quant_key(pre_wp)) {
                                let new_local = inv_t.transform_point(pd.post_verts[vi]);
                                let d = new_local.sub(cur_cv);
                                if d.length_sq() > 1e-14 {
                                    local_moves.push((ci, d));
                                }
                            }
                        }
                    }
                    if !local_moves.is_empty() {
                        bound_parts[k] = move_part_points(&bound_parts[k], &local_moves)?;
                    }
                } else {
                    bound_parts[k] =
                        bake_moved_garment(&bound_parts[k], &pd.pre_pm, &pd.tri_vidx, &pd.post_verts);
                }
            } else {
                bound_parts[k] =
                    bake_moved_garment(&bound_parts[k], &pd.pre_pm, &pd.tri_vidx, &pd.post_verts);
            }
        }

        // Update synchronized per-triangle skin weights.
        let mut tri_joints = Vec::with_capacity(pd.tri_vidx.len());
        let mut tri_weights = Vec::with_capacity(pd.tri_vidx.len());
        for &[a, b, c] in &pd.tri_vidx {
            tri_joints.push([pd.vert_skin[a].0, pd.vert_skin[b].0, pd.vert_skin[c].0]);
            tri_weights.push([pd.vert_skin[a].1, pd.vert_skin[b].1, pd.vert_skin[c].1]);
        }
        bound_parts[k].game.follow_skin = Some(Arc::new(CageSkinWeights {
            bone_names: bone_names.clone(),
            tri_joints,
            tri_weights,
        }));
        if pd.pos_changed {
            let pname = bound_parts[k]
                .name
                .clone()
                .unwrap_or_else(|| format!("part_{k}"));
            let prev_pr = bound_parts[k]
                .game
                .apparel_over
                .as_deref()
                .and_then(|m| m.push_report.as_ref());
            let prev_unclipped = prev_pr.map(|r| r.max_unclipped_mm);
            let prev_clipped = prev_pr.map(|r| r.clipped.clone()).unwrap_or_default();
            let updated_rep = compute_push_report(
                &pname,
                opts,
                &pd.pre_verts,
                &pd.post_verts,
                &body_w,
                &body_grid,
                None,
                prev_unclipped,
                prev_clipped,
            );
            set_push_report_part(&mut bound_parts[k], updated_rep);
        }
    }
    Ok(())
}

/// Bind every `Part` inside a `Group` with `follow_skin=True` and optional `over` inner layers,
/// synchronizing seam/border vertices across all parts in the group so push-out never opens seams.
#[allow(clippy::too_many_arguments)]
pub fn bind_apparel_group(
    body: &Part,
    skel: &Skeleton,
    group: &Group,
    over: &[Part],
    point_map: Option<&HashMap<usize, usize>>,
    anchors: Option<&HashMap<usize, ([usize; 3], [f64; 3])>>,
    clearance_m: Option<f64>,
) -> Result<Group, String> {
    bind_apparel_group_with_options(
        body,
        skel,
        group,
        over,
        point_map,
        anchors,
        clearance_m,
        &ApparelBindOptions::default(),
    )
}

#[allow(clippy::too_many_arguments)]
pub fn bind_apparel_group_with_options(
    body: &Part,
    skel: &Skeleton,
    group: &Group,
    over: &[Part],
    point_map: Option<&HashMap<usize, usize>>,
    anchors: Option<&HashMap<usize, ([usize; 3], [f64; 3])>>,
    clearance_m: Option<f64>,
    opts: &ApparelBindOptions,
) -> Result<Group, String> {
    fn collect_leaf_parts(nodes: &[SceneNode], out: &mut Vec<Part>) {
        for n in nodes {
            match n {
                SceneNode::Part(p) => out.push(p.clone()),
                SceneNode::Group(g) => collect_leaf_parts(&g.children, out),
                _ => {}
            }
        }
    }
    fn replace_leaf_parts(nodes: &[SceneNode], bound: &[Part], cursor: &mut usize) -> Vec<SceneNode> {
        let mut out = Vec::with_capacity(nodes.len());
        for n in nodes {
            match n {
                SceneNode::Part(_) => {
                    out.push(SceneNode::Part(bound[*cursor].clone()));
                    *cursor += 1;
                }
                SceneNode::Group(g) => {
                    let mut ng = g.clone();
                    ng.children = replace_leaf_parts(&g.children, bound, cursor);
                    out.push(SceneNode::Group(ng));
                }
                other => out.push(other.clone()),
            }
        }
        out
    }

    let mut pre_parts = Vec::new();
    collect_leaf_parts(&group.children, &mut pre_parts);

    let mut bound_parts = Vec::with_capacity(pre_parts.len());
    for p in &pre_parts {
        bound_parts.push(bind_apparel_part_with_options_inner(
            body,
            skel,
            p,
            over,
            point_map,
            anchors,
            clearance_m,
            opts,
            false,
        )?);
    }

    // Lock seams across all parts in the group (e.g. sole + upper + toe cap of a turnshoe).
    synchronize_group_seams(&pre_parts, &mut bound_parts, body, skel, over, clearance_m, opts)?;

    // Propagate body shape keys across all parts in the group (with seam sync at weight 1).
    crate::apparel_keys::propagate_body_keys_to_parts(
        body,
        skel,
        &mut bound_parts,
        &pre_parts,
        over,
        point_map,
        anchors,
        clearance_m,
        opts,
        true,
    );

    let mut out = group.clone();
    let mut cursor = 0usize;
    out.children = replace_leaf_parts(&group.children, &bound_parts, &mut cursor);
    Ok(tag_wearable_group(&out, &group.name))
}
