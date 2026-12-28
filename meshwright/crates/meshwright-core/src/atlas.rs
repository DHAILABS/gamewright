use std::collections::{HashMap, HashSet};

use mikktspace::Geometry;
use serde::{Deserialize, Serialize};

use crate::math::Vec3;
use crate::scene::{PartMesh, SceneMesh};

/// Scale factor applied to strictly buried underground UV charts (`y <= -0.004`),
/// shrinking their pixel area to ~0.6% so visible above-ground faces get almost the entire atlas.
pub const BURIED_CHART_DENSITY_SCALE: f64 = 0.08;

/// Packed chart rectangle in integer atlas pixel coordinates.
#[derive(Debug, Clone, Copy)]
pub struct PackedChart {
    pub chart_id: usize,
    pub rep_mesh_idx: usize,
    /// Pixel origin `(x, y)` of the chart's inner area (gutter sits outside this box).
    pub px_x: u32,
    pub px_y: u32,
    /// Inner pixel dimensions `(w, h)`.
    pub px_w: u32,
    pub px_h: u32,
    pub rotated: bool,
    pub u_min: f64,
    pub v_min: f64,
    pub u_max: f64,
    pub v_max: f64,
    /// True when every triangle in this chart lies strictly underground (`y <= -0.004`).
    pub is_buried: bool,
}

/// Group of parts that share one UV chart set (from `repeat`, `around`, or `mirrored`).
#[derive(Debug, Clone)]
pub struct CopyGroup {
    pub rep_mesh_idx: usize,
    /// All mesh indices in `scene.meshes` sharing this chart group (starts with `rep_mesh_idx`).
    pub members: Vec<usize>,
}

/// Per-part UV quality metrics computed from the packed atlas.
#[derive(Debug, Clone)]
pub struct PartUvMetrics {
    pub mesh_idx: usize,
    pub part_name: String,
    /// Area-weighted effective texel density in pixels per metre.
    pub texel_density_ppm: f64,
    /// Worst area-significant stretch/shear factor (`>= 1.0`; `> 1.5` triggers `uv_stretch`).
    pub max_stretch: f64,
    /// Total 3D surface area in square metres.
    pub world_area_m2: f64,
    /// Number of UV charts assigned to this part.
    pub charts: usize,
}

/// Complete packed UV atlas layout and MikkTSpace tangents for a `SceneMesh`.
#[derive(Debug, Clone)]
pub struct AtlasLayout {
    pub atlas_size: u32,
    pub gutter_px: u32,
    /// Uniform target texel density chosen by packing binary search (px/m).
    pub texel_density_ppm: f64,
    /// Ratio of covered chart pixel area to total `atlas_size^2` area in `[0, 1]`.
    pub packing_efficiency: f64,
    pub copy_groups: Vec<CopyGroup>,
    pub charts: Vec<PackedChart>,
    /// Per-chart triangle indices inside `scene.meshes[chart.rep_mesh_idx].triangles`.
    pub chart_tris: Vec<Vec<usize>>,
    /// Atlas UV `[0, 1]^2` for every triangle corner: `[mesh_idx][tri_idx][corner]`.
    pub atlas_uvs: Vec<Vec<[[f64; 2]; 3]>>,
    /// MikkTSpace tangent `[tx, ty, tz, sign]` for every triangle corner: `[mesh_idx][tri_idx][corner]`.
    pub tangents: Vec<Vec<[[f32; 4]; 3]>>,
    /// Chart ID owning each triangle of each mesh (shared across copy-group members).
    pub tri_chart_id: Vec<Vec<usize>>,
    /// Per-part UV stretch & density metrics.
    pub part_metrics: Vec<PartUvMetrics>,
    /// Slice 9c: per-part share of the surface stretched (the `uv_stretch` warning's measure).
    pub visible_stretch: Vec<crate::uv_visible::VisibleStretch>,
}

/// Summary metrics serialized into `report.json` under `atlas`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AtlasReport {
    pub size: u32,
    pub charts: usize,
    pub shared_groups: usize,
    pub packing_efficiency: f64,
    pub texel_density_ppm: f64,
    pub gutter_px: u32,
    pub base_color_bytes: usize,
    pub orm_bytes: usize,
    pub normal_bytes: usize,
    pub total_bytes: usize,
    /// Slice 35: the asset's `texel_density=` target scaled to this sheet (absent without one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_ppm: Option<f64>,
    /// Slice 35: every set of equal parts, and why some did not share texture space.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sharing: Option<Vec<crate::texels::SharingEntry>>,
}

pub(crate) struct RawChart {
    pub(crate) rep_mesh_idx: usize,
    pub(crate) tri_indices: Vec<usize>,
    /// Optional world-scale UV override (general unwrapper or conical sector unwrap for tapered lathes).
    pub(crate) override_uvs: Option<Vec<[[f64; 2]; 3]>>,
    pub(crate) u_min: f64,
    pub(crate) v_min: f64,
    pub(crate) u_max: f64,
    pub(crate) v_max: f64,
    pub(crate) width_m: f64,
    pub(crate) height_m: f64,
    /// Relative texel-density multiplier (`1.0` for visible charts, `BURIED_CHART_DENSITY_SCALE`
    /// for charts strictly below ground; slice 35: times the part's `texels(weight=)`, or a token
    /// scale for faces no view can see).
    pub(crate) density_scale: f64,
    pub(crate) is_buried: bool,
    /// Slice 71 (F1): single seamless canonical head UV island (~25% of atlas), preserved unbroken.
    pub(crate) is_canonical_head: bool,
}

/// Pack non-overlapping UV charts into `[0, 1]^2` for the specified representative meshes
/// (`active_reps`) with `gutter_px` margin on an `atlas_size` grid (used by `lightmap.rs`).
pub(crate) fn pack_unique_uv_layout(
    scene: &SceneMesh,
    active_reps: &[usize],
    atlas_size: u32,
    gutter_px: u32,
) -> Result<(Vec<PackedChart>, Vec<Vec<[[f64; 2]; 3]>>, f64), String> {
    let n_meshes = scene.meshes.len();
    let mut raw_charts: Vec<RawChart> = Vec::new();
    for &rep_idx in active_reps {
        let pm = &scene.meshes[rep_idx];
        let part_charts = extract_part_charts(rep_idx, pm);
        raw_charts.extend(part_charts);
    }
    if raw_charts.is_empty() {
        return Ok((
            Vec::new(),
            (0..n_meshes)
                .map(|i| vec![[[0.0, 0.0]; 3]; scene.meshes[i].triangles.len()])
                .collect(),
            0.0,
        ));
    }
    let (ppm, packed_rects) = pack_charts_uniform(&raw_charts, atlas_size, gutter_px)?;
    let mut charts: Vec<PackedChart> = Vec::with_capacity(raw_charts.len());
    let mut chart_tris: Vec<Vec<usize>> = Vec::with_capacity(raw_charts.len());
    let mut chart_override_uvs: Vec<Option<Vec<[[f64; 2]; 3]>>> =
        Vec::with_capacity(raw_charts.len());
    let mut chart_density_scales: Vec<f64> = Vec::with_capacity(raw_charts.len());
    let mut covered_px: u64 = 0;
    for (cid, (rc, placement)) in raw_charts.into_iter().zip(packed_rects.into_iter()).enumerate() {
        covered_px += (placement.w as u64) * (placement.h as u64);
        charts.push(PackedChart {
            chart_id: cid,
            rep_mesh_idx: rc.rep_mesh_idx,
            px_x: placement.x,
            px_y: placement.y,
            px_w: placement.w,
            px_h: placement.h,
            rotated: placement.rotated,
            u_min: rc.u_min,
            v_min: rc.v_min,
            u_max: rc.u_max,
            v_max: rc.v_max,
            is_buried: rc.is_buried,
        });
        chart_tris.push(rc.tri_indices);
        chart_override_uvs.push(rc.override_uvs);
        chart_density_scales.push(rc.density_scale);
    }
    let packing_efficiency = (covered_px as f64) / ((atlas_size as f64) * (atlas_size as f64));
    let inv_size = 1.0 / (atlas_size as f64);
    let mut uv_out: Vec<Vec<[[f64; 2]; 3]>> = (0..n_meshes)
        .map(|i| vec![[[0.0, 0.0]; 3]; scene.meshes[i].triangles.len()])
        .collect();
    for chart in &charts {
        let pm = &scene.meshes[chart.rep_mesh_idx];
        let chart_ppm = ppm * chart_density_scales[chart.chart_id];
        let u_span = (chart.u_max - chart.u_min).max(1e-6);
        let v_span = (chart.v_max - chart.v_min).max(1e-6);
        let x_lo = chart.px_x as f64 + 0.5;
        let y_lo = chart.px_y as f64 + 0.5;
        let max_x_span = (chart.px_w as f64 - 1.0).max(0.5);
        let max_y_span = (chart.px_h as f64 - 1.0).max(0.5);
        let (x_span, y_span) = if !chart.rotated {
            ((u_span * chart_ppm).min(max_x_span), (v_span * chart_ppm).min(max_y_span))
        } else {
            ((v_span * chart_ppm).min(max_x_span), (u_span * chart_ppm).min(max_y_span))
        };
        let ov_opt = chart_override_uvs[chart.chart_id].as_deref();
        for (local_i, &ti) in chart_tris[chart.chart_id].iter().enumerate() {
            let src_uv = match ov_opt {
                Some(ov) => ov[local_i],
                None => pm.triangles[ti].uv,
            };
            let mut out_uv = [[0.0_f64; 2]; 3];
            for k in 0..3 {
                let nu = ((src_uv[k][0] - chart.u_min) / u_span).clamp(0.0, 1.0);
                let nv = ((src_uv[k][1] - chart.v_min) / v_span).clamp(0.0, 1.0);
                let (px, py) = if !chart.rotated {
                    (x_lo + nu * x_span, y_lo + nv * y_span)
                } else {
                    (x_lo + nv * x_span, y_lo + nu * y_span)
                };
                out_uv[k] = [
                    (px * inv_size).clamp(0.0, 1.0),
                    (py * inv_size).clamp(0.0, 1.0),
                ];
            }
            uv_out[chart.rep_mesh_idx][ti] = out_uv;
        }
    }
    Ok((charts, uv_out, packing_efficiency))
}

/// Build the complete unique atlas UV layout and MikkTSpace tangents for `scene`.
pub fn build_atlas_layout(
    scene: &SceneMesh,
    atlas_size: u32,
    gutter_px: u32,
) -> Result<AtlasLayout, String> {
    let n_meshes = scene.meshes.len();
    let copy_groups = build_copy_groups(scene);

    // Extract analytic charts only for representative meshes (copies share the rep's charts).
    let mut raw_charts: Vec<RawChart> = Vec::new();
    let mut rep_tri_chart: HashMap<usize, Vec<usize>> = HashMap::new();

    let hidden = crate::texels_charts::HiddenFaces::for_scene(scene, &copy_groups);
    for group in &copy_groups {
        let rep_idx = group.rep_mesh_idx;
        let pm = &scene.meshes[rep_idx];
        let mut part_charts = extract_part_charts(rep_idx, pm);
        crate::texels_charts::adjust_charts(scene, group, &mut part_charts, &hidden);
        let mut tri_to_chart = vec![0_usize; pm.triangles.len()];
        for rc in part_charts {
            let cid = raw_charts.len();
            for &ti in &rc.tri_indices {
                tri_to_chart[ti] = cid;
            }
            raw_charts.push(rc);
        }
        rep_tri_chart.insert(rep_idx, tri_to_chart);
    }

    if raw_charts.is_empty() {
        return Err("atlas: scene contains no triangles to pack".to_string());
    }

    // Binary search for the highest uniform texels-per-metre that packs all charts with gutters.
    let (ppm, packed_rects) = pack_charts_uniform(&raw_charts, atlas_size, gutter_px)?;

    let mut charts: Vec<PackedChart> = Vec::with_capacity(raw_charts.len());
    let mut chart_tris: Vec<Vec<usize>> = Vec::with_capacity(raw_charts.len());
    let mut chart_override_uvs: Vec<Option<Vec<[[f64; 2]; 3]>>> =
        Vec::with_capacity(raw_charts.len());
    let mut chart_density_scales: Vec<f64> = Vec::with_capacity(raw_charts.len());
    let mut covered_px: u64 = 0;

    for (cid, (rc, placement)) in raw_charts.into_iter().zip(packed_rects.into_iter()).enumerate() {
        covered_px += (placement.w as u64) * (placement.h as u64);
        charts.push(PackedChart {
            chart_id: cid,
            rep_mesh_idx: rc.rep_mesh_idx,
            px_x: placement.x,
            px_y: placement.y,
            px_w: placement.w,
            px_h: placement.h,
            rotated: placement.rotated,
            u_min: rc.u_min,
            v_min: rc.v_min,
            u_max: rc.u_max,
            v_max: rc.v_max,
            is_buried: rc.is_buried,
        });
        chart_tris.push(rc.tri_indices);
        chart_override_uvs.push(rc.override_uvs);
        chart_density_scales.push(rc.density_scale);
    }

    let packing_efficiency =
        (covered_px as f64) / ((atlas_size as f64) * (atlas_size as f64));
    crate::texels_charts::debug_atlas_use(scene, &charts, gutter_px);

    // Compute atlas UVs for every representative mesh, then propagate to copy-group members.
    // Also retain world-scale chart UVs (in metres) so `uv_stretch` and relative `texel_density`
    // metrics are 100% invariant across bake qualities (`draft`, `standard`, `final`).
    let inv_size = 1.0 / (atlas_size as f64);
    let mut atlas_uvs: Vec<Vec<[[f64; 2]; 3]>> = (0..n_meshes)
        .map(|i| vec![[[0.0, 0.0]; 3]; scene.meshes[i].triangles.len()])
        .collect();
    let mut world_chart_uvs: Vec<Vec<[[f64; 2]; 3]>> = (0..n_meshes)
        .map(|i| vec![[[0.0, 0.0]; 3]; scene.meshes[i].triangles.len()])
        .collect();
    let mut tri_chart_id: Vec<Vec<usize>> = (0..n_meshes)
        .map(|i| vec![0_usize; scene.meshes[i].triangles.len()])
        .collect();

    for chart in &charts {
        let pm = &scene.meshes[chart.rep_mesh_idx];
        let chart_ppm = ppm * chart_density_scales[chart.chart_id];
        let u_span = (chart.u_max - chart.u_min).max(1e-6);
        let v_span = (chart.v_max - chart.v_min).max(1e-6);
        // Place chart UVs at exact uniform texel density `ppm` starting at `px_x + 0.5` so
        // bilinear taps along chart borders stay inside valid chart texels without squishing narrow faces.
        let x_lo = chart.px_x as f64 + 0.5;
        let y_lo = chart.px_y as f64 + 0.5;
        let max_x_span = (chart.px_w as f64 - 1.0).max(0.5);
        let max_y_span = (chart.px_h as f64 - 1.0).max(0.5);
        let (x_span, y_span) = if !chart.rotated {
            ((u_span * chart_ppm).min(max_x_span), (v_span * chart_ppm).min(max_y_span))
        } else {
            ((v_span * chart_ppm).min(max_x_span), (u_span * chart_ppm).min(max_y_span))
        };

        let ov_opt = chart_override_uvs[chart.chart_id].as_deref();
        for (local_i, &ti) in chart_tris[chart.chart_id].iter().enumerate() {
            let src_uv = match ov_opt {
                Some(ov) => ov[local_i],
                None => pm.triangles[ti].uv,
            };
            let mut out_uv = [[0.0_f64; 2]; 3];
            for k in 0..3 {
                let nu = ((src_uv[k][0] - chart.u_min) / u_span).clamp(0.0, 1.0);
                let nv = ((src_uv[k][1] - chart.v_min) / v_span).clamp(0.0, 1.0);
                let (px, py) = if !chart.rotated {
                    (x_lo + nu * x_span, y_lo + nv * y_span)
                } else {
                    (x_lo + nv * x_span, y_lo + nu * y_span)
                };
                out_uv[k] = [px * inv_size, py * inv_size];
            }
            atlas_uvs[chart.rep_mesh_idx][ti] = out_uv;
            world_chart_uvs[chart.rep_mesh_idx][ti] = src_uv;
            tri_chart_id[chart.rep_mesh_idx][ti] = chart.chart_id;
        }
    }

    // Copy atlas UVs to every non-representative member in each copy group.
    for group in &copy_groups {
        let rep_idx = group.rep_mesh_idx;
        let rep_mirrored = scene.meshes[rep_idx].is_mirrored_copy;
        for &m_idx in &group.members[1..] {
            let flip_winding = scene.meshes[m_idx].is_mirrored_copy != rep_mirrored;
            let n_tris = scene.meshes[m_idx].triangles.len();
            for ti in 0..n_tris {
                let mut uv = atlas_uvs[rep_idx][ti];
                let mut wuv = world_chart_uvs[rep_idx][ti];
                if flip_winding {
                    uv.swap(1, 2);
                    wuv.swap(1, 2);
                }
                atlas_uvs[m_idx][ti] = uv;
                world_chart_uvs[m_idx][ti] = wuv;
                tri_chart_id[m_idx][ti] = tri_chart_id[rep_idx][ti];
            }
        }
    }

    // Generate MikkTSpace tangents for every mesh independently using its own positions,
    // shading normals, and final atlas UVs (automatically handles mirrored parts & rotated charts).
    let mut tangents: Vec<Vec<[[f32; 4]; 3]>> = Vec::with_capacity(n_meshes);
    for (mi, pm) in scene.meshes.iter().enumerate() {
        tangents.push(compute_mikktspace_tangents(pm, &atlas_uvs[mi]));
    }

    // Compute per-part UV stretch, chart count, and effective texel density diagnostics.
    let mut part_chart_counts = vec![0_usize; n_meshes];
    for ch in &charts {
        part_chart_counts[ch.rep_mesh_idx] += 1;
    }
    for group in &copy_groups {
        let rep_c = part_chart_counts[group.rep_mesh_idx];
        for &m_idx in &group.members[1..] {
            part_chart_counts[m_idx] = rep_c;
        }
    }
    let part_metrics = compute_part_uv_metrics(scene, &world_chart_uvs, &part_chart_counts, ppm);
    let visible_stretch = crate::uv_visible::compute_visible_stretch(scene, &world_chart_uvs);

    // Slice 24: every card in a cell shares the cell's texels, so the bakers rasterise only the
    // first card of each cell (every card still has its atlas UVs above).
    for chart in &charts {
        let pm = &scene.meshes[chart.rep_mesh_idx];
        if crate::cards::is_card_mesh(pm) {
            chart_tris[chart.chart_id] = crate::cards::template_triangles(pm);
        }
    }

    Ok(AtlasLayout {
        visible_stretch,
        atlas_size,
        gutter_px,
        texel_density_ppm: ppm,
        packing_efficiency,
        copy_groups,
        charts,
        chart_tris,
        atlas_uvs,
        tangents,
        tri_chart_id,
        part_metrics,
    })
}

/// Group parts produced by `repeat`, `around`, or `mirrored` with identical geometry & material
/// so they share one atlas chart set (unless `scene.unique_uv` is set).
pub(crate) fn build_copy_groups(scene: &SceneMesh) -> Vec<CopyGroup> {
    if scene.unique_uv {
        return (0..scene.meshes.len())
            .map(|i| CopyGroup {
                rep_mesh_idx: i,
                members: vec![i],
            })
            .collect();
    }

    // Signatures that have at least one copy-op member and >= 2 parts with matching triangle count.
    let mut sig_has_copy: HashSet<(u64, usize)> = HashSet::new();
    let mut sig_counts: HashMap<(u64, usize), usize> = HashMap::new();
    for pm in &scene.meshes {
        if pm.copy_signature != 0 && !pm.triangles.is_empty() {
            let key = (pm.copy_signature, pm.triangles.len());
            *sig_counts.entry(key).or_insert(0) += 1;
            if pm.from_copy_op {
                sig_has_copy.insert(key);
            }
        }
    }

    let mut groups: Vec<CopyGroup> = Vec::new();
    let mut sig_to_group: HashMap<(u64, usize), usize> = HashMap::new();

    for (mi, pm) in scene.meshes.iter().enumerate() {
        let key = (pm.copy_signature, pm.triangles.len());
        // Slice 35: the refusals (and `texels(share=False)`) live in `texels::share_refusal`,
        // which also words them for the report's `atlas.sharing`.
        let eligible = pm.copy_signature != 0
            && sig_has_copy.contains(&key)
            && sig_counts.get(&key).copied().unwrap_or(0) >= 2
            && crate::texels::share_refusal(pm).is_none();
        if eligible {
            if let Some(&g_idx) = sig_to_group.get(&key) {
                groups[g_idx].members.push(mi);
            } else {
                let g_idx = groups.len();
                sig_to_group.insert(key, g_idx);
                groups.push(CopyGroup {
                    rep_mesh_idx: mi,
                    members: vec![mi],
                });
            }
        } else {
            groups.push(CopyGroup {
                rep_mesh_idx: mi,
                members: vec![mi],
            });
        }
    }

    groups
}

#[inline]
fn q3(p: Vec3) -> (i64, i64, i64) {
    (
        (p.x * 10000.0).round() as i64,
        (p.y * 10000.0).round() as i64,
        (p.z * 10000.0).round() as i64,
    )
}

#[inline]
fn q2(uv: [f64; 2]) -> (i64, i64) {
    (
        (uv[0] * 10000.0).round() as i64,
        (uv[1] * 10000.0).round() as i64,
    )
}

#[inline]
fn tri_uv_signed_area(uv: [[f64; 2]; 3]) -> f64 {
    let du1 = uv[1][0] - uv[0][0];
    let dv1 = uv[1][1] - uv[0][1];
    let du2 = uv[2][0] - uv[0][0];
    let dv2 = uv[2][1] - uv[0][1];
    du1 * dv2 - dv1 * du2
}

/// Slice 34: each triangle's UVs as the atlas charts `pm`, when the atlas would unwrap some chart
/// afresh (a lathe's narrow neck, unwrapped as revolved strips); `None` when every chart keeps the
/// part's own UVs. Each re-unwrapped chart is moved clear of the others in UV space, so a deformer
/// that carries these UVs onto its result keeps the same seams. A dent made after the shape no
/// longer counts as revolved, so without this its neck fell back to the raw, stretched UVs.
pub(crate) fn charted_uvs(pm: &PartMesh) -> Option<Vec<[[f64; 2]; 3]>> {
    let charts = extract_part_charts(0, pm);
    if charts.iter().all(|c| c.override_uvs.is_none()) {
        return None;
    }
    let mut out: Vec<[[f64; 2]; 3]> = pm.triangles.iter().map(|t| t.uv).collect();
    for (k, c) in charts.iter().enumerate() {
        if let Some(ov) = &c.override_uvs {
            let shift = 64.0 * (k + 1) as f64;
            for (i, &ti) in c.tri_indices.iter().enumerate() {
                if let Some(uv) = ov.get(i) {
                    out[ti] = [[uv[0][0] + shift, uv[0][1]], [uv[1][0] + shift, uv[1][1]], [uv[2][0] + shift, uv[2][1]]];
                }
            }
        }
    }
    Some(out)
}

/// Partition a `PartMesh`'s triangles into non-overlapping UV charts along hard edges & UV seams.
fn extract_part_charts(rep_mesh_idx: usize, pm: &PartMesh) -> Vec<RawChart> {
    let n = pm.triangles.len();
    if n == 0 {
        return Vec::new();
    }

    // Slice 24: all the cards of a card part share one square chart of strand cells.
    if let Some(sheet) = crate::cards::mesh_sheet(pm) {
        return vec![RawChart {
            rep_mesh_idx,
            tri_indices: (0..n).collect(),
            override_uvs: None,
            u_min: 0.0,
            v_min: 0.0,
            u_max: 1.0,
            v_max: 1.0,
            width_m: 1.0,
            height_m: 1.0,
            density_scale: sheet.chart_m,
            is_buried: false,
            is_canonical_head: false,
        }];
    }

    // Use the general unwrapper whenever analytic UVs were lost (`facet`, `split`, `reduce`).
    // Analytic UVs stay the first choice wherever they exist.
    if pm.needs_general_unwrap {
        // Slice 71 (F1): person body meshes carry canonical subdivided face-map UVs on all head
        // triangles (`pm.head_tri_mask`). Pack the entire head as ONE seamless canonical UV island
        // occupying ~25% of the packed atlas, while unwrapping the remaining body normally.
        if pm.head_tri_mask.len() == n && pm.head_tri_mask.iter().any(|&b| b) {
            let mut head_tris = Vec::new();
            let mut head_uvs = Vec::new();
            let mut body_orig_idx = Vec::new();
            let mut body_tris = Vec::new();
            for (ti, tri) in pm.triangles.iter().enumerate() {
                if pm.head_tri_mask[ti] {
                    head_tris.push(ti);
                    head_uvs.push(tri.uv);
                } else {
                    body_orig_idx.push(ti);
                    body_tris.push(tri.clone());
                }
            }
            let unwrapped_body = crate::unwrap::unwrap_triangles(&body_tris);
            let mut charts: Vec<RawChart> = Vec::with_capacity(unwrapped_body.charts.len() + 1);
            let mut body_area = 0.0_f64;
            for uc in unwrapped_body.charts {
                let d_scale = if uc.is_buried {
                    BURIED_CHART_DENSITY_SCALE
                } else {
                    1.0
                };
                body_area += (uc.width_m * d_scale) * (uc.height_m * d_scale);
                let orig_tris: Vec<usize> = uc
                    .tri_indices
                    .into_iter()
                    .map(|local_i| body_orig_idx[local_i])
                    .collect();
                charts.push(RawChart {
                    rep_mesh_idx,
                    tri_indices: orig_tris,
                    override_uvs: Some(uc.tri_uvs),
                    u_min: uc.u_min,
                    v_min: uc.v_min,
                    u_max: uc.u_max,
                    v_max: uc.v_max,
                    width_m: uc.width_m,
                    height_m: uc.height_m,
                    density_scale: d_scale,
                    is_buried: uc.is_buried,
                    is_canonical_head: false,
                });
            }
            // Size the canonical `[0, 1]²` head island so `head_px_area / atlas_px_area ≈ 0.25`.
            let head_side_m = (0.36 * body_area).sqrt().max(0.18);
            charts.push(RawChart {
                rep_mesh_idx,
                tri_indices: head_tris,
                override_uvs: Some(head_uvs),
                u_min: 0.0,
                v_min: 0.0,
                u_max: 1.0,
                v_max: 1.0,
                width_m: 1.0,
                height_m: 1.0,
                density_scale: head_side_m,
                is_buried: false,
                is_canonical_head: true,
            });
            return charts;
        }
        let unwrapped = crate::unwrap::unwrap_part_mesh(pm);
        return unwrapped
            .charts
            .into_iter()
            .map(|uc| RawChart {
                rep_mesh_idx,
                tri_indices: uc.tri_indices,
                override_uvs: Some(uc.tri_uvs),
                u_min: uc.u_min,
                v_min: uc.v_min,
                u_max: uc.u_max,
                v_max: uc.v_max,
                width_m: uc.width_m,
                height_m: uc.height_m,
                density_scale: if uc.is_buried {
                    BURIED_CHART_DENSITY_SCALE
                } else {
                    1.0
                },
                is_buried: uc.is_buried,
                is_canonical_head: false,
            })
            .collect();
    }

    // Build adjacency across shared (3D + UV) edges.
    // Seams already encoded in analytic UVs (such as cylinder/lathe back seam at -Z) do NOT share
    // UV edge endpoints, so they stay cleanly split without cutting across visible faces.
    type EdgeKey = (
        (i64, i64, i64),
        (i64, i64, i64),
        (i64, i64),
        (i64, i64),
    );
    let mut edge_map: HashMap<EdgeKey, Vec<usize>> = HashMap::with_capacity(n * 2);
    for (ti, tri) in pm.triangles.iter().enumerate() {
        for e in 0..3 {
            let i0 = e;
            let i1 = (e + 1) % 3;
            let p0 = q3(tri.v[i0]);
            let p1 = q3(tri.v[i1]);
            let u0 = q2(tri.uv[i0]);
            let u1 = q2(tri.uv[i1]);
            let key = if (p0, u0) <= (p1, u1) {
                (p0, p1, u0, u1)
            } else {
                (p1, p0, u1, u0)
            };
            edge_map.entry(key).or_default().push(ti);
        }
    }

    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    // Allow curved strips (12+ sides: 30 deg turn -> cos 0.866; 8 sides: 45 deg -> cos 0.707)
    // to stay as one continuous strip chart while hard 90 deg box/cap edges (cos ~ 0) split cleanly.
    // Cloth parts carry an exact non-overlapping flat-pattern UV, so keep front/back faces unified across folds.
    let is_cloth_part = pm
        .soft_meta
        .as_ref()
        .is_some_and(|sm| sm.kind == crate::settle::SoftKind::Cloth);
    let normal_cos_thresh: f64 = if is_cloth_part { -0.25 } else { 0.65 };

    for tris_on_edge in edge_map.values() {
        if tris_on_edge.len() < 2 {
            continue;
        }
        for i in 0..tris_on_edge.len() {
            let a = tris_on_edge[i];
            let ta = &pm.triangles[a];
            let sign_a = tri_uv_signed_area(ta.uv);
            for &b in &tris_on_edge[(i + 1)..] {
                let tb = &pm.triangles[b];
                if ta.normal.dot(tb.normal) < normal_cos_thresh {
                    continue;
                }
                let sign_b = tri_uv_signed_area(tb.uv);
                if is_cloth_part && (sign_a.abs() <= 1e-10 || sign_b.abs() <= 1e-10) {
                    continue;
                }
                if sign_a.abs() > 1e-10 && sign_b.abs() > 1e-10 && (sign_a * sign_b) < 0.0 {
                    continue;
                }
                adj[a].push(b);
                adj[b].push(a);
            }
        }
    }

    let mut visited = vec![false; n];
    let mut charts: Vec<RawChart> = Vec::new();
    let mut queue: Vec<usize> = Vec::new();
    let mut detached_single_tris: Vec<usize> = Vec::new();

    for start in 0..n {
        if visited[start] {
            continue;
        }
        visited[start] = true;
        queue.clear();
        queue.push(start);
        let mut comp: Vec<usize> = Vec::new();
        let mut head = 0;
        while head < queue.len() {
            let cur = queue[head];
            head += 1;
            comp.push(cur);
            for &nbr in &adj[cur] {
                if !visited[nbr] {
                    visited[nbr] = true;
                    queue.push(nbr);
                }
            }
        }
        comp.sort_unstable();

        // Collect detached single-triangle cone/cap facets whose analytic UV is stretched (> 1.45x)
        // so sibling cone-tip wedges sharing the same 3D apex point merge into one seamless polar
        // sector chart instead of fragmenting into 1-triangle charts.
        if comp.len() == 1 && chart_world_stretch(pm, &comp, None) > 1.45 {
            detached_single_tris.push(comp[0]);
            continue;
        }

        // Check if this connected component's UV projection wraps/self-overlaps (rare, e.g. on
        // a heavily displaced mesh whose box-projected faces folded over each other). If we detect
        // a UV bounding box dramatically smaller than total 2D triangle area, split by triangle.
        let mut u_min = f64::INFINITY;
        let mut v_min = f64::INFINITY;
        let mut u_max = f64::NEG_INFINITY;
        let mut v_max = f64::NEG_INFINITY;
        let mut sum_uv_area = 0.0_f64;
        for &ti in &comp {
            let uv = pm.triangles[ti].uv;
            for c in uv {
                u_min = u_min.min(c[0]);
                v_min = v_min.min(c[1]);
                u_max = u_max.max(c[0]);
                v_max = v_max.max(c[1]);
            }
            sum_uv_area += 0.5 * tri_uv_signed_area(uv).abs();
        }
        let bbox_area = ((u_max - u_min) * (v_max - v_min)).max(1e-12);
        if comp.len() > 2 && sum_uv_area > bbox_area * 1.15 {
            // Self-overlapping UV island: split into planar face groups by dominant normal sign.
            let mut sub_groups: HashMap<i8, Vec<usize>> = HashMap::new();
            for &ti in &comp {
                let n = pm.triangles[ti].normal;
                let ax = n.x.abs();
                let ay = n.y.abs();
                let az = n.z.abs();
                let bucket = if az >= ax && az >= ay {
                    if n.z >= 0.0 { 1 } else { -1 }
                } else if ax >= ay {
                    if n.x >= 0.0 { 2 } else { -2 }
                } else if n.y >= 0.0 {
                    3
                } else {
                    -3
                };
                sub_groups.entry(bucket).or_default().push(ti);
            }
            let mut keys: Vec<i8> = sub_groups.keys().copied().collect();
            keys.sort_unstable();
            for k in keys {
                let sub = sub_groups.remove(&k).unwrap();
                charts.extend(make_raw_charts(rep_mesh_idx, pm, sub));
            }
        } else {
            charts.extend(make_raw_charts(rep_mesh_idx, pm, comp));
        }
    }

    if !detached_single_tris.is_empty() {
        // Group detached stretched cone-tip triangles sharing a common 3D apex vertex (>= 3 tris).
        let mut vert_counts: HashMap<(i64, i64, i64), Vec<usize>> = HashMap::new();
        for &ti in &detached_single_tris {
            for &v in &pm.triangles[ti].v {
                vert_counts.entry(q3(v)).or_default().push(ti);
            }
        }
        let mut fan_keys: Vec<((i64, i64, i64), Vec<usize>)> = vert_counts
            .into_iter()
            .filter(|(_, list)| list.len() >= 3)
            .collect();
        fan_keys.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));

        let mut consumed: std::collections::HashSet<usize> = std::collections::HashSet::new();
        for (_, mut fan_tris) in fan_keys {
            fan_tris.retain(|ti| !consumed.contains(ti));
            fan_tris.sort_unstable();
            fan_tris.dedup();
            if fan_tris.len() >= 3 {
                for &ti in &fan_tris {
                    consumed.insert(ti);
                }
                charts.extend(make_raw_charts(rep_mesh_idx, pm, fan_tris));
            }
        }
        for &ti in &detached_single_tris {
            if !consumed.contains(&ti) {
                charts.extend(make_raw_charts(rep_mesh_idx, pm, vec![ti]));
            }
        }
    }

    charts
}

pub(crate) fn chart_world_stretch(pm: &PartMesh, tri_indices: &[usize], uvs: Option<&[[[f64; 2]; 3]]>) -> f64 {
    let mut max_s = 1.0_f64;
    for (local_i, &ti) in tri_indices.iter().enumerate() {
        let tri = &pm.triangles[ti];
        let dp1 = tri.v[1].sub(tri.v[0]);
        let dp2 = tri.v[2].sub(tri.v[0]);
        let world_area = 0.5 * dp1.cross(dp2).length();
        if world_area < 1.5e-4 {
            continue;
        }
        let uv = match uvs {
            Some(ov) => ov[local_i],
            None => tri.uv,
        };
        let du1 = uv[1][0] - uv[0][0];
        let dv1 = uv[1][1] - uv[0][1];
        let du2 = uv[2][0] - uv[0][0];
        let dv2 = uv[2][1] - uv[0][1];
        let det = du1 * dv2 - dv1 * du2;
        if det.abs() < 1e-10 {
            continue;
        }
        let inv_det = 1.0 / det;
        let dp_du = dp1.scale(dv2 * inv_det).sub(dp2.scale(dv1 * inv_det));
        let dp_dv = dp2.scale(du1 * inv_det).sub(dp1.scale(du2 * inv_det));
        let a = dp_du.length_sq();
        let b = dp_du.dot(dp_dv);
        let c = dp_dv.length_sq();
        let trace = a + c;
        let disc = ((a - c) * (a - c) + 4.0 * b * b).sqrt();
        let lam_max = (0.5 * (trace + disc)).max(1e-12);
        let lam_min = (0.5 * (trace - disc)).max(1e-12);
        let s_max = lam_max.sqrt();
        let s_min = lam_min.sqrt();
        let stretch = (s_max / s_min).max(s_max).max(1.0 / s_min);
        if stretch > max_s {
            max_s = stretch;
        }
    }
    max_s
}

/// If a cylindrical lathe strip tapers strongly (causing > 1.45x UV stretch near the narrow end),
/// re-project it as a world-scale conical sector so circumferential texel density stays ~1:1.
fn try_conical_unwrap(
    pm: &PartMesh,
    tri_indices: &[usize],
    u_min: f64,
    u_max: f64,
    v_min: f64,
    v_max: f64,
) -> Option<Vec<[[f64; 2]; 3]>> {
    let orig_stretch = chart_world_stretch(pm, tri_indices, None);
    if orig_stretch <= 1.45 {
        return None;
    }
    let u_span = u_max - u_min;
    let v_span = v_max - v_min;
    if u_span < 1e-4 || v_span < 1e-4 {
        return None;
    }

    // Estimate true 3D perimeter at v_min and v_max from horizontal ring edges (|dv| ~ 0).
    let v_tol = (v_span * 0.02).max(1e-4);
    let mut sum_p0 = 0.0_f64;
    let mut cnt_p0 = 0_usize;
    let mut sum_p1 = 0.0_f64;
    let mut cnt_p1 = 0_usize;
    for &ti in tri_indices {
        let tri = &pm.triangles[ti];
        for e in 0..3 {
            let a = e;
            let b = (e + 1) % 3;
            let du = (tri.uv[b][0] - tri.uv[a][0]).abs();
            let dv = (tri.uv[b][1] - tri.uv[a][1]).abs();
            if du < 1e-5 || dv > 1e-4 {
                continue;
            }
            let vm = 0.5 * (tri.uv[a][1] + tri.uv[b][1]);
            let d_world = tri.v[b].sub(tri.v[a]).length();
            let perim = d_world * (u_span / du);
            if (vm - v_min).abs() <= v_tol {
                sum_p0 += perim;
                cnt_p0 += 1;
            } else if (vm - v_max).abs() <= v_tol {
                sum_p1 += perim;
                cnt_p1 += 1;
            }
        }
    }
    // Also detect pointed apex poles at v_min or v_max (r = 0, where horizontal edges vanish).
    let end_is_apex = |target_v: f64| -> bool {
        let mut first: Option<Vec3> = None;
        let mut count = 0_usize;
        for &ti in tri_indices {
            let tri = &pm.triangles[ti];
            for k in 0..3 {
                if (tri.uv[k][1] - target_v).abs() <= v_tol {
                    count += 1;
                    match first {
                        None => first = Some(tri.v[k]),
                        Some(p0) => {
                            if tri.v[k].sub(p0).length() > 1e-4 {
                                return false;
                            }
                        }
                    }
                }
            }
        }
        count >= 3
    };

    let r0 = if cnt_p0 > 0 {
        (sum_p0 / (cnt_p0 as f64)) / (2.0 * std::f64::consts::PI)
    } else if end_is_apex(v_min) {
        0.0
    } else {
        return None;
    };
    let r1 = if cnt_p1 > 0 {
        (sum_p1 / (cnt_p1 as f64)) / (2.0 * std::f64::consts::PI)
    } else if end_is_apex(v_max) {
        0.0
    } else {
        return None;
    };
    let dr = (r0 - r1).abs();
    if dr < 1e-4 || dr >= v_span * 1.05 {
        return None;
    }

    let slope = (dr / v_span).min(0.995);
    let alpha = (2.0 * std::f64::consts::PI * slope).min(2.0 * std::f64::consts::PI * 0.99);
    let tapers_up = r0 > r1;
    let s_narrow = r0.min(r1) / slope;
    let s_wide = s_narrow + v_span;

    let mut new_uvs = Vec::with_capacity(tri_indices.len());
    for &ti in tri_indices {
        let tri = &pm.triangles[ti];
        let mut out = [[0.0_f64; 2]; 3];
        for k in 0..3 {
            let theta = ((tri.uv[k][0] - u_min) / u_span) * alpha;
            let dv = tri.uv[k][1] - v_min;
            if tapers_up {
                let s = (s_wide - dv).max(0.0);
                out[k] = [s * theta.sin(), -s * theta.cos()];
            } else {
                let s = (s_narrow + dv).max(0.0);
                out[k] = [s * theta.sin(), s * theta.cos()];
            }
        }
        new_uvs.push(out);
    }

    let new_stretch = chart_world_stretch(pm, tri_indices, Some(&new_uvs));
    if new_stretch + 0.05 < orig_stretch {
        Some(new_uvs)
    } else {
        None
    }
}

pub(crate) fn build_raw_chart_with_uvs(
    rep_mesh_idx: usize,
    pm: &PartMesh,
    tri_indices: Vec<usize>,
    override_uvs: Option<Vec<[[f64; 2]; 3]>>,
) -> RawChart {
    let mut u_min = f64::INFINITY;
    let mut v_min = f64::INFINITY;
    let mut u_max = f64::NEG_INFINITY;
    let mut v_max = f64::NEG_INFINITY;
    if let Some(ref ov) = override_uvs {
        for tri_uv in ov {
            for c in tri_uv {
                u_min = u_min.min(c[0]);
                v_min = v_min.min(c[1]);
                u_max = u_max.max(c[0]);
                v_max = v_max.max(c[1]);
            }
        }
    } else {
        for &ti in &tri_indices {
            for c in pm.triangles[ti].uv {
                u_min = u_min.min(c[0]);
                v_min = v_min.min(c[1]);
                u_max = u_max.max(c[0]);
                v_max = v_max.max(c[1]);
            }
        }
    }
    let width_m = (u_max - u_min).max(1e-3);
    let height_m = (v_max - v_min).max(1e-3);
    let is_buried = pm.bounds.max.y > 0.0
        && !tri_indices.is_empty()
        && tri_indices
            .iter()
            .all(|&ti| crate::unwrap::is_triangle_buried(&pm.triangles[ti]));
    RawChart {
        rep_mesh_idx,
        tri_indices,
        override_uvs,
        u_min,
        v_min,
        u_max: u_min + width_m,
        v_max: v_min + height_m,
        width_m,
        height_m,
        density_scale: if is_buried {
            BURIED_CHART_DENSITY_SCALE
        } else {
            1.0
        },
        is_buried,
        is_canonical_head: false,
    }
}

/// Partition a strongly varying revolved strip (e.g., an apple, sphere, narrow-necked vase, loaf, or
/// skull lathe whose ends narrow towards the axis) into pole/conical sectors and local-radius
/// cylindrical bands so every triangle stays below ~1.35x UV stretch without geometric seams.
fn try_revolved_polar_unwrap(
    rep_mesh_idx: usize,
    pm: &PartMesh,
    tri_indices: &[usize],
    u_min: f64,
    u_max: f64,
    v_min: f64,
    v_max: f64,
    orig_stretch: f64,
) -> Option<Vec<RawChart>> {
    let u_span = u_max - u_min;
    let v_span = v_max - v_min;
    if u_span < 1e-4 || v_span < 1e-4 || tri_indices.len() < 6 {
        return None;
    }

    // Collect quantized ring v-levels and estimate true 3D radius at each ring from horizontal edges.
    let mut ring_r_sum: HashMap<i64, (f64, usize)> = HashMap::new();
    let mut ring_pts: HashMap<i64, Vec<Vec3>> = HashMap::new();
    for &ti in tri_indices {
        let tri = &pm.triangles[ti];
        for k in 0..3 {
            let vk = (tri.uv[k][1] * 10000.0).round() as i64;
            ring_pts.entry(vk).or_default().push(tri.v[k]);
        }
        for e in 0..3 {
            let a = e;
            let b = (e + 1) % 3;
            let du = (tri.uv[b][0] - tri.uv[a][0]).abs();
            let dv = (tri.uv[b][1] - tri.uv[a][1]).abs();
            if du < 1e-5 || dv > 2e-4 {
                continue;
            }
            let vm = 0.5 * (tri.uv[a][1] + tri.uv[b][1]);
            let vk = (vm * 10000.0).round() as i64;
            let d_world = tri.v[b].sub(tri.v[a]).length();
            let r = (d_world * (u_span / du)) / (2.0 * std::f64::consts::PI);
            let entry = ring_r_sum.entry(vk).or_insert((0.0, 0));
            entry.0 += r;
            entry.1 += 1;
        }
    }

    let mut v_keys: Vec<i64> = ring_pts.keys().copied().collect();
    v_keys.sort_unstable();
    if v_keys.len() < 3 {
        return None;
    }

    // Merge nearly coincident v-levels within 0.2 mm
    let mut levels: Vec<(f64, f64)> = Vec::new(); // (v, radius)
    for vk in v_keys {
        let v_val = (vk as f64) * 1e-4;
        let r_val = if let Some(&(sum, cnt)) = ring_r_sum.get(&vk) {
            sum / (cnt as f64)
        } else if let Some(pts) = ring_pts.get(&vk) {
            // Check if all vertices at this v collapse to a pole apex (r == 0)
            let p0 = pts[0];
            let max_d = pts
                .iter()
                .map(|p| p.sub(p0).length())
                .fold(0.0_f64, f64::max);
            if max_d < 5e-4 {
                0.0
            } else {
                continue;
            }
        } else {
            continue;
        };
        if let Some(last) = levels.last_mut() {
            if (v_val - last.0).abs() < 3e-4 {
                last.1 = 0.5 * (last.1 + r_val);
                continue;
            }
        }
        levels.push((v_val, r_val));
    }

    if levels.len() < 3 {
        return None;
    }

    let r_max = levels.iter().map(|l| l.1).fold(0.0_f64, f64::max);
    let r_min = levels.iter().map(|l| l.1).fold(f64::INFINITY, f64::min);
    // Require genuine radius variation (a constant-radius twisted cylinder has r_min ~ r_max and must NOT match).
    if r_max < 1e-4 || r_min / r_max >= 0.72 {
        return None;
    }

    let n_bands = levels.len() - 1;
    let mut band_tris: Vec<Vec<usize>> = vec![Vec::new(); n_bands];
    for &ti in tri_indices {
        let tri = &pm.triangles[ti];
        let v_mid = (tri.uv[0][1] + tri.uv[1][1] + tri.uv[2][1]) / 3.0;
        // Find band containing v_mid
        let mut bi = n_bands - 1;
        for b in 0..n_bands {
            if v_mid <= levels[b + 1].0 + 1e-5 {
                bi = b;
                break;
            }
        }
        band_tris[bi].push(ti);
    }

    // Group adjacent bands into charts:
    // - Bands touching a narrow end (r < 0.22 * r_other) or strongly tapering (r_hi / r_lo > 1.75)
    //   use exact isometric conical/polar sector projection.
    // - Adjacent bands with compatible radii (r_hi / r_lo <= 1.72) merge into one cylindrical band
    //   with geometric-mean circumference (stretch <= sqrt(1.72) ~ 1.31x).
    #[derive(Clone, Copy)]
    enum GroupMode {
        Conical { v0: f64, v1: f64, r0: f64, r1: f64 },
        Cylindrical { r_ref: f64 },
    }
    let mut groups: Vec<(Vec<usize>, GroupMode)> = Vec::new();
    let mut b = 0_usize;
    while b < n_bands {
        let (v0, r0) = levels[b];
        let (v1, r1) = levels[b + 1];
        let r_lo = r0.min(r1);
        let r_hi = r0.max(r1);
        let is_pole_or_steep = r_lo < 1e-5 || (r_hi / r_lo.max(1e-6)) > 1.72;
        if is_pole_or_steep {
            // Extend monotonic conical run only while slope stays close so sector stays low-stretch
            let mut end_b = b;
            let slope0 = (r1 - r0) / (v1 - v0).max(1e-6);
            while end_b + 1 < n_bands {
                let (nv0, nr0) = levels[end_b + 1];
                let (nv1, nr1) = levels[end_b + 2];
                let nslope = (nr1 - nr0) / (nv1 - nv0).max(1e-6);
                let n_lo = nr0.min(nr1);
                let n_hi = nr0.max(nr1);
                let n_steep = n_lo < 1e-5 || (n_hi / n_lo.max(1e-6)) > 1.72;
                if n_steep && slope0 * nslope > 0.0 && (nslope - slope0).abs() <= 0.35 * slope0.abs().max(0.2) {
                    end_b += 1;
                } else {
                    break;
                }
            }
            let mut tris = Vec::new();
            for k in b..=end_b {
                tris.extend_from_slice(&band_tris[k]);
            }
            if !tris.is_empty() {
                groups.push((
                    tris,
                    GroupMode::Conical {
                        v0: levels[b].0,
                        v1: levels[end_b + 1].0,
                        r0: levels[b].1,
                        r1: levels[end_b + 1].1,
                    },
                ));
            }
            b = end_b + 1;
        } else {
            let mut end_b = b;
            let mut g_min = r_lo;
            let mut g_max = r_hi;
            while end_b + 1 < n_bands {
                let (_, nr0) = levels[end_b + 1];
                let (_, nr1) = levels[end_b + 2];
                let cand_min = g_min.min(nr0).min(nr1);
                let cand_max = g_max.max(nr0).max(nr1);
                if cand_min > 1e-5 && (cand_max / cand_min) <= 1.72 {
                    g_min = cand_min;
                    g_max = cand_max;
                    end_b += 1;
                } else {
                    break;
                }
            }
            let mut tris = Vec::new();
            for k in b..=end_b {
                tris.extend_from_slice(&band_tris[k]);
            }
            if !tris.is_empty() {
                let r_ref = (g_min * g_max).sqrt().max(1e-5);
                groups.push((tris, GroupMode::Cylindrical { r_ref }));
            }
            b = end_b + 1;
        }
    }

    if groups.is_empty() {
        return None;
    }

    let mut out_charts = Vec::with_capacity(groups.len());
    let mut worst_new_stretch = 1.0_f64;

    for (tris, mode) in groups {
        let mut new_uvs = Vec::with_capacity(tris.len());
        match mode {
            GroupMode::Conical { v0, v1, r0, r1 } => {
                let dv_span = (v1 - v0).max(1e-6);
                let dr = (r1 - r0).abs();
                if dr < 1e-6 {
                    // Fallback to local cylindrical
                    let circ = 2.0 * std::f64::consts::PI * r0.max(1e-5);
                    for &ti in &tris {
                        let tri = &pm.triangles[ti];
                        let mut out = [[0.0; 2]; 3];
                        for k in 0..3 {
                            out[k] = [
                                ((tri.uv[k][0] - u_min) / u_span) * circ,
                                tri.uv[k][1],
                            ];
                        }
                        new_uvs.push(out);
                    }
                } else {
                    let slope = (dr / dv_span).min(0.995);
                    let alpha = (2.0 * std::f64::consts::PI * slope)
                        .min(2.0 * std::f64::consts::PI * 0.99);
                    let tapers_up = r0 > r1;
                    let s_narrow = r0.min(r1) / slope;
                    let s_wide = s_narrow + dv_span;
                    for &ti in &tris {
                        let tri = &pm.triangles[ti];
                        let mut out = [[0.0; 2]; 3];
                        for k in 0..3 {
                            let theta = ((tri.uv[k][0] - u_min) / u_span) * alpha;
                            let dv = (tri.uv[k][1] - v0).clamp(0.0, dv_span);
                            let s = if tapers_up {
                                (s_wide - dv).max(0.0)
                            } else {
                                (s_narrow + dv).max(0.0)
                            };
                            out[k] = if tapers_up {
                                [s * theta.sin(), -s * theta.cos()]
                            } else {
                                [s * theta.sin(), s * theta.cos()]
                            };
                        }
                        new_uvs.push(out);
                    }
                }
            }
            GroupMode::Cylindrical { r_ref } => {
                let circ = 2.0 * std::f64::consts::PI * r_ref;
                for &ti in &tris {
                    let tri = &pm.triangles[ti];
                    let mut out = [[0.0; 2]; 3];
                    for k in 0..3 {
                        out[k] = [
                            ((tri.uv[k][0] - u_min) / u_span) * circ,
                            tri.uv[k][1],
                        ];
                    }
                    new_uvs.push(out);
                }
            }
        }
        let st = chart_world_stretch(pm, &tris, Some(&new_uvs));
        worst_new_stretch = worst_new_stretch.max(st);
        out_charts.push(build_raw_chart_with_uvs(rep_mesh_idx, pm, tris, Some(new_uvs)));
    }

    if worst_new_stretch + 0.05 < orig_stretch {
        Some(out_charts)
    } else {
        None
    }
}

/// Split a stretched faceted/bevelled/tapered chart (such as a bevelled box's corner triangles or
/// slanted bevel strips whose cardinal box-projection foreshortened by sqrt(2)..sqrt(3)) into
/// flat planar groups projected onto their own exact 1:1 world-scale orthonormal planes.
fn try_planar_bevel_unwrap(
    rep_mesh_idx: usize,
    pm: &PartMesh,
    tri_indices: &[usize],
    orig_stretch: f64,
) -> Option<Vec<RawChart>> {
    use crate::scene::PartKind;
    if pm.is_displaced
        || !matches!(
            pm.part_kind,
            PartKind::Box | PartKind::Extrude | PartKind::Wall | PartKind::Merged
        )
    {
        return None;
    }

    // Group triangles by quantized face normal (exact flat planes stay grouped together).
    let mut groups: HashMap<(i32, i32, i32), Vec<usize>> = HashMap::new();
    for &ti in tri_indices {
        let n = pm.triangles[ti].normal;
        let key = (
            (n.x * 50.0).round() as i32,
            (n.y * 50.0).round() as i32,
            (n.z * 50.0).round() as i32,
        );
        groups.entry(key).or_default().push(ti);
    }

    let mut keys: Vec<(i32, i32, i32)> = groups.keys().copied().collect();
    keys.sort_unstable();

    let mut out_charts = Vec::with_capacity(keys.len());
    let mut worst_new = 1.0_f64;

    for key in keys {
        let tris = groups.remove(&key).unwrap();
        let g_orig = chart_world_stretch(pm, &tris, None);
        if g_orig <= 1.45 {
            worst_new = worst_new.max(g_orig);
            out_charts.push(build_raw_chart_with_uvs(rep_mesh_idx, pm, tris, None));
            continue;
        }
        // Compute average unit normal for this flat facet group and orthonormal basis `(t1, t2)`
        let mut n_sum = Vec3::ZERO;
        for &ti in &tris {
            n_sum = n_sum.add(pm.triangles[ti].normal);
        }
        let n = if n_sum.length_sq() > 1e-12 {
            n_sum.normalize()
        } else {
            pm.triangles[tris[0]].normal
        };
        let ref_up = if n.y.abs() < 0.9 {
            Vec3::new(0.0, 1.0, 0.0)
        } else {
            Vec3::new(1.0, 0.0, 0.0)
        };
        let t1 = ref_up.cross(n).normalize();
        let t2 = n.cross(t1).normalize();

        let mut ov = Vec::with_capacity(tris.len());
        for &ti in &tris {
            let tri = &pm.triangles[ti];
            ov.push([
                [tri.v[0].dot(t1), tri.v[0].dot(t2)],
                [tri.v[1].dot(t1), tri.v[1].dot(t2)],
                [tri.v[2].dot(t1), tri.v[2].dot(t2)],
            ]);
        }
        let st = chart_world_stretch(pm, &tris, Some(&ov));
        worst_new = worst_new.max(st);
        out_charts.push(build_raw_chart_with_uvs(rep_mesh_idx, pm, tris, Some(ov)));
    }

    if worst_new + 0.05 < orig_stretch {
        // Slice 35: fold bevel strips and corners onto their neighbour faces.
        Some(crate::texels_bevel::fold_bevel_charts(rep_mesh_idx, pm, out_charts))
    } else {
        None
    }
}

fn make_raw_charts(rep_mesh_idx: usize, pm: &PartMesh, tri_indices: Vec<usize>) -> Vec<RawChart> {
    let mut u_min = f64::INFINITY;
    let mut v_min = f64::INFINITY;
    let mut u_max = f64::NEG_INFINITY;
    let mut v_max = f64::NEG_INFINITY;
    for &ti in &tri_indices {
        for c in pm.triangles[ti].uv {
            u_min = u_min.min(c[0]);
            v_min = v_min.min(c[1]);
            u_max = u_max.max(c[0]);
            v_max = v_max.max(c[1]);
        }
    }

    let orig_stretch = chart_world_stretch(pm, &tri_indices, None);
    if orig_stretch <= 1.45 {
        return vec![build_raw_chart_with_uvs(rep_mesh_idx, pm, tri_indices, None)];
    }

    if let Some(ov) = try_conical_unwrap(pm, &tri_indices, u_min, u_max, v_min, v_max) {
        if chart_world_stretch(pm, &tri_indices, Some(&ov)) <= 1.45 {
            return vec![build_raw_chart_with_uvs(rep_mesh_idx, pm, tri_indices, Some(ov))];
        }
    }

    if let Some(revolved) = try_revolved_polar_unwrap(
        rep_mesh_idx,
        pm,
        &tri_indices,
        u_min,
        u_max,
        v_min,
        v_max,
        orig_stretch,
    ) {
        return revolved;
    }

    if let Some(planar) = try_planar_bevel_unwrap(rep_mesh_idx, pm, &tri_indices, orig_stretch) {
        return planar;
    }

    if let Some(ov) = try_conical_unwrap(pm, &tri_indices, u_min, u_max, v_min, v_max) {
        return vec![build_raw_chart_with_uvs(rep_mesh_idx, pm, tri_indices, Some(ov))];
    }

    vec![build_raw_chart_with_uvs(rep_mesh_idx, pm, tri_indices, None)]
}

/// Slice 35: the uniform density (px/m at weight 1) `scene` packs to on a `size` px sheet, without
/// building UVs, tangents or metrics (the sheet-size search for `texel_density=`).
pub(crate) fn packed_density(scene: &SceneMesh, size: u32, gutter_px: u32) -> Result<f64, String> {
    let copy_groups = build_copy_groups(scene);
    let hidden = crate::texels_charts::HiddenFaces::for_scene(scene, &copy_groups);
    let mut raw_charts: Vec<RawChart> = Vec::new();
    for group in &copy_groups {
        let pm = &scene.meshes[group.rep_mesh_idx];
        let mut part_charts = extract_part_charts(group.rep_mesh_idx, pm);
        crate::texels_charts::adjust_charts(scene, group, &mut part_charts, &hidden);
        raw_charts.extend(part_charts);
    }
    if raw_charts.is_empty() {
        return Ok(0.0);
    }
    let (ppm, _) = pack_charts_uniform(&raw_charts, size, gutter_px)?;
    Ok(ppm)
}

// ---------------------------------------------------------------------------
// Deterministic MaxRects Best-Short-Side-Fit (BSSF) 2D bin packer
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
struct Rect {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

#[derive(Debug, Clone, Copy)]
struct Placement {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    rotated: bool,
}

struct MaxRectsBin {
    free: Vec<Rect>,
}

impl MaxRectsBin {
    fn new(w: u32, h: u32) -> Self {
        Self {
            free: vec![Rect { x: 0, y: 0, w, h }],
        }
    }

    fn insert(&mut self, rw: u32, rh: u32) -> Option<(u32, u32, bool)> {
        let mut best_score1 = u32::MAX;
        let mut best_score2 = u32::MAX;
        let mut best_pos: Option<(u32, u32, u32, u32, bool)> = None;

        for r in &self.free {
            // Try upright
            if rw <= r.w && rh <= r.h {
                let left_x = r.w - rw;
                let left_y = r.h - rh;
                let short_side = left_x.min(left_y);
                let long_side = left_x.max(left_y);
                if (short_side, long_side, r.y, r.x) < (best_score1, best_score2, best_pos.map_or(u32::MAX, |p| p.1), best_pos.map_or(u32::MAX, |p| p.0)) {
                    best_score1 = short_side;
                    best_score2 = long_side;
                    best_pos = Some((r.x, r.y, rw, rh, false));
                }
            }
            // Try rotated 90 deg
            if rw != rh && rh <= r.w && rw <= r.h {
                let left_x = r.w - rh;
                let left_y = r.h - rw;
                let short_side = left_x.min(left_y);
                let long_side = left_x.max(left_y);
                if (short_side, long_side, r.y, r.x) < (best_score1, best_score2, best_pos.map_or(u32::MAX, |p| p.1), best_pos.map_or(u32::MAX, |p| p.0)) {
                    best_score1 = short_side;
                    best_score2 = long_side;
                    best_pos = Some((r.x, r.y, rh, rw, true));
                }
            }
        }

        let (px, py, pw, ph, rot) = best_pos?;
        let used = Rect {
            x: px,
            y: py,
            w: pw,
            h: ph,
        };

        let mut i = 0;
        let mut new_rects = Vec::new();
        while i < self.free.len() {
            let f = self.free[i];
            if rects_intersect(f, used) {
                self.free.swap_remove(i);
                if used.x > f.x && used.x < f.x + f.w {
                    new_rects.push(Rect {
                        x: f.x,
                        y: f.y,
                        w: used.x - f.x,
                        h: f.h,
                    });
                }
                if used.x + used.w < f.x + f.w {
                    new_rects.push(Rect {
                        x: used.x + used.w,
                        y: f.y,
                        w: (f.x + f.w) - (used.x + used.w),
                        h: f.h,
                    });
                }
                if used.y > f.y && used.y < f.y + f.h {
                    new_rects.push(Rect {
                        x: f.x,
                        y: f.y,
                        w: f.w,
                        h: used.y - f.y,
                    });
                }
                if used.y + used.h < f.y + f.h {
                    new_rects.push(Rect {
                        x: f.x,
                        y: used.y + used.h,
                        w: f.w,
                        h: (f.y + f.h) - (used.y + used.h),
                    });
                }
            } else {
                i += 1;
            }
        }
        self.free.extend(new_rects);
        self.prune_contained();
        Some((px, py, rot))
    }

    fn prune_contained(&mut self) {
        let mut i = 0;
        while i < self.free.len() {
            let mut contained = false;
            for j in 0..self.free.len() {
                if i != j && rect_contains(self.free[j], self.free[i]) {
                    contained = true;
                    break;
                }
            }
            if contained {
                self.free.swap_remove(i);
            } else {
                i += 1;
            }
        }
    }
}

#[inline]
fn rects_intersect(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.w && a.x + a.w > b.x && a.y < b.y + b.h && a.y + a.h > b.y
}

#[inline]
fn rect_contains(outer: Rect, inner: Rect) -> bool {
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.x + inner.w <= outer.x + outer.w
        && inner.y + inner.h <= outer.y + outer.h
}

/// Fast deterministic Skyline Bottom-Left 2D bin packer (`O(charts * skyline_len)`).
/// Used for high chart counts (> 120) so assets with 500–2,000 charts pack in a few milliseconds
/// while maintaining high packing efficiency.
struct SkylineBin {
    bin_w: u32,
    bin_h: u32,
    /// `(x, y, width)` horizontal segments covering `[0, bin_w)` left-to-right.
    skyline: Vec<(u32, u32, u32)>,
}

impl SkylineBin {
    fn new(w: u32, h: u32) -> Self {
        Self {
            bin_w: w,
            bin_h: h,
            skyline: vec![(0, 0, w)],
        }
    }

    #[inline]
    fn fits_at(&self, idx: usize, w: u32, h: u32) -> Option<u32> {
        let x = self.skyline[idx].0;
        if x + w > self.bin_w {
            return None;
        }
        let mut width_left = w;
        let mut i = idx;
        let mut max_y = self.skyline[idx].1;
        while width_left > 0 {
            let seg = self.skyline[i];
            if seg.1 > max_y {
                max_y = seg.1;
            }
            if max_y + h > self.bin_h {
                return None;
            }
            if seg.2 >= width_left {
                width_left = 0;
            } else {
                width_left -= seg.2;
                i += 1;
                if i >= self.skyline.len() {
                    return None;
                }
            }
        }
        Some(max_y)
    }

    fn insert(&mut self, rw: u32, rh: u32) -> Option<(u32, u32, bool)> {
        let mut best_top = u32::MAX;
        let mut best_w = u32::MAX;
        let mut best_idx = 0_usize;
        let mut best_x = 0_u32;
        let mut best_y = 0_u32;
        let mut best_pw = 0_u32;
        let mut best_ph = 0_u32;
        let mut best_rot = false;
        let mut found = false;

        for i in 0..self.skyline.len() {
            let seg_w = self.skyline[i].2;
            if let Some(y) = self.fits_at(i, rw, rh) {
                let top = y + rh;
                if (top, seg_w, self.skyline[i].0) < (best_top, best_w, best_x) || !found {
                    found = true;
                    best_top = top;
                    best_w = seg_w;
                    best_idx = i;
                    best_x = self.skyline[i].0;
                    best_y = y;
                    best_pw = rw;
                    best_ph = rh;
                    best_rot = false;
                }
            }
            if rw != rh {
                if let Some(y) = self.fits_at(i, rh, rw) {
                    let top = y + rw;
                    if (top, seg_w, self.skyline[i].0) < (best_top, best_w, best_x) || !found {
                        found = true;
                        best_top = top;
                        best_w = seg_w;
                        best_idx = i;
                        best_x = self.skyline[i].0;
                        best_y = y;
                        best_pw = rh;
                        best_ph = rw;
                        best_rot = true;
                    }
                }
            }
        }

        if !found {
            return None;
        }

        let new_seg = (best_x, best_y + best_ph, best_pw);
        self.skyline.insert(best_idx, new_seg);

        let right_edge = best_x + best_pw;
        let i = best_idx + 1;
        while i < self.skyline.len() {
            let cur = self.skyline[i];
            if cur.0 < right_edge {
                let shrink = right_edge - cur.0;
                if cur.2 <= shrink {
                    self.skyline.remove(i);
                } else {
                    self.skyline[i].0 += shrink;
                    self.skyline[i].2 -= shrink;
                    break;
                }
            } else {
                break;
            }
        }

        // Merge adjacent skyline nodes with identical height.
        let mut m = 0;
        while m + 1 < self.skyline.len() {
            if self.skyline[m].1 == self.skyline[m + 1].1 {
                self.skyline[m].2 += self.skyline[m + 1].2;
                self.skyline.remove(m + 1);
            } else {
                m += 1;
            }
        }

        Some((best_x, best_y, best_rot))
    }
}

fn try_pack(
    charts: &[RawChart],
    order: &[usize],
    ppm: f64,
    atlas_size: u32,
    gutter_px: u32,
) -> Option<Vec<Placement>> {
    let half_g = gutter_px / 2;
    let usable = atlas_size.checked_sub(gutter_px)?;
    let use_skyline = charts.len() > 120;
    let mut maxrects = if use_skyline {
        None
    } else {
        Some(MaxRectsBin::new(usable, usable))
    };
    let mut skyline = if use_skyline {
        Some(SkylineBin::new(usable, usable))
    } else {
        None
    };
    let mut out = vec![
        Placement {
            x: 0,
            y: 0,
            w: 0,
            h: 0,
            rotated: false,
        };
        charts.len()
    ];

    for &idx in order {
        let c = &charts[idx];
        let chart_ppm = ppm * c.density_scale;
        // Allocate exact (w_m * chart_ppm) + 1 px so the 0.5 px inner texel-center inset keeps exact
        // uniform texel density even on narrow bevel strips without artificial compression.
        let iw = ((c.width_m * chart_ppm).ceil() as u32 + 1).max(2);
        let ih = ((c.height_m * chart_ppm).ceil() as u32 + 1).max(2);
        let pw = iw + gutter_px;
        let ph = ih + gutter_px;
        if pw > usable && ph > usable {
            return None;
        }
        let (rx, ry, rotated) = if let Some(ref mut sb) = skyline {
            sb.insert(pw, ph)?
        } else {
            maxrects.as_mut().unwrap().insert(pw, ph)?
        };
        let (final_w, final_h) = if rotated { (ih, iw) } else { (iw, ih) };
        out[idx] = Placement {
            x: rx + half_g,
            y: ry + half_g,
            w: final_w,
            h: final_h,
            rotated,
        };
    }

    Some(out)
}

fn pack_charts_uniform(
    charts: &[RawChart],
    atlas_size: u32,
    gutter_px: u32,
) -> Result<(f64, Vec<Placement>), String> {
    // Sort deterministically by effective max(width, height) descending, then effective area, then index.
    let mut order: Vec<usize> = (0..charts.len()).collect();
    order.sort_by(|&a, &b| {
        let ca = &charts[a];
        let cb = &charts[b];
        let wa = ca.width_m * ca.density_scale;
        let ha = ca.height_m * ca.density_scale;
        let wb = cb.width_m * cb.density_scale;
        let hb = cb.height_m * cb.density_scale;
        let ma = wa.max(ha);
        let mb = wb.max(hb);
        mb.total_cmp(&ma)
            .then_with(|| (wb * hb).total_cmp(&(wa * ha)))
            .then_with(|| a.cmp(&b))
    });

    let total_area_m2: f64 = charts
        .iter()
        .map(|c| (c.width_m * c.density_scale) * (c.height_m * c.density_scale))
        .sum::<f64>()
        .max(1e-6);
    let max_dim_m: f64 = charts
        .iter()
        .map(|c| (c.width_m * c.density_scale).max(c.height_m * c.density_scale))
        .fold(1e-4_f64, f64::max);

    let usable = atlas_size.saturating_sub(gutter_px * 2).max(16) as f64;
    let hi_area = ((usable * usable) / total_area_m2).sqrt();
    let hi_dim = usable / max_dim_m;
    let mut hi = hi_area.min(hi_dim).max(2.0);
    let mut lo = 0.5_f64;

    // Guarantee `lo` fits even for huge chart counts.
    let mut best = try_pack(charts, &order, lo, atlas_size, gutter_px);
    while best.is_none() && lo > 0.01 {
        lo *= 0.5;
        best = try_pack(charts, &order, lo, atlas_size, gutter_px);
    }

    // Fallback if chart count is so enormous that even minimum 2px + gutter exceeds atlas_size:
    // shrink gutter down to 2 px only in that pathological case.
    let effective_gutter = if best.is_some() {
        gutter_px
    } else {
        best = try_pack(charts, &order, 0.01, atlas_size, 2);
        if best.is_none() {
            return Err(format!(
                "atlas: could not pack {} charts into {atlas_size}x{atlas_size} atlas",
                charts.len()
            ));
        }
        2
    };

    let mut best_ppm = lo;
    let mut best_places = best.unwrap();

    for _ in 0..10 {
        let mid = 0.5 * (lo + hi);
        if let Some(places) = try_pack(charts, &order, mid, atlas_size, effective_gutter) {
            best_ppm = mid;
            best_places = places;
            lo = mid;
        } else {
            hi = mid;
        }
    }

    // Center the packed chart bounding box when buried charts were compacted so all 4 atlas
    // borders carry balanced dilation margins (leaving non-sunk assets byte-for-byte unchanged).
    if charts.iter().any(|c| c.is_buried) && !best_places.is_empty() {
        let half_g = effective_gutter / 2;
        let max_x = best_places
            .iter()
            .map(|p| p.x + p.w)
            .max()
            .unwrap_or(0);
        let max_y = best_places
            .iter()
            .map(|p| p.y + p.h)
            .max()
            .unwrap_or(0);
        let slack_x = atlas_size.saturating_sub(half_g).saturating_sub(max_x);
        let slack_y = atlas_size.saturating_sub(half_g).saturating_sub(max_y);
        let shift_x = slack_x / 2;
        let shift_y = slack_y / 2;
        if shift_x > 0 || shift_y > 0 {
            for p in &mut best_places {
                p.x += shift_x;
                p.y += shift_y;
            }
        }
    }

    Ok((best_ppm, best_places))
}

// ---------------------------------------------------------------------------
// MikkTSpace tangent generation (exact glTF 2.0 / Godot / Blender convention)
// ---------------------------------------------------------------------------

struct MikktMesh<'a> {
    pm: &'a PartMesh,
    uvs: &'a [[[f64; 2]; 3]],
    out: Vec<[[f32; 4]; 3]>,
}

impl Geometry for MikktMesh<'_> {
    fn num_faces(&self) -> usize {
        self.pm.triangles.len()
    }

    fn num_vertices_of_face(&self, _face: usize) -> usize {
        3
    }

    fn position(&self, face: usize, vert: usize) -> [f32; 3] {
        let v = self.pm.triangles[face].v[vert];
        [v.x as f32, v.y as f32, v.z as f32]
    }

    fn normal(&self, face: usize, vert: usize) -> [f32; 3] {
        let n = if self.pm.is_smooth {
            self.pm.triangles[face].v_normals[vert]
        } else {
            self.pm.triangles[face].normal
        };
        [n.x as f32, n.y as f32, n.z as f32]
    }

    fn tex_coord(&self, face: usize, vert: usize) -> [f32; 2] {
        let uv = self.uvs[face][vert];
        [uv[0] as f32, uv[1] as f32]
    }

    fn set_tangent_encoded(&mut self, tangent: [f32; 4], face: usize, vert: usize) {
        self.out[face][vert] = tangent;
    }
}

/// Compute unit-length MikkTSpace tangents `[tx, ty, tz, sign]` for every triangle corner of `pm`.
pub fn compute_mikktspace_tangents(pm: &PartMesh, uvs: &[[[f64; 2]; 3]]) -> Vec<[[f32; 4]; 3]> {
    let mut ctx = MikktMesh {
        pm,
        uvs,
        out: vec![[[0.0_f32; 4]; 3]; pm.triangles.len()],
    };
    let _ = mikktspace::generate_tangents(&mut ctx);

    // Ensure every corner has a finite, strictly unit-length tangent orthogonal to its normal
    // and sign strictly +1.0 or -1.0 (handles degenerate pole triangles gracefully).
    for (ti, tri) in pm.triangles.iter().enumerate() {
        for k in 0..3 {
            let n = if pm.is_smooth {
                tri.v_normals[k]
            } else {
                tri.normal
            };
            let nf = [n.x as f32, n.y as f32, n.z as f32];
            let raw = ctx.out[ti][k];
            let mut tx = raw[0];
            let mut ty = raw[1];
            let mut tz = raw[2];
            let sign = if raw[3] < 0.0 { -1.0_f32 } else { 1.0_f32 };

            // Orthonormalize against N
            let dot = tx * nf[0] + ty * nf[1] + tz * nf[2];
            tx -= nf[0] * dot;
            ty -= nf[1] * dot;
            tz -= nf[2] * dot;
            let len = (tx * tx + ty * ty + tz * tz).sqrt();
            if len.is_finite() && len > 1e-4 {
                ctx.out[ti][k] = [tx / len, ty / len, tz / len, sign];
            } else {
                let fallback = fallback_tangent(nf);
                ctx.out[ti][k] = [fallback[0], fallback[1], fallback[2], 1.0];
            }
        }
    }
    ctx.out
}

#[inline]
fn fallback_tangent(n: [f32; 3]) -> [f32; 3] {
    let up = if n[1].abs() < 0.9 {
        [0.0_f32, 1.0, 0.0]
    } else {
        [1.0_f32, 0.0, 0.0]
    };
    let tx = up[1] * n[2] - up[2] * n[1];
    let ty = up[2] * n[0] - up[0] * n[2];
    let tz = up[0] * n[1] - up[1] * n[0];
    let len = (tx * tx + ty * ty + tz * tz).sqrt().max(1e-8);
    [tx / len, ty / len, tz / len]
}

// ---------------------------------------------------------------------------
// Per-part UV stretch & texel density measurement
// ---------------------------------------------------------------------------

fn compute_part_uv_metrics(
    scene: &SceneMesh,
    world_chart_uvs: &[Vec<[[f64; 2]; 3]>],
    part_chart_counts: &[usize],
    target_ppm: f64,
) -> Vec<PartUvMetrics> {
    let mut out = Vec::with_capacity(scene.meshes.len());

    for (mi, pm) in scene.meshes.iter().enumerate() {
        let mut world_area_sum = 0.0_f64;
        let mut uv_m2_area_sum = 0.0_f64;
        let mut max_stretch = 1.0_f64;

        let skip_buried = pm.bounds.max.y > 0.0 && pm.bounds.min.y < crate::unwrap::BURIED_Y_THRESHOLD;
        // Slice 24: cards share their strand cells by design; they have no stretch or density
        // of their own to report.
        let is_cards = crate::cards::is_card_mesh(pm);
        for (ti, tri) in pm.triangles.iter().enumerate() {
            if is_cards || (skip_buried && crate::unwrap::is_triangle_buried(tri)) {
                continue;
            }
            let dp1 = tri.v[1].sub(tri.v[0]);
            let dp2 = tri.v[2].sub(tri.v[0]);
            let world_area = 0.5 * dp1.cross(dp2).length();
            if world_area <= 1e-8 {
                continue;
            }
            world_area_sum += world_area;

            let uv = world_chart_uvs[mi][ti];
            let du1 = uv[1][0] - uv[0][0];
            let dv1 = uv[1][1] - uv[0][1];
            let du2 = uv[2][0] - uv[0][0];
            let dv2 = uv[2][1] - uv[0][1];
            let det = du1 * dv2 - dv1 * du2;
            let uv_area = 0.5 * det.abs();
            uv_m2_area_sum += uv_area;

            // Ignore tiny bevel/chamfer sliver triangles (< 1.5e-4 m^2); real bend/twist/displace
            // stretch shows up on main faces. Measured in world-metre chart UV space so stretch
            // is 100% invariant across bake qualities (draft/standard/final).
            if world_area < 1.5e-4 || det.abs() < 1e-10 {
                continue;
            }
            let inv_det = 1.0 / det;
            let dp_du = dp1.scale(dv2 * inv_det).sub(dp2.scale(dv1 * inv_det));
            let dp_dv = dp2.scale(du1 * inv_det).sub(dp1.scale(du2 * inv_det));
            let a = dp_du.length_sq();
            let b = dp_du.dot(dp_dv);
            let c = dp_dv.length_sq();
            let trace = a + c;
            let disc = ((a - c) * (a - c) + 4.0 * b * b).sqrt();
            let lam_max = (0.5 * (trace + disc)).max(1e-12);
            let lam_min = (0.5 * (trace - disc)).max(1e-12);
            let s_max = lam_max.sqrt(); // world metres per UV metre (max axis)
            let s_min = lam_min.sqrt(); // world metres per UV metre (min axis)

            let aniso = s_max / s_min;
            let scale_stretch = s_max.max(1.0 / s_min.max(1e-6));
            let stretch = aniso.max(scale_stretch);
            if stretch > max_stretch {
                max_stretch = stretch;
            }
        }

        let ppm = if world_area_sum > 1e-9 {
            (uv_m2_area_sum / world_area_sum).sqrt() * target_ppm
        } else {
            target_ppm
        } * pm.texels.density_factor();
        out.push(PartUvMetrics {
            mesh_idx: mi,
            part_name: pm.name.clone(),
            texel_density_ppm: ppm,
            max_stretch,
            world_area_m2: world_area_sum,
            charts: part_chart_counts.get(mi).copied().unwrap_or(0),
        });
    }

    out
}
