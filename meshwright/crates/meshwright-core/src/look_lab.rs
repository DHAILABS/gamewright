use std::f64::consts::PI;
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::look::{LookConfig, LookMeasured, LookReport};
use crate::look_bake::{
    bake_look_texture_set, build_look_outlines, compute_look_measured_from_view,
    render_look_view_measured_room, scene_bounding_radius, ProbeRoom,
};
use crate::material::{BaseMaterial, MaterialSpec};
use crate::math::{Anchor, Color, Vec3};
use crate::pbr::{blit_image, draw_badge_label, draw_label_rgb, PbrCameraKind};
use crate::render::{RenderedImage, SceneFrame};
use crate::scene::{Asset, Part, SceneNode};
use crate::style::BakeQuality;

pub const LOOK_LAB_MAX_CELLS: usize = 36;
pub const LOOK_LAB_CELL_PX: u32 = 256;

/// The neutral studio corner behind the probe: walls just behind the back-left cube.
pub const PROBE_ROOM: ProbeRoom = ProbeRoom {
    half: 0.36,
    far: 0.70,
    height: 0.60,
};

/// Material slot specification for the looks lab probe (up to 3 slots: cube, sphere, cylinder).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProbeMaterialSpec {
    pub base: String,
    pub tint: Option<String>,
    pub wear: f64,
    pub grime: f64,
}

impl ProbeMaterialSpec {
    pub fn from_label(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.starts_with('#') {
            let c = Color::parse(trimmed)
                .map_err(|e| format!("materials: invalid hex colour {raw:?}: {e}"))?;
            return Ok(Self {
                base: "plaster".to_string(),
                tint: Some(c.hex),
                wear: 0.18,
                grime: 0.14,
            });
        }
        let norm = trimmed.to_ascii_lowercase().replace('-', "_");
        // Friendly artist aliases
        let canonical = match norm.as_str() {
            "iron" => "cast_iron",
            "wood" => "oak",
            "stone" => "granite",
            "fabric" => "linen",
            "metal" => "steel",
            other => other,
        };
        let _ = BaseMaterial::parse(canonical)?;
        Ok(Self {
            base: canonical.to_string(),
            tint: None,
            wear: 0.28,
            grime: 0.20,
        })
    }

    pub fn to_material_spec(&self, seed: i64) -> Result<MaterialSpec, String> {
        let base_m = BaseMaterial::parse(&self.base)?;
        let tint_c = match &self.tint {
            Some(h) => Some(Color::parse(h)?),
            None => None,
        };
        MaterialSpec::new(
            base_m,
            tint_c,
            None,
            None,
            self.wear,
            self.grime,
            1.0,
            seed,
        )
    }
}

/// Build the fixed looks-lab still-life probe: a neutral corner room (floor + 2 corner walls)
/// holding a bevelled cube, a smooth sphere, and a short chamfered cylinder wearing up to 3 materials.
pub fn build_probe_asset(materials: &[ProbeMaterialSpec], seed: i64) -> Result<Asset, String> {
    if materials.len() > 3 {
        return Err(format!(
            "materials: looks lab probe supports at most 3 materials (got {})",
            materials.len()
        ));
    }
    let defaults = [
        ProbeMaterialSpec::from_label("oak")?,
        ProbeMaterialSpec::from_label("cast_iron")?,
        ProbeMaterialSpec::from_label("linen")?,
    ];
    let slot = |idx: usize| -> Result<MaterialSpec, String> {
        if let Some(m) = materials.get(idx) {
            m.to_material_spec(seed + idx as i64)
        } else if !materials.is_empty() {
            materials[idx % materials.len()].to_material_spec(seed + idx as i64)
        } else {
            defaults[idx].to_material_spec(seed + idx as i64)
        }
    };

    let mat_cube = slot(0)?;
    let mat_sphere = slot(1)?;
    let mat_cyl = slot(2)?;

    // The corner room (floor and two walls) is not part of the asset: it is the fixed neutral
    // `PROBE_ROOM` backdrop drawn by the renderer, so no look dial restyles it.
    let a_bottom = Anchor::parse("bottom")?;

    // 1. Bevelled cube (back-left)
    let cube = Part::new_box_ex(
        0.34,
        0.34,
        0.34,
        mat_cube.preview_color(),
        None,
        Some(0.022),
        false,
        None,
        None,
        Some("probe_cube".to_string()),
    )?
    .apply_material(mat_cube)
    .place(a_bottom, Vec3::new(-0.14, 0.0, -0.14));

    // 2. Smooth sphere (front-left) built via semicircular lathe
    let sphere_r = 0.165;
    let rings = 14_usize;
    let mut sphere_profile = Vec::with_capacity(rings + 1);
    for i in 0..=rings {
        let theta = -PI * 0.5 + PI * (i as f64) / (rings as f64);
        let rad = (sphere_r * theta.cos()).max(0.0);
        let y = sphere_r * (1.0 + theta.sin());
        sphere_profile.push((rad, y));
    }
    let sphere = Part::new_lathe(
        sphere_profile,
        24,
        vec![mat_sphere.preview_color()],
        None,
        Some("probe_sphere".to_string()),
    )?
    .apply_material(mat_sphere)
    .smooth(60.0)?
    .place(a_bottom, Vec3::new(0.24, 0.0, 0.14));

    // 3. Short chamfered cylinder (front-right)
    let cyl_r = 0.135;
    let cyl_h = 0.25;
    let ch = 0.014;
    let cyl_profile = vec![
        (cyl_r - ch, 0.0),
        (cyl_r, ch),
        (cyl_r, cyl_h - ch),
        (cyl_r - ch, cyl_h),
        (0.0, cyl_h),
    ];
    let cylinder = Part::new_lathe(
        cyl_profile,
        24,
        vec![mat_cyl.preview_color()],
        None,
        Some("probe_cylinder".to_string()),
    )?
    .apply_material(mat_cyl)
    .smooth(45.0)?
    .place(a_bottom, Vec3::new(-0.14, 0.0, 0.24));

    Asset::new(
        "look_lab_probe".to_string(),
        vec![
            SceneNode::Part(cube),
            SceneNode::Part(sphere),
            SceneNode::Part(cylinder),
        ],
        None,
        None,
    )
}

/// One cell specification for the looks lab grid.
#[derive(Debug, Clone)]
pub struct LookLabCellSpec {
    pub row: usize,
    pub col: usize,
    pub label: String,
    pub look: LookConfig,
}

/// Output JSON entry for one rendered looks-lab cell.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LookLabCellReport {
    pub index: usize,
    pub row: usize,
    pub col: usize,
    pub label: String,
    pub look: LookReport,
    pub look_measured: LookMeasured,
}

/// Full output of a `look_lab` invocation.
pub struct LookLabOutput {
    pub image: RenderedImage,
    pub cells: Vec<LookLabCellReport>,
    pub rows: usize,
    pub cols: usize,
    pub total_ms: f64,
}

/// Render a looks-lab grid of up to 36 cells on `asset` (either the built-in probe or a custom
/// `subject` script asset), reusing geometry, unwrap, and masks across every cell!
#[allow(clippy::too_many_arguments)]
pub fn render_look_lab_grid(
    asset: &Asset,
    cells: &[LookLabCellSpec],
    rows: usize,
    cols: usize,
    col_headers: Option<&[String]>,
    row_headers: Option<&[String]>,
    cell_px: u32,
    build_seed: i64,
    room: Option<ProbeRoom>,
) -> Result<LookLabOutput, String> {
    if cells.is_empty() {
        return Err("look_lab: at least one look cell is required".to_string());
    }
    if cells.len() > LOOK_LAB_MAX_CELLS {
        return Err(format!(
            "look_lab: requested {} cells, exceeding maximum of {} cells per call",
            cells.len(),
            LOOK_LAB_MAX_CELLS
        ));
    }

    let t0 = Instant::now();
    let quality = BakeQuality::Draft;
    let cam_fl = PbrCameraKind::Perspective {
        azimuth_deg: 35.0,
        elevation_deg: 28.0,
    };

    // Pre-build the default base SceneMesh once when simplify == 0
    let base_scene = asset.build_scene_mesh();
    let margin = if room.is_some() { 1.24 } else { 1.12 };
    let base_frame = SceneFrame::from_scene(&base_scene, 30.0, margin);
    let base_radius = scene_bounding_radius(&base_scene);

    // Always use the unified look renderer across every cell of a looks-lab grid so all tiles
    // share one identical background, floor, camera, and light and reuse the cached atlas masks.
    if let Some(first_simple) = cells.iter().find(|c| c.look.simplify <= 1e-4) {
        let _ = crate::look_bake::get_or_bake_look_masks(
            &base_scene,
            quality.atlas_size(),
            quality.gutter_px(),
            first_simple.look.rounding,
            build_seed,
        );
    }

    // Render every cell cleanly (each cell reuses cached masks!)
    let mut rendered_cells: Vec<(RenderedImage, LookLabCellReport)> =
        Vec::with_capacity(cells.len());

    for (idx, cell) in cells.iter().enumerate() {
        let mut cell_look = cell.look.clone();
        cell_look.exact_legacy = None;
        let (mut img, measured) = if cell_look.simplify <= 1e-4 {
            let (tex_set, _, _) =
                bake_look_texture_set(&base_scene, &cell_look, quality, build_seed, false)?;
            let outlines = build_look_outlines(&base_scene, &cell_look, base_radius, build_seed);
            let out = render_look_view_measured_room(
                &base_scene,
                &tex_set,
                &outlines,
                base_frame,
                cam_fl,
                cell_px,
                cell_px,
                1,
                None,
                &[0.0],
                None,
                room,
            );
            let m = compute_look_measured_from_view(&out, &tex_set, &base_scene);
            (out.image, m)
        } else {
            let (sm, _) = asset.build_scene_mesh_for_look(&cell_look)?;
            let (tex_set, _, _) =
                bake_look_texture_set(&sm, &cell_look, quality, build_seed, false)?;
            let r = scene_bounding_radius(&sm);
            let outlines = build_look_outlines(&sm, &cell_look, r, build_seed);
            // Same camera as every other cell: frame from the unsimplified probe.
            let out = render_look_view_measured_room(
                &sm,
                &tex_set,
                &outlines,
                base_frame,
                cam_fl,
                cell_px,
                cell_px,
                1,
                None,
                &[0.0],
                None,
                room,
            );
            let m = compute_look_measured_from_view(&out, &tex_set, &sm);
            (out.image, m)
        };

        if col_headers.is_none() || row_headers.is_none() {
            draw_badge_label(
                &mut img.rgb,
                cell_px as usize,
                cell_px as usize,
                6,
                6,
                &cell.label,
            );
        }

        let report = LookLabCellReport {
            index: idx,
            row: cell.row,
            col: cell.col,
            label: cell.label.clone(),
            look: cell.look.to_report(),
            look_measured: measured,
        };
        rendered_cells.push((img, report));
    }

    // Compose labelled grid image (with optional sweep axis header bars)
    let top_bar: u32 = if col_headers.is_some() { 30 } else { 0 };
    let left_bar: u32 = if row_headers.is_some() { 132 } else { 0 };
    let sheet_w = left_bar + (cols as u32) * cell_px;
    let sheet_h = top_bar + (rows as u32) * cell_px;
    let mut rgb = vec![34_u8; (sheet_w as usize) * (sheet_h as usize) * 3];

    // Fill header strips with dark slate
    for y in 0..(sheet_h as usize) {
        for x in 0..(sheet_w as usize) {
            if y < top_bar as usize || x < left_bar as usize {
                let p = (y * (sheet_w as usize) + x) * 3;
                rgb[p] = 36;
                rgb[p + 1] = 39;
                rgb[p + 2] = 46;
            }
        }
    }

    if let Some(ch) = col_headers {
        for (c, title) in ch.iter().enumerate().take(cols) {
            let x0 = (left_bar as usize) + c * (cell_px as usize) + 8;
            draw_label_rgb(
                &mut rgb,
                sheet_w as usize,
                sheet_h as usize,
                x0,
                10,
                title,
                [240, 242, 246],
            );
        }
    }
    if let Some(rh) = row_headers {
        for (r, title) in rh.iter().enumerate().take(rows) {
            let y0 = (top_bar as usize) + r * (cell_px as usize) + (cell_px as usize) / 2 - 4;
            draw_label_rgb(
                &mut rgb,
                sheet_w as usize,
                sheet_h as usize,
                8,
                y0,
                title,
                [240, 242, 246],
            );
        }
    }

    let mut cell_reports = Vec::with_capacity(rendered_cells.len());
    for (img, rep) in rendered_cells {
        let ox = (left_bar as usize) + rep.col * (cell_px as usize);
        let oy = (top_bar as usize) + rep.row * (cell_px as usize);
        blit_image(&mut rgb, sheet_w as usize, sheet_h as usize, ox, oy, &img);
        cell_reports.push(rep);
    }

    let total_ms = t0.elapsed().as_secs_f64() * 1000.0;
    Ok(LookLabOutput {
        image: RenderedImage {
            width: sheet_w,
            height: sheet_h,
            rgb,
        },
        cells: cell_reports,
        rows,
        cols,
        total_ms,
    })
}

/// JSON bridge entrypoint for Python/worker/CLI/MCP `look_lab`.
#[allow(clippy::too_many_arguments)]
pub fn run_look_lab_json(
    cells_json: &str,
    rows: usize,
    cols: usize,
    col_headers: Option<&[String]>,
    row_headers: Option<&[String]>,
    materials: &[String],
    subject_asset: Option<&Asset>,
    cell_px: u32,
    build_seed: i64,
) -> Result<(Vec<u8>, String, f64), String> {
    let raw_cells: Vec<serde_json::Value> = serde_json::from_str(cells_json)
        .map_err(|e| format!("look_lab: invalid cells JSON: {e}"))?;
    let mut specs = Vec::with_capacity(raw_cells.len());
    for (i, item) in raw_cells.iter().enumerate() {
        let obj = item
            .as_object()
            .ok_or_else(|| format!("look_lab: cell[{i}] must be a JSON object"))?;
        let row = obj.get("row").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let col = obj.get("col").and_then(|v| v.as_u64()).unwrap_or(i as u64) as usize;
        let label = obj
            .get("label")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let look_val = obj
            .get("look")
            .ok_or_else(|| format!("look_lab: cell[{i}] missing 'look'"))?;
        let look = LookConfig::from_json_value(look_val)?;
        specs.push(LookLabCellSpec {
            row,
            col,
            label,
            look,
        });
    }

    let probe_owned;
    let target_asset: &Asset = match subject_asset {
        Some(a) => a,
        None => {
            let mut mats = Vec::with_capacity(materials.len());
            for m in materials {
                mats.push(ProbeMaterialSpec::from_label(m)?);
            }
            probe_owned = build_probe_asset(&mats, build_seed)?;
            &probe_owned
        }
    };

    let out = render_look_lab_grid(
        target_asset,
        &specs,
        rows,
        cols,
        col_headers,
        row_headers,
        cell_px,
        build_seed,
        subject_asset.is_none().then_some(PROBE_ROOM),
    )?;
    let png = out.image.encode_png()?;
    let cells_out_json = serde_json::to_string(&out.cells)
        .map_err(|e| format!("look_lab: failed to serialize cells: {e}"))?;
    Ok((png, cells_out_json, out.total_ms))
}
