//! Slice 29b (print shop): painted detail on a printed part. A print has no albedo, normal or
//! roughness map, so detail a look paints into textures either becomes real relief, where the
//! offer can hold it, or is reported as lost:
//!
//! - **Material relief**: the height a procedural base's normal map stands for
//!   (`material::base_relief_m`), centred on its mean, scaled to the print. Applied when its spread
//!   (5th to 95th percentile) reaches the offer's minimum detail.
//! - **Text decals** (`part.text`): raised (or cut) by the text relief, when their strokes reach
//!   the offer's minimum detail.
//! - **Picture decals and colour** (wear, grime, paint): lost in a one-colour print, kept by an
//!   offer that prints colour.
//!
//! Also the text check for text that is modelled (parts named like labels): stroke width
//! (twice the area over the perimeter of the letters' faces) and relief against the offer.

use serde_json::{json, Value};

use crate::decal::DecalSpec;
use crate::math::Vec3;
use crate::print::round_to;
use crate::print_extra::{ReliefSpec, TextRelief};
use crate::print_solid::{cross3, dot3, len3, sub3};
use crate::print_spec::Limits;
use crate::scene::PartMesh;
use crate::texture::BASE_REPEAT_M;

/// Strokes and relief that read in a material: one and a half times its minimum detail.
pub fn needs_text_mm(l: &Limits) -> f64 {
    let steps = ((l.min_detail * 1.5) / 0.05 - 1e-6).ceil().max(1.0);
    (steps * 0.05 * 1e6).round() / 1e6
}

/// What to do with one part's painted detail.
pub struct PartPlan {
    /// Material relief applied: mean (model metres) to centre on.
    pub material_mean_m: Option<f64>,
    /// Text decals raised: (decal index, millimetres).
    pub text: Vec<(usize, f64)>,
    /// The largest relief, millimetres (for the band of grid points to look at).
    pub max_mm: f64,
}

fn is_text(d: &DecalSpec) -> bool {
    d.image.data.as_ref().map(|x| x.name.starts_with("text ")).unwrap_or(false)
}

/// Stroke width of a decal's ink in metres: twice the inked area over its perimeter.
fn decal_stroke_m(d: &DecalSpec) -> Option<f64> {
    let data = d.image.data.as_ref()?;
    let (w, h) = (data.width as usize, data.height as usize);
    if w == 0 || h == 0 || data.rgba.len() < w * h * 4 {
        return None;
    }
    let ink = |x: usize, y: usize| data.rgba[(y * w + x) * 4 + 3] >= 128;
    let (mut area, mut edge) = (0usize, 0usize);
    for y in 0..h {
        for x in 0..w {
            if !ink(x, y) {
                continue;
            }
            area += 1;
            if x == 0 || y == 0 || x + 1 == w || y + 1 == h || !ink(x - 1, y) || !ink(x + 1, y) || !ink(x, y - 1) || !ink(x, y + 1) {
                edge += 1;
            }
        }
    }
    if edge == 0 {
        return None;
    }
    let m_per_px = d.size[0] / w as f64;
    Some(2.0 * area as f64 / edge as f64 * m_per_px)
}

fn tri_material(pm: &PartMesh, ti: usize) -> Option<&crate::material::MaterialSpec> {
    match pm.tri_material.get(ti).copied().flatten() {
        Some(i) => pm.materials.get(i),
        None => pm.materials.first(),
    }
}

/// The material relief at a point of triangle `ti` with barycentric weights, model metres.
pub fn material_relief_m(pm: &PartMesh, ti: usize, bary: [f64; 3]) -> f64 {
    let Some(m) = tri_material(pm, ti) else { return 0.0 };
    let Some(t) = pm.triangles.get(ti) else { return 0.0 };
    let u = bary[0] * t.uv[0][0] + bary[1] * t.uv[1][0] + bary[2] * t.uv[2][0];
    let v = bary[0] * t.uv[0][1] + bary[1] * t.uv[1][1] + bary[2] * t.uv[2][1];
    crate::material::base_relief_m(m, u, v, BASE_REPEAT_M * m.scale)
}

/// Plan one part's painted detail; returns the plan (None: nothing to apply), lost-detail entries
/// and text-check entries.
pub fn plan_part(pm: &PartMesh, closed: bool, mm_per_m: f64, l: &Limits, rs: &ReliefSpec) -> (Option<PartPlan>, Vec<Value>, Vec<Value>) {
    let mut lost = Vec::new();
    let mut text = Vec::new();
    let mut plan = PartPlan { material_mean_m: None, text: Vec::new(), max_mm: 0.0 };
    // Material relief, sampled at up to 3000 triangle centres.
    let n = pm.triangles.len();
    if n > 0 && !pm.materials.is_empty() {
        let step = n.div_ceil(3000).max(1);
        let mut s: Vec<f64> = (0..n).step_by(step).map(|ti| material_relief_m(pm, ti, [1.0 / 3.0; 3])).collect();
        s.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mean = s.iter().sum::<f64>() / s.len() as f64;
        let p5 = s[(s.len() - 1) * 5 / 100];
        let p95 = s[(s.len() - 1) * 95 / 100];
        let amp_mm = (p95 - p5) * mm_per_m;
        let base = tri_material(pm, 0).map(|m| format!("{:?}", m.base).to_lowercase()).unwrap_or_default();
        // Relief under a tenth of the detail (at most 5 µm) is nothing anyone would miss.
        if amp_mm >= (l.min_detail * 0.1).min(0.005) {
            if rs.materials && closed && amp_mm >= l.min_detail {
                plan.material_mean_m = Some(mean);
                let top = s.iter().map(|x| (x - mean).abs()).fold(0.0, f64::max) * mm_per_m;
                plan.max_mm = plan.max_mm.max(top);
                lost.push(json!({"part": pm.name, "detail": format!("material relief ({base})"), "relief_mm": round_to(amp_mm, 4), "kept": "relief"}));
            } else {
                let reason = if !closed {
                    "the part is open, so it is thickened, not displaced".to_string()
                } else if amp_mm < l.min_detail {
                    format!("{} mm of relief is under the {} mm minimum detail", round_to(amp_mm, 3), l.min_detail)
                } else {
                    "relief is off (relief=False)".to_string()
                };
                lost.push(json!({"part": pm.name, "detail": format!("material relief ({base})"), "relief_mm": round_to(amp_mm, 4), "kept": false, "reason": reason}));
            }
        }
        let colour_detail = pm.materials.iter().any(|m| m.wear > 0.0 || m.grime > 0.0 || m.coating.is_some()) || pm.colors.len() > 1;
        if colour_detail {
            if rs.colour {
                lost.push(json!({"part": pm.name, "detail": "colour (paint, wear, grime)", "kept": "colour"}));
            } else {
                lost.push(json!({"part": pm.name, "detail": "colour (paint, wear, grime)", "kept": false, "reason": "a one-colour print shows none of it"}));
            }
        }
    }
    for (di, d) in pm.decals.iter().enumerate() {
        if is_text(d) {
            let stroke_mm = decal_stroke_m(d).map(|s| s * mm_per_m);
            let need = needs_text_mm(l);
            let mm = match &rs.text {
                Some(TextRelief::Auto) => Some(need),
                Some(TextRelief::Mm(v)) => Some(*v),
                None => None,
            };
            let stroke_ok = stroke_mm.map(|s| s >= l.min_detail).unwrap_or(false);
            let name = d.image.data.as_ref().map(|x| x.name.clone()).unwrap_or_default();
            let mut entry = json!({
                "part": pm.name,
                "kind": "decal",
                "text": name,
                "stroke_mm": stroke_mm.map(|s| round_to(s, 4)),
                "needs_stroke_mm": need,
                "needs_relief_mm": need,
            });
            match mm {
                Some(v) if closed && stroke_ok && v.abs() >= l.min_detail * 0.999 => {
                    plan.text.push((di, v));
                    plan.max_mm = plan.max_mm.max(v.abs());
                    entry["relief_mm"] = json!(v);
                    entry["kind"] = json!(if v > 0.0 { "decal raised" } else { "decal cut" });
                    entry["ok"] = json!(stroke_mm.map(|s| s >= need).unwrap_or(false) && v.abs() >= need * 0.999);
                    lost.push(json!({"part": pm.name, "detail": name, "kept": if v > 0.0 { "raised" } else { "cut" }, "relief_mm": v}));
                }
                _ => {
                    entry["ok"] = json!(false);
                    let reason = if !stroke_ok {
                        format!("its strokes ({} mm) are under the {} mm minimum detail: make the text larger or bolder", stroke_mm.map(|s| round_to(s, 3)).unwrap_or(0.0), l.min_detail)
                    } else if mm.is_none() {
                        "text_relief is 0: a decal is colour only".to_string()
                    } else {
                        format!("{} mm of relief is under the {} mm minimum detail", mm.unwrap_or(0.0), l.min_detail)
                    };
                    entry["reason"] = json!(reason.clone());
                    if rs.colour {
                        lost.push(json!({"part": pm.name, "detail": name, "kept": "colour"}));
                    } else {
                        lost.push(json!({"part": pm.name, "detail": name, "kept": false, "reason": reason}));
                    }
                }
            }
            text.push(entry);
        } else {
            let name = d.image.data.as_ref().map(|x| x.name.clone()).unwrap_or_else(|| d.image.name.clone());
            if rs.colour {
                lost.push(json!({"part": pm.name, "detail": format!("decal {name}"), "kept": "colour"}));
            } else {
                lost.push(json!({"part": pm.name, "detail": format!("decal {name}"), "kept": false, "reason": "a picture decal is colour only; an offer that prints colour keeps it"}));
            }
        }
    }
    let any = plan.material_mean_m.is_some() || !plan.text.is_empty();
    (if any { Some(plan) } else { None }, lost, text)
}

/// The relief (print millimetres, out when positive) of a planned part at a point of its
/// triangle `ti` (print coordinates `q`, model metres = `to_model(q)`), face normal `n_model`.
pub fn eval(plan: &PartPlan, pm: &PartMesh, ti: usize, bary: [f64; 3], q_model: Vec3, n_model: Vec3, mm_per_m: f64) -> f64 {
    let mut r = 0.0;
    if let Some(mean) = plan.material_mean_m {
        r += (material_relief_m(pm, ti, bary) - mean) * mm_per_m;
    }
    for (di, mm) in &plan.text {
        if let Some(d) = pm.decals.get(*di) {
            if let Some((_, _, a)) = crate::decal::sample_decal_at(d, q_model, n_model) {
                r += mm * (a as f64).clamp(0.0, 1.0);
            }
        }
    }
    r
}

const LABEL_WORDS: [&str; 7] = ["label", "text", "letter", "lettering", "inscription", "engraving", "number"];

/// Whether a part's name says it is text.
pub fn named_like_text(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    low.split(|c: char| !c.is_ascii_alphabetic()).any(|tok| LABEL_WORDS.iter().any(|w| tok == *w || tok == format!("{w}s")))
}

/// Stroke width of modelled letters (print units): faces facing the letters' main direction (the
/// strongest axis of the area-weighted normals), twice their area over their outline's length.
pub fn modelled_stroke(tris: &[[[f64; 3]; 3]]) -> Option<f64> {
    // Main direction: the largest eigenvector of the normals' area-weighted covariance (power
    // iteration from the direction with the most area along an axis).
    let mut cov = [[0.0f64; 3]; 3];
    let mut normals = Vec::with_capacity(tris.len());
    for t in tris {
        let n = cross3(sub3(t[1], t[0]), sub3(t[2], t[0]));
        let a2 = len3(n);
        if a2 <= 0.0 {
            normals.push(None);
            continue;
        }
        let u = [n[0] / a2, n[1] / a2, n[2] / a2];
        for r in 0..3 {
            for c in 0..3 {
                cov[r][c] += 0.5 * a2 * u[r] * u[c];
            }
        }
        normals.push(Some((u, 0.5 * a2)));
    }
    let mut v = [cov[0][0], cov[1][1], cov[2][2]];
    let big = v.iter().cloned().fold(0.0, f64::max);
    v = [if v[0] == big { 1.0 } else { 0.1 }, if v[1] == big { 1.0 } else { 0.1 }, if v[2] == big { 1.0 } else { 0.1 }];
    for _ in 0..32 {
        let w = [dot3(cov[0], v), dot3(cov[1], v), dot3(cov[2], v)];
        let l = len3(w);
        if l <= 0.0 {
            return None;
        }
        v = [w[0] / l, w[1] / l, w[2] / l];
    }
    // The faces of one side (both sides of an extrusion are the same letters), by their area seen
    // along the main direction, so a rounded stroke counts at its full width.
    let mut area = 0.0;
    let mut edges: std::collections::HashMap<([i64; 3], [i64; 3]), i32> = std::collections::HashMap::new();
    let q = 1e-6;
    let kq = |p: [f64; 3]| [(p[0] / q).round() as i64, (p[1] / q).round() as i64, (p[2] / q).round() as i64];
    let mut pos: std::collections::HashMap<[i64; 3], [f64; 3]> = std::collections::HashMap::new();
    for (ti, t) in tris.iter().enumerate() {
        let Some((u, a)) = normals[ti] else { continue };
        let facing = dot3(u, v);
        if facing < 0.2 {
            continue;
        }
        area += a * facing;
        let ks = [kq(t[0]), kq(t[1]), kq(t[2])];
        for e in 0..3 {
            pos.insert(ks[e], t[e]);
            let (x, y) = (ks[e], ks[(e + 1) % 3]);
            let key = if x < y { (x, y) } else { (y, x) };
            *edges.entry(key).or_insert(0) += 1;
        }
    }
    let mut perim = 0.0;
    for ((a, b), c) in &edges {
        if *c == 1 {
            perim += len3(sub3(pos[a], pos[b]));
        }
    }
    if perim <= 0.0 || area <= 0.0 {
        return None;
    }
    Some(2.0 * area / perim)
}
