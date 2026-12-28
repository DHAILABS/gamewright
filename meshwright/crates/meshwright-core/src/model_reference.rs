//! Slice 25: a reference model to fit (`mw.reference(...)`) and the model import check image.
//!
//! The reference is drawn as a ghost (tinted fill plus outline) over every view tile of the sheet
//! with the sheet's own cameras, and its silhouette is compared with the asset's per view
//! (intersection over union in a frame holding both, so a reference larger than the asset is
//! measured whole even where the sheet's frame clips its ghost).

use serde::Serialize;

use crate::math::{Aabb, Vec3};
use crate::model_import::{analyze_model, ImportedModel, ModelAnalysis};
use crate::render::{draw_text, RenderedImage, SceneFrame};
use crate::scene::SceneMesh;

/// Ghost colour (sRGB), chosen to read over wood, stone, paint and the light studio backdrop.
pub const GHOST_RGB: [u8; 3] = [0, 168, 214];
const GHOST_FILL: f32 = 0.26;
const GHOST_LINE: f32 = 0.9;
const SHEET_TILE: usize = 512;
const METRIC_RES: usize = 256;

/// The five fixed sheet views (label, column, row) shared by every style's sheet.
pub const SHEET_VIEWS: [(&str, usize, usize); 5] = [
    ("front left", 0, 0),
    ("front", 1, 0),
    ("left", 2, 0),
    ("back right", 0, 1),
    ("top", 1, 1),
];

/// Reference triangles placed in asset space.
#[derive(Debug, Clone)]
pub struct ReferenceMesh {
    pub name: String,
    pub tris: Vec<[Vec3; 3]>,
}

impl ReferenceMesh {
    pub fn bounds(&self) -> Option<Aabb> {
        let pts: Vec<Vec3> = self.tris.iter().flat_map(|t| *t).collect();
        if pts.is_empty() {
            None
        } else {
            Some(Aabb::from_points(&pts))
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Proj {
    Persp { tan_half: f64 },
    Ortho { half: f64 },
}

#[derive(Debug, Clone, Copy)]
struct Cam {
    eye: Vec3,
    forward: Vec3,
    right: Vec3,
    up: Vec3,
    proj: Proj,
}

impl Cam {
    fn perspective(frame: &SceneFrame, az_deg: f64, el_deg: f64) -> Self {
        let az = az_deg.to_radians();
        let el = el_deg.to_radians();
        let dir = Vec3::new(el.cos() * az.sin(), el.sin(), el.cos() * az.cos());
        let eye = frame.target.add(dir.scale(frame.distance));
        let forward = frame.target.sub(eye).normalize();
        let right = forward.cross(Vec3::new(0.0, 1.0, 0.0)).normalize();
        let up = right.cross(forward).normalize();
        Self {
            eye,
            forward,
            right,
            up,
            proj: Proj::Persp {
                tan_half: frame.tan_half_fov,
            },
        }
    }

    fn ortho(frame: &SceneFrame, forward: Vec3, right: Vec3, up: Vec3) -> Self {
        Self {
            eye: frame.target.sub(forward.scale(frame.distance)),
            forward,
            right,
            up,
            proj: Proj::Ortho {
                half: frame.ortho_half_extent,
            },
        }
    }

    fn for_view(frame: &SceneFrame, view: &str) -> Self {
        match view {
            "front" => Self::ortho(
                frame,
                Vec3::new(0.0, 0.0, -1.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
            ),
            "left" => Self::ortho(
                frame,
                Vec3::new(-1.0, 0.0, 0.0),
                Vec3::new(0.0, 0.0, -1.0),
                Vec3::new(0.0, 1.0, 0.0),
            ),
            "top" => Self::ortho(
                frame,
                Vec3::new(0.0, -1.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 0.0, -1.0),
            ),
            "back right" => Self::perspective(frame, 215.0, 30.0),
            _ => Self::perspective(frame, 35.0, 30.0),
        }
    }

    fn project(&self, p: Vec3, w: f64, h: f64) -> Option<(f64, f64)> {
        let rel = p.sub(self.eye);
        let cz = rel.dot(self.forward);
        let cx = rel.dot(self.right);
        let cy = rel.dot(self.up);
        let (nx, ny) = match self.proj {
            Proj::Persp { tan_half } => {
                if cz <= 1e-4 {
                    return None;
                }
                (cx / cz / tan_half, cy / cz / tan_half)
            }
            Proj::Ortho { half } => (cx / half, cy / half),
        };
        Some(((nx + 1.0) * 0.5 * w, (1.0 - ny) * 0.5 * h))
    }
}

/// Frame of the same kind the sheet uses (30 degree field of view, 1.12 margin) around points.
fn frame_from_points(points: &[Vec3]) -> SceneFrame {
    let b = Aabb::from_points(points);
    let target = b.center();
    let mut r2 = 0.0_f64;
    for p in points {
        r2 = r2.max(p.sub(target).length_sq());
    }
    let radius = r2.sqrt().max(0.05);
    let half_fov = 15.0_f64.to_radians();
    let tan_half_fov = half_fov.tan();
    let distance = (radius / half_fov.sin()) * 1.12;
    SceneFrame {
        target,
        radius,
        distance,
        tan_half_fov,
        ortho_half_extent: distance * tan_half_fov,
    }
}

/// Fill a coverage mask (`w * h`, values 0 or 1) with every triangle's projection.
fn rasterize_mask<'a>(tris: impl Iterator<Item = &'a [Vec3; 3]>, cam: &Cam, w: usize, h: usize) -> Vec<u8> {
    let mut mask = vec![0u8; w * h];
    let wf = w as f64;
    let hf = h as f64;
    for t in tris {
        let (Some(a), Some(b), Some(c)) = (
            cam.project(t[0], wf, hf),
            cam.project(t[1], wf, hf),
            cam.project(t[2], wf, hf),
        ) else {
            continue;
        };
        let area = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
        if area.abs() < 1e-12 {
            continue;
        }
        let (b, c) = if area > 0.0 { (b, c) } else { (c, b) };
        let min_x = a.0.min(b.0).min(c.0).floor().max(0.0) as i64;
        let max_x = a.0.max(b.0).max(c.0).ceil().min(wf - 1.0) as i64;
        let min_y = a.1.min(b.1).min(c.1).floor().max(0.0) as i64;
        let max_y = a.1.max(b.1).max(c.1).ceil().min(hf - 1.0) as i64;
        if min_x > max_x || min_y > max_y {
            continue;
        }
        let edge = |p: (f64, f64), q: (f64, f64), x: f64, y: f64| (q.0 - p.0) * (y - p.1) - (q.1 - p.1) * (x - p.0);
        for py in min_y..=max_y {
            let y = py as f64 + 0.5;
            let row = py as usize * w;
            for px in min_x..=max_x {
                let x = px as f64 + 0.5;
                if edge(a, b, x, y) >= 0.0 && edge(b, c, x, y) >= 0.0 && edge(c, a, x, y) >= 0.0 {
                    mask[row + px as usize] = 1;
                }
            }
        }
    }
    mask
}

fn scene_tris(scene: &SceneMesh) -> impl Iterator<Item = &[Vec3; 3]> {
    scene.meshes.iter().flat_map(|m| m.triangles.iter().map(|t| &t.v))
}

#[derive(Debug, Clone, Serialize)]
pub struct ReferenceViewOverlap {
    pub view: String,
    pub overlap: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReferenceReport {
    pub name: String,
    /// Intersection over union of the asset's and the reference's silhouettes, per view.
    pub overlap: Vec<ReferenceViewOverlap>,
    /// Mean of the five views.
    pub overlap_mean: f64,
    /// Lowest view.
    pub overlap_min: f64,
    pub worst_view: String,
    pub reference_size_m: [f64; 3],
    pub asset_size_m: [f64; 3],
    /// Asset size divided by reference size along X, Y, Z.
    pub size_ratio: [f64; 3],
    /// True when part of the ghost falls outside the sheet's frame (the frame follows the asset).
    pub ghost_clipped: bool,
}

fn r4(x: f64) -> f64 {
    let r = (x * 10_000.0).round() / 10_000.0;
    if r == 0.0 {
        0.0
    } else {
        r
    }
}

/// Measure silhouette overlap between the built asset and the reference in all five views.
pub fn measure_reference(scene: &SceneMesh, reference: &ReferenceMesh) -> ReferenceReport {
    let mut pts: Vec<Vec3> = scene_tris(scene).flat_map(|t| *t).collect();
    let asset_pts = pts.len();
    pts.extend(reference.tris.iter().flat_map(|t| *t));
    let frame = frame_from_points(&pts);
    let mut overlap = Vec::new();
    for (view, _, _) in SHEET_VIEWS {
        let cam = Cam::for_view(&frame, view);
        let a = rasterize_mask(scene_tris(scene), &cam, METRIC_RES, METRIC_RES);
        let b = rasterize_mask(reference.tris.iter(), &cam, METRIC_RES, METRIC_RES);
        let mut inter = 0usize;
        let mut uni = 0usize;
        for (x, y) in a.iter().zip(b.iter()) {
            if *x == 1 && *y == 1 {
                inter += 1;
            }
            if *x == 1 || *y == 1 {
                uni += 1;
            }
        }
        let iou = if uni == 0 { 0.0 } else { inter as f64 / uni as f64 };
        overlap.push(ReferenceViewOverlap {
            view: view.to_string(),
            overlap: r4(iou),
        });
    }
    let mean = overlap.iter().map(|o| o.overlap).sum::<f64>() / overlap.len() as f64;
    let (worst_view, min) = overlap
        .iter()
        .fold((String::new(), f64::INFINITY), |acc, o| {
            if o.overlap < acc.1 {
                (o.view.clone(), o.overlap)
            } else {
                acc
            }
        });
    let size_of = |p: &[Vec3]| -> [f64; 3] {
        if p.is_empty() {
            return [0.0; 3];
        }
        let (x, y, z) = Aabb::from_points(p).size();
        [r4(x), r4(y), r4(z)]
    };
    let asset_size = size_of(&pts[..asset_pts]);
    let ref_size = size_of(&pts[asset_pts..]);
    let ratio = |i: usize| if ref_size[i] > 1e-9 { r4(asset_size[i] / ref_size[i]) } else { 0.0 };

    // Is the ghost clipped by the sheet's (asset-only) frame?
    let ghost_clipped = {
        let sheet_frame = frame_from_points(&pts[..asset_pts.max(1).min(pts.len())]);
        let ref_pts = &pts[asset_pts..];
        let mut clipped = false;
        if asset_pts > 0 {
            'outer: for (view, _, _) in SHEET_VIEWS {
                let cam = Cam::for_view(&sheet_frame, view);
                for p in ref_pts {
                    match cam.project(*p, 1.0, 1.0) {
                        Some((x, y)) if (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y) => {}
                        _ => {
                            clipped = true;
                            break 'outer;
                        }
                    }
                }
            }
        }
        clipped
    };

    ReferenceReport {
        name: reference.name.clone(),
        overlap,
        overlap_mean: r4(mean),
        overlap_min: r4(if min.is_finite() { min } else { 0.0 }),
        worst_view,
        reference_size_m: ref_size,
        asset_size_m: asset_size,
        size_ratio: [ratio(0), ratio(1), ratio(2)],
        ghost_clipped,
    }
}

/// Ghost the reference over one tile of `img` at pixel offset (`x0`, `y0`), `size` pixels square.
fn ghost_tile(img: &mut RenderedImage, x0: usize, y0: usize, size: usize, cam: &Cam, reference: &ReferenceMesh, label: Option<&str>) {
    // 2x supersampled coverage gives soft edges.
    let ss = 2;
    let hi = rasterize_mask(reference.tris.iter(), cam, size * ss, size * ss);
    let w = img.width as usize;
    let h = img.height as usize;
    let mut cov = vec![0.0_f32; size * size];
    for y in 0..size {
        for x in 0..size {
            let mut s = 0u32;
            for dy in 0..ss {
                for dx in 0..ss {
                    s += hi[(y * ss + dy) * size * ss + x * ss + dx] as u32;
                }
            }
            cov[y * size + x] = s as f32 / (ss * ss) as f32;
        }
    }
    let inside = |x: i64, y: i64| -> f32 {
        if x < 0 || y < 0 || x >= size as i64 || y >= size as i64 {
            0.0
        } else {
            cov[y as usize * size + x as usize]
        }
    };
    for y in 0..size {
        for x in 0..size {
            let c = cov[y * size + x];
            // Outline: inside pixels with an outside neighbour (1.5 px wide).
            let mut edge = 0.0_f32;
            if c > 0.0 {
                let (xi, yi) = (x as i64, y as i64);
                let mn = inside(xi - 1, yi).min(inside(xi + 1, yi)).min(inside(xi, yi - 1)).min(inside(xi, yi + 1));
                edge = (c - mn).clamp(0.0, 1.0);
                if c < 1.0 {
                    edge = edge.max(c);
                }
            }
            let a = (GHOST_FILL * c).max(GHOST_LINE * edge);
            if a <= 0.0 {
                continue;
            }
            let px = x0 + x;
            let py = y0 + y;
            if px >= w || py >= h {
                continue;
            }
            let i = (py * w + px) * 3;
            for k in 0..3 {
                let base = img.rgb[i + k] as f32;
                img.rgb[i + k] = (base + (GHOST_RGB[k] as f32 - base) * a).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    if let Some(text) = label {
        let ty = y0 + size.saturating_sub(22);
        crate::render::draw_rect_fill(&mut img.rgb, w, h, x0 + 6, ty - 3, text.len() * 8 + 8, 16, [255, 255, 255]);
        draw_text(&mut img.rgb, w, h, x0 + 10, ty, text, 1, GHOST_RGB);
    }
}

/// Draw the reference ghost onto a sheet image whose first columns follow the standard layout.
pub fn apply_reference_to_sheet(
    sheet: &mut RenderedImage,
    scene: &SceneMesh,
    moved: Option<&SceneMesh>,
    reference: &ReferenceMesh,
    report: &ReferenceReport,
) {
    let frame = SceneFrame::from_scenes(scene, moved, 30.0, 1.12);
    let mut views: Vec<(&str, usize, usize, &str)> = SHEET_VIEWS.iter().map(|(v, c, r)| (*v, *c, *r, *v)).collect();
    if moved.is_some() {
        views.push(("front left", 3, 0, "moved: front left"));
        views.push(("left", 3, 1, "moved: left"));
    }
    for (view, col, row, key) in views {
        if (col + 1) * SHEET_TILE > sheet.width as usize || (row + 1) * SHEET_TILE > sheet.height as usize {
            continue;
        }
        let cam = Cam::for_view(&frame, view);
        let ov = report.overlap.iter().find(|o| o.view == view).map(|o| o.overlap);
        let label = if key.starts_with("moved") {
            None
        } else {
            ov.map(|o| format!("ref {} overlap {:.2}", reference.name, o))
        };
        ghost_tile(sheet, col * SHEET_TILE, row * SHEET_TILE, SHEET_TILE, &cam, reference, label.as_deref());
    }
}

/// Draw the reference ghost onto the 768 px front-left preview.
pub fn apply_reference_to_view(view: &mut RenderedImage, scene: &SceneMesh, moved: Option<&SceneMesh>, reference: &ReferenceMesh) {
    if view.width != view.height {
        return;
    }
    let frame = SceneFrame::from_scenes(scene, moved, 30.0, 1.12);
    let cam = Cam::for_view(&frame, "front left");
    let size = view.width as usize;
    ghost_tile(view, 0, 0, size, &cam, reference, None);
}

/// Decode an 8-bit RGB or RGBA PNG into a `RenderedImage`.
pub fn decode_png_rgb(bytes: &[u8]) -> Result<RenderedImage, String> {
    let dec = png::Decoder::new(bytes);
    let mut reader = dec.read_info().map_err(|e| format!("png: {e}"))?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).map_err(|e| format!("png: {e}"))?;
    let (w, h) = (info.width, info.height);
    let n = (w as usize) * (h as usize);
    let rgb = match info.color_type {
        png::ColorType::Rgb => buf[..n * 3].to_vec(),
        png::ColorType::Rgba => buf[..n * 4].chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect(),
        other => return Err(format!("png: unsupported colour type {other:?}")),
    };
    Ok(RenderedImage { width: w, height: h, rgb })
}

/// Encode RGB as JPEG at the given quality.
pub fn encode_jpeg(img: &RenderedImage, quality: u8) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let enc = jpeg_encoder::Encoder::new(&mut out, quality);
    enc.encode(&img.rgb, img.width as u16, img.height as u16, jpeg_encoder::ColorType::Rgb)
        .map_err(|e| format!("jpeg: {e}"))?;
    Ok(out)
}

/// Lay a header strip with the import's numbers on top of the model's sheet.
pub fn compose_model_check_image(sheet: &RenderedImage, name: &str, analysis: &ModelAnalysis, scale: f64) -> RenderedImage {
    let header_h = 160usize;
    let w = sheet.width as usize;
    let h = sheet.height as usize + header_h;
    let mut rgb = vec![250u8; w * h * 3];
    rgb[header_h * w * 3..].copy_from_slice(&sheet.rgb);
    let line0 = format!(
        "model {name} ({}): {} triangles, {:.3} x {:.3} x {:.3} in the file",
        analysis.format, analysis.triangles, analysis.size_m[0], analysis.size_m[1], analysis.size_m[2],
    );
    let line1 = format!(
        "scale {} -> {:.3} x {:.3} x {:.3} m (width, height, depth)",
        r4(scale),
        analysis.size_m[0] * scale,
        analysis.size_m[1] * scale,
        analysis.size_m[2] * scale,
    );
    let line2 = format!(
        "open edges {}  non-manifold {}  normals {}  uvs {}  nodes {}",
        analysis.open_edges,
        analysis.nonmanifold_edges,
        if analysis.has_normals { "yes" } else { "no" },
        if analysis.has_uvs { "yes" } else { "no" },
        analysis.nodes.join(", ")
    );
    let line_m = format!(
        "materials {}",
        analysis
            .materials
            .iter()
            .map(|m| format!("{} {}", m.name, m.color))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let line3 = if analysis.problems.is_empty() {
        "problems: none".to_string()
    } else {
        format!(
            "problems: {}",
            analysis
                .problems
                .iter()
                .map(|p| p.code.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    // Shrink the text if a line would not fit at scale 2 (8 px glyphs).
    // Each line at the large font when it fits the width, otherwise at the small one.
    let col3 = if analysis.problems.is_empty() { [40, 130, 60] } else { [190, 60, 40] };
    let lines = [
        (&line0, [30, 34, 40]),
        (&line1, [30, 34, 40]),
        (&line2, [60, 64, 72]),
        (&line_m, [60, 64, 72]),
        (&line3, col3),
    ];
    for (i, (text, colour)) in lines.iter().enumerate() {
        let s = if text.len() * 16 + 24 <= w { 2 } else { 1 };
        draw_text(&mut rgb, w, h, 12, 6 + i * 30 + if s == 1 { 4 } else { 0 }, text, s, *colour);
    }
    RenderedImage {
        width: w as u32,
        height: h as u32,
        rgb,
    }
}

/// Analysis of a model already parsed, re-exported for callers holding only the model.
pub fn analyze(model: &ImportedModel) -> ModelAnalysis {
    analyze_model(model)
}
