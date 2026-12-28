//! Slice 19: Second UV set (`mw.asset(..., lightmap_uv=True)`) — non-overlapping `TEXCOORD_1`
//! packed with a margin for baked lightmaps, plus strict overlap verification (`lightmap_uv_overlap`).

use serde::{Deserialize, Serialize};

use crate::atlas::{pack_unique_uv_layout, PackedChart};
use crate::checks::ReportIssue;
use crate::instancing::InstancingPlan;
use crate::math::round4;
use crate::scene::SceneMesh;

/// Virtual lightmap grid size used to pack `TEXCOORD_1` with crisp margins.
pub const LIGHTMAP_GRID_SIZE: u32 = 1024;
/// Minimum texel margin between every pair of lightmap charts on the `1024` grid (~0.39% UV).
pub const LIGHTMAP_MARGIN_PX: u32 = 4;

/// Complete non-overlapping `TEXCOORD_1` layout for a `SceneMesh`.
#[derive(Debug, Clone)]
pub struct LightmapUvLayout {
    pub grid_size: u32,
    pub margin_px: u32,
    pub packing_efficiency: f64,
    pub charts: Vec<PackedChart>,
    /// Lightmap UV `[0, 1]^2` for every triangle corner: `[mesh_idx][tri_idx][corner]`.
    pub uv1: Vec<Vec<[[f64; 2]; 3]>>,
    /// Number of chart-to-chart or intra-chart overlaps detected during validation.
    pub overlap_count: usize,
}

/// Summary serialized into `report.json` under `"lightmap_uv"`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LightmapUvReport {
    pub charts: usize,
    pub margin_px: u32,
    pub packing_efficiency: f64,
    pub overlaps: usize,
}

impl LightmapUvLayout {
    pub fn to_report(&self) -> LightmapUvReport {
        LightmapUvReport {
            charts: self.charts.len(),
            margin_px: self.margin_px,
            packing_efficiency: round4(self.packing_efficiency),
            overlaps: self.overlap_count,
        }
    }
}

/// Build a non-overlapping `TEXCOORD_1` layout for `scene`, packing each unique mesh (taking
/// `instancing` into account so every shared glTF mesh has non-overlapping `TEXCOORD_1` while
/// distinct parts never collide) with a margin of `LIGHTMAP_MARGIN_PX` on a `1024` grid.
pub fn build_lightmap_uv_layout(
    scene: &SceneMesh,
    instancing: Option<&InstancingPlan>,
) -> Result<LightmapUvLayout, String> {
    let n_meshes = scene.meshes.len();
    // Collect unique representative mesh indices (each non-empty part is packed uniquely,
    // except instanced duplicates which share their representative's mesh and UV2).
    let mut rep_for_mesh: Vec<usize> = (0..n_meshes).collect();
    if let Some(plan) = instancing {
        for (mi, g_idx) in plan.mesh_to_group.iter().enumerate() {
            rep_for_mesh[mi] = plan.groups[*g_idx].rep_mesh_idx;
        }
    }

    let mut active_reps: Vec<usize> = Vec::new();
    for (mi, pm) in scene.meshes.iter().enumerate() {
        if !pm.triangles.is_empty() && rep_for_mesh[mi] == mi {
            active_reps.push(mi);
        }
    }
    if active_reps.is_empty() {
        return Ok(LightmapUvLayout {
            grid_size: LIGHTMAP_GRID_SIZE,
            margin_px: LIGHTMAP_MARGIN_PX,
            packing_efficiency: 0.0,
            charts: Vec::new(),
            uv1: vec![Vec::new(); n_meshes],
            overlap_count: 0,
        });
    }

    let (charts, mut uv1, packing_efficiency) = pack_unique_uv_layout(
        scene,
        &active_reps,
        LIGHTMAP_GRID_SIZE,
        LIGHTMAP_MARGIN_PX,
    )?;

    // Copy representative's UV2 onto its instanced duplicates (same triangle order & count).
    for mi in 0..n_meshes {
        let rep = rep_for_mesh[mi];
        if rep != mi && uv1[rep].len() == scene.meshes[mi].triangles.len() {
            uv1[mi] = uv1[rep].clone();
        }
    }

    let overlap_count = detect_lightmap_overlaps(&charts, &uv1, &active_reps, LIGHTMAP_GRID_SIZE);

    Ok(LightmapUvLayout {
        grid_size: LIGHTMAP_GRID_SIZE,
        margin_px: LIGHTMAP_MARGIN_PX,
        packing_efficiency,
        charts,
        uv1,
        overlap_count,
    })
}

/// Check chart bounding boxes and UV2 range/overlap across all packed charts.
fn detect_lightmap_overlaps(
    charts: &[PackedChart],
    uv1: &[Vec<[[f64; 2]; 3]>],
    active_reps: &[usize],
    grid_size: u32,
) -> usize {
    let mut overlaps = 0_usize;

    // 1. Verify no two packed chart rectangles overlap (and each sits strictly inside [0, grid_size])
    for i in 0..charts.len() {
        let a = &charts[i];
        if a.px_x + a.px_w > grid_size || a.px_y + a.px_h > grid_size {
            overlaps += 1;
        }
        for b in &charts[(i + 1)..] {
            let x_ov = a.px_x < b.px_x + b.px_w && b.px_x < a.px_x + a.px_w;
            let y_ov = a.px_y < b.px_y + b.px_h && b.px_y < a.px_y + a.px_h;
            if x_ov && y_ov {
                overlaps += 1;
            }
        }
    }

    // 2. Verify all UV2 coordinates are finite and in [0, 1]
    for &rep_mi in active_reps {
        for tri_uv in &uv1[rep_mi] {
            for uv in tri_uv {
                if !uv[0].is_finite()
                    || !uv[1].is_finite()
                    || uv[0] < -1e-5
                    || uv[0] > 1.0 + 1e-5
                    || uv[1] < -1e-5
                    || uv[1] > 1.0 + 1e-5
                {
                    overlaps += 1;
                }
            }
        }
    }

    overlaps
}

/// Emit `lightmap_uv_overlap` warning if any lightmap UV charts overlap or exit `[0, 1]^2`.
pub fn apply_lightmap_uv_checks(layout: &LightmapUvLayout, warnings: &mut Vec<ReportIssue>) {
    if layout.overlap_count > 0 {
        warnings.push(ReportIssue::new(
            "lightmap_uv_overlap",
            format!(
                "Lightmap UV (TEXCOORD_1) has {} overlapping or out-of-bounds chart(s); check geometry or simplify overlapping faces",
                layout.overlap_count
            ),
        ));
    }
}
