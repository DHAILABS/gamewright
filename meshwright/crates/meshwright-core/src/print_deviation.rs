//! Slice 29d: how far the print's surface lies from the model's, both ways.
//!
//! Points are laid on every triangle in a barycentric lattice (corners and edges included) with a
//! spacing that keeps each direction near `BUDGET` points. From the print, the distance to the
//! nearest source triangle; from the source, the distance to the nearest print triangle, leaving
//! out source surface that lies inside the printed solid (where overlapping parts were joined it
//! is not meant to be printed; where the print bulges past it, the print-side points measure the
//! bulge). The largest and the 95th percentile of all distances are reported.
//! An exact print reads near zero (its corners rounded to the files' precision).

use serde_json::{json, Value};

use crate::print::{round_to, SolidObject};
use crate::print_checks::Bvh;
use crate::print_edit::ClosestBvh;
use crate::print_solid::{cross3, dot3, len3, sub3};

/// About this many points each way.
pub const BUDGET: f64 = 100_000.0;

pub struct Deviation {
    pub max: f64,
    pub p95: f64,
    pub at: [f64; 3],
    pub samples: usize,
}

impl Deviation {
    pub fn to_json(&self) -> Value {
        json!({
            "max": round_to(self.max, 5),
            "p95": round_to(self.p95, 5),
            "max_point_mm": self.at.iter().map(|x| round_to(*x, 4)).collect::<Vec<_>>(),
            "samples": self.samples,
        })
    }
}

/// How a grid print's time grows as its cell shrinks: the steps after the ray cast work on the
/// surface (cell²), the ray cast and voids on the volume (cell³); measured in slice 29d's notes.
pub const TIME_EXPONENT: f64 = 2.0;

/// `print_coarse_grid`'s message: the cell, the deviation it gives, and `resolution_mm=` with the
/// time the wanted cell would take (`seconds`: this print so far).
pub fn coarse_advice(w: &mut Value, cell: f64, wanted: f64, dev: Option<&Deviation>, seconds: f64) {
    let f = |x: f64| crate::print_write::fmt_num(x, 3);
    let est = seconds * (cell / wanted.max(1e-12)).powf(TIME_EXPONENT);
    let dev_words = dev.map(|d| format!(", so the print lies up to {} mm from the model (95% within {} mm)", f(d.max), f(d.p95))).unwrap_or_default();
    let head = w["message"].as_str().unwrap_or("").split("; print smaller").next().unwrap_or("").to_string();
    let finer = if wanted < cell * 0.999 {
        format!(
            "; resolution_mm={} gives a finer grid in about {} s (this print took {} s), or print smaller",
            f(wanted),
            crate::print_write::fmt_num(est.max(0.1), 1),
            crate::print_write::fmt_num(seconds.max(0.1), 1)
        )
    } else {
        "; the model's surface is too large for a finer grid: print smaller".to_string()
    };
    w["message"] = json!(format!("{head}{dev_words}{finer}, or join overlapping parts into one solid (union) so it prints exactly"));
    w["cell_mm"] = json!(round_to(cell, 5));
    w["wanted_cell_mm"] = json!(round_to(wanted, 5));
    w["estimated_seconds"] = json!(round_to(est, 1));
    if let Some(d) = dev {
        w["deviation_mm"] = d.to_json();
    }
}

fn area(t: &[[f64; 3]; 3]) -> f64 {
    0.5 * len3(cross3(sub3(t[1], t[0]), sub3(t[2], t[0])))
}

/// About one point per `s²` of area over all of `tris`: a triangle larger than `4 s²` gets its
/// lattice; smaller ones give their centre each time the running area passes another `s²`.
fn points(tris: &[[[f64; 3]; 3]], s: f64, mut each: impl FnMut(usize, [f64; 3])) {
    let cell = s * s;
    let mut acc = 0.0;
    let mut tmp = Vec::new();
    for (i, t) in tris.iter().enumerate() {
        let a = area(t);
        if a > 4.0 * cell {
            tmp.clear();
            lattice(t, s, &mut tmp);
            for p in &tmp {
                each(i, *p);
            }
            continue;
        }
        acc += a;
        if acc >= cell {
            acc -= cell * (acc / cell).floor();
            each(i, [(t[0][0] + t[1][0] + t[2][0]) / 3.0, (t[0][1] + t[1][1] + t[2][1]) / 3.0, (t[0][2] + t[1][2] + t[2][2]) / 3.0]);
        }
    }
}

/// Lattice points on `t` about `s` apart (at most 64 steps along an edge).
fn lattice(t: &[[f64; 3]; 3], s: f64, out: &mut Vec<[f64; 3]>) {
    let e = len3(sub3(t[1], t[0])).max(len3(sub3(t[2], t[1]))).max(len3(sub3(t[0], t[2])));
    // Along the longest edge every `s`, but no more points than the area holds (slivers).
    let by_area = (2.0 * area(t) / (s * s)).sqrt().ceil() + 1.0;
    let n = ((e / s).ceil().min(by_area) as usize).clamp(1, 64);
    for i in 0..=n {
        for j in 0..=(n - i) {
            let (u, v) = (i as f64 / n as f64, j as f64 / n as f64);
            let w = 1.0 - u - v;
            out.push([
                t[0][0] * w + t[1][0] * u + t[2][0] * v,
                t[0][1] * w + t[1][1] * u + t[2][1] * v,
                t[0][2] * w + t[1][2] * u + t[2][2] * v,
            ]);
        }
    }
}

fn spacing(tris: &[[[f64; 3]; 3]], floor: f64) -> f64 {
    let a: f64 = tris.iter().map(area).sum();
    // About area / s² points (more on small triangles, whose corners always count), never finer
    // than `floor`.
    (a / BUDGET).sqrt().max(floor)
}

/// `sources`: the source triangles in print millimetres with their part index. Print triangles
/// no part made (hollows' and drain holes' walls) are not measured from.
pub fn measure(objects: &[SolidObject], sources: &[([[f64; 3]; 3], u32)], floor: f64) -> Option<Deviation> {
    if sources.is_empty() || objects.is_empty() {
        return None;
    }
    let src_tris: Vec<[[f64; 3]; 3]> = sources.iter().map(|s| s.0).collect();
    let src_tag: Vec<u32> = sources.iter().map(|s| s.1).collect();
    let src_near = ClosestBvh::new(src_tris.clone(), src_tag.clone());
    let mut print_tris: Vec<[[f64; 3]; 3]> = Vec::new();
    for o in objects {
        for (ti, t) in o.tris.iter().enumerate() {
            if o.tri_part[ti] == u32::MAX {
                continue;
            }
            print_tris.push([o.verts[t[0] as usize], o.verts[t[1] as usize], o.verts[t[2] as usize]]);
        }
    }
    if print_tris.is_empty() {
        return None;
    }
    let all_print: Vec<[[f64; 3]; 3]> = objects
        .iter()
        .flat_map(|o| o.tris.iter().map(move |t| [o.verts[t[0] as usize], o.verts[t[1] as usize], o.verts[t[2] as usize]]))
        .collect();
    let n_all = all_print.len();
    let print_ray = Bvh::new(all_print.clone(), vec![0; n_all]);
    let print_near = ClosestBvh::new(all_print, vec![0; n_all]);

    // Print to source.
    let s1 = spacing(&print_tris, floor);
    let mut pts1 = Vec::new();
    points(&print_tris, s1, |_, p| pts1.push(p));
    let d1: Vec<f64> = crate::print_threads::par_map(pts1.len(), |i| src_near.nearest(pts1[i], f64::INFINITY).map(|n| n.dist).unwrap_or(0.0));
    // Source to print, outside other parts only.
    let s2 = spacing(&src_tris, floor);
    let mut pts2: Vec<([f64; 3], u32)> = Vec::new();
    points(&src_tris, s2, |ti, p| pts2.push((p, src_tag[ti])));
    let dirs = [[0.5773, 0.5774, 0.5773], [-0.6, 0.48, -0.64], [0.36, -0.8, 0.48]];
    let on = floor * 1e-3;
    let d2: Vec<f64> = crate::print_threads::par_map(pts2.len(), |i| {
        let p = pts2[i].0;
        let d = print_near.nearest(p, f64::INFINITY).map(|n| n.dist).unwrap_or(0.0);
        if d <= on {
            return d;
        }
        // Model surface inside the printed solid is buried (where parts overlap, or inside a
        // merged part) or lies under a bulge the print-side points already measure: left out.
        // Inside when most rays first meet a print face from behind.
        let mut inside = 0;
        for dir in &dirs {
            if let Some((_, h)) = print_ray.ray(p, *dir, 0.0, f64::INFINITY, u32::MAX, u32::MAX) {
                let u = print_ray.tri(h);
                if dot3(cross3(sub3(u[1], u[0]), sub3(u[2], u[0])), *dir) > 0.0 {
                    inside += 1;
                }
            }
        }
        if inside >= 2 {
            f64::NAN
        } else {
            d
        }
    });
    let mut all: Vec<(f64, [f64; 3])> = d1.iter().zip(pts1.iter()).map(|(d, p)| (*d, *p)).collect();
    all.extend(d2.iter().zip(pts2.iter()).filter(|(d, _)| d.is_finite()).map(|(d, p)| (*d, p.0)));
    if all.is_empty() {
        return None;
    }
    let samples = all.len();
    let (mut max, mut at) = (0.0f64, all[0].1);
    for (d, p) in &all {
        if *d > max {
            max = *d;
            at = *p;
        }
    }
    let mut ds: Vec<f64> = all.into_iter().map(|x| x.0).collect();
    let k = ((ds.len() as f64 * 0.95).ceil() as usize).clamp(1, ds.len()) - 1;
    let (_, p95, _) = ds.select_nth_unstable_by(k, |a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    Some(Deviation { max, p95: *p95, at, samples })
}
