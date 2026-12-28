//! Slice 29d, round 2: where a print warning is on the model, and whether the model or the print
//! step made it.
//!
//! Each warning with a `point_mm` (print orientation, millimetres, objects laid out) gains, as
//! additions, `point_m` (the asset's own coordinates in metres, as the script wrote them), `part`
//! (the source part nearest the point) and `source`: `"model"` when the same place on the source
//! mesh has the fault too, `"print_step"` when only the print has it (the grid thinned a wall,
//! parted touching parts or closed a hollow inside material). An exact object is its source, so
//! its faults are the model's.

use crate::print_edit::ClosestBvh;
use serde_json::{json, Value};

/// One source part as the print saw it: print millimetres, its object's layout shift applied.
pub struct SrcPart<'a> {
    pub name: &'a str,
    pub object: usize,
    pub closed: bool,
    pub tris: &'a [[[f64; 3]; 3]],
}

pub struct Ctx<'a> {
    pub parts: Vec<SrcPart<'a>>,
    pub shift: &'a [[f64; 3]],
    /// Slice 39c, round 2: each object's turn from `down=` (None: as modelled).
    pub rot: &'a [Option<[[f64; 3]; 3]>],
    pub mm_per_m: f64,
    /// Per printed object (source object index): made exactly.
    pub exact: &'a [bool],
    pub min_wall: f64,
    pub min_detail: f64,
    pub min_gap: f64,
    /// The finest grid cell any grid object used (mm), 0 when none.
    pub cell_mm: f64,
    pub floating: &'a [(String, Vec<String>, f64, [f64; 3])],
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn len(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}
fn normal(t: &[[f64; 3]; 3]) -> [f64; 3] {
    let n = cross(sub(t[1], t[0]), sub(t[2], t[0]));
    let l = len(n);
    if l > 0.0 {
        [n[0] / l, n[1] / l, n[2] / l]
    } else {
        [0.0; 3]
    }
}

/// Distance along `d` from `o` to triangle `t` (Möller–Trumbore), if hit beyond `tmin`.
fn ray_tri(o: [f64; 3], d: [f64; 3], t: &[[f64; 3]; 3], tmin: f64) -> Option<f64> {
    let e1 = sub(t[1], t[0]);
    let e2 = sub(t[2], t[0]);
    let p = cross(d, e2);
    let det = dot(e1, p);
    if det.abs() < 1e-18 {
        return None;
    }
    let inv = 1.0 / det;
    let s = sub(o, t[0]);
    let u = dot(s, p) * inv;
    if !(-1e-12..=1.0 + 1e-12).contains(&u) {
        return None;
    }
    let q = cross(s, e1);
    let v = dot(d, q) * inv;
    if v < -1e-12 || u + v > 1.0 + 1e-12 {
        return None;
    }
    let tt = dot(e2, q) * inv;
    (tt > tmin).then_some(tt)
}

/// Nearest crossing along `d` of a triangle facing `want` (> 0: facing along `d`, the ray leaves
/// a solid; < 0: facing against it, the ray enters one).
fn first_hit<'a>(o: [f64; 3], d: [f64; 3], tris: impl Iterator<Item = &'a [[f64; 3]; 3]>, want: f64, tmin: f64) -> f64 {
    let mut best = f64::INFINITY;
    for t in tris {
        let n = normal(t);
        if dot(n, d) * want <= 0.0 {
            continue;
        }
        if let Some(h) = ray_tri(o, d, t, tmin) {
            best = best.min(h);
        }
    }
    best
}

/// Winding number of a triangle soup around `p` (about 1 inside a closed, outward-facing part).
fn winding(tris: &[[[f64; 3]; 3]], p: [f64; 3]) -> f64 {
    let mut w = 0.0;
    for t in tris {
        let a = sub(t[0], p);
        let b = sub(t[1], p);
        let c = sub(t[2], p);
        let (la, lb, lc) = (len(a), len(b), len(c));
        let num = dot(a, cross(b, c));
        let den = la * lb * lc + dot(a, b) * lc + dot(b, c) * la + dot(c, a) * lb;
        w += 2.0 * num.atan2(den);
    }
    w / (4.0 * std::f64::consts::PI)
}

fn at_of(w: &Value) -> [f64; 3] {
    let v: Vec<f64> = w.get("point_mm").and_then(|p| p.as_array()).map(|a| a.iter().filter_map(|x| x.as_f64()).collect()).unwrap_or_default();
    if v.len() == 3 {
        [v[0], v[1], v[2]]
    } else {
        [0.0; 3]
    }
}

fn round6(x: f64) -> f64 {
    (x * 1e6).round() / 1e6
}

/// Fill `point_m`, `part` and `source` on every warning with a `point_mm`; say in the message when
/// the print step made the fault.
pub fn locate(warnings: &mut [Value], ctx: &Ctx) {
    if !warnings.iter().any(|w| w.get("point_mm").is_some_and(|p| p.is_array())) {
        return;
    }
    let mut tris = Vec::new();
    let mut tag = Vec::new();
    for (pi, p) in ctx.parts.iter().enumerate() {
        for t in p.tris {
            tris.push(*t);
            tag.push(pi as u32);
        }
    }
    if tris.is_empty() {
        return;
    }
    let bvh = ClosestBvh::new(tris, tag);
    for w in warnings.iter_mut() {
        let Some(at) = w.get("point_mm").and_then(|p| p.as_array()).and_then(|a| {
            let v: Vec<f64> = a.iter().filter_map(|x| x.as_f64()).collect();
            (v.len() == 3).then(|| [v[0], v[1], v[2]])
        }) else {
            continue;
        };
        let Some(near) = bvh.nearest(at, f64::INFINITY) else { continue };
        let pi = bvh.tag[near.tri as usize] as usize;
        let part = &ctx.parts[pi];
        let sh = ctx.shift.get(part.object).copied().unwrap_or([0.0; 3]);
        let k = ctx.mm_per_m;
        let at = match ctx.rot.get(part.object).copied().flatten() {
            Some(r) => {
                let u = crate::print::mat_t_vec(&r, sub(at, sh));
                [u[0] + sh[0], u[1] + sh[1], u[2] + sh[2]]
            }
            None => at,
        };
        w["point_m"] = json!([round6((at[0] - sh[0]) / k), round6((at[2] - sh[2]) / k), round6(-(at[1] - sh[1]) / k)]);
        w["part"] = json!(part.name);
        let code = w.get("code").and_then(|c| c.as_str()).unwrap_or("").to_string();
        let exact = ctx.exact.get(part.object).copied().unwrap_or(false);
        let mut model_gap = f64::INFINITY;
        let (source, why) = if exact {
            ("model", String::new())
        } else {
            judge(&code, w, ctx, &bvh, &near, pi, &mut model_gap)
        };
        w["source"] = json!(source);
        // Slice 39b: a closing gap the grid made from a model gap within one grid cell of the limit
        // is as much the grid's rounding as the model's: advice, naming the two ways to be sure.
        let gap_only = code == "print_small_detail"
            && w.get("area_mm2").and_then(|x| x.as_f64()).unwrap_or(0.0) < ctx.min_detail * ctx.min_detail
            && w.get("relief_mm").and_then(|x| x.as_array()).map(|a| a.is_empty()).unwrap_or(true)
            // No part too small to make ("... smaller than 0.4 mm across").
            && !w["message"].as_str().unwrap_or("").contains(" mm across");
        if source == "print_step" && gap_only && model_gap.is_finite() && (model_gap - ctx.min_gap).abs() <= ctx.cell_mm {
            let msg = w["message"].as_str().unwrap_or("").to_string();
            w["advice"] = json!(true);
            w["near_limit"] = json!(true);
            w["message"] = json!(format!(
                "{msg}. The print step made this, not the model ({why}, within one grid cell of the {} mm limit), so it is advice: to be sure, give a finer resolution_mm= (cells of {} mm now), or let the part print exactly (closed parts that neither overlap nor touch; join touching ones with part.union)",
                crate::print_write::fmt_num(ctx.min_gap, 4),
                crate::print_write::fmt_num((ctx.cell_mm * 1e4).round() / 1e4, 4)
            ));
        } else if source == "print_step" {
            let msg = w["message"].as_str().unwrap_or("").to_string();
            w["message"] = json!(format!(
                "{msg}. The print step made this, not the model ({why}): the grid it rebuilt the solid on (cells of {} mm) did; give a finer resolution_mm=, or let the part print exactly (closed parts that neither overlap nor touch; join touching ones with part.union)",
                crate::print_write::fmt_num((ctx.cell_mm * 1e4).round() / 1e4, 4)
            ));
        }
    }
}

fn judge(
    code: &str,
    w: &Value,
    ctx: &Ctx,
    bvh: &ClosestBvh,
    near: &crate::print_edit::Nearest,
    pi: usize,
    model_gap: &mut f64,
) -> (&'static str, String) {
    let part = &ctx.parts[pi];
    let fmt = |x: f64| crate::print_write::fmt_num((x * 1000.0).round() / 1000.0, 3);
    match code {
        "print_thin_wall" | "print_small_detail" => {
            if !part.closed {
                return ("model", String::new());
            }
            let small = code == "print_small_detail";
            let area = w.get("area_mm2").and_then(|x| x.as_f64()).unwrap_or(0.0);
            let gap_area = w.get("gap_area_mm2").and_then(|x| x.as_f64()).unwrap_or(0.0);
            let floor = ctx.min_detail * ctx.min_detail;
            if small && area < floor && gap_area < floor {
                // Only low relief or parts too small: those are the model's.
                return ("model", String::new());
            }
            let t = &bvh.tris[near.tri as usize];
            let n = normal(t);
            let eps = 1e-6 * (1.0 + len(near.point));
            let q = near.point;
            let limit = if small { ctx.min_detail } else { ctx.min_wall };
            // The model's thickness about the point: the thinnest straight-through reading from
            // the part's faces within a wall's reach of it (an edge's side face alone reads along
            // the wall, not across it).
            let reach = near.dist + limit * 1.5;
            let at = at_of(w);
            // The nearest few dozen faces in reach (a finely meshed part has thousands).
            let mut cand: Vec<(f64, usize, [f64; 3])> = part
                .tris
                .iter()
                .enumerate()
                .filter_map(|(i, f)| {
                    let c = crate::print_exact::closest_on_tri(at, f);
                    let d = len(sub(c, at));
                    (d <= reach).then_some((d, i, c))
                })
                .collect();
            cand.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal).then(a.1.cmp(&b.1)));
            cand.truncate(48);
            let mut thick = f64::INFINITY;
            for &(_, i, c) in &cand {
                let f = &part.tris[i];
                let fnrm = normal(f);
                let inward = [-fnrm[0], -fnrm[1], -fnrm[2]];
                let o = sub(c, [fnrm[0] * eps, fnrm[1] * eps, fnrm[2] * eps]);
                thick = thick.min(first_hit(o, inward, part.tris.iter(), 1.0, 0.0));
            }
            // A small-detail warning of gaps alone says nothing of thickness.
            let thick_ok = (small && area < floor) || thick >= limit * 0.95;
            let mut gap_ok = true;
            let mut gap = f64::INFINITY;
            if small && gap_area >= floor {
                let obj = part.object;
                let others = ctx.parts.iter().filter(|p| p.object == obj).flat_map(|p| p.tris.iter());
                gap = first_hit([q[0] + n[0] * eps, q[1] + n[1] * eps, q[2] + n[2] * eps], n, others, -1.0, 0.0);
                gap_ok = gap >= ctx.min_gap * 0.95;
                *model_gap = gap;
            }
            if thick_ok && gap_ok && (thick.is_finite() || gap.is_finite()) {
                let mut bits = Vec::new();
                if thick.is_finite() && !(small && area < floor) {
                    bits.push(format!("'{}' is {} mm thick there in the model", part.name, fmt(thick)));
                }
                if gap.is_finite() && gap_area >= floor {
                    bits.push(format!("the model's gap there is {} mm", fmt(gap)));
                }
                ("print_step", bits.join(", and "))
            } else {
                ("model", String::new())
            }
        }
        "print_floating" => {
            // Floating pieces whose parts come within the grid's reach of the rest of their object
            // in the model were parted by the grid.
            let Some(f) = ctx.floating.first() else { return ("model", String::new()) };
            let reach = ctx.min_gap.max(ctx.cell_mm * 1.5);
            let piece: Vec<usize> = ctx.parts.iter().enumerate().filter(|(_, p)| f.1.iter().any(|n| n == p.name)).map(|(i, _)| i).collect();
            let Some(&first) = piece.first() else { return ("model", String::new()) };
            let obj = ctx.parts[first].object;
            let rest: Vec<[[f64; 3]; 3]> = ctx
                .parts
                .iter()
                .enumerate()
                .filter(|(i, p)| p.object == obj && !piece.contains(i))
                .flat_map(|(_, p)| p.tris.iter().copied())
                .collect();
            if rest.is_empty() {
                return ("model", String::new());
            }
            let n_rest = rest.len();
            let near_rest = ClosestBvh::new(rest, vec![0; n_rest]);
            let mut pts: Vec<[f64; 3]> = Vec::new();
            for &i in &piece {
                for t in ctx.parts[i].tris {
                    pts.push(t[0]);
                    pts.push([(t[0][0] + t[1][0] + t[2][0]) / 3.0, (t[0][1] + t[1][1] + t[2][1]) / 3.0, (t[0][2] + t[1][2] + t[2][2]) / 3.0]);
                }
            }
            let step = (pts.len() / 20000).max(1);
            let touch = pts.iter().step_by(step).filter_map(|p| near_rest.nearest(*p, reach)).map(|n| n.dist).fold(f64::INFINITY, f64::min);
            if touch.is_finite() {
                ("print_step", format!("in the model the piece comes within {} mm of the rest", fmt(touch)))
            } else {
                ("model", String::new())
            }
        }
        "print_trapped_volume" => {
            // A hollow whose middle lies inside a closed source part is the grid's.
            let Some(at) = w.get("point_mm").and_then(|p| p.as_array()).map(|a| a.iter().filter_map(|x| x.as_f64()).collect::<Vec<_>>()) else {
                return ("model", String::new());
            };
            if at.len() != 3 {
                return ("model", String::new());
            }
            let p = [at[0], at[1], at[2]];
            for sp in &ctx.parts {
                if sp.closed && winding(sp.tris, p) > 0.5 {
                    return ("print_step", format!("its middle lies inside '{}' in the model", sp.name));
                }
            }
            ("model", String::new())
        }
        _ => ("model", String::new()),
    }
}

/// `{"width", "depth", "height"}` of a print-orientation size `[x, y, z]` (Z up).
pub fn dims(size: [f64; 3], decimals: i32) -> Value {
    let m = 10f64.powi(decimals);
    json!({"width": (size[0] * m).round() / m, "depth": (size[1] * m).round() / m, "height": (size[2] * m).round() / m})
}
