//! Slice 19: Detail levels (`mw.asset(..., lod=[1.0, 0.5, 0.25, 0.1])`) — chain of reduced
//! meshes using Slice 12's QEM simplifier (preserving UVs and materials), automatic switch
//! distances, far form as the last level, separate-file export for Godot 4, and the `lod` tile.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::math::round4;
use crate::reduce::{simplify_triangles_qem, MIN_REDUCE_TRIANGLES};
use crate::render::{
    blit_tile, draw_rect_border, draw_rect_fill, draw_tile_label_scaled, render_front_left_tile,
    RenderedImage, SceneFrame,
};
use crate::scene::{MeshNode, PartMesh, SceneMesh};
use crate::smooth::compute_smooth_normals;
use crate::toon::DetailTag;

/// Validated LOD chain configuration attached to `Asset`.
#[derive(Debug, Clone, PartialEq)]
pub struct LodConfig {
    /// Strictly decreasing triangle ratios in `(0.0, 1.0]`, e.g. `[1.0, 0.5, 0.25, 0.1]`.
    pub ratios: Vec<f64>,
    /// Optional explicit switch distances in metres (same length as `ratios`).
    pub distances: Option<Vec<f64>>,
}

impl LodConfig {
    pub fn new(ratios: Vec<f64>, distances: Option<Vec<f64>>) -> Result<Self, String> {
        if ratios.len() < 2 {
            return Err(format!(
                "lod: expected at least 2 detail level ratios (e.g. [1.0, 0.5, 0.25, 0.1]), got {}",
                ratios.len()
            ));
        }
        for (i, &r) in ratios.iter().enumerate() {
            if !r.is_finite() || r <= 0.0 || r > 1.0 {
                return Err(format!(
                    "lod[{i}]: invalid ratio {r}; each ratio must be finite in (0.0, 1.0]"
                ));
            }
            if i > 0 && r >= ratios[i - 1] {
                return Err(format!(
                    "lod[{i}]: ratios must be strictly decreasing ({} >= {})",
                    r,
                    ratios[i - 1]
                ));
            }
        }
        if let Some(ref ds) = distances {
            if ds.len() != ratios.len() {
                return Err(format!(
                    "lod_distances: length {} must match lod length {}",
                    ds.len(),
                    ratios.len()
                ));
            }
            for (i, &d) in ds.iter().enumerate() {
                if !d.is_finite() || d < 0.0 {
                    return Err(format!(
                        "lod_distances[{i}]: invalid distance {d}; must be finite >= 0"
                    ));
                }
                if i > 0 && d <= ds[i - 1] {
                    return Err(format!(
                        "lod_distances[{i}]: distances must be strictly increasing ({} <= {})",
                        d,
                        ds[i - 1]
                    ));
                }
            }
        }
        Ok(Self { ratios, distances })
    }

    /// Compute switch distances in metres for an asset with bounding radius `radius_m`.
    pub fn resolve_distances(&self, radius_m: f64) -> Vec<f64> {
        if let Some(ref ds) = self.distances {
            return ds.iter().map(|&d| round4(d)).collect();
        }
        let base = (radius_m * 8.0).clamp(6.0, 20.0);
        let mut out = Vec::with_capacity(self.ratios.len());
        for (i, &r) in self.ratios.iter().enumerate() {
            if i == 0 && (r - 1.0).abs() < 1e-6 {
                out.push(0.0);
            } else {
                let raw = (base / r.sqrt()).round();
                let prev = out.last().copied().unwrap_or(0.0);
                out.push(raw.max(prev + 4.0));
            }
        }
        out
    }
}

/// One generated LOD level ready for export, rendering, and reporting.
#[derive(Debug, Clone)]
pub struct GeneratedLodLevel {
    pub level: usize,
    pub ratio: f64,
    pub switch_distance_m: f64,
    pub triangles: usize,
    pub scene: SceneMesh,
    /// Relative GLB filename suffix: `""` for level 0 (`<name>.glb`), `"_lod1"`, ..., `"_far"` for last level.
    pub suffix: String,
}

/// Report entry serialized into `report.json` under `"lod"`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LodLevelReport {
    pub level: usize,
    pub ratio: f64,
    pub triangles: usize,
    pub switch_distance_m: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

/// Build the full LOD chain from the full-detail `base_scene`.
/// Level 0 is `base_scene` itself (if ratio == 1.0); intermediate levels reduce each surviving part
/// with Slice 12's `simplify_triangles_qem` (preserving UVs, materials, and per-part hierarchy);
/// the last level serves as the far form (`_far.glb`).
pub fn build_lod_chain(
    base_scene: &SceneMesh,
    config: &LodConfig,
    explicit_far: Option<&SceneMesh>,
) -> Vec<GeneratedLodLevel> {
    let (dx, dy, dz) = base_scene.bounds.size();
    let radius = ((dx * dx + dy * dy + dz * dz).sqrt() * 0.5).max(0.25);
    let distances = config.resolve_distances(radius);
    let base_tris = base_scene.total_triangles().max(1);
    let n_levels = config.ratios.len();

    let mut out = Vec::with_capacity(n_levels);
    for (idx, (&ratio, &dist)) in config.ratios.iter().zip(distances.iter()).enumerate() {
        let is_last = idx + 1 == n_levels;
        let suffix = if idx == 0 && (ratio - 1.0).abs() < 1e-6 {
            String::new()
        } else if is_last {
            "_far".to_string()
        } else {
            format!("_lod{idx}")
        };

        let level_scene = if idx == 0 && (ratio - 1.0).abs() < 1e-6 {
            base_scene.clone()
        } else if is_last && explicit_far.is_some() {
            explicit_far.unwrap().clone()
        } else {
            let target_tris = ((base_tris as f64) * ratio).round().max(MIN_REDUCE_TRIANGLES as f64) as usize;
            reduce_scene_mesh_for_lod(base_scene, ratio, target_tris)
        };

        let tris = level_scene.total_triangles();
        out.push(GeneratedLodLevel {
            level: idx,
            ratio: round4(ratio),
            switch_distance_m: round4(dist),
            triangles: tris,
            scene: level_scene,
            suffix,
        });
    }
    out
}

/// Reduce `base_scene` to approximately `target_tris` triangles while preserving UVs, materials,
/// and silhouette cleanly.
fn reduce_scene_mesh_for_lod(
    base_scene: &SceneMesh,
    ratio: f64,
    target_tris: usize,
) -> SceneMesh {
    let mut out = base_scene.clone();

    // Decide which detail tags to keep at this ratio:
    // - Drop `Fine` parts for ratio <= 0.65 (if enough non-fine triangles remain)
    // - Drop `Mid` parts for ratio <= 0.18 (if enough main triangles remain)
    let drop_fine = ratio <= 0.65
        && base_scene
            .meshes
            .iter()
            .any(|m| m.detail_tag != DetailTag::Fine && !m.triangles.is_empty());
    let drop_mid = ratio <= 0.18
        && base_scene
            .meshes
            .iter()
            .any(|m| m.detail_tag == DetailTag::Main && !m.triangles.is_empty());

    let mut kept_flags: Vec<bool> = base_scene
        .meshes
        .iter()
        .map(|pm| {
            if pm.triangles.is_empty() {
                return false;
            }
            if drop_fine && pm.detail_tag == DetailTag::Fine {
                return false;
            }
            if drop_mid && pm.detail_tag == DetailTag::Mid {
                return false;
            }
            true
        })
        .collect();

    // If many small parts remain and even 4 tris each exceeds target_tris, drop smallest parts first
    // (preserving large silhouette parts!)
    let mut kept_indices: Vec<usize> = kept_flags
        .iter()
        .enumerate()
        .filter_map(|(i, &k)| k.then_some(i))
        .collect();
    let max_parts = (target_tris / MIN_REDUCE_TRIANGLES).max(1);
    if kept_indices.len() > max_parts {
        // Rank by bounding-box diagonal * surface area so big silhouette parts always survive
        kept_indices.sort_by(|&a, &b| {
            let sa = part_visual_weight(&base_scene.meshes[a]);
            let sb = part_visual_weight(&base_scene.meshes[b]);
            sb.total_cmp(&sa).then_with(|| a.cmp(&b))
        });
        for &drop_i in &kept_indices[max_parts..] {
            kept_flags[drop_i] = false;
        }
        kept_indices.truncate(max_parts);
    }

    let kept_total: usize = kept_indices
        .iter()
        .map(|&i| base_scene.meshes[i].triangles.len())
        .sum();

    // Allocate triangle budgets proportionally across kept parts
    let mut budgets: Vec<usize> = vec![0; base_scene.meshes.len()];
    if kept_total <= target_tris {
        for &i in &kept_indices {
            budgets[i] = base_scene.meshes[i].triangles.len();
        }
    } else {
        let min_total = kept_indices.len() * MIN_REDUCE_TRIANGLES;
        let extra = target_tris.saturating_sub(min_total);
        let mut assigned = 0_usize;
        for &i in &kept_indices {
            let c = base_scene.meshes[i].triangles.len();
            let base_b = MIN_REDUCE_TRIANGLES.min(c);
            let share = if kept_total > 0 {
                ((extra as f64) * (c as f64) / (kept_total as f64)).floor() as usize
            } else {
                0
            };
            let capped = share.min(c.saturating_sub(base_b));
            budgets[i] = base_b + capped;
            assigned += capped;
        }
        let mut rem = extra.saturating_sub(assigned);
        for &i in &kept_indices {
            if rem == 0 {
                break;
            }
            let c = base_scene.meshes[i].triangles.len();
            if budgets[i] < c {
                let add = (c - budgets[i]).min(rem);
                budgets[i] += add;
                rem -= add;
            }
        }
    }

    // Reduce each kept part using Slice 12's `simplify_triangles_qem` (preserving UVs & materials)
    let mut old_to_new: Vec<Option<usize>> = vec![None; base_scene.meshes.len()];
    let mut new_meshes: Vec<PartMesh> = Vec::with_capacity(kept_indices.len());
    for (i, pm) in base_scene.meshes.iter().enumerate() {
        if !kept_flags[i] {
            continue;
        }
        let target = budgets[i].max(MIN_REDUCE_TRIANGLES);
        let mut reduced = pm.clone();
        // Clear morph targets on reduced LODs (different triangle topology)
        reduced.morph_targets.clear();
        if pm.triangles.len() > target && pm.triangles.len() > MIN_REDUCE_TRIANGLES {
            let (new_tris, new_mats) =
                simplify_triangles_qem(&pm.triangles, &pm.tri_material, target);
            if !new_tris.is_empty() {
                reduced.triangles = new_tris;
                reduced.tri_material = new_mats;
                if reduced.is_smooth {
                    compute_smooth_normals(&mut reduced.triangles, reduced.crease_deg);
                }
                reduced.needs_general_unwrap = true;
                // Recompute tight bounds
                let mut pts = Vec::with_capacity(reduced.triangles.len() * 3);
                for t in &reduced.triangles {
                    pts.push(t.v[0]);
                    pts.push(t.v[1]);
                    pts.push(t.v[2]);
                }
                if !pts.is_empty() {
                    reduced.bounds = crate::math::Aabb::from_points(&pts);
                }
            }
        }
        let new_idx = new_meshes.len();
        old_to_new[i] = Some(new_idx);
        new_meshes.push(reduced);
    }

    out.meshes = new_meshes;
    out.root_children = remap_mesh_nodes(&base_scene.root_children, &old_to_new);
    // Reduced LODs are standalone static meshes without morph clips or physics duplication
    out.clips.retain(|c| !c.keys.is_empty());
    out
}

fn part_visual_weight(pm: &PartMesh) -> f64 {
    let (sx, sy, sz) = pm.bounds.size();
    let area = 2.0 * (sx * sy + sy * sz + sz * sx);
    let diag = (sx * sx + sy * sy + sz * sz).sqrt();
    area * diag.max(0.05)
}

fn remap_mesh_nodes(nodes: &[MeshNode], old_to_new: &[Option<usize>]) -> Vec<MeshNode> {
    let mut out = Vec::new();
    for node in nodes {
        match node {
            MeshNode::Part {
                name,
                mesh_index,
                joint,
            } => {
                if let Some(Some(new_idx)) = old_to_new.get(*mesh_index) {
                    out.push(MeshNode::Part {
                        name: name.clone(),
                        mesh_index: *new_idx,
                        joint: joint.clone(),
                    });
                }
            }
            MeshNode::Group {
                name,
                children,
                joint,
            } => {
                let mapped = remap_mesh_nodes(children, old_to_new);
                if !mapped.is_empty() {
                    out.push(MeshNode::Group {
                        name: name.clone(),
                        children: mapped,
                        joint: joint.clone(),
                    });
                }
            }
            MeshNode::Socket {
                name,
                position,
                facing,
                bone_binding,
            } => {
                out.push(MeshNode::Socket {
                    name: name.clone(),
                    position: *position,
                    facing: *facing,
                    bone_binding: *bone_binding,
                });
            }
        }
    }
    out
}

/// Build `extras.meshwright.lod` JSON table to embed in the main `.glb` so Godot import scripts
/// can wire `visibility_range_begin` / `visibility_range_end` automatically.
pub fn lod_extras_json(asset_name: &str, levels: &[GeneratedLodLevel]) -> Value {
    let arr: Vec<Value> = levels
        .iter()
        .map(|lv| {
            let file = format!("{asset_name}{}.glb", lv.suffix);
            json!({
                "level": lv.level,
                "ratio": lv.ratio,
                "triangles": lv.triangles,
                "switch_distance_m": lv.switch_distance_m,
                "file": file
            })
        })
        .collect();
    Value::Array(arr)
}

/// Render the diagnostic `lod` tile showing every LOD level at one shared scale with triangle
/// counts and switch distances.
pub fn render_lod_tile(levels: &[GeneratedLodLevel], size: u32) -> RenderedImage {
    let bg = [226_u8, 229, 234];
    let mut out = RenderedImage {
        width: size,
        height: size,
        rgb: vec![0_u8; (size as usize) * (size as usize) * 3],
    };
    for px in out.rgb.chunks_exact_mut(3) {
        px.copy_from_slice(&bg);
    }
    if levels.is_empty() {
        return out;
    }

    let shared_frame = SceneFrame::from_scene(&levels[0].scene, 30.0, 1.12);
    let count = levels.len().min(6);
    let (cols, rows) = if count <= 2 {
        (2_u32, 1_u32)
    } else if count <= 4 {
        (2_u32, 2_u32)
    } else {
        (3_u32, 2_u32)
    };
    let cell_w = size / cols;
    let cell_h = size / rows;
    let cell_sq = cell_w.min(cell_h);
    let scale = if size >= 1024 { 2 } else { 1 };
    let header_h = if rows == 1 { 26 * scale } else { 0 };

    for (idx, lv) in levels.iter().take(count).enumerate() {
        let c = (idx as u32) % cols;
        let r = (idx as u32) / cols;
        let sub = render_front_left_tile(&lv.scene, shared_frame, cell_sq, None);
        let ox = (c * cell_w) as usize + ((cell_w - cell_sq) / 2) as usize;
        let oy = (r * cell_h) as usize + ((cell_h - cell_sq) / 2).max(header_h as u32 / 2) as usize;
        blit_tile(&mut out.rgb, size as usize, &sub, ox, oy);
        draw_rect_border(
            &mut out.rgb,
            size as usize,
            size as usize,
            ox,
            oy,
            cell_sq as usize,
            cell_sq as usize,
            [180, 185, 194],
        );
        let lbl = format!("LOD{} {}t {}m", lv.level, lv.triangles, lv.switch_distance_m as i32);
        draw_tile_label_scaled(&mut out.rgb, size as usize, size as usize, ox, oy, &lbl, 1);
    }

    if rows == 1 {
        draw_rect_fill(
            &mut out.rgb,
            size as usize,
            size as usize,
            0,
            0,
            size as usize,
            header_h,
            [236, 239, 244],
        );
    }
    let title = format!("lod ({} levels)", levels.len());
    draw_tile_label_scaled(&mut out.rgb, size as usize, size as usize, 0, 0, &title, scale);
    out
}
