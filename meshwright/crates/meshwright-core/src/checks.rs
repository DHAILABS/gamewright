use serde::{Deserialize, Serialize};
use serde_json::Value;

#[path = "faceted_toon.rs"]
mod faceted_toon;
#[path = "toon_gap.rs"]
mod toon_gap;

use crate::anim::{run_clip_checks, ClipReport};
use crate::atlas::AtlasReport;
use crate::bake::PbrTextureSet;
use crate::collision::CollisionReport;
use crate::image::ImageUsedReport;
use crate::instancing::InstancingReport;
use crate::lightmap::LightmapUvReport;
use crate::lod::LodLevelReport;
use crate::look::{LookMeasured, LookReport};
use crate::morph::MorphTargetReport;
use crate::material::{linear_luma, METAL_TINT_MIN_LUMA};
use crate::math::{round4, triangle_triangle_dist_sq, Aabb, Color, Direction, Vec3};
use crate::neutral::NeutralMaterialReport;
use crate::outline::{total_outline_triangles, OutlineMesh};
use crate::rig_report::{build_rig_report, RigReport};
use crate::scene::{Asset, JointKind, PartMesh, SceneMesh, Triangle};
use crate::smooth::max_smoothed_edge_turn_deg;
use crate::texture::TextureReport;
use crate::tiling::check_tile_seam;
use crate::toon::{
    part_has_glow, OmittedPartReport, ToonConfig, ToonReport, ToonViewDiagnostics,
};

pub const CONTACT_TOLERANCE_M: f64 = 0.001;
pub const GROUND_TOLERANCE_M: f64 = 0.001;
pub const HINGE_OFF_PART_TOLERANCE_M: f64 = 0.01;
pub const SOCKET_OUTSIDE_TOLERANCE_M: f64 = 0.01;
pub const FAR_OUTLINE_IOU_MIN: f64 = 0.80;
/// Average sRGB silhouette RMS colour distance threshold (on [0, 1] RGB channels).
/// Values around 0.01-0.06 occur naturally from simplified shading and fewer facets;
/// >= 0.12 corresponds to a clearly noticeable hue or lightness mismatch at 60 m.
pub const FAR_COLOUR_DIFF_MAX: f64 = 0.12;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SizeReport {
    pub width: f64,
    pub height: f64,
    pub depth: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoundsReport {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl BoundsReport {
    pub fn from_aabb(aabb: Aabb) -> Self {
        Self {
            min: aabb.min.rounded4(),
            max: aabb.max.rounded4(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColorReport {
    pub name: Option<String>,
    pub hex: String,
}

impl ColorReport {
    pub fn from_color(c: &Color) -> Self {
        Self {
            name: c.name.clone(),
            hex: c.hex.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PartReport {
    pub name: String,
    pub path: String,
    pub triangles: usize,
    pub color: ColorReport,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub colors: Option<Vec<ColorReport>>,
    pub visible: Option<bool>,
    pub bounds_m: BoundsReport,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uv_charts: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uv_stretch: Option<f64>,
    /// Slice 35: the part's texture density in px per metre (baked looks only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub px_per_m: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JointReport {
    pub node: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub pivot_m: [f64; 3],
    pub axis: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    pub unit: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SocketReport {
    pub name: String,
    pub path: String,
    pub position_m: [f64; 3],
    pub facing: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClusterInfo {
    pub parts: Vec<String>,
    pub nearest_cluster_distance_m: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OffPaletteEntry {
    pub part: String,
    pub color: ColorReport,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReportIssue {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub triangles: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub budget: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub excess: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lowest_y_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clusters: Option<Vec<ClusterInfo>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parts: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub off_palette: Option<Vec<OffPaletteEntry>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub socket: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub point_m: Option<[f64; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bones: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_s: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outline_iou_front: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outline_iou_left: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub colour_diff_front: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub colour_diff_left: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tile_seam_overlap: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stretch: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub texel_density_ppm: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub depth_mm: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub against: Option<String>,
    #[serde(rename = "class", skip_serializing_if = "Option::is_none")]
    pub issue_class: Option<String>,
}

impl ReportIssue {
    pub(crate) fn new(code: &str, message: String) -> Self {
        Self {
            code: code.to_string(),
            message,
            triangles: None,
            budget: None,
            excess: None,
            lowest_y_m: None,
            clusters: None,
            parts: None,
            off_palette: None,
            node: None,
            socket: None,
            distance_m: None,
            part: None,
            point_m: None,
            clip: None,
            bones: None,
            time_s: None,
            outline_iou_front: None,
            outline_iou_left: None,
            colour_diff_front: None,
            colour_diff_left: None,
            tile_seam_overlap: None,
            stretch: None,
            texel_density_ppm: None,
            region: None,
            depth_mm: None,
            against: None,
            issue_class: None,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct FarMetrics {
    pub front_iou: f64,
    pub left_iou: f64,
    pub front_colour_diff: f64,
    pub left_colour_diff: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FarReport {
    pub asset: String,
    pub triangles: usize,
    pub budget: Option<usize>,
    pub outline_iou_front: f64,
    pub outline_iou_left: f64,
    pub outline_iou: f64,
    pub colour_diff_front: f64,
    pub colour_diff_left: f64,
    pub colour_diff: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TimingsMs {
    pub script: f64,
    pub mesh: f64,
    pub render: f64,
    pub export: f64,
    pub total: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoverShellReport {
    pub part: String,
    pub source_part: String,
    pub covered_faces: usize,
    pub triangles: usize,
}

/// Slice 63 round 2: `report["person"]` wrapper that preserves every `PersonReport` key
/// via `#[serde(flatten)]` and mirrors `report["apparel"]["fit"]` under `person.fit`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersonCheckReport {
    #[serde(flatten)]
    pub base: crate::person::PersonReport,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fit: Vec<crate::apparel_fit::GarmentFitReport>,
}

impl std::ops::Deref for PersonCheckReport {
    type Target = crate::person::PersonReport;
    fn deref(&self) -> &Self::Target {
        &self.base
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckOutput {
    pub ok: bool,
    pub clean: bool,
    pub asset: String,
    pub triangles: usize,
    pub budget: Option<usize>,
    /// Slice 23c: what `budget` is judged on when scattered copies share meshes (each copy mesh
    /// counted once); absent without a scatter, where it equals `triangles`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub budget_triangles: Option<usize>,
    pub size_m: SizeReport,
    pub bounds_m: BoundsReport,
    pub parts: Vec<PartReport>,
    pub joints: Vec<JointReport>,
    pub sockets: Vec<SocketReport>,
    pub textures: Vec<TextureReport>,
    pub texture_bytes: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub materials: Option<Vec<NeutralMaterialReport>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub masks: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub atlas: Option<AtlasReport>,
    /// Slice 73: repeating tile sets + overlay report when `materials="tiled"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tiled: Option<crate::tiled::TiledReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub toon: Option<ToonReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outline_triangles: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub look: Option<LookReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub look_measured: Option<LookMeasured>,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub omitted_parts: Vec<OmittedPartReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tile: Option<f64>,
    pub clips: Vec<ClipReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rig: Option<RigReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover_shells: Option<Vec<CoverShellReport>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub far: Option<FarReport>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ImageUsedReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collision: Option<CollisionReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lod: Option<Vec<LodLevelReport>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub morphs: Option<Vec<MorphTargetReport>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lightmap_uv: Option<LightmapUvReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instancing: Option<InstancingReport>,
    /// Slice 23: scattered copies (`mw.scatter`), present when the asset has any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scatter: Option<crate::scatter_checks::ScatterReport>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub expectations: Vec<crate::expect::ExpectationReport>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowances: Vec<crate::expect::AllowanceReport>,
    pub errors: Vec<ReportIssue>,
    pub warnings: Vec<ReportIssue>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<ReportIssue>,
    /// Slice 24: fur, hair and feather card parts (absent when there are none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cards: Vec<crate::cards::CardPartReport>,
    /// Slice 27b: what the shape dials did (absent when no shape dial is turned).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<crate::shape_dials::ShapeReport>,
    /// Slice 27c: the script's own look, set aside by a neutral export (`--style neutral`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look_set_aside: Option<String>,
    /// Slice 29c: holes the script drilled (`part.drill`), absent when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Value>,
    /// Slice 61: additive metadata for `mw.person` assets (absent when none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person: Option<PersonCheckReport>,
    /// Slice 63: additive apparel fit report for `follow_skin` garments (absent when none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apparel: Option<crate::apparel_fit::ApparelReport>,
    /// Slice 63 round 4 (item 17): per-clip, per-key signed ground height (mm) for bare and
    /// dressed soles left & right (absent when no footwear is worn).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub ground_mm_left_right:
        std::collections::BTreeMap<String, Vec<crate::apparel_fit::GroundLeftRightRow>>,
    /// Slice 63: wall-clock ms spent in apparel fit checks (forwarded to `timings_ms["apparel_fit"]`
    /// by the worker so `check_json` / `report["apparel"]` stay strictly deterministic).
    #[serde(skip)]
    pub apparel_fit_ms: Option<f64>,
}

fn direction_value(v: Vec3) -> Value {
    if let Some(word) = Direction::name_from_unit_vec(v) {
        Value::String(word.to_string())
    } else {
        serde_json::json!(v.normalize().rounded4())
    }
}

/// Run geometry, budget, palette, joint, and socket checks on the built rest & moved scene meshes.
pub fn run_checks(
    asset: &Asset,
    scene: &SceneMesh,
    moved_scene: Option<&SceneMesh>,
) -> CheckOutput {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let mut notes = Vec::new();

    let triangles = scene.total_triangles();
    // Slice 23: scattered copies count once per copy mesh (copies are counted apart).
    let repeated = crate::scatter_checks::repeated_copy_triangles(scene);
    let budget_triangles = triangles - repeated.min(triangles);
    if let Some(budget) = asset.budget {
        if budget_triangles > budget {
            let excess = budget_triangles - budget;
            let message = if repeated == 0 {
                format!(
                    "Asset '{}' has {} triangles, exceeding budget of {} by {} triangles.",
                    asset.name, triangles, budget, excess
                )
            } else {
                format!(
                    "Asset '{}' has {} triangles counting each scattered copy's mesh once ({} with every copy), exceeding budget of {} by {} triangles.",
                    asset.name, budget_triangles, triangles, budget, excess
                )
            };
            let mut issue = ReportIssue::new("over_budget", message);
            issue.triangles = Some(budget_triangles);
            issue.budget = Some(budget);
            issue.excess = Some(excess);
            errors.push(issue);
        }
    }

    // Grounding check: asset must not float above y = 0 (> 1 mm) or sit completely underground.
    // Parts sunk slightly into the ground (<= 1/3 of their height) are allowed; deeper sinking is
    // caught per-part by `sunk_too_deep`.
    let lowest_y = scene.bounds.min.y;
    let highest_y = scene.bounds.max.y;
    if lowest_y > GROUND_TOLERANCE_M + 1e-9 || highest_y <= GROUND_TOLERANCE_M {
        let lowest_r = round4(lowest_y);
        let fix = if lowest_y > 0.0 {
            format!(
                "Ground it with .move(down={lowest_r}) or .place(\"bottom\", at=mw.ORIGIN)."
            )
        } else {
            let up = round4(-lowest_y);
            format!(
                "Ground it with .move(up={up}) or .place(\"bottom\", at=mw.ORIGIN)."
            )
        };
        let mut issue = ReportIssue::new(
            "not_grounded",
            format!(
                "Lowest point is at y = {lowest_r} m (not resting on or slightly into y = 0). {fix}"
            ),
        );
        issue.lowest_y_m = Some(lowest_r);
        warnings.push(issue);
    }

    // Sunk too deep check: warn if any part extends below y = 0 by more than 1/3 of its own height.
    // Slice 23b: over terrain, a part is measured from the ground under it (ground_under.rs).
    let terrain = crate::ground_under::terrain_meshes(scene);
    // Slice 35: an asset's own ground (slabs whose tops lie at y = 0, with a moat dug into them)
    // is not sunk, nor is what lies within it (the moat's water, bed and banks).
    let own_ground = crate::focus_view::own_ground(scene);
    for mesh in &scene.meshes {
        if own_ground.as_ref().is_some_and(|g| g.holds(mesh.bounds)) {
            continue;
        }
        let part_h = mesh.bounds.max.y - mesh.bounds.min.y;
        let mut sunk_m = (-mesh.bounds.min.y).max(0.0);
        if let Some(g) = crate::ground_under::ground_under(&terrain, mesh) {
            sunk_m = (g - mesh.bounds.min.y).max(0.0);
        }
        if part_h > 1e-6 && sunk_m > (part_h / 3.0) + 1e-9 {
            let lowest_r = round4(mesh.bounds.min.y);
            let frac_pct = (sunk_m / part_h) * 100.0;
            let mut issue = ReportIssue::new(
                "sunk_too_deep",
                format!(
                    "Part '{}' is sunk {:.4} m below ground ({:.0}% of its {:.4} m height, limit 33%). {}",
                    mesh.name,
                    sunk_m,
                    frac_pct,
                    part_h,
                    if matches!(mesh.part_kind, crate::scene::PartKind::Terrain { .. }) {
                        "Give the terrain base=<metres> to keep that much slab under its deepest carve and stand the tile on y = 0."
                    } else {
                        "Raise it or sink it less."
                    }
                ),
            );
            issue.part = Some(mesh.name.clone());
            issue.lowest_y_m = Some(lowest_r);
            warnings.push(issue);
        }
    }

    // Split tiny check: warn if any fragment from `split()` is under 2% of the original volume.
    for mesh in &scene.meshes {
        if let Some(ratio) = mesh.split_volume_ratio {
            if ratio < 0.02 - 1e-9 {
                let pct = ratio * 100.0;
                let mut issue = ReportIssue::new(
                    "split_tiny",
                    format!(
                        "Split fragment '{}' is only {:.2}% of the original volume (under 2% limit; wasteful sliver). Use fewer pieces or drop tiny shards.",
                        mesh.name, pct
                    ),
                );
                issue.part = Some(mesh.name.clone());
                warnings.push(issue);
            }
        }
    }

    // Floating parts check on real triangle geometry.
    let rest_clusters = find_contact_clusters(scene);
    // A part held by a joint whose pivot sits on another part (a hinged door fitted with a gap)
    // does not float; `floating_when_moved` below still compares raw contact clusters.
    let held_clusters = crate::pieces::join_clusters_by_joints(scene, &rest_clusters);
    // Slice 23: a scatter on the ground makes the ground a surface that holds what rests on it.
    let held_clusters = crate::scatter_checks::join_clusters_on_scattered_ground(scene, held_clusters);
    // Slice 32b: separate things on the ground (`apart=`) are held by it.
    let held_clusters = crate::apart::join_clusters_held_by_ground(asset, scene, held_clusters);
    // Slice 61: garments bound with `follow_skin=True` within a few mm of the skin count as attached.
    let held_clusters = crate::person::join_clusters_by_follow_skin(asset, scene, held_clusters);
    // Slice 63: outer garments bound `over=` an inner layer within 30 mm count as attached to it.
    let held_clusters = crate::apparel_fit::join_clusters_by_apparel_layers(asset, scene, held_clusters);
    if held_clusters.len() > 1 {
        // Slice 39c: the message names the first clusters and parts and counts the rest (300 loose
        // cubes made a 51,000-character reply); `clusters` keeps them all.
        const MAX_CLUSTERS: usize = 4;
        const MAX_NAMES: usize = 8;
        let summary: Vec<String> = held_clusters
            .iter()
            .take(MAX_CLUSTERS)
            .map(|c| {
                let names = if c.parts.len() > MAX_NAMES {
                    format!("{}, ... {} more", c.parts[..MAX_NAMES].join(", "), c.parts.len() - MAX_NAMES)
                } else {
                    c.parts.join(", ")
                };
                format!("[{}] (nearest cluster {} m away)", names, c.nearest_cluster_distance_m)
            })
            .collect();
        let more = if held_clusters.len() > MAX_CLUSTERS {
            format!("; and {} more clusters (the warning's `clusters` lists them all)", held_clusters.len() - MAX_CLUSTERS)
        } else {
            String::new()
        };
        let mut issue = ReportIssue::new(
            "floating_parts",
            format!(
                "Parts form {} disconnected clusters (parts touch when their geometry is within 0.001 m): {}{}.",
                held_clusters.len(),
                summary.join("; "),
                more
            ),
        );
        issue.clusters = Some(held_clusters.clone());
        warnings.push(issue);
    }

    // Floating when moved check (when asset has joints).
    // For spin joints, sample at 4 angles (45, 90, 180, 270 deg) to catch detachment around the turn.
    if let Some(moved) = moved_scene {
        let has_spin = scene.joints.iter().any(|rj| rj.joint.kind == JointKind::Spin);
        let mut worst_clusters: Option<(Vec<ClusterInfo>, Option<f64>)> = None;

        if has_spin {
            for &angle in &[90.0_f64, 180.0, 270.0, 45.0] {
                let sample_scene = if (angle - 90.0).abs() < 1e-9 {
                    None
                } else {
                    Some(asset.build_moved_scene_mesh_at_spin(angle))
                };
                let target_scene = sample_scene.as_ref().unwrap_or(moved);
                let clusters = find_contact_clusters(target_scene);
                if clusters.len() > rest_clusters.len() {
                    let is_worse = worst_clusters
                        .as_ref()
                        .is_none_or(|(prev, _)| clusters.len() > prev.len());
                    if is_worse {
                        worst_clusters = Some((clusters, Some(angle)));
                    }
                }
            }
        } else {
            let moved_clusters = find_contact_clusters(moved);
            if moved_clusters.len() > rest_clusters.len() {
                worst_clusters = Some((moved_clusters, None));
            }
        }

        if let Some((moved_clusters, spin_angle)) = worst_clusters {
            let summary: Vec<String> = moved_clusters
                .iter()
                .map(|c| {
                    format!(
                        "[{}] (nearest cluster {} m away)",
                        c.parts.join(", "),
                        c.nearest_cluster_distance_m
                    )
                })
                .collect();
            let pose_desc = match spin_angle {
                Some(a) => format!("With spin joints at {a} deg"),
                None => "With joints at max".to_string(),
            };
            let mut issue = ReportIssue::new(
                "floating_when_moved",
                format!(
                    "{pose_desc}, parts separate into {} clusters (up from {} at rest): {}.",
                    moved_clusters.len(),
                    rest_clusters.len(),
                    summary.join("; ")
                ),
            );
            issue.clusters = Some(moved_clusters);
            warnings.push(issue);
        }
    }

    // Hinge pivot off-part check (> 1 cm outside shape bounds).
    for rj in &scene.joints {
        if rj.joint.kind == JointKind::Hinge {
            let dist = rj.shape_bounds.distance_to_point(rj.joint.pivot);
            if dist > HINGE_OFF_PART_TOLERANCE_M + 1e-9 {
                let d_r = round4(dist);
                let mut issue = ReportIssue::new(
                    "hinge_off_part",
                    format!(
                        "Hinge on '{}' has pivot {:?} which is {} m outside the shape's bounds (limit 0.01 m).",
                        rj.node,
                        rj.joint.pivot.rounded4(),
                        d_r
                    ),
                );
                issue.node = Some(rj.node.clone());
                issue.distance_m = Some(d_r);
                warnings.push(issue);
            }
        }
    }

    // Socket outside asset bounds check (> 1 cm outside asset geometry bounds).
    for sock in &scene.sockets {
        let dist = scene.bounds.distance_to_point(sock.position);
        if dist > SOCKET_OUTSIDE_TOLERANCE_M + 1e-9 {
            let d_r = round4(dist);
            let mut issue = ReportIssue::new(
                "socket_outside",
                format!(
                    "Socket '{}' at {:?} is {} m outside the asset's bounds (limit 0.01 m).",
                    sock.name,
                    sock.position.rounded4(),
                    d_r
                ),
            );
            issue.socket = Some(sock.name.clone());
            issue.distance_m = Some(d_r);
            warnings.push(issue);
        }
    }

    // Off-palette check when asset specifies a palette.
    // Checks palette_colors (includes gradient end colours and cover colour, not blends)
    // as well as deferred per-texel soft covers and ground stains.
    if let Some(ref pal) = asset.palette {
        let mut off_entries = Vec::new();
        for mesh in &scene.meshes {
            let mut seen_hexes: Vec<String> = Vec::new();
            let mut check_col = |c: &crate::math::Color| {
                if !pal.contains_color(c) && !seen_hexes.iter().any(|h| h == &c.hex) {
                    seen_hexes.push(c.hex.clone());
                    off_entries.push(OffPaletteEntry {
                        part: mesh.name.clone(),
                        color: ColorReport::from_color(c),
                    });
                }
            };
            for c in &mesh.palette_colors {
                check_col(c);
            }
            for op in &mesh.soft_covers {
                check_col(&op.color);
            }
            for st in &mesh.stains {
                check_col(&st.color);
            }
        }
        if !off_entries.is_empty() {
            let summary: Vec<String> = off_entries
                .iter()
                .map(|e| match &e.color.name {
                    Some(n) => format!("{} ({}: {})", e.part, n, e.color.hex),
                    None => format!("{} ({})", e.part, e.color.hex),
                })
                .collect();
            let mut issue = ReportIssue::new(
                "off_palette",
                format!(
                    "Found {} off-palette colour(s): {}.",
                    off_entries.len(),
                    summary.join(", ")
                ),
            );
            issue.off_palette = Some(off_entries);
            warnings.push(issue);
        }
    }

    // Tiling seam check when asset declares `tile`.
    if let Some(tile_len) = asset.tile {
        warnings.extend(check_tile_seam(scene, tile_len, &asset.overhang));
    }
    // Slice 26: terrain tiles check their own edges on both axes.
    warnings.extend(crate::terrain::check_terrain_tiles(scene));

    // Faceted curve check: smooth-shaded curved surface with turn > 30 deg/segment and radius > 5% of asset height.
    let (_, asset_height, _) = scene.bounds.size();
    let min_radius_threshold = 0.05 * asset_height;
    for mesh in &scene.meshes {
        if !mesh.is_smooth {
            continue;
        }
        // Organic SDF blobs (with optional sharp CSG seams or bumps) are not coarse faceted curves.
        if matches!(
            mesh.part_kind,
            crate::scene::PartKind::Blob | crate::scene::PartKind::Cage | crate::scene::PartKind::Terrain { .. }
        ) {
            continue;
        }
        // Slice 24: fur, hair and feather cards (and their tufts) are strips, not round outlines.
        if crate::cards::is_card_mesh(mesh) || crate::cards::is_tuft_mesh(mesh) {
            continue;
        }
        // Soft cloth folds and stuffed gathers naturally crease sharper than 30 deg without being faceted curves.
        if mesh.soft_meta.as_ref().is_some_and(|sm| {
            matches!(
                sm.kind,
                crate::settle::SoftKind::Cloth | crate::settle::SoftKind::Stuffed
            )
        }) {
            continue;
        }
        if faceted_toon::smoothed_by_toon(asset, scene, mesh) {
            continue;
        }
        let mut flagged: Option<(f64, f64)> = None;
        for info in &mesh.curved_info {
            if info.turn_deg > 30.0 + 1e-9 && info.radius > min_radius_threshold + 1e-9 {
                flagged = Some((info.turn_deg, info.radius));
                break;
            }
        }
        // The smoothed edges of a box or an extrusion are its bevel's (weighted normals since
        // slice 21), not a coarse round outline, and their radius is the bevel's, not half the
        // part. Round extrusions record their outline in `curved_info` and are checked above.
        if flagged.is_none()
            && !matches!(mesh.part_kind, crate::scene::PartKind::Box | crate::scene::PartKind::Extrude)
            && mesh.curved_info.is_empty()
            && mesh.bake_source.is_none()
            && mesh.cover_shell_meta.is_none()
            && mesh.crease_deg > 30.0
        {
            let max_turn = max_smoothed_edge_turn_deg(&mesh.triangles, mesh.crease_deg);
            let (mw, mh, md) = mesh.bounds.size();
            let approx_r = 0.5 * mw.max(mh).max(md);
            if max_turn > 30.0 + 1e-9 && approx_r > min_radius_threshold + 1e-9 {
                flagged = Some((max_turn, approx_r));
            }
        }
        if let Some((turn_deg, radius)) = flagged {
            let mut issue = ReportIssue::new(
                "faceted_curve",
                format!(
                    "Smooth-shaded curved part '{}' turns {:.1} deg per segment (limit 30 deg) with radius {:.4} m (> 5% of asset height {:.4} m); omit sides or increase sides/detail so its outline does not look polygonal. The sides asked for are kept: smoothing hides the corners in the shading but not in the outline. For corners on purpose, shade it flat or add mw.allow(\"faceted_curve\", part, reason=...).",
                    mesh.name, turn_deg, radius, asset_height
                ),
            );
            issue.part = Some(mesh.name.clone());
            warnings.push(issue);
        }
    }
    // Slice 23c: copies of one scattered item share one finding.
    crate::copy_warnings::fold(scene, &mut warnings, &["faceted_curve"]);

    // Sweep pinch check: tube or sweep bending tighter than its own radius so sections cross.
    for mesh in &scene.meshes {
        for &pt in &mesh.pinch_points {
            let pt_r = pt.rounded4();
            let mut issue = ReportIssue::new(
                "sweep_pinch",
                format!(
                    "Part '{}' bends tighter than its own section radius at {:?} m so its sections cross.",
                    mesh.name, pt_r
                ),
            );
            issue.part = Some(mesh.name.clone());
            issue.point_m = Some(pt_r);
            warnings.push(issue);
        }
    }

    // Metal tint check:
    // - Dark tints within the blacking range promote automatically to a `blacking` coating over
    //   the bright metallic base, recorded as an info note (not a warning).
    // - Near-black tints or dark tints paired with a conflicting film coating warn with `metal_tint`
    //   and name the fix (`coating="blacking"`, `"paint"`, or `"soot"`).
    for mesh in &scene.meshes {
        for mat in &mesh.materials {
            if mat.should_warn_metal_tint() {
                let lin = mat.effective_base_linear();
                let luma = linear_luma(lin) as f64;
                let hex = mat
                    .tint
                    .as_ref()
                    .map(|c| c.hex.as_str())
                    .unwrap_or(mat.base.default_hex());
                let mut issue = ReportIssue::new(
                    "metal_tint",
                    format!(
                        "Part '{}' uses metallic base '{}' tinted to {} (linear luminance {:.3} < {:.2}), which reads like a dielectric/plastic surface. Keep the metal base untinted and use coating=\"blacking\" (or \"paint\", \"soot\") with coating_tint instead.",
                        mesh.name,
                        mat.base_name(),
                        hex,
                        luma,
                        METAL_TINT_MIN_LUMA
                    ),
                );
                issue.part = Some(mesh.name.clone());
                warnings.push(issue);
                break;
            } else if let Some(dark_col) = mat.auto_blacking_color() {
                let mut note = ReportIssue::new(
                    "metal_tint_blacking",
                    format!(
                        "Part '{}' has dark tint {} on metallic base '{}'; applied it as a 'blacking' coating colour over bare '{}' so the metal stays metallic underneath.",
                        mesh.name,
                        dark_col.hex,
                        mat.base_name(),
                        mat.base_name()
                    ),
                );
                note.part = Some(mesh.name.clone());
                notes.push(note);
                break;
            }
        }
    }

    let (w, h, d) = scene.bounds.size();
    let parts = scene
        .meshes
        .iter()
        .map(|m| {
            let primary = ColorReport::from_color(&m.colors[0]);
            let all_colors = if m.colors.len() > 1 {
                Some(m.colors.iter().map(ColorReport::from_color).collect())
            } else {
                None
            };
            PartReport {
                name: m.name.clone(),
                path: m.path.clone(),
                triangles: m.triangles.len(),
                color: primary,
                colors: all_colors,
                visible: None,
                bounds_m: BoundsReport::from_aabb(m.bounds),
                uv_charts: None,
                uv_stretch: None,
                px_per_m: None,
            }
        })
        .collect();

    let joints = scene
        .joints
        .iter()
        .map(|rj| {
            let (min_opt, max_opt) = match rj.joint.kind {
                JointKind::Spin => (None, None),
                JointKind::Hinge | JointKind::Slider => {
                    (Some(round4(rj.joint.min)), Some(round4(rj.joint.max)))
                }
            };
            JointReport {
                node: rj.node.clone(),
                kind: rj.joint.kind.as_str().to_string(),
                pivot_m: rj.joint.pivot.rounded4(),
                axis: direction_value(rj.joint.axis),
                min: min_opt,
                max: max_opt,
                unit: rj.joint.kind.unit_str().to_string(),
            }
        })
        .collect();

    let sockets = scene
        .sockets
        .iter()
        .map(|s| SocketReport {
            name: s.name.clone(),
            path: s.path.clone(),
            position_m: s.position.rounded4(),
            facing: direction_value(s.facing),
        })
        .collect();

    // Clip checks (clip_loop, clip_below_ground, clip_foot_slide, floating_when_moved on clips).
    let (clips, clip_errors, mut clip_warnings) = run_clip_checks(scene, rest_clusters.len());
    // Slice 61: skin-tied garments (`follow_skin=True`) that maintain a few mm of skin clearance
    // during animation count as attached to the body rather than floating when moved.
    clip_warnings.retain(|w| {
        if w.code == "floating_when_moved" {
            if let Some(ref cls) = w.clusters {
                let joined = crate::person::join_clusters_by_follow_skin(asset, scene, cls.clone());
                let joined = crate::apparel_fit::join_clusters_by_apparel_layers(asset, scene, joined);
                if joined.len() <= held_clusters.len() {
                    return false;
                }
            }
        }
        true
    });
    errors.extend(clip_errors);
    warnings.extend(clip_warnings);
    // Slice 33: motion and skinning checks on every skeleton.
    crate::motion_checks::run_motion_checks(scene, &mut warnings);
    crate::motion_checks::run_skin_checks(scene, &mut warnings);

    let mut person = crate::person::person_report_for_asset(asset);
    if let Some(meta) = &mut person {
        crate::person::hands::check(scene, meta, &mut warnings);
        crate::person::kneel::check(scene, meta);
    }
    let rig = build_rig_report(scene);

    let shell_reports: Vec<CoverShellReport> = scene
        .meshes
        .iter()
        .filter_map(|m| {
            m.cover_shell_meta.as_ref().map(|meta| CoverShellReport {
                part: m.name.clone(),
                source_part: meta.source_part.clone(),
                covered_faces: meta.covered_faces,
                triangles: m.triangles.len(),
            })
        })
        .collect();
    let cover_shells = if shell_reports.is_empty() {
        None
    } else {
        Some(shell_reports)
    };

    let mut out = CheckOutput {
        ok: errors.is_empty(),
        clean: errors.is_empty() && warnings.is_empty(),
        asset: asset.name.clone(),
        triangles,
        budget: asset.budget,
        budget_triangles: if repeated > 0 { Some(budget_triangles) } else { None },
        size_m: SizeReport {
            width: round4(w),
            height: round4(h),
            depth: round4(d),
        },
        bounds_m: BoundsReport::from_aabb(scene.bounds),
        parts,
        joints,
        sockets,
        textures: Vec::new(),
        texture_bytes: 0,
        style: None,
        materials: None,
        masks: None,
        atlas: None,
        tiled: None,
        toon: None,
        outline_triangles: None,
        look: None,
        look_measured: None,
        omitted_parts: Vec::new(),
        tile: asset.tile.map(round4),
        clips,
        rig,
        cover_shells,
        far: None,
        images: Vec::new(),
        collision: None,
        lod: None,
        morphs: None,
        lightmap_uv: None,
        instancing: None,
        scatter: None,
        expectations: Vec::new(),
        allowances: Vec::new(),
        errors,
        warnings,
        notes,
        cards: crate::cards::card_reports_for_scene(asset, scene),
        shape: None,
        look_set_aside: None,
        holes: crate::cuts::hole_reports(asset),
        person: person.map(|base| PersonCheckReport {
            base,
            fit: Vec::new(),
        }),
        apparel: None,
        ground_mm_left_right: std::collections::BTreeMap::new(),
        apparel_fit_ms: None,
    };
    if let Some(ref pr) = out.person {
        if !pr.beyond_human.is_empty() {
            let items: Vec<String> = pr
                .beyond_human
                .iter()
                .map(|b| format!("{}={} (human range {})", b.dial, b.value, b.range))
                .collect();
            let mut issue = ReportIssue::new(
                "beyond_human",
                format!("Person dials pulled past the human range: {}.", items.join(", ")),
            );
            issue.issue_class = Some("advice".to_string());
            out.warnings.push(issue);
        }
        for msg in &pr.advice {
            let mut issue = ReportIssue::new("adult_only_dial", msg.clone());
            issue.issue_class = Some("advice".to_string());
            out.warnings.push(issue);
        }
    }
    crate::cloth::apply_cloth_checks(&mut out, scene);
    crate::settle::apply_rope_and_settle_checks(&mut out, scene);
    crate::scatter_checks::apply_scatter_checks(&mut out, asset, scene);
    crate::cards_regions::apply_card_checks(&mut out, asset);
    crate::apparel_fit::apply_apparel_fit_checks(&mut out, asset, scene);
    crate::expect::apply_slice9b_checks_and_expectations(&mut out, asset, scene);
    crate::expect::finalize_check_output(&mut out, asset);
    out
}

/// Record PBR atlas metrics and run `uv_stretch`, `texel_density`, and `texture_budget` checks.
pub fn apply_pbr_checks(
    check: &mut CheckOutput,
    asset: &Asset,
    pbr: &PbrTextureSet,
    requested_atlas_size: u32,
) {
    let report = pbr.report();
    check.texture_bytes = report.total_bytes;
    check.atlas = Some(report);

    // 1. texture_budget: requested quality's atlas size exceeds `mw.asset(..., textures=N)` cap.
    if let Some(cap) = asset.texture_budget {
        if requested_atlas_size > cap {
            let mut issue = ReportIssue::new(
                "texture_budget",
                format!(
                    "Requested atlas size {} px exceeds asset '{}' texture budget of {} px.",
                    requested_atlas_size, asset.name, cap
                ),
            );
            issue.budget = Some(cap as usize);
            check.warnings.push(issue);
        }
    }

    // 2. uv_stretch & per-part chart/stretch reporting.
    for pm in &pbr.layout.part_metrics {
        if let Some(pr) = check.parts.get_mut(pm.mesh_idx) {
            pr.uv_charts = Some(pm.charts);
            pr.uv_stretch = Some(round4(pm.max_stretch));
        }
        // Slice 9c: warn on the stretch the eye sees (a fair share of the surface, or a broken chart).
        let vs = crate::uv_visible::VisibleStretch {
            max: pm.max_stretch,
            share_over: pbr.layout.visible_stretch.get(pm.mesh_idx).map_or(1.0, |v| v.share_over),
        };
        if vs.warns() {
            let stretch_r = round4(pm.max_stretch);
            let mut issue = ReportIssue::new(
                "uv_stretch",
                crate::uv_visible::uv_stretch_message(&pm.part_name, &vs, "surface detail"),
            );
            issue.part = Some(pm.part_name.clone());
            issue.stretch = Some(stretch_r);
            check.warnings.push(issue);
        }
    }

    // 4. bake_miss: warn when `bake_from(high)` ray casts missed the high-detail mesh.
    for (part_name, missed, total) in &pbr.bake_misses {
        if *missed > 0 {
            let pct = if *total > 0 {
                (*missed as f64) * 100.0 / (*total as f64)
            } else {
                100.0
            };
            let mut issue = ReportIssue::new(
                "bake_miss",
                format!(
                    "Part '{}' had {} missed high-to-low bake texel(s) out of {} ({:.1}%); check that the high shape covers the low shape closely.",
                    part_name, missed, total, pct
                ),
            );
            issue.part = Some(part_name.clone());
            check.warnings.push(issue);
        }
    }

    // 3. texel_density: any part with effective density < 0.5x asset median will look blurry.
    let mut densities: Vec<f64> = pbr
        .layout
        .part_metrics
        .iter()
        .filter(|pm| pm.world_area_m2 > 1e-5 && pm.texel_density_ppm.is_finite() && pm.texel_density_ppm > 0.0)
        .map(|pm| pm.texel_density_ppm)
        .collect();
    if !densities.is_empty() {
        densities.sort_by(|a, b| a.total_cmp(b));
        let median = if densities.len() % 2 == 1 {
            densities[densities.len() / 2]
        } else {
            0.5 * (densities[densities.len() / 2 - 1] + densities[densities.len() / 2])
        };
        for pm in &pbr.layout.part_metrics {
            if pm.world_area_m2 > 1e-5 && pm.texel_density_ppm < median * 0.5 {
                let ppm_r = round4(pm.texel_density_ppm);
                let mut issue = ReportIssue::new(
                    "texel_density",
                    format!(
                        "Part '{}' has texel density {:.1} px/m, below half the asset median ({:.1} px/m); it may look blurry.",
                        pm.part_name, pm.texel_density_ppm, median
                    ),
                );
                issue.part = Some(pm.part_name.clone());
                issue.texel_density_ppm = Some(ppm_r);
                check.warnings.push(issue);
            }
        }
    }
}

/// Record far-form triangle count, budget check, `far_outline`, and `far_colour` checks.
pub fn apply_far_checks(
    check: &mut CheckOutput,
    far_asset: &Asset,
    far_scene: &SceneMesh,
    metrics: FarMetrics,
) {
    let far_tris = far_scene.total_triangles();
    if let Some(budget) = far_asset.budget {
        if far_tris > budget {
            let excess = far_tris - budget;
            let mut issue = ReportIssue::new(
                "over_budget",
                format!(
                    "Far asset '{}' has {} triangles, exceeding budget of {} by {} triangles.",
                    far_asset.name, far_tris, budget, excess
                ),
            );
            issue.triangles = Some(far_tris);
            issue.budget = Some(budget);
            issue.excess = Some(excess);
            check.errors.push(issue);
            check.ok = false;
        }
    }

    let front_iou = round4(metrics.front_iou);
    let left_iou = round4(metrics.left_iou);
    let min_iou = round4(metrics.front_iou.min(metrics.left_iou));
    if metrics.front_iou < FAR_OUTLINE_IOU_MIN || metrics.left_iou < FAR_OUTLINE_IOU_MIN {
        let mut issue = ReportIssue::new(
            "far_outline",
            format!(
                "Far silhouette overlap is below {:.2} (front IoU = {:.3}, left IoU = {:.3}). Match the far form's outer shape closer to the near form.",
                FAR_OUTLINE_IOU_MIN, metrics.front_iou, metrics.left_iou
            ),
        );
        issue.outline_iou_front = Some(front_iou);
        issue.outline_iou_left = Some(left_iou);
        check.warnings.push(issue);
    }

    let front_cd = round4(metrics.front_colour_diff);
    let left_cd = round4(metrics.left_colour_diff);
    let max_cd = round4(metrics.front_colour_diff.max(metrics.left_colour_diff));
    if metrics.front_colour_diff >= FAR_COLOUR_DIFF_MAX
        || metrics.left_colour_diff >= FAR_COLOUR_DIFF_MAX
    {
        let mut issue = ReportIssue::new(
            "far_colour",
            format!(
                "Far average silhouette colour differs from near (front RMS diff = {:.3}, left RMS diff = {:.3}; limit {:.2} in sRGB [0..1]). Match the far form's colours to the near form.",
                metrics.front_colour_diff, metrics.left_colour_diff, FAR_COLOUR_DIFF_MAX
            ),
        );
        issue.colour_diff_front = Some(front_cd);
        issue.colour_diff_left = Some(left_cd);
        check.warnings.push(issue);
    }

    check.far = Some(FarReport {
        asset: far_asset.name.clone(),
        triangles: far_tris,
        budget: far_asset.budget,
        outline_iou_front: front_iou,
        outline_iou_left: left_iou,
        outline_iou: min_iou,
        colour_diff_front: front_cd,
        colour_diff_left: left_cd,
        colour_diff: max_cd,
    });
}

/// Apply per-part visibility from the 5-view renderer ID pass and emit `hidden_parts` warning
/// if any part had zero visible pixels across all five geometry views.
pub fn apply_visibility(check: &mut CheckOutput, visible_flags: &[bool]) {
    apply_visibility_impl(check, None, visible_flags);
}

/// Apply per-part visibility from the 5-view renderer ID pass, suppressing `hidden_parts`
/// for parts explicitly covered by a cloth via `drape_over`.
pub fn apply_visibility_for_scene(
    check: &mut CheckOutput,
    scene: &SceneMesh,
    visible_flags: &[bool],
) {
    apply_visibility_impl(check, Some(scene), visible_flags);
}

fn apply_visibility_impl(
    check: &mut CheckOutput,
    scene: Option<&SceneMesh>,
    visible_flags: &[bool],
) {
    let mut expanded = visible_flags.to_vec();
    if let Some(sc) = scene {
        if expanded.iter().any(|&v| !v) {
            crate::render::expand_visibility_extra_views(sc, &mut expanded);
        }
    }
    let visible_flags = &expanded;

    let mut covered_by_cloth: std::collections::HashSet<String> = std::collections::HashSet::new();
    if let Some(sc) = scene {
        for pm in &sc.meshes {
            if let Some(ref meta) = pm.soft_meta {
                if meta.kind == crate::settle::SoftKind::Cloth {
                    for name in &meta.collider_names {
                        covered_by_cloth.insert(name.clone());
                    }
                }
            }
        }
    }

    // Slice 24b: a part whose cards are seen counts as seen.
    let seen_by_cards = match scene {
        Some(sc) if visible_flags.iter().any(|&v| !v) => crate::cards_regions::parts_seen_through_cards(sc, visible_flags),
        _ => Default::default(),
    };
    let mut hidden_names = Vec::new();
    let mut hidden_flags = vec![false; check.parts.len()];
    for (pi, (part, &vis)) in check.parts.iter_mut().zip(visible_flags.iter()).enumerate() {
        part.visible = Some(vis);
        if !vis {
            let covered = seen_by_cards.contains(&part.name)
                || covered_by_cloth.contains(&part.name)
                || part.path.split('/').any(|seg| covered_by_cloth.contains(seg));
            if !covered {
                hidden_names.push(part.name.clone());
                hidden_flags[pi] = true;
            }
        }
    }
    // Slice 23b: a scattered copy is seen when any of its parts is seen; a copy hidden as a whole
    // is named with its scatter.
    if let Some(sc) = scene {
        if !hidden_names.is_empty() && sc.meshes.len() == check.parts.len() && crate::scatter::any_scatter() {
            let (loose, whole) = crate::copy_groups::fold_hidden_copies(sc, &hidden_flags);
            let folded = loose.len() + whole.iter().map(|w| w.2.len()).sum::<usize>();
            if folded != hidden_names.len() || !whole.is_empty() {
                if loose.is_empty() && whole.is_empty() {
                    return;
                }
                let mut parts: Vec<String> = loose.iter().map(|&i| check.parts[i].name.clone()).collect();
                let mut text = Vec::new();
                if !loose.is_empty() {
                    text.push(format!(
                        "Part(s) not visible in any of the five geometry views: {}. Check whether they sit inside another part.",
                        parts.join(", ")
                    ));
                }
                // One sentence per scatter, naming its hidden copies.
                let mut order: Vec<&str> = Vec::new();
                for (scatter, _, _) in &whole {
                    if !order.contains(&scatter.as_str()) {
                        order.push(scatter.as_str());
                    }
                }
                for scatter in order {
                    let copies: Vec<&(String, String, Vec<usize>)> = whole.iter().filter(|w| w.0 == scatter).collect();
                    let names: Vec<String> = copies.iter().map(|w| format!("'{}'", w.1)).collect();
                    for w in &copies {
                        parts.extend(w.2.iter().map(|&i| check.parts[i].name.clone()));
                    }
                    let what = if copies.len() == 1 {
                        format!("copy {} is", names[0])
                    } else {
                        format!("{} copies are", copies.len())
                    };
                    let list = if copies.len() == 1 { String::new() } else { format!(" ({})", crate::copy_groups::short_list(&names)) };
                    text.push(format!(
                        "Scatter '{scatter}': {what} hidden in every view{list}, sunk into the surface or covered by another part; lower sink=, or keep copies out of covered places with avoid=, facing= or height=."
                    ));
                }
                let mut issue = ReportIssue::new("hidden_parts", text.join(" "));
                issue.parts = Some(parts);
                if let Some((scatter, _, _)) = whole.first() {
                    if loose.is_empty() {
                        issue.node = Some(scatter.clone());
                    }
                }
                check.warnings.push(issue);
                return;
            }
        }
    }
    if !hidden_names.is_empty() {
        let mut issue = ReportIssue::new(
            "hidden_parts",
            format!(
                "Part(s) not visible in any of the five geometry views: {}. Check whether they sit inside another part.",
                hidden_names.join(", ")
            ),
        );
        issue.parts = Some(hidden_names);
        check.warnings.push(issue);
    }
}

/// Emit `glow_unlit` warning for any glowing part that is hidden from every rendered view.
pub fn apply_glow_unlit_check(
    check: &mut CheckOutput,
    scene: &SceneMesh,
    visible_flags: &[bool],
) {
    // Slice 35: a room is also judged from views inside it.
    let inside = crate::focus_view::inside_visibility_for_glow(scene, visible_flags, part_has_glow);
    let visible_flags = inside.as_deref().unwrap_or(visible_flags);
    for (pm, &vis) in scene.meshes.iter().zip(visible_flags.iter()) {
        if !vis && part_has_glow(pm) {
            let mut issue = ReportIssue::new(
                "glow_unlit",
                format!(
                    "Glowing part '{}' is not visible from any view; move it out or expose it so its glow is seen.",
                    pm.name
                ),
            );
            issue.part = Some(pm.name.clone());
            check.warnings.push(issue);
        }
    }
}

/// Record outline triangle count separately and warn if outline triangles exceed `outline_budget`
/// (which defaults to `asset.budget`). Never fails `over_budget` — only the asset's own mesh
/// counts against `budget`.
pub fn apply_outline_budget_check(
    check: &mut CheckOutput,
    asset: &Asset,
    outline_tris: usize,
) {
    if outline_tris == 0 {
        return;
    }
    check.outline_triangles = Some(outline_tris);
    check.triangles += outline_tris;
    if let Some(out_budget) = asset.outline_budget.or(asset.budget) {
        if outline_tris > out_budget {
            let excess = outline_tris - out_budget;
            let mut issue = ReportIssue::new(
                "outline_budget",
                format!(
                    "Asset '{}' has {} outline triangles, exceeding outline_budget of {} by {} triangles.",
                    asset.name, outline_tris, out_budget, excess
                ),
            );
            issue.triangles = Some(outline_tris);
            issue.budget = Some(out_budget);
            issue.excess = Some(excess);
            check.warnings.push(issue);
        }
    }
}

/// Record toon metadata, omitted fine-detail parts, and report outline triangles apart from `budget`.
pub fn apply_toon_metadata_and_budget(
    check: &mut CheckOutput,
    asset: &Asset,
    config: &ToonConfig,
    outlines: &[OutlineMesh],
    omitted_parts: Vec<OmittedPartReport>,
) {
    let outline_tris = total_outline_triangles(outlines);
    check.style = Some("toon".to_string());
    check.toon = Some(ToonReport::from_config(config, outline_tris));
    check.omitted_parts = omitted_parts;
    apply_outline_budget_check(check, asset, outline_tris);
}

/// Apply toon-specific rendered diagnostics (`outline_gap` and `toon_banding`).
pub fn apply_toon_view_checks(
    check: &mut CheckOutput,
    scene: &SceneMesh,
    diag: &ToonViewDiagnostics,
) {
    // Slice 23b: scattered copies are judged for banding together (toon_copies.rs).
    let copies = crate::copy_groups::copies_in_scene(scene);
    let is_copy = |mi: usize| matches!(copies.get(mi), Some(Some(_)));
    for (mi, pm) in scene.meshes.iter().enumerate() {
        // Slice 24b: a tuft mesh is hundreds of small strips drawn as one part (flat feathers,
        // clumps of fur): its pixel counts do not describe one surface's bands or outline.
        if crate::cards::is_tuft_mesh(pm) {
            continue;
        }
        // 1. outline_gap: outlined part has visible silhouette pixels directly touching background
        let sil_px = diag.outline_silhouette_pixels.get(mi).copied().unwrap_or(0);
        let gap_px = diag.outline_gap_pixels.get(mi).copied().unwrap_or(0);
        if sil_px > 0 && (gap_px >= 4 || (gap_px as f64 / sil_px as f64) > 0.03) {
            let asset_m = check.toon.as_ref().map(|t| t.outline_m).unwrap_or(0.0);
            // Slice 39c: quote the width this part is drawn with: its own `part.outline(w)`
            // overrides the asset's (an alpha tester's `.outline(0.02)` was quoted as the 0.045 m default).
            let own = matches!(pm.outline, crate::outline::OutlineOverride::Width(_));
            let now_m = if own { pm.outline.resolve(asset_m).unwrap_or(asset_m) } else { asset_m };
            let least = toon_gap::least_outline_width(scene, now_m);
            let how = if own {
                "this part's own part.outline(width), which overrides mw.toon(outline=...)"
            } else {
                "mw.toon(outline=...) or part.outline(width)"
            };
            let mut issue = ReportIssue::new(
                "outline_gap",
                format!(
                    "Part '{}' outline hull left a visible gap ({} of {} silhouette pixels exposed to background). Increase outline width to at least {:.3} m (now {:.3} m; {}) or check corner geometry.",
                    pm.name, gap_px, sil_px, least, now_m, how
                ),
            );
            issue.part = Some(pm.name.clone());
            check.warnings.push(issue);
        }

        // 2. toon_banding: non-glowing visible part lands in only one cel band across every view
        if !diag.visible.get(mi).copied().unwrap_or(false) || part_has_glow(pm) || is_copy(mi) {
            continue;
        }
        let counts = diag.band_pixels.get(mi).copied().unwrap_or([0; 3]);
        let total_px: usize = counts.iter().sum();
        if total_px == 0 {
            continue;
        }
        let min_band_px = (total_px / 200).max(2);
        let active_bands = counts.iter().filter(|&&c| c >= min_band_px).count();
        // Slice 39b: a thin part (a post, a branch, a rail) cannot span several bands, and bevels
        // or curvature at its size do not show; only broad parts are judged.
        if active_bands <= 1 && is_thin_on_sheet(pm, scene.bounds) {
            continue;
        }
        if active_bands <= 1 {
            let mut issue = ReportIssue::new(
                "toon_banding",
                format!(
                    "Part '{}' landed in only one cel-shading band across all views and reads flat. Add curvature, bevels, or 3D relief so it spans multiple bands.",
                    pm.name
                ),
            );
            issue.part = Some(pm.name.clone());
            check.warnings.push(issue);
        }
    }
    if !copies.is_empty() {
        let glow: Vec<bool> = scene.meshes.iter().map(part_has_glow).collect();
        check.warnings.extend(crate::toon_copies::copy_banding(scene, diag, &copies, &glow));
        // Slice 23c: outline gaps on copies of one item, one line per scatter and item part.
        crate::copy_warnings::fold(scene, &mut check.warnings, &["outline_gap"]);
    }
}

/// Slice 39b: a part's width across its longest direction, under a tenth of the asset's largest
/// size. The sheet frames the whole asset, so a tenth is about 40 pixels of a 512-pixel tile: each
/// face of such a part is a strip a few dozen pixels wide, too narrow for a bevel or a curve to
/// carry it across two band edges. Measured over 128 directions, so a diagonal branch is as thin
/// as an upright post.
pub(crate) fn is_thin_on_sheet(pm: &PartMesh, asset_bounds: Aabb) -> bool {
    let (ax, ay, az) = asset_bounds.size();
    let asset_max = ax.max(ay).max(az);
    if !(asset_max > 0.0) || pm.triangles.is_empty() {
        return false;
    }
    cross_section_m(pm) < 0.1 * asset_max
}

/// A part's width across its length (metres): the largest extent in the plane square to its long
/// axis. The long axis is the main axis of its surface (area-weighted covariance) or a world
/// axis, whichever leaves the part thinnest (an upright post, a diagonal branch, a plank's width).
pub(crate) fn cross_section_m(pm: &PartMesh) -> f64 {
    // Area-weighted covariance of the surface (triangle corners).
    let mut wsum = 0.0;
    let mut c = Vec3::ZERO;
    for t in &pm.triangles {
        let a = 0.5 * t.v[1].sub(t.v[0]).cross(t.v[2].sub(t.v[0])).length();
        for v in &t.v {
            c = c.add(v.scale(a / 3.0));
        }
        wsum += a;
    }
    let mut axes = vec![Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0)];
    if wsum > 0.0 {
        c = c.scale(1.0 / wsum);
        let mut m = [[0.0_f64; 3]; 3];
        for t in &pm.triangles {
            let a = 0.5 * t.v[1].sub(t.v[0]).cross(t.v[2].sub(t.v[0])).length();
            for v in &t.v {
                let d = v.sub(c);
                let d = [d.x, d.y, d.z];
                for i in 0..3 {
                    for j in 0..3 {
                        m[i][j] += a / 3.0 * d[i] * d[j];
                    }
                }
            }
        }
        if let Some(major) = major_axis(m) {
            axes.push(major);
        }
    }
    let mut best = f64::INFINITY;
    for l in axes {
        let seed = if l.x.abs() < 0.9 { Vec3::new(1.0, 0.0, 0.0) } else { Vec3::new(0.0, 1.0, 0.0) };
        let u = seed.sub(l.scale(seed.dot(l))).normalize();
        let w = l.cross(u).normalize();
        const M: usize = 36;
        let mut across = 0.0_f64;
        for k in 0..M {
            let a = std::f64::consts::PI * k as f64 / M as f64;
            let d = u.scale(a.cos()).add(w.scale(a.sin()));
            let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
            for t in &pm.triangles {
                for v in &t.v {
                    let p = v.dot(d);
                    lo = lo.min(p);
                    hi = hi.max(p);
                }
            }
            across = across.max(hi - lo);
        }
        best = best.min(across);
    }
    best
}

/// The eigenvector of the largest eigenvalue of a symmetric 3×3 matrix (Jacobi rotations).
fn major_axis(mut a: [[f64; 3]; 3]) -> Option<Vec3> {
    let mut v = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..50 {
        let (mut p, mut q, mut off) = (0, 1, a[0][1].abs());
        for (i, j) in [(0, 2), (1, 2)] {
            if a[i][j].abs() > off {
                p = i;
                q = j;
                off = a[i][j].abs();
            }
        }
        let scale = a[0][0].abs() + a[1][1].abs() + a[2][2].abs();
        if off <= 1e-15 * scale.max(1e-300) {
            break;
        }
        let theta = 0.5 * (2.0 * a[p][q]).atan2(a[q][q] - a[p][p]);
        let (s, cs) = theta.sin_cos();
        for k in 0..3 {
            let (akp, akq) = (a[k][p], a[k][q]);
            a[k][p] = cs * akp - s * akq;
            a[k][q] = s * akp + cs * akq;
        }
        for k in 0..3 {
            let (apk, aqk) = (a[p][k], a[q][k]);
            a[p][k] = cs * apk - s * aqk;
            a[q][k] = s * apk + cs * aqk;
        }
        for k in 0..3 {
            let (vkp, vkq) = (v[k][p], v[k][q]);
            v[k][p] = cs * vkp - s * vkq;
            v[k][q] = s * vkp + cs * vkq;
        }
    }
    let i = (0..3).max_by(|&x, &y| a[x][x].partial_cmp(&a[y][y]).unwrap_or(std::cmp::Ordering::Equal))?;
    let e = Vec3::new(v[0][i], v[1][i], v[2][i]);
    (e.length() > 0.0 && e.length().is_finite()).then(|| e.normalize())
}

trait TriVerts {
    fn verts(&self) -> [Vec3; 3];
}

impl TriVerts for Triangle {
    #[inline]
    fn verts(&self) -> [Vec3; 3] {
        self.v
    }
}

impl TriVerts for [Vec3; 3] {
    #[inline]
    fn verts(&self) -> [Vec3; 3] {
        *self
    }
}

fn tri_aabbs_slice<T: TriVerts>(tris: &[T]) -> Vec<Aabb> {
    tris.iter().map(|t| Aabb::from_points(&t.verts())).collect()
}

/// True if two meshes have true triangle-to-triangle distance <= `tolerance`.
fn meshes_touch_slice<T: TriVerts>(
    a_bounds: Aabb,
    a_tris: &[T],
    a_boxes: &[Aabb],
    b_bounds: Aabb,
    b_tris: &[T],
    b_boxes: &[Aabb],
    tolerance: f64,
) -> bool {
    let limit = tolerance + 1e-9;
    if a_bounds.distance_to(b_bounds) > limit {
        return false;
    }
    let limit_sq = limit * limit;
    for (ta, ba) in a_tris.iter().zip(a_boxes.iter()) {
        if ba.distance_sq_to(b_bounds) > limit_sq {
            continue;
        }
        let av = ta.verts();
        for (tb, bb) in b_tris.iter().zip(b_boxes.iter()) {
            if ba.distance_sq_to(*bb) > limit_sq {
                continue;
            }
            if triangle_triangle_dist_sq(av, tb.verts()) <= limit_sq {
                return true;
            }
        }
    }
    false
}

/// Exact minimum Euclidean distance between two meshes' triangles, pruned by `upper_bound`.
fn mesh_distance_slice<T: TriVerts>(
    a_bounds: Aabb,
    a_tris: &[T],
    a_boxes: &[Aabb],
    b_bounds: Aabb,
    b_tris: &[T],
    b_boxes: &[Aabb],
    upper_bound: f64,
) -> f64 {
    if a_bounds.distance_to(b_bounds) >= upper_bound {
        return upper_bound;
    }
    let mut best_sq = upper_bound * upper_bound;
    for (ta, ba) in a_tris.iter().zip(a_boxes.iter()) {
        if ba.distance_sq_to(b_bounds) >= best_sq {
            continue;
        }
        let av = ta.verts();
        for (tb, bb) in b_tris.iter().zip(b_boxes.iter()) {
            if ba.distance_sq_to(*bb) >= best_sq {
                continue;
            }
            let d2 = triangle_triangle_dist_sq(av, tb.verts());
            if d2 < best_sq {
                best_sq = d2;
                if best_sq == 0.0 {
                    return 0.0;
                }
            }
        }
    }
    best_sq.sqrt()
}

/// Lightweight view of a posed part for contact-cluster checks (positions + bounds only).
pub(crate) struct ContactPart<'a> {
    pub name: &'a str,
    pub bounds: Aabb,
    pub tris: &'a [[Vec3; 3]],
}

fn find_contact_clusters_impl<'a, T: TriVerts + 'a>(
    scene_bounds: Aabb,
    n: usize,
    part_name: impl Fn(usize) -> String,
    part_bounds: impl Fn(usize) -> Aabb,
    part_tris: impl Fn(usize) -> &'a [T],
) -> Vec<ClusterInfo> {
    if n == 0 {
        return Vec::new();
    }
    if n == 1 {
        return vec![ClusterInfo {
            parts: vec![part_name(0)],
            nearest_cluster_distance_m: 0.0,
        }];
    }

    let all_tri_boxes: Vec<Vec<Aabb>> = (0..n).map(|i| tri_aabbs_slice(part_tris(i))).collect();

    let mut parent: Vec<usize> = (0..n).collect();
    fn find(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    fn union(parent: &mut [usize], a: usize, b: usize) {
        let ra = find(parent, a);
        let rb = find(parent, b);
        if ra != rb {
            if ra < rb {
                parent[rb] = ra;
            } else {
                parent[ra] = rb;
            }
        }
    }

    if n <= 32 {
        for i in 0..n {
            for j in (i + 1)..n {
                if find(&mut parent, i) == find(&mut parent, j) {
                    continue;
                }
                if meshes_touch_slice(
                    part_bounds(i),
                    part_tris(i),
                    &all_tri_boxes[i],
                    part_bounds(j),
                    part_tris(j),
                    &all_tri_boxes[j],
                    CONTACT_TOLERANCE_M,
                ) {
                    union(&mut parent, i, j);
                }
            }
        }
    } else {
        // Coarse 3D spatial hash grid: parts touching within CONTACT_TOLERANCE_M always share
        // at least one grid cell. Huge parts (e.g. ground slabs) spanning > 64 cells go into
        // `large_parts` and are tested directly against all parts.
        let (sx, sy, sz) = scene_bounds.size();
        let max_extent = sx.max(sy).max(sz).max(0.25);
        let cell_size = (max_extent / 16.0).clamp(0.20, 2.0);
        let inv_cell = 1.0 / cell_size;
        let pad = CONTACT_TOLERANCE_M + 1e-6;

        let mut grid: std::collections::HashMap<(i32, i32, i32), Vec<usize>> =
            std::collections::HashMap::new();
        let mut large_parts: Vec<usize> = Vec::new();

        for i in 0..n {
            let b = part_bounds(i);
            let x0 = ((b.min.x - pad) * inv_cell).floor() as i32;
            let y0 = ((b.min.y - pad) * inv_cell).floor() as i32;
            let z0 = ((b.min.z - pad) * inv_cell).floor() as i32;
            let x1 = ((b.max.x + pad) * inv_cell).floor() as i32;
            let y1 = ((b.max.y + pad) * inv_cell).floor() as i32;
            let z1 = ((b.max.z + pad) * inv_cell).floor() as i32;

            let count = (x1 - x0 + 1) as i64 * (y1 - y0 + 1) as i64 * (z1 - z0 + 1) as i64;
            if count > 64 {
                large_parts.push(i);
            } else {
                for cx in x0..=x1 {
                    for cy in y0..=y1 {
                        for cz in z0..=z1 {
                            grid.entry((cx, cy, cz)).or_default().push(i);
                        }
                    }
                }
            }
        }

        // Test large parts first — they often unify hundreds of floor/wall parts immediately.
        for &li in &large_parts {
            for j in 0..n {
                if li == j || find(&mut parent, li) == find(&mut parent, j) {
                    continue;
                }
                if meshes_touch_slice(
                    part_bounds(li),
                    part_tris(li),
                    &all_tri_boxes[li],
                    part_bounds(j),
                    part_tris(j),
                    &all_tri_boxes[j],
                    CONTACT_TOLERANCE_M,
                ) {
                    union(&mut parent, li, j);
                }
            }
        }

        // Test candidate pairs within each grid cell (skipping already-connected pairs).
        for bucket in grid.values() {
            let len = bucket.len();
            for a in 0..len {
                let i = bucket[a];
                for &j in &bucket[(a + 1)..len] {
                    if find(&mut parent, i) == find(&mut parent, j) {
                        continue;
                    }
                    if meshes_touch_slice(
                        part_bounds(i),
                        part_tris(i),
                        &all_tri_boxes[i],
                        part_bounds(j),
                        part_tris(j),
                        &all_tri_boxes[j],
                        CONTACT_TOLERANCE_M,
                    ) {
                        union(&mut parent, i, j);
                    }
                }
            }
        }
    }

    let mut groups: Vec<(usize, Vec<usize>)> = Vec::new();
    for i in 0..n {
        let r = find(&mut parent, i);
        if let Some((_, members)) = groups.iter_mut().find(|(root, _)| *root == r) {
            members.push(i);
        } else {
            groups.push((r, vec![i]));
        }
    }

    groups.sort_by_key(|(_, members)| (members.len(), members[0]));

    if groups.len() <= 1 {
        let parts = groups
            .into_iter()
            .next()
            .map(|(_, ms)| ms.into_iter().map(&part_name).collect())
            .unwrap_or_default();
        return vec![ClusterInfo {
            parts,
            nearest_cluster_distance_m: 0.0,
        }];
    }

    let mut out = Vec::with_capacity(groups.len());
    for (ci, (_, members_a)) in groups.iter().enumerate() {
        let mut min_dist = f64::INFINITY;
        // Sort candidate pairs by AABB lower-bound distance so exact distance prunes early.
        let mut cand: Vec<(f64, usize, usize)> = Vec::new();
        for (cj, (_, members_b)) in groups.iter().enumerate() {
            if ci == cj {
                continue;
            }
            for &ia in members_a {
                for &ib in members_b {
                    let lb = part_bounds(ia).distance_to(part_bounds(ib));
                    cand.push((lb, ia, ib));
                }
            }
        }
        cand.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (lb, ia, ib) in cand {
            if lb >= min_dist {
                break;
            }
            let d = mesh_distance_slice(
                part_bounds(ia),
                part_tris(ia),
                &all_tri_boxes[ia],
                part_bounds(ib),
                part_tris(ib),
                &all_tri_boxes[ib],
                min_dist,
            );
            if d < min_dist {
                min_dist = d;
            }
        }
        out.push(ClusterInfo {
            parts: members_a.iter().map(|&i| part_name(i)).collect(),
            nearest_cluster_distance_m: round4(min_dist),
        });
    }

    out
}

/// Partition leaf parts into connected components under exact 1 mm triangle-geometry contact.
/// Uses a coarse 3D spatial grid plus union-find short-circuiting so 500+ part buildings check
/// in milliseconds while remaining 100% exact.
/// Returns clusters sorted smallest first, each with true minimum Euclidean gap to its nearest cluster.
pub fn find_contact_clusters(scene: &SceneMesh) -> Vec<ClusterInfo> {
    find_contact_clusters_impl(
        scene.bounds,
        scene.meshes.len(),
        |i| scene.meshes[i].name.clone(),
        |i| scene.meshes[i].bounds,
        |i| scene.meshes[i].triangles.as_slice(),
    )
}

/// Same exact contact-cluster check over lightweight posed triangle slices (no `SceneMesh` clones).
pub(crate) fn find_contact_clusters_parts(
    scene_bounds: Aabb,
    parts: &[ContactPart<'_>],
) -> Vec<ClusterInfo> {
    find_contact_clusters_impl(
        scene_bounds,
        parts.len(),
        |i| parts[i].name.to_string(),
        |i| parts[i].bounds,
        |i| parts[i].tris,
    )
}
