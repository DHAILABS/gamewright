//! Slice 35: focus directions and inside cameras.
//!
//! `--render "focus: microwave from back"` frames one part as `focus:` does, from a named direction,
//! and cuts away whatever stands between the camera and the part (a wall in front of it).
//! `--render "inside at=(0,1.6,2) look=(0,1.2,-1.7)"` places the camera at a point (inside a room)
//! looking at another, with a wide lens (`fov=`, 60 degrees by default).
//!
//! Every style's renderer builds its perspective camera from an azimuth and elevation around a
//! frame's target; while a view is drawn, a thread-local override swaps in this view's angles and
//! near plane (`view_override`). The realistic and painted rasteriser clips triangles at the near
//! plane (`clip_near`), so a floor under the camera or a wall beside it is drawn up to the lens.
//! The flat, toon and dial rasterisers drop a triangle that reaches behind the near plane.

use std::cell::Cell;

use crate::math::{Aabb, Vec3};
use crate::render::{BesideConfig, RenderedImage, SceneFrame};
use crate::scene::SceneMesh;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ViewOverride {
    pub azimuth_deg: f64,
    pub elevation_deg: f64,
    /// Distance of the near plane in front of the eye (metres), when this view sets it.
    pub near: Option<f64>,
    /// Clip triangles at the near plane instead of dropping those that reach behind it.
    pub clip: bool,
}

thread_local! {
    static VIEW: Cell<Option<ViewOverride>> = const { Cell::new(None) };
}

/// The view override active on this thread (set only while a focus or inside view is drawn).
pub(crate) fn view_override() -> Option<ViewOverride> {
    VIEW.with(|v| v.get())
}

/// A perspective camera's angles and near plane, after this thread's view override.
pub(crate) fn perspective_angles(azimuth_deg: f64, elevation_deg: f64, near: f64) -> (f64, f64, f64) {
    match view_override() {
        Some(o) => (o.azimuth_deg, o.elevation_deg, o.near.unwrap_or(near)),
        None => (azimuth_deg, elevation_deg, near),
    }
}

/// Whether the active view clips triangles at the near plane.
pub(crate) fn clips_near() -> bool {
    view_override().is_some_and(|o| o.clip)
}

/// One focus or inside view, resolved against a scene.
#[derive(Debug, Clone)]
pub struct FocusView {
    pub frame: SceneFrame,
    pub caption: String,
    pub bounds: Option<Aabb>,
    view: Option<ViewOverride>,
}

impl FocusView {
    /// Run `f` (one tile's render) with this view's camera.
    pub fn with<R>(&self, f: impl FnOnce() -> R) -> R {
        let prev = VIEW.with(|v| v.replace(self.view));
        struct Restore(Option<ViewOverride>);
        impl Drop for Restore {
            fn drop(&mut self) {
                let p = self.0;
                VIEW.with(|v| v.set(p));
            }
        }
        let _restore = Restore(prev);
        f()
    }

    /// Caption the tile and add the optional `--beside` panel.
    pub fn finish(&self, img: RenderedImage, beside: Option<&BesideConfig>) -> RenderedImage {
        crate::focus::finalize_with_caption(img, &self.caption, beside)
    }
}

/// Named directions for `focus: <part> from <direction>`: (azimuth, elevation) in degrees, azimuth
/// 0 looking from the front (+Z) and 90 from the asset's left (+X).
pub const FOCUS_DIRECTIONS: &[(&str, f64, f64)] = &[
    ("front", 0.0, 20.0),
    ("front left", 35.0, 30.0),
    ("left", 90.0, 20.0),
    ("back left", 145.0, 30.0),
    ("back", 180.0, 20.0),
    ("back right", 215.0, 30.0),
    ("right", 270.0, 20.0),
    ("front right", 325.0, 30.0),
    ("top", 0.0, 80.0),
    ("below", 0.0, -60.0),
];

fn direction_names() -> String {
    FOCUS_DIRECTIONS.iter().map(|d| format!("'{}'", d.0)).collect::<Vec<_>>().join(", ")
}

/// Split `"microwave from back"` into the part name and the direction's angles. A name with no
/// ` from ` (or one whose tail is not a direction) is all name.
pub fn split_focus_direction(spec: &str) -> Result<(String, Option<(f64, f64, &'static str)>), String> {
    let trimmed = spec.trim();
    let lower = trimmed.to_ascii_lowercase();
    if let Some(idx) = lower.rfind(" from ") {
        let tail: String = lower[idx + 6..]
            .replace(['_', '-'], " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let name = trimmed[..idx].trim();
        if let Some(d) = FOCUS_DIRECTIONS.iter().find(|d| d.0 == tail) {
            if name.is_empty() {
                return Err(format!("render: focus {spec:?} names no part before 'from'"));
            }
            return Ok((name.to_string(), Some((d.1, d.2, d.0))));
        }
        // "from" followed by a word that is no direction: a mistyped direction, unless the whole
        // text is a part's name (checked by the caller).
        return Err(format!(
            "render: focus {spec:?}: unknown direction {tail:?}; use one of {}",
            direction_names()
        ));
    }
    Ok((trimmed.to_string(), None))
}

fn parse_triple(text: &str, key: &str, spec: &str) -> Result<Vec3, String> {
    let inner = text.trim().trim_start_matches('(').trim_end_matches(')');
    let nums: Vec<&str> = inner.split(|c: char| c == ',' || c.is_whitespace()).filter(|s| !s.is_empty()).collect();
    let bad = || {
        format!("render: inside view {spec:?}: {key}= takes three numbers in metres, such as {key}=(0,1.6,2)")
    };
    if nums.len() != 3 {
        return Err(bad());
    }
    let mut out = [0.0; 3];
    for (i, n) in nums.iter().enumerate() {
        out[i] = n.parse::<f64>().map_err(|_| bad())?;
        if !out[i].is_finite() {
            return Err(bad());
        }
    }
    Ok(Vec3::new(out[0], out[1], out[2]))
}

/// The value after `key=` in an inside spec: a bracketed triple or a bare number.
fn spec_value<'a>(rest: &'a str, key: &str) -> Option<&'a str> {
    let lower = rest.to_ascii_lowercase();
    let pat = format!("{key}=");
    let mut start = None;
    for (i, _) in lower.match_indices(&pat) {
        if i == 0 || lower.as_bytes()[i - 1].is_ascii_whitespace() {
            start = Some(i + pat.len());
            break;
        }
    }
    let s = start?;
    let tail = &rest[s..];
    let t = tail.trim_start();
    if t.starts_with('(') {
        let end = t.find(')').map(|e| e + 1).unwrap_or(t.len());
        Some(&t[..end])
    } else {
        Some(t.split_whitespace().next().unwrap_or(""))
    }
}

/// Whether a render spec is an inside view (`inside at=(...) look=(...)`).
pub fn is_inside_spec(spec: &str) -> bool {
    let lower = spec.trim().to_ascii_lowercase();
    (lower.starts_with("inside ") || lower.starts_with("inside:")) && lower.contains("at=")
}

/// Parse `inside at=(x,y,z) look=(x,y,z) [fov=60]` into the eye, the point looked at and the lens.
pub fn parse_inside_spec(spec: &str) -> Result<(Vec3, Vec3, f64), String> {
    let trimmed = spec.trim();
    let rest = trimmed[6..].trim_start_matches(':').trim();
    let usage = "expected 'inside at=(x,y,z) look=(x,y,z)' (metres; fov= degrees, 60 by default)";
    let at = parse_triple(spec_value(rest, "at").ok_or_else(|| format!("render: inside view {spec:?}: {usage}"))?, "at", spec)?;
    let look = parse_triple(
        spec_value(rest, "look").ok_or_else(|| format!("render: inside view {spec:?}: {usage}"))?,
        "look",
        spec,
    )?;
    let fov = match spec_value(rest, "fov") {
        Some(v) => v
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|f| (10.0..=120.0).contains(f))
            .ok_or_else(|| format!("render: inside view {spec:?}: fov= takes degrees from 10 to 120"))?,
        None => 60.0,
    };
    if at.sub(look).length() < 0.05 {
        return Err(format!("render: inside view {spec:?}: at= and look= must be at least 5 cm apart"));
    }
    Ok((at, look, fov))
}

fn fmt3(v: Vec3) -> String {
    let f = |x: f64| {
        let s = format!("{x:.2}");
        let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
        if s == "-0" { "0".to_string() } else { s }
    };
    format!("({}, {}, {})", f(v.x), f(v.y), f(v.z))
}

/// Angles (azimuth, elevation) of `eye` seen from `target`, as the renderers' cameras use them.
pub(crate) fn angles_from(target: Vec3, eye: Vec3) -> (f64, f64) {
    let d = eye.sub(target);
    let len = d.length().max(1e-9);
    let el = (d.y / len).clamp(-1.0, 1.0).asin().to_degrees().clamp(-89.0, 89.0);
    let az = d.x.atan2(d.z).to_degrees();
    (az, el)
}

/// Resolve a focus spec (`microwave`, `microwave from back`) or an inside spec against `scene`.
pub fn resolve_focus_view(scene: &SceneMesh, spec: &str) -> Result<FocusView, String> {
    // Slice 30: `focus: mark 3` frames a mark given with `--marks` (marks.rs).
    if let Some(found) = crate::marks::focus_box_for_spec(scene, spec) {
        let (bounds, az, el, caption) = found?;
        return Ok(focus_from(bounds, az, el, caption));
    }
    if is_inside_spec(spec) {
        let (at, look, fov) = parse_inside_spec(spec)?;
        let half = (fov * 0.5).to_radians();
        let distance = at.sub(look).length();
        let b = scene.bounds;
        let mut radius = 0.0_f64;
        for c in [b.min, b.max] {
            radius = radius.max(c.sub(look).length());
        }
        let frame = SceneFrame {
            target: look,
            radius: radius.max(distance),
            distance,
            tan_half_fov: half.tan(),
            ortho_half_extent: distance * half.tan(),
        };
        let (az, el) = angles_from(look, at);
        return Ok(FocusView {
            frame,
            caption: format!("inside at {} looking at {}", fmt3(at), fmt3(look)),
            bounds: None,
            view: Some(ViewOverride { azimuth_deg: az, elevation_deg: el, near: Some(0.03), clip: true }),
        });
    }
    let (name, dir) = match split_focus_direction(spec) {
        Ok(v) => v,
        // A part whose own name holds " from <word>" still resolves.
        Err(e) => match crate::focus::resolve_focus_bounds(scene, spec) {
            Ok(_) => (spec.trim().to_string(), None),
            Err(_) => return Err(e),
        },
    };
    let bounds = crate::focus::resolve_focus_bounds(scene, &name)?;
    let frame = crate::focus::focus_frame_for_bounds(bounds);
    let Some((az, el, dir_name)) = dir else {
        return Ok(FocusView {
            frame,
            caption: crate::focus::format_focus_caption(&name, bounds),
            bounds: Some(bounds),
            view: None,
        });
    };
    // Cut away what stands nearer the camera than the part's nearest corner (a wall in front).
    let (azr, elr) = (az.to_radians(), el.to_radians());
    let offset = Vec3::new(elr.cos() * azr.sin(), elr.sin(), elr.cos() * azr.cos());
    let eye = frame.target.add(offset.scale(frame.distance));
    let forward = frame.target.sub(eye).normalize();
    let mut nearest = f64::INFINITY;
    for i in 0..8 {
        let c = Vec3::new(
            if i & 1 == 0 { bounds.min.x } else { bounds.max.x },
            if i & 2 == 0 { bounds.min.y } else { bounds.max.y },
            if i & 4 == 0 { bounds.min.z } else { bounds.max.z },
        );
        nearest = nearest.min(c.sub(eye).dot(forward));
    }
    let default_near = (frame.distance * 0.01).clamp(1e-4, 0.1);
    let margin = (frame.radius * 0.02).max(0.002);
    let near = (nearest - margin).max(default_near);
    let mut caption = crate::focus::format_focus_caption(&name, bounds);
    caption.push_str(&format!(" from {dir_name}"));
    Ok(FocusView {
        frame,
        caption,
        bounds: Some(bounds),
        view: Some(ViewOverride { azimuth_deg: az, elevation_deg: el, near: Some(near), clip: true }),
    })
}

/// Slice 30: a focus view framing `bounds` from (`az`, `el`), cutting away what stands nearer.
pub(crate) fn focus_from(bounds: Aabb, az: f64, el: f64, caption: String) -> FocusView {
    let frame = crate::focus::focus_frame_for_bounds(bounds);
    let (azr, elr) = (az.to_radians(), el.to_radians());
    let offset = Vec3::new(elr.cos() * azr.sin(), elr.sin(), elr.cos() * azr.cos());
    let eye = frame.target.add(offset.scale(frame.distance));
    let forward = frame.target.sub(eye).normalize();
    let nearest = frame.target.sub(eye).dot(forward) - frame.radius;
    let default_near = (frame.distance * 0.01).clamp(1e-4, 0.1);
    let near = (nearest - (frame.radius * 0.02).max(0.002)).max(default_near);
    FocusView {
        frame,
        caption,
        bounds: Some(bounds),
        view: Some(ViewOverride { azimuth_deg: az, elevation_deg: el, near: Some(near), clip: true }),
    }
}

/// Eyes for judging a room from inside: at standing height (1.6 m above its lowest point, kept
/// within its height), over its middle and the middles of its four quarters.
pub(crate) fn inside_eyes(scene: &SceneMesh) -> Vec<Vec3> {
    let b = scene.bounds;
    let h = (b.max.y - b.min.y).max(0.0);
    let y = b.min.y + 1.6_f64.clamp(0.15 * h, (0.85 * h).max(0.15 * h));
    let at = |fx: f64, fz: f64| Vec3::new(b.min.x + fx * (b.max.x - b.min.x), y, b.min.z + fz * (b.max.z - b.min.z));
    let mut eyes: Vec<Vec3> = scene.large.eyes.iter().map(|e| Vec3::new(e[0], e[1], e[2])).collect();
    eyes.extend([at(0.5, 0.5), at(0.25, 0.25), at(0.75, 0.25), at(0.25, 0.75), at(0.75, 0.75)]);
    eyes
}

/// Mark the parts seen from inside a room (`mw.asset(..., interior=True)`): from each inside eye,
/// six square 90-degree views (four level, up and down). Does nothing for other assets.
pub(crate) fn add_inside_visibility(scene: &SceneMesh, visible: &mut [bool]) {
    if !scene.large.interior || visible.len() != scene.meshes.len() || visible.iter().all(|&v| v) {
        return;
    }
    let dirs = [
        Vec3::new(0.0, 0.0, -1.0),
        Vec3::new(0.0, 0.0, 1.0),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(-1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(0.0, -1.0, 0.0),
    ];
    for eye in inside_eyes(scene) {
        for d in dirs {
            let cam = crate::render::Camera::looking(eye, d, 90.0);
            crate::render::rasterize_id_only(scene, &cam, 256, 256, None, visible);
            if visible.iter().all(|&v| v) {
                return;
            }
        }
    }
}

/// For `glow_unlit` in a room: the visibility with the inside views added, when a glowing part
/// is otherwise unseen.
pub(crate) fn inside_visibility_for_glow(
    scene: &SceneMesh,
    visible: &[bool],
    glows: impl Fn(&crate::scene::PartMesh) -> bool,
) -> Option<Vec<bool>> {
    if !scene.large.interior || visible.len() != scene.meshes.len() {
        return None;
    }
    if !scene.meshes.iter().zip(visible).any(|(pm, &v)| !v && glows(pm)) {
        return None;
    }
    let mut out = visible.to_vec();
    add_inside_visibility(scene, &mut out);
    Some(out)
}

/// The studio floor's height for an asset that brings its own ground: parts whose tops lie at
/// y = 0 (within 3 cm below to 5 cm above) and that reach below it, covering at least 30% of the
/// asset's footprint, in an asset reaching at least 10 cm below y = 0 (a slab the castle stands on, with its moat dug below y = 0). `None` keeps
/// the floor at y = 0 (and a sunk asset sunk into it).
pub(crate) fn own_ground_floor(scene: &SceneMesh) -> Option<f64> {
    own_ground(scene).map(|g| g.floor)
}

/// How far below y = 0 an asset must reach before its ground counts as its own.
pub const OWN_GROUND_MIN_DEPTH_M: f64 = 0.1;

/// An asset's own ground (see `own_ground_floor`).
pub(crate) struct OwnGround {
    /// The asset's lowest point, where the studio floor goes.
    pub floor: f64,
    /// Footprint of the ground parts: min x, max x, min z, max z.
    pub xz: [f64; 4],
}

impl OwnGround {
    /// Whether a part belongs to the ground: its top is no higher than 5 cm above y = 0 and its
    /// footprint lies within the ground's (the ground itself, a moat's water, bed and banks).
    pub fn holds(&self, b: Aabb) -> bool {
        let tol = 0.01;
        b.max.y <= 0.05
            && b.min.x >= self.xz[0] - tol
            && b.max.x <= self.xz[1] + tol
            && b.min.z >= self.xz[2] - tol
            && b.max.z <= self.xz[3] + tol
    }
}

pub(crate) fn own_ground(scene: &SceneMesh) -> Option<OwnGround> {
    let b = scene.bounds;
    // A plinth sunk flush into the floor (a few cm) keeps the studio floor and the sunk checks.
    if b.min.y >= -OWN_GROUND_MIN_DEPTH_M {
        return None;
    }
    let foot = ((b.max.x - b.min.x) * (b.max.z - b.min.z)).max(1e-9);
    let mut ground = 0.0;
    let mut xz = [f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY];
    for pm in &scene.meshes {
        let pb = pm.bounds;
        if (-0.03..=0.05).contains(&pb.max.y) && pb.min.y < -0.005 {
            ground += (pb.max.x - pb.min.x) * (pb.max.z - pb.min.z);
            xz = [xz[0].min(pb.min.x), xz[1].max(pb.max.x), xz[2].min(pb.min.z), xz[3].max(pb.max.z)];
        }
    }
    (ground >= 0.3 * foot).then_some(OwnGround { floor: b.min.y, xz })
}

type ClipTri = ([Vec3; 3], [Vec3; 3], [[f64; 2]; 3], [[f32; 4]; 3]);

/// Clip triangles (positions, normals, atlas uvs, tangents) to the part of space at least `near`
/// in front of `eye` along `forward`, interpolating every attribute along cut edges.
pub(crate) fn clip_near(tris: Vec<ClipTri>, eye: Vec3, forward: Vec3, near: f64) -> Vec<ClipTri> {
    let plane = near * 1.001;
    let mut out = Vec::with_capacity(tris.len());
    for (v, n, uv, t) in tris {
        let d = [0, 1, 2].map(|i| v[i].sub(eye).dot(forward) - plane);
        if d.iter().all(|&x| x >= 0.0) {
            out.push((v, n, uv, t));
            continue;
        }
        if d.iter().all(|&x| x < 0.0) {
            continue;
        }
        let mut poly: Vec<(Vec3, Vec3, [f64; 2], [f32; 4])> = Vec::with_capacity(4);
        for i in 0..3 {
            let j = (i + 1) % 3;
            let (a_in, b_in) = (d[i] >= 0.0, d[j] >= 0.0);
            if a_in {
                poly.push((v[i], n[i], uv[i], t[i]));
            }
            if a_in != b_in {
                let f = (d[i] / (d[i] - d[j])).clamp(0.0, 1.0);
                let ff = f as f32;
                poly.push((
                    v[i].add(v[j].sub(v[i]).scale(f)),
                    n[i].add(n[j].sub(n[i]).scale(f)).normalize(),
                    [uv[i][0] + (uv[j][0] - uv[i][0]) * f, uv[i][1] + (uv[j][1] - uv[i][1]) * f],
                    [
                        t[i][0] + (t[j][0] - t[i][0]) * ff,
                        t[i][1] + (t[j][1] - t[i][1]) * ff,
                        t[i][2] + (t[j][2] - t[i][2]) * ff,
                        t[i][3],
                    ],
                ));
            }
        }
        for k in 1..poly.len().saturating_sub(1) {
            out.push((
                [poly[0].0, poly[k].0, poly[k + 1].0],
                [poly[0].1, poly[k].1, poly[k + 1].1],
                [poly[0].2, poly[k].2, poly[k + 1].2],
                [poly[0].3, poly[k].3, poly[k + 1].3],
            ));
        }
    }
    out
}
