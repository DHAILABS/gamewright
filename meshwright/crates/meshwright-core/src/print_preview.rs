//! Slice 29b (print shop): `--render "print preview"`, what the customer gets: the print solid in
//! the offer's colour and finish (matte filament, satin resin, grainy powder), at print size, with
//! layer lines where the offer's layer height shows at that size, and the faces that need support
//! striped. Four views on one sheet (front left, front, top, back right), and a close-up of the
//! surface at layer scale in the first.

use crate::print::PrintResult;
use crate::print_extra::{Finish, PreviewSpec};
use crate::print_solid::{cross3, len3, sub3};
use crate::render::{draw_text, RenderedImage};

const TILE: usize = 512;
const INSET: usize = 168;

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn norm(a: [f64; 3]) -> [f64; 3] {
    let l = len3(a).max(1e-300);
    [a[0] / l, a[1] / l, a[2] / l]
}

fn fill_rect(rgb: &mut [u8], w: usize, x0: usize, y0: usize, x1: usize, y1: usize, c: [u8; 3]) {
    for y in y0..y1 {
        for x in x0..x1 {
            let i = (y * w + x) * 3;
            if i + 2 < rgb.len() {
                rgb[i..i + 3].copy_from_slice(&c);
            }
        }
    }
}

fn hash3(x: i64, y: i64, z: i64) -> f64 {
    let mut h = (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ (z as u64).wrapping_mul(0x1656_67B1_9E37_79F9);
    h ^= h >> 31;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 29;
    (h >> 11) as f64 / (1u64 << 53) as f64
}

/// A view: toward the viewer, with right and up in the picture.
struct View {
    label: &'static str,
    right: [f64; 3],
    up: [f64; 3],
    toward: [f64; 3],
}

fn view(label: &'static str, toward: [f64; 3]) -> View {
    let t = norm(toward);
    let (right, up) = if t[2].abs() > 0.999 {
        ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0])
    } else {
        let r = norm(cross3([0.0, 0.0, 1.0], t));
        (r, cross3(t, r))
    };
    View { label, right, up, toward: t }
}

struct Frame {
    ox: usize,
    oy: usize,
    size: usize,
    /// Picture centre in world units along right and up.
    cu: f64,
    cv: f64,
    scale: f64,
}

#[allow(clippy::too_many_arguments)]
fn draw(r: &PrintResult, look: &PreviewSpec, v: &View, f: &Frame, rgb: &mut [u8], w: usize, supports: bool, lines_amp: f64) {
    let light = norm([0.35, -0.55, 0.75]);
    let half = norm([light[0] + v.toward[0], light[1] + v.toward[1], light[2] + v.toward[2]]);
    let base = [look.rgb[0] as f64, look.rgb[1] as f64, look.rgb[2] as f64];
    let layer = look.layer_mm.max(1e-9);
    let grain = match look.finish {
        Finish::Grainy => 0.09,
        _ => 0.0,
    };
    let (spec_k, spec_n) = match look.finish {
        Finish::Matte | Finish::Grainy => (0.0, 1.0),
        Finish::Satin => (0.22, 24.0),
        Finish::Gloss => (0.55, 90.0),
    };
    let mut depth = vec![f64::NEG_INFINITY; f.size * f.size];
    let fill = norm([-0.5, 0.6, 0.35]);
    for o in &r.objects {
        let zmin = o.verts.iter().map(|p| p[2]).fold(f64::INFINITY, f64::min);
        let corners = corner_normals(&o.verts, &o.tris);
        for (ti, t) in o.tris.iter().enumerate() {
            let p = [o.verts[t[0] as usize], o.verts[t[1] as usize], o.verts[t[2] as usize]];
            let n = cross3(sub3(p[1], p[0]), sub3(p[2], p[0]));
            let nl = len3(n);
            if nl <= 0.0 || dot(n, v.toward) <= 0.0 {
                continue;
            }
            let n = [n[0] / nl, n[1] / nl, n[2] / nl];
            let cn = corners[ti];
            let cz = (p[0][2] + p[1][2] + p[2][2]) / 3.0;
            let needs_support = supports && n[2] < -std::f64::consts::FRAC_1_SQRT_2 && cz > zmin + 2.0 * o.cell_mm;
            // Layer lines show on walls, not on faces lying flat (each is one layer's top).
            let wall = (1.0 - n[2].abs()).clamp(0.0, 1.0);
            let q: Vec<(f64, f64, f64)> = p
                .iter()
                .map(|x| {
                    let u = dot(*x, v.right) - f.cu;
                    let vv = dot(*x, v.up) - f.cv;
                    (f.ox as f64 + f.size as f64 * 0.5 + u * f.scale, f.oy as f64 + f.size as f64 * 0.5 - vv * f.scale, dot(*x, v.toward))
                })
                .collect();
            let minx = q.iter().map(|x| x.0).fold(f64::INFINITY, f64::min).floor().max(f.ox as f64) as i64;
            let maxx = q.iter().map(|x| x.0).fold(f64::NEG_INFINITY, f64::max).ceil().min((f.ox + f.size - 1) as f64) as i64;
            let miny = q.iter().map(|x| x.1).fold(f64::INFINITY, f64::min).floor().max(f.oy as f64) as i64;
            let maxy = q.iter().map(|x| x.1).fold(f64::NEG_INFINITY, f64::max).ceil().min((f.oy + f.size - 1) as f64) as i64;
            let area = (q[1].0 - q[0].0) * (q[2].1 - q[0].1) - (q[2].0 - q[0].0) * (q[1].1 - q[0].1);
            if area.abs() < 1e-12 || minx > maxx || miny > maxy {
                continue;
            }
            for y in miny..=maxy {
                for x in minx..=maxx {
                    let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
                    let w0 = ((q[1].0 - px) * (q[2].1 - py) - (q[2].0 - px) * (q[1].1 - py)) / area;
                    let w1 = ((q[2].0 - px) * (q[0].1 - py) - (q[0].0 - px) * (q[2].1 - py)) / area;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                        continue;
                    }
                    let d = w0 * q[0].2 + w1 * q[1].2 + w2 * q[2].2;
                    let di = (y as usize - f.oy) * f.size + (x as usize - f.ox);
                    if d <= depth[di] {
                        continue;
                    }
                    depth[di] = d;
                    let wp = [
                        w0 * p[0][0] + w1 * p[1][0] + w2 * p[2][0],
                        w0 * p[0][1] + w1 * p[1][1] + w2 * p[2][1],
                        w0 * p[0][2] + w1 * p[1][2] + w2 * p[2][2],
                    ];
                    let sn = norm([
                        w0 * cn[0][0] + w1 * cn[1][0] + w2 * cn[2][0],
                        w0 * cn[0][1] + w1 * cn[1][1] + w2 * cn[2][1],
                        w0 * cn[0][2] + w1 * cn[1][2] + w2 * cn[2][2],
                    ]);
                    let diffuse = 0.26 + 0.6 * dot(sn, light).max(0.0) + 0.3 * dot(sn, fill).max(0.0);
                    let spec = if spec_k > 0.0 { spec_k * dot(sn, half).max(0.0).powf(spec_n) * 255.0 } else { 0.0 };
                    let mut s = diffuse;
                    if lines_amp > 0.0 {
                        // A dark seam where one layer meets the next.
                        let fr = (wp[2] / layer).rem_euclid(1.0);
                        let seam = (1.0 - (fr - 0.5).abs() * 2.0).powi(6);
                        s *= 1.0 - lines_amp * wall * seam;
                    }
                    if grain > 0.0 {
                        let g = 0.12;
                        s *= 1.0 + grain * (hash3((wp[0] / g).floor() as i64, (wp[1] / g).floor() as i64, (wp[2] / g).floor() as i64) - 0.5) * 2.0;
                    }
                    let mut col = [base[0] * s + spec, base[1] * s + spec, base[2] * s + spec];
                    if needs_support && ((x + y).rem_euclid(9) < 3) {
                        col = [col[0] * 0.45 + 40.0 * 0.55, col[1] * 0.45 + 110.0 * 0.55, col[2] * 0.45 + 230.0 * 0.55];
                    }
                    let i = (y as usize * w + x as usize) * 3;
                    rgb[i] = col[0].clamp(0.0, 255.0) as u8;
                    rgb[i + 1] = col[1].clamp(0.0, 255.0) as u8;
                    rgb[i + 2] = col[2].clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
}

/// Smooth normals at each triangle's corners: the area-weighted mean of the faces round the
/// corner that turn less than 40 degrees from this face (edges sharper than that stay sharp).
fn corner_normals(verts: &[[f64; 3]], tris: &[[u32; 3]]) -> Vec<[[f64; 3]; 3]> {
    let fnorm: Vec<[f64; 3]> = tris
        .iter()
        .map(|t| cross3(sub3(verts[t[1] as usize], verts[t[0] as usize]), sub3(verts[t[2] as usize], verts[t[0] as usize])))
        .collect();
    let mut at: Vec<Vec<u32>> = vec![Vec::new(); verts.len()];
    for (ti, t) in tris.iter().enumerate() {
        for &v in t {
            at[v as usize].push(ti as u32);
        }
    }
    let cos_lim = 40f64.to_radians().cos();
    tris.iter()
        .enumerate()
        .map(|(ti, t)| {
            let own = norm(fnorm[ti]);
            let mut out = [own; 3];
            for (c, &v) in t.iter().enumerate() {
                let mut s = [0.0; 3];
                for &fj in &at[v as usize] {
                    let fnj = fnorm[fj as usize];
                    if dot(norm(fnj), own) >= cos_lim {
                        s = [s[0] + fnj[0], s[1] + fnj[1], s[2] + fnj[2]];
                    }
                }
                if len3(s) > 0.0 {
                    out[c] = norm(s);
                }
            }
            out
        })
        .collect()
}

fn view_bounds(r: &PrintResult, v: &View) -> ([f64; 2], [f64; 2]) {
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for o in &r.objects {
        for p in &o.verts {
            let q = [dot(*p, v.right), dot(*p, v.up)];
            for a in 0..2 {
                lo[a] = lo[a].min(q[a]);
                hi[a] = hi[a].max(q[a]);
            }
        }
    }
    (lo, hi)
}

fn view_extent(r: &PrintResult, v: &View) -> (f64, f64) {
    let (lo, hi) = view_bounds(r, v);
    (hi[0] - lo[0], hi[1] - lo[1])
}

fn view_centre(r: &PrintResult, v: &View) -> (f64, f64) {
    let (lo, hi) = view_bounds(r, v);
    ((lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5)
}

/// How strongly layer lines are drawn for a layer of `layer_mm` seen at `px_per_mm`: none where a
/// layer is under 1.5 pixels (the picture cannot show it) or under 0.04 mm (the eye cannot).
fn line_strength(layer_mm: f64, px_per_mm: f64) -> f64 {
    if layer_mm * px_per_mm < 1.5 || layer_mm < 0.04 {
        return 0.0;
    }
    (0.08 + 0.9 * (layer_mm - 0.04)).clamp(0.08, 0.35)
}

pub fn render_preview(r: &PrintResult, look: Option<&PreviewSpec>) -> RenderedImage {
    let fallback = PreviewSpec::default();
    let look = look.unwrap_or(&fallback);
    let (w, h) = (TILE * 2, TILE * 2);
    let mut rgb = vec![0u8; w * h * 3];
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for o in &r.objects {
        for v in &o.verts {
            for a in 0..3 {
                lo[a] = lo[a].min(v[a]);
                hi[a] = hi[a].max(v[a]);
            }
        }
    }
    let c = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5, (lo[2] + hi[2]) * 0.5];
    let radius = 0.5 * len3(sub3(hi, lo)).max(1e-9);
    let supports = r.report.get("supports").and_then(|x| x.as_bool()).unwrap_or(false);
    let views = [
        view("front left", [0.62, -0.62, 0.48]),
        view("front", [0.0, -1.0, 0.0]),
        view("top", [0.0, 0.0, 1.0]),
        view("back right", [-0.62, 0.62, 0.48]),
    ];
    let _ = radius;
    let scale = views
        .iter()
        .map(|v| {
            let (su, sv) = view_extent(r, v);
            ((TILE as f64 - 2.0 * 48.0) / su.max(1e-9)).min((TILE as f64 - 2.0 * 64.0) / sv.max(1e-9))
        })
        .fold(f64::INFINITY, f64::min);
    let lines = line_strength(look.layer_mm, scale);
    let unit = if r.micron { 1000.0 } else { 1.0 };
    let ext = sub3(hi, lo);
    for (vi, v) in views.iter().enumerate() {
        let ox = (vi % 2) * TILE;
        let oy = (vi / 2) * TILE;
        // A soft studio backdrop.
        for y in 0..TILE {
            let g = (246.0 - 22.0 * y as f64 / TILE as f64) as u8;
            fill_rect(&mut rgb, w, ox, oy + y, ox + TILE, oy + y + 1, [g, g, g.saturating_add(2)]);
        }
        // Fit this view: the solid's extent along the picture's own axes (one scale for all four,
        // the smallest, so sizes compare between views).
        let (cu, cv) = view_centre(r, v);
        let f = Frame { ox, oy, size: TILE, cu, cv, scale };
        draw(r, look, v, &f, &mut rgb, w, supports, lines);
        draw_text(&mut rgb, w, h, ox + 8, oy + 8, &format!("print preview: {}", v.label), 2, [30, 30, 36]);
        if vi == 0 {
            let lab = if look.label.is_empty() { format!("{} finish", look.finish.as_str()) } else { look.label.clone() };
            draw_text(&mut rgb, w, h, ox + 8, oy + 28, &lab, 1, [50, 50, 60]);
            let lay = if lines > 0.0 {
                format!("layers {} mm", crate::print_write::fmt_num(look.layer_mm, 3))
            } else {
                format!("layers {} mm: too fine to see at this size; close-up below", crate::print_write::fmt_num(look.layer_mm, 3))
            };
            draw_text(&mut rgb, w, h, ox + 8, oy + 42, &lay, 1, [50, 50, 60]);
        }
        if vi == 1 {
            let size = if r.micron {
                format!("{} x {} x {} um", crate::print_write::fmt_num(ext[0] * unit, 1), crate::print_write::fmt_num(ext[1] * unit, 1), crate::print_write::fmt_num(ext[2] * unit, 1))
            } else {
                format!("{} x {} x {} mm", crate::print_write::fmt_num(ext[0], 2), crate::print_write::fmt_num(ext[1], 2), crate::print_write::fmt_num(ext[2], 2))
            };
            draw_text(&mut rgb, w, h, ox + 8, oy + 28, &size, 1, [50, 50, 60]);
        }
        if supports && vi == 3 {
            fill_rect(&mut rgb, w, ox + 8, oy + 30, ox + 22, oy + 40, [70, 120, 220]);
            draw_text(&mut rgb, w, h, ox + 28, oy + 30, "stripes: supports go here", 1, [50, 50, 60]);
        }
        fill_rect(&mut rgb, w, ox, oy, ox + TILE, oy + 1, [150, 150, 150]);
        fill_rect(&mut rgb, w, ox, oy, ox + 1, oy + TILE, [150, 150, 150]);
    }
    // Close-up: the first view at a scale where one layer is six pixels, at the model's middle.
    let zoom = (6.0 / look.layer_mm.max(1e-9)).max(scale * 4.0);
    if zoom > scale * 1.5 {
        let (ix, iy) = (TILE - INSET - 10, TILE - INSET - 10);
        fill_rect(&mut rgb, w, ix - 2, iy - 2, ix + INSET + 2, iy + INSET + 2, [90, 90, 96]);
        fill_rect(&mut rgb, w, ix, iy, ix + INSET, iy + INSET, [236, 236, 238]);
        let v = &views[0];
        // Aim at the visible surface nearest the model's middle, seen from this view.
        let f = Frame { ox: ix, oy: iy, size: INSET, cu: dot(c, v.right), cv: dot(c, v.up), scale: zoom };
        let close_lines = line_strength(look.layer_mm, zoom).max(if look.layer_mm >= 0.02 { 0.12 } else { 0.0 });
        draw(r, look, v, &f, &mut rgb, w, supports, close_lines);
        let mm = INSET as f64 / zoom;
        draw_text(&mut rgb, w, h, ix + 4, iy + INSET - 12, &format!("close-up {} mm", crate::print_write::fmt_num(mm, 2)), 1, [30, 30, 36]);
    }
    RenderedImage { width: w as u32, height: h as u32, rgb }
}
