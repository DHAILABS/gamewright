//! Slice 29 (printing): `--render print`, the printable solid in plain grey at print size on a
//! millimetre grid (a micron grid for parts under 2 mm), seen from four sides, with thin walls
//! (orange), small detail (red) and the checks' marks drawn on.

use crate::print::PrintResult;
use crate::print_solid::{cross3, len3, sub3};
use crate::render::{draw_text, RenderedImage};

const TILE: usize = 512;

/// A "nice" grid step (1, 2 or 5 times a power of ten) giving about `want` lines over `span`.
fn nice_step(span: f64, want: f64) -> f64 {
    let raw = (span / want).max(1e-12);
    let p = 10f64.powf(raw.log10().floor());
    for m in [1.0, 2.0, 5.0, 10.0] {
        if m * p >= raw {
            return m * p;
        }
    }
    10.0 * p
}

/// Views: (label, right axis vector, up axis = +Z, toward the viewer).
fn views() -> [(&'static str, [f64; 3], [f64; 3]); 4] {
    // The file's front is -Y; the asset's own left is +X.
    [
        ("front", [1.0, 0.0, 0.0], [0.0, -1.0, 0.0]),
        ("left", [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]),
        ("back", [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        ("right", [0.0, -1.0, 0.0], [-1.0, 0.0, 0.0]),
    ]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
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

pub fn render_print(r: &PrintResult) -> RenderedImage {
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
    let ext = sub3(hi, lo);
    let span = ext[0].max(ext[1]).max(ext[2]).max(1e-9);
    let micron_grid = span < 2.0;
    let step = nice_step(span, 12.0);
    let major = step * 5.0;
    let light = [0.35f64, -0.55, 0.75];
    let ll = len3(light);
    let light = [light[0] / ll, light[1] / ll, light[2] / ll];
    for (vi, (label, right, toward)) in views().iter().enumerate() {
        let ox = (vi % 2) * TILE;
        let oy = (vi / 2) * TILE;
        // Background and grid.
        fill_rect(&mut rgb, w, ox, oy, ox + TILE, oy + TILE, [236, 238, 240]);
        let c = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5, (lo[2] + hi[2]) * 0.5];
        let margin = 56.0;
        let scale = (TILE as f64 - 2.0 * margin) / span;
        let cu = dot(c, *right);
        let to_px = |p: [f64; 3]| -> (f64, f64, f64) {
            let u = dot(p, *right) - cu;
            let v = p[2] - c[2];
            (ox as f64 + TILE as f64 * 0.5 + u * scale, oy as f64 + TILE as f64 * 0.5 - v * scale, dot(p, *toward))
        };
        // Grid lines at multiples of `step` in the picture's own axes (u across, z up).
        let umin = -(TILE as f64 * 0.5) / scale + cu;
        let umax = (TILE as f64 * 0.5) / scale + cu;
        let zmin = c[2] - (TILE as f64 * 0.5) / scale;
        let zmax = c[2] + (TILE as f64 * 0.5) / scale;
        let mut g = (umin / step).floor() * step;
        while g <= umax {
            let x = (ox as f64 + TILE as f64 * 0.5 + (g - cu) * scale).round() as i64;
            if x >= ox as i64 && x < (ox + TILE) as i64 {
                let is_major = ((g / major).round() * major - g).abs() < step * 1e-6;
                let col = if is_major { [190, 194, 200] } else { [218, 221, 225] };
                fill_rect(&mut rgb, w, x as usize, oy, x as usize + 1, oy + TILE, col);
            }
            g += step;
        }
        let mut g = (zmin / step).floor() * step;
        while g <= zmax {
            let y = (oy as f64 + TILE as f64 * 0.5 - (g - c[2]) * scale).round() as i64;
            if y >= oy as i64 && y < (oy + TILE) as i64 {
                let is_major = ((g / major).round() * major - g).abs() < step * 1e-6;
                let col = if is_major { [190, 194, 200] } else { [218, 221, 225] };
                fill_rect(&mut rgb, w, ox, y as usize, ox + TILE, y as usize + 1, col);
            }
            g += step;
        }
        // The build plate (z = lowest point).
        let (_, yb, _) = to_px([c[0], c[1], lo[2]]);
        let yb = yb.round() as i64;
        if yb >= oy as i64 && yb + 2 < (oy + TILE) as i64 {
            fill_rect(&mut rgb, w, ox, yb as usize, ox + TILE, yb as usize + 2, [90, 90, 96]);
        }
        // Triangles with a depth buffer.
        let mut depth = vec![f64::NEG_INFINITY; TILE * TILE];
        for (oi, o) in r.objects.iter().enumerate() {
            let flags = r.tri_flags.get(oi);
            for (ti, t) in o.tris.iter().enumerate() {
                let p = [o.verts[t[0] as usize], o.verts[t[1] as usize], o.verts[t[2] as usize]];
                let n = cross3(sub3(p[1], p[0]), sub3(p[2], p[0]));
                let nl = len3(n);
                if nl <= 0.0 || dot(n, *toward) <= 0.0 {
                    continue;
                }
                let n = [n[0] / nl, n[1] / nl, n[2] / nl];
                let shade = 0.35 + 0.65 * dot(n, light).max(0.0);
                let base = match flags.and_then(|f| f.get(ti)).copied().unwrap_or(0) {
                    2 => [225.0, 40.0, 40.0],
                    1 => [240.0, 150.0, 30.0],
                    _ => [178.0, 178.0, 178.0],
                };
                let col = [(base[0] * shade) as u8, (base[1] * shade) as u8, (base[2] * shade) as u8];
                let q: Vec<(f64, f64, f64)> = p.iter().map(|x| to_px(*x)).collect();
                let minx = q.iter().map(|x| x.0).fold(f64::INFINITY, f64::min).floor().max(ox as f64) as i64;
                let maxx = q.iter().map(|x| x.0).fold(f64::NEG_INFINITY, f64::max).ceil().min((ox + TILE - 1) as f64) as i64;
                let miny = q.iter().map(|x| x.1).fold(f64::INFINITY, f64::min).floor().max(oy as f64) as i64;
                let maxy = q.iter().map(|x| x.1).fold(f64::NEG_INFINITY, f64::max).ceil().min((oy + TILE - 1) as f64) as i64;
                let area = (q[1].0 - q[0].0) * (q[2].1 - q[0].1) - (q[2].0 - q[0].0) * (q[1].1 - q[0].1);
                if area.abs() < 1e-12 {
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
                        let di = (y as usize - oy) * TILE + (x as usize - ox);
                        if d > depth[di] {
                            depth[di] = d;
                            let i = (y as usize * w + x as usize) * 3;
                            rgb[i..i + 3].copy_from_slice(&col);
                        }
                    }
                }
            }
        }
        // Marks: a ring round each check's point.
        for (p, _) in &r.marks {
            let (x, y, _) = to_px(*p);
            for a in 0..96 {
                let ang = std::f64::consts::TAU * a as f64 / 96.0;
                for rr in [13.0, 14.0, 15.0] {
                    let (px, py) = ((x + rr * ang.cos()).round() as i64, (y + rr * ang.sin()).round() as i64);
                    if px >= ox as i64 && px < (ox + TILE) as i64 && py >= oy as i64 && py < (oy + TILE) as i64 {
                        let i = (py as usize * w + px as usize) * 3;
                        rgb[i..i + 3].copy_from_slice(&[200, 0, 160]);
                    }
                }
            }
        }
        // Labels.
        let unit = if micron_grid { format!("grid {} um", crate::print_write::fmt_num(step * 1000.0, 3)) } else { format!("grid {} mm", crate::print_write::fmt_num(step, 4)) };
        draw_text(&mut rgb, w, h, ox + 8, oy + 8, &format!("print: {label}"), 2, [30, 30, 36]);
        draw_text(&mut rgb, w, h, ox + 8, oy + 28, &unit, 1, [60, 60, 70]);
        let size = if r.micron || micron_grid {
            format!("{} x {} x {} um", crate::print_write::fmt_num(ext[0] * 1000.0, 1), crate::print_write::fmt_num(ext[1] * 1000.0, 1), crate::print_write::fmt_num(ext[2] * 1000.0, 1))
        } else {
            format!("{} x {} x {} mm", crate::print_write::fmt_num(ext[0], 2), crate::print_write::fmt_num(ext[1], 2), crate::print_write::fmt_num(ext[2], 2))
        };
        draw_text(&mut rgb, w, h, ox + 8, oy + TILE - 18, &size, 1, [60, 60, 70]);
        // Tile border.
        fill_rect(&mut rgb, w, ox, oy, ox + TILE, oy + 1, [120, 120, 120]);
        fill_rect(&mut rgb, w, ox, oy, ox + 1, oy + TILE, [120, 120, 120]);
    }
    RenderedImage { width: w as u32, height: h as u32, rgb }
}
