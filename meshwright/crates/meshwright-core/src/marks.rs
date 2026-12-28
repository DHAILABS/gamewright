//! Slice 30: marks in pictures. Numbered pins drawn over the finished sheet and views (as the
//! reference ghost is), with the sheet's own cameras: a filled pin where the marked point is seen,
//! a hollow one where the model hides it (a ray from the point to the camera meets a triangle).
//!
//! A mark stands at a point (glb world coordinates, optionally mid-clip) or at an anchor (a part
//! and a point in its own frame, from `located`), placed on the model as built now.

use serde_json::{json, Value};

use crate::locate::{place_anchor, rest_hit, Anchor, RestHit};
use crate::math::{round4, Aabb, Vec3};
use crate::model_reference::SHEET_VIEWS;
use crate::render::{draw_text, RenderedImage, SceneFrame};
use crate::scene::SceneMesh;

/// Pin colour (sRGB): a red-orange that reads over wood, stone, metal and the light backdrop, and
/// differs from the magenta socket crosses and the cyan reference ghost.
pub const PIN_RGB: [u8; 3] = [232, 52, 28];
const SHEET_TILE: usize = 512;

/// One mark as given.
#[derive(Debug, Clone)]
pub struct MarkInput {
    pub n: usize,
    pub anchor: Option<Anchor>,
    pub point: Option<Vec3>,
    pub normal: Option<Vec3>,
    pub clip: Option<String>,
    pub time: f64,
}

/// One mark placed on the model as built now (rest pose).
#[derive(Debug, Clone)]
pub struct PlacedMark {
    pub n: usize,
    pub hit: RestHit,
    pub part: String,
    pub anchored: bool,
}

/// Place marks: an anchor whose part is still there wins; else the point (carried to rest).
pub fn place_marks(scene: &SceneMesh, marks: &[MarkInput]) -> Vec<Result<PlacedMark, String>> {
    marks
        .iter()
        .map(|m| {
            if let Some(a) = &m.anchor {
                if let Some(hit) = place_anchor(scene, a) {
                    let part = scene.meshes[hit.mesh].name.clone();
                    return Ok(PlacedMark { n: m.n, hit, part, anchored: true });
                }
            }
            let Some(p) = m.point else {
                return Err(match &m.anchor {
                    Some(a) => format!("mark {}: part {:?} is not in this build and no point was given", m.n, a.part),
                    None => format!("mark {}: needs \"point\" or \"anchor\"", m.n),
                });
            };
            let hit = rest_hit(scene, p, m.normal, m.clip.as_deref(), m.time)
                .ok_or_else(|| format!("mark {}: the model has no triangles", m.n))?;
            let part = scene.meshes[hit.mesh].name.clone();
            Ok(PlacedMark { n: m.n, hit, part, anchored: false })
        })
        .collect()
}

#[derive(Debug, Clone, Copy)]
enum Proj {
    Persp { tan_half: f64 },
    Ortho { half: f64 },
}

/// A camera of the same kind the sheet's views use.
#[derive(Debug, Clone, Copy)]
pub struct MarkCam {
    eye: Vec3,
    forward: Vec3,
    right: Vec3,
    up: Vec3,
    proj: Proj,
}

impl MarkCam {
    pub fn perspective(frame: &SceneFrame, az_deg: f64, el_deg: f64) -> Self {
        let az = az_deg.to_radians();
        let el = el_deg.to_radians();
        let dir = Vec3::new(el.cos() * az.sin(), el.sin(), el.cos() * az.cos());
        let eye = frame.target.add(dir.scale(frame.distance));
        let forward = frame.target.sub(eye).normalize();
        let world_up = if forward.y.abs() > 0.99 { Vec3::new(0.0, 0.0, -1.0) } else { Vec3::new(0.0, 1.0, 0.0) };
        let right = forward.cross(world_up).normalize();
        let up = right.cross(forward).normalize();
        Self { eye, forward, right, up, proj: Proj::Persp { tan_half: frame.tan_half_fov } }
    }

    fn ortho(frame: &SceneFrame, forward: Vec3, right: Vec3, up: Vec3) -> Self {
        Self {
            eye: frame.target.sub(forward.scale(frame.distance)),
            forward,
            right,
            up,
            proj: Proj::Ortho { half: frame.ortho_half_extent },
        }
    }

    /// The camera of one of the sheet's views.
    pub fn for_view(frame: &SceneFrame, view: &str) -> Self {
        match view {
            "front" => Self::ortho(frame, Vec3::new(0.0, 0.0, -1.0), Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)),
            "left" => Self::ortho(frame, Vec3::new(-1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, -1.0), Vec3::new(0.0, 1.0, 0.0)),
            "top" => Self::ortho(frame, Vec3::new(0.0, -1.0, 0.0), Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, -1.0)),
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

    /// The point the ray to `p` starts from (the eye, or the point's own place on the image plane).
    fn origin_for(&self, p: Vec3) -> Vec3 {
        match self.proj {
            Proj::Persp { .. } => self.eye,
            Proj::Ortho { .. } => p.sub(self.forward.scale(p.sub(self.eye).dot(self.forward))),
        }
    }
}

/// Ray and triangle (Möller–Trumbore): the distance along `dir` (unit) or None.
fn ray_tri(o: Vec3, dir: Vec3, v: &[Vec3; 3]) -> Option<f64> {
    let e1 = v[1].sub(v[0]);
    let e2 = v[2].sub(v[0]);
    let pv = dir.cross(e2);
    let det = e1.dot(pv);
    if det.abs() < 1e-14 {
        return None;
    }
    let inv = 1.0 / det;
    let tv = o.sub(v[0]);
    let u = tv.dot(pv) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let qv = tv.cross(e1);
    let w = dir.dot(qv) * inv;
    if w < 0.0 || u + w > 1.0 {
        return None;
    }
    let t = e2.dot(qv) * inv;
    (t > 0.0).then_some(t)
}

fn seg_hits_box(o: Vec3, dir: Vec3, len: f64, b: &Aabb) -> bool {
    let mut t0 = 0.0_f64;
    let mut t1 = len;
    for (oo, dd, lo, hi) in [(o.x, dir.x, b.min.x, b.max.x), (o.y, dir.y, b.min.y, b.max.y), (o.z, dir.z, b.min.z, b.max.z)] {
        if dd.abs() < 1e-15 {
            if oo < lo || oo > hi {
                return false;
            }
            continue;
        }
        let a = (lo - oo) / dd;
        let c = (hi - oo) / dd;
        let (a, c) = if a < c { (a, c) } else { (c, a) };
        t0 = t0.max(a);
        t1 = t1.min(c);
        if t0 > t1 {
            return false;
        }
    }
    true
}

/// Whether the camera sees `p` (on `scene`'s surface): nothing lies between them.
pub fn seen(scene: &SceneMesh, cam: &MarkCam, p: Vec3, normal: Vec3) -> bool {
    let o = cam.origin_for(p);
    let d = p.sub(o);
    let len = d.length();
    if len < 1e-9 {
        return true;
    }
    let dir = d.scale(1.0 / len);
    // A point on a face turned away from the camera is hidden by its own part.
    if normal.dot(dir) > 0.05 {
        return false;
    }
    let eps = (scene.bounds.max.sub(scene.bounds.min).length() * 2e-3).max(5e-4);
    let reach = len - eps;
    for pm in &scene.meshes {
        if !seg_hits_box(o, dir, reach, &pm.bounds) {
            continue;
        }
        for t in &pm.triangles {
            if let Some(tt) = ray_tri(o, dir, &t.v) {
                if tt < reach {
                    return false;
                }
            }
        }
    }
    true
}

fn blend(img: &mut RenderedImage, x: i64, y: i64, c: [u8; 3], a: f32) {
    let (w, h) = (img.width as i64, img.height as i64);
    if x < 0 || y < 0 || x >= w || y >= h || a <= 0.0 {
        return;
    }
    let i = ((y * w + x) * 3) as usize;
    for k in 0..3 {
        let base = img.rgb[i + k] as f32;
        img.rgb[i + k] = (base + (c[k] as f32 - base) * a.min(1.0)).round().clamp(0.0, 255.0) as u8;
    }
}

/// Fill a disc (anti-aliased) of radius `r` at (`cx`, `cy`), clipped to the box `clip`.
fn disc(img: &mut RenderedImage, cx: f64, cy: f64, r: f64, c: [u8; 3], clip: (i64, i64, i64, i64)) {
    let (x0, y0, x1, y1) = clip;
    for y in ((cy - r - 1.0).floor() as i64).max(y0)..=((cy + r + 1.0).ceil() as i64).min(y1 - 1) {
        for x in ((cx - r - 1.0).floor() as i64).max(x0)..=((cx + r + 1.0).ceil() as i64).min(x1 - 1) {
            let d = ((x as f64 + 0.5 - cx).powi(2) + (y as f64 + 0.5 - cy).powi(2)).sqrt();
            let a = (r + 0.5 - d).clamp(0.0, 1.0) as f32;
            blend(img, x, y, c, a);
        }
    }
}

fn line(img: &mut RenderedImage, a: (f64, f64), b: (f64, f64), width: f64, c: [u8; 3], clip: (i64, i64, i64, i64)) {
    let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
    let steps = (len * 2.0).ceil().max(1.0) as usize;
    for i in 0..=steps {
        let t = i as f64 / steps as f64;
        disc(img, a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, width * 0.5, c, clip);
    }
}

/// Draw one numbered pin whose tip is at (`x`, `y`) and whose head is at (`hx`, `hy`).
#[allow(clippy::too_many_arguments)]
fn pin(img: &mut RenderedImage, x: f64, y: f64, hx: f64, hy: f64, n: usize, filled: bool, scale: f64, clip: (i64, i64, i64, i64)) {
    let label = n.to_string();
    let r = (if label.len() > 1 { 11.0 } else { 9.0 }) * scale;
    let dark = [24, 20, 20];
    let white = [255, 255, 255];
    line(img, (x, y), (hx, hy), 3.0 * scale + 2.0, dark, clip);
    line(img, (x, y), (hx, hy), 2.0 * scale, if filled { PIN_RGB } else { white }, clip);
    disc(img, x, y, 2.5 * scale + 1.0, dark, clip);
    disc(img, x, y, 2.0 * scale, if filled { PIN_RGB } else { white }, clip);
    disc(img, hx, hy, r + 1.5, dark, clip);
    disc(img, hx, hy, r, PIN_RGB, clip);
    if !filled {
        disc(img, hx, hy, r - 2.5 * scale, white, clip);
    }
    let ts = scale.round().max(1.0) as usize;
    let tw = (label.len() * 8 * ts) as f64;
    let tx = (hx - tw * 0.5 + 0.5 * ts as f64).round();
    let ty = (hy - 4.0 * ts as f64).round();
    if tx < clip.0 as f64 || ty < clip.1 as f64 || tx + tw > clip.2 as f64 || ty + 8.0 * ts as f64 > clip.3 as f64 {
        return;
    }
    let (w, h) = (img.width as usize, img.height as usize);
    let tc = if filled { white } else { PIN_RGB };
    // Bold: the glyphs twice, a pixel apart.
    draw_text(&mut img.rgb, w, h, tx as usize, ty as usize, &label, ts, tc);
    draw_text(&mut img.rgb, w, h, tx as usize + 1, ty as usize, &label, ts, tc);
}

/// Where each mark falls in one view: `"seen"`, `"hidden"` or `"outside"` (beyond the picture).
fn draw_view(
    img: &mut RenderedImage,
    x0: usize,
    y0: usize,
    size: usize,
    cam: &MarkCam,
    scene: &SceneMesh,
    points: &[(usize, Vec3, Vec3)],
    scale: f64,
) -> Vec<&'static str> {
    let clip = (x0 as i64, y0 as i64, (x0 + size) as i64, (y0 + size) as i64);
    let mut heads: Vec<(f64, f64)> = Vec::new();
    let mut out = Vec::with_capacity(points.len());
    // Hidden pins first, so seen ones are drawn over them.
    let states: Vec<Option<((f64, f64), bool)>> = points
        .iter()
        .map(|&(_, p, n)| {
            let (sx, sy) = cam.project(p, size as f64, size as f64)?;
            if sx < 0.0 || sy < 0.0 || sx >= size as f64 || sy >= size as f64 {
                return None;
            }
            Some(((x0 as f64 + sx, y0 as f64 + sy), seen(scene, cam, p, n)))
        })
        .collect();
    for st in &states {
        out.push(match st {
            None => "outside",
            Some((_, true)) => "seen",
            Some((_, false)) => "hidden",
        });
    }
    let rise = 20.0 * scale;
    let step = 22.0 * scale;
    for pass in [false, true] {
        for (k, st) in states.iter().enumerate() {
            let Some(((x, y), vis)) = st else { continue };
            if *vis != pass {
                continue;
            }
            // Heads stand above their tips; one that would cover another moves aside.
            let mut hx = *x;
            let mut hy = (*y - rise).max(y0 as f64 + 12.0 * scale);
            let mut tries = 0;
            while heads.iter().any(|h| (h.0 - hx).abs() < step && (h.1 - hy).abs() < step) && tries < 8 {
                hx += step;
                if hx > (x0 + size) as f64 - 12.0 * scale {
                    hx = *x - step * (tries as f64 + 1.0);
                }
                tries += 1;
            }
            hy = hy.min((y0 + size) as f64 - 12.0 * scale);
            heads.push((hx, hy));
            pin(img, *x, *y, hx, hy, points[k].0, *vis, scale, clip);
        }
    }
    out
}

/// The point of a placed mark on `scene` (the rest scene or a moved copy of it with the same
/// meshes and triangles).
fn point_on(scene: &SceneMesh, m: &PlacedMark) -> Option<(Vec3, Vec3)> {
    let t = scene.meshes.get(m.hit.mesh)?.triangles.get(m.hit.tri)?;
    let w = m.hit.bary;
    let p = t.v[0].scale(w[0]).add(t.v[1].scale(w[1])).add(t.v[2].scale(w[2]));
    let n = t.v[1].sub(t.v[0]).cross(t.v[2].sub(t.v[0]));
    Some((p, if n.length_sq() > 0.0 { n.normalize() } else { m.hit.normal }))
}

/// Draw marks on a sheet whose first columns follow the standard layout (five views, and the
/// two moved views in column 3 when the asset has joints). Returns, per mark, view -> state.
pub fn draw_on_sheet(sheet: &mut RenderedImage, scene: &SceneMesh, moved: Option<&SceneMesh>, marks: &[PlacedMark]) -> Vec<Vec<(String, &'static str)>> {
    let frame = SceneFrame::from_scenes(scene, moved, 30.0, 1.12);
    let mut views: Vec<(&str, usize, usize, String, &SceneMesh)> =
        SHEET_VIEWS.iter().map(|(v, c, r)| (*v, *c, *r, v.to_string(), scene)).collect();
    if let Some(m) = moved {
        views.push(("front left", 3, 0, "moved: front left".into(), m));
        views.push(("left", 3, 1, "moved: left".into(), m));
    }
    let mut per_mark: Vec<Vec<(String, &'static str)>> = vec![Vec::new(); marks.len()];
    for (view, col, row, key, sc) in views {
        if (col + 1) * SHEET_TILE > sheet.width as usize || (row + 1) * SHEET_TILE > sheet.height as usize {
            continue;
        }
        let cam = MarkCam::for_view(&frame, view);
        let pts: Vec<(usize, Vec3, Vec3)> = marks
            .iter()
            .map(|m| {
                let (p, n) = point_on(sc, m).unwrap_or((m.hit.point, m.hit.normal));
                (m.n, p, n)
            })
            .collect();
        let states = draw_view(sheet, col * SHEET_TILE, row * SHEET_TILE, SHEET_TILE, &cam, sc, &pts, 1.0);
        for (k, s) in states.into_iter().enumerate() {
            per_mark[k].push((key.clone(), s));
        }
    }
    per_mark
}

/// Draw marks on a square picture taken with `cam` (the 768 px view, a focus view).
pub fn draw_on_view(img: &mut RenderedImage, cam: &MarkCam, scene: &SceneMesh, marks: &[PlacedMark]) -> Vec<&'static str> {
    let size = img.width.min(img.height) as usize;
    let pts: Vec<(usize, Vec3, Vec3)> = marks.iter().map(|m| (m.n, m.hit.point, m.hit.normal)).collect();
    let scale = (size as f64 / 512.0).max(1.0);
    draw_view(img, 0, 0, size, cam, scene, &pts, scale)
}

/// The sheet's frame (rest plus moved scenes).
pub fn sheet_frame(scene: &SceneMesh, moved: Option<&SceneMesh>) -> SceneFrame {
    SceneFrame::from_scenes(scene, moved, 30.0, 1.12)
}

/// A focus view framing one mark: a cube around the point, from the side its face looks to.
/// Returns the render spec the renderers understand (`focus: <part> ...` is not enough to frame a
/// point), the frame and the camera's angles.
pub fn mark_focus(scene: &SceneMesh, m: &PlacedMark) -> (Aabb, f64, f64) {
    let size = scene.bounds.max.sub(scene.bounds.min).length();
    let part = &scene.meshes[m.hit.mesh].bounds;
    let part_size = part.max.sub(part.min).length();
    let half = (part_size * 0.6).clamp(size * 0.06, size * 0.25).max(0.01);
    let c = m.hit.point;
    let b = Aabb { min: c.sub(Vec3::new(half, half, half)), max: c.add(Vec3::new(half, half, half)) };
    let n = m.hit.normal;
    // Look from the side the face turns to, a little from above.
    let flat = (n.x * n.x + n.z * n.z).sqrt();
    let az = if flat > 1e-6 { n.x.atan2(n.z).to_degrees() } else { 35.0 };
    let el = (n.y.clamp(-1.0, 1.0).asin().to_degrees() * 0.8 + 15.0).clamp(-60.0, 80.0);
    (b, az, el)
}

/// Marks the next focus views may frame (`focus: mark 3`): number, box, angles, part.
type FocusMark = (usize, Aabb, f64, f64, String);
static FOCUS_MARKS: std::sync::Mutex<Vec<FocusMark>> = std::sync::Mutex::new(Vec::new());

/// Set the marks `focus: mark N` frames (empty: none).
pub fn set_focus_marks(scene: &SceneMesh, marks: &[PlacedMark]) {
    let list: Vec<FocusMark> = marks
        .iter()
        .map(|m| {
            let (b, az, el) = mark_focus(scene, m);
            (m.n, b, az, el, m.part.clone())
        })
        .collect();
    if let Ok(mut g) = FOCUS_MARKS.lock() {
        *g = list;
    }
}

/// Forget the marks `focus: mark N` frames.
pub fn clear_focus_marks() {
    if let Ok(mut g) = FOCUS_MARKS.lock() {
        g.clear();
    }
}

/// The number in a `mark N` focus spec.
pub fn mark_number(spec: &str) -> Option<usize> {
    let s = spec.trim().to_ascii_lowercase();
    let rest = s.strip_prefix("mark")?;
    // `mark 3` or `mark #3` (never a part named `mark3` or `markers`).
    if !rest.starts_with(' ') && !rest.starts_with('#') {
        return None;
    }
    let digits = rest.trim().trim_start_matches('#').trim();
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// The focus box, angles and caption for `mark N`, when the spec names a mark (and no part of
/// that name exists when no marks were given).
pub fn focus_box_for_spec(scene: &SceneMesh, spec: &str) -> Option<Result<(Aabb, f64, f64, String), String>> {
    let n = mark_number(spec)?;
    let g = FOCUS_MARKS.lock().ok()?;
    if g.is_empty() && crate::focus::resolve_focus_bounds(scene, spec).is_ok() {
        return None;
    }
    Some(match g.iter().find(|m| m.0 == n) {
        Some((_, b, az, el, part)) => Ok((*b, *az, *el, format!("focus: mark {n} on {part}"))),
        None => Err(if g.is_empty() {
            format!("render: focus {spec:?}: no marks given (pass marks= with the build)")
        } else {
            let have: Vec<String> = g.iter().map(|m| m.0.to_string()).collect();
            format!("render: focus {spec:?}: no mark {n}; marks are {}", have.join(", "))
        }),
    })
}

/// The camera of a `focus: mark N` view (as `focus_view::focus_from` sets it).
pub fn focus_cam(n: usize) -> Option<MarkCam> {
    let g = FOCUS_MARKS.lock().ok()?;
    let (_, b, az, el, _) = g.iter().find(|m| m.0 == n)?;
    let frame = crate::focus::focus_frame_for_bounds(*b);
    Some(MarkCam::perspective(&frame, *az, *el))
}

/// Report one placed mark (`views`: view name -> seen / hidden / outside).
pub fn mark_report(m: &PlacedMark, scene: &SceneMesh, views: &[(String, &'static str)]) -> Value {
    let seen_in: Vec<&str> = views.iter().filter(|v| v.1 == "seen").map(|v| v.0.as_str()).collect();
    let hidden_in: Vec<&str> = views.iter().filter(|v| v.1 == "hidden").map(|v| v.0.as_str()).collect();
    let mut view_map = serde_json::Map::new();
    for (k, s) in views {
        view_map.insert(k.clone(), json!(s));
    }
    json!({
        "n": m.n,
        "part": m.part,
        "path": scene.meshes[m.hit.mesh].path,
        "point": [round4(m.hit.point.x), round4(m.hit.point.y), round4(m.hit.point.z)],
        "anchored": m.anchored,
        "distance": round4(m.hit.distance),
        "views": Value::Object(view_map),
        "seen_in": seen_in,
        "hidden_in": hidden_in,
    })
}
