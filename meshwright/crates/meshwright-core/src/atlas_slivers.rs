//! Slice 11b: slivers in the baked atlas.
//!
//! The atlas G-buffer takes a texel for a triangle when the texel's centre lies inside it (with a
//! small barycentric margin). A sliver thinner than a texel — a bevel strip on a far wall, often
//! packed as a chart of its own one or two texels high — can hold no texel centre at all, so its
//! texels kept the atlas's grey fill and showed as grey lines in `painted` and `realistic` (the
//! `atlas_seam` advice on merged walls of bevelled blocks). Every triangle of a chart that took no
//! texel at all now takes the free texels of its chart within [`SLIVER_REACH_PX`] of it, with the
//! barycentric coordinates of the nearest point on the triangle. In a chart at most
//! [`THIN_CHART_PX`] texels across that holds texels, the free texels copy the chart's own nearest
//! texel, so the gutter fill cannot bring in a neighbouring chart's colour. Wider charts that hold
//! texels are untouched, so atlases without thin or empty charts do not change.

use crate::atlas::AtlasLayout;
use crate::bake::AtlasTexel;

/// How far (in texels) from a sliver a free texel may be and still be given to it.
pub const SLIVER_REACH_PX: f64 = 0.75;

/// Charts this thin (texels, inner box) give their free texels to their triangles.
pub const THIN_CHART_PX: u32 = 3;

/// Barycentric coordinates of the point of triangle `abc` nearest to `p`, and its distance.
pub fn nearest_bary_2d(p: [f64; 2], a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> ([f64; 3], f64) {
    let area2 = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    if area2.abs() > 1e-12 {
        let w0 = ((b[0] - p[0]) * (c[1] - p[1]) - (b[1] - p[1]) * (c[0] - p[0])) / area2;
        let w1 = ((c[0] - p[0]) * (a[1] - p[1]) - (c[1] - p[1]) * (a[0] - p[0])) / area2;
        let w2 = 1.0 - w0 - w1;
        if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
            return ([w0, w1, w2], 0.0);
        }
    }
    let corners = [a, b, c];
    let mut best = ([1.0, 0.0, 0.0], f64::INFINITY);
    for e in 0..3 {
        let (i, j) = (e, (e + 1) % 3);
        let (p0, p1) = (corners[i], corners[j]);
        let d = [p1[0] - p0[0], p1[1] - p0[1]];
        let len2 = d[0] * d[0] + d[1] * d[1];
        let t = if len2 > 1e-18 {
            (((p[0] - p0[0]) * d[0] + (p[1] - p0[1]) * d[1]) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let q = [p0[0] + d[0] * t, p0[1] + d[1] * t];
        let dist = (p[0] - q[0]).hypot(p[1] - q[1]);
        if dist < best.1 {
            let mut w = [0.0; 3];
            w[i] = 1.0 - t;
            w[j] = t;
            best = (w, dist);
        }
    }
    best
}

/// Height in pixels below which a triangle has no area in the atlas: its corners lie on one line
/// (a cloth's two faces unwrapped onto one edge), so no texel can say which of its edges in the
/// model it shows; it is left to the gutter fill as before.
pub const FLAT_IN_ATLAS_PX: f64 = 0.05;

/// Height of triangle `abc` (pixels) across its longest edge.
fn atlas_height(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    let longest = (b[0] - a[0]).hypot(b[1] - a[1]).max((c[0] - b[0]).hypot(c[1] - b[1])).max((a[0] - c[0]).hypot(a[1] - c[1]));
    if longest < 1e-12 {
        return 0.0;
    }
    ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs() / longest
}

/// Give every triangle that took no texel the free texels of its chart near it.
pub(crate) fn cover_sliver_triangles(layout: &AtlasLayout, gbuf: &mut [AtlasTexel]) {
    let s = layout.atlas_size as usize;
    let sf = layout.atlas_size as f64;
    for chart in &layout.charts {
        let mi = chart.rep_mesh_idx;
        let cid = chart.chart_id as i32;
        let tris = &layout.chart_tris[chart.chart_id];
        if tris.is_empty() {
            continue;
        }
        let x_lo = chart.px_x as usize;
        let y_lo = chart.px_y as usize;
        let x_hi = ((chart.px_x + chart.px_w) as usize).min(s).saturating_sub(1);
        let y_hi = ((chart.px_y + chart.px_h) as usize).min(s).saturating_sub(1);
        if x_hi < x_lo || y_hi < y_lo {
            continue;
        }
        let holds_texels = (y_lo..=y_hi).any(|py| (x_lo..=x_hi).any(|px| gbuf[py * s + px].chart_id == cid));
        // A chart that holds texels: a wide one is left to the gutter fill, which continues its
        // own colours over a sliver at its edge. In a thin one (at most THIN_CHART_PX texels
        // across) the gutter fill could reach a free texel from a neighbouring chart first, so its
        // free texels copy their nearest texel of the same chart instead (the nearest point on a
        // triangle that is almost flat in the atlas may lie on its far edge in the model).
        if holds_texels {
            if chart.px_w.min(chart.px_h) <= THIN_CHART_PX {
                fill_from_own_texels(gbuf, s, cid, (x_lo, x_hi, y_lo, y_hi));
            }
            continue;
        }
        // A chart that holds no texel at all: each triangle takes the free texels near it.
        for &ti in tris.iter() {
            let uv = layout.atlas_uvs[mi][ti];
            let p = [
                [uv[0][0] * sf, uv[0][1] * sf],
                [uv[1][0] * sf, uv[1][1] * sf],
                [uv[2][0] * sf, uv[2][1] * sf],
            ];
            if atlas_height(p[0], p[1], p[2]) < FLAT_IN_ATLAS_PX {
                continue;
            }
            let bx0 = (p[0][0].min(p[1][0]).min(p[2][0]) - SLIVER_REACH_PX).floor().max(x_lo as f64) as usize;
            let bx1 = (p[0][0].max(p[1][0]).max(p[2][0]) + SLIVER_REACH_PX).ceil().min(x_hi as f64) as usize;
            let by0 = (p[0][1].min(p[1][1]).min(p[2][1]) - SLIVER_REACH_PX).floor().max(y_lo as f64) as usize;
            let by1 = (p[0][1].max(p[1][1]).max(p[2][1]) + SLIVER_REACH_PX).ceil().min(y_hi as f64) as usize;
            if bx1 < bx0 || by1 < by0 {
                continue;
            }
            for py in by0..=by1 {
                for px in bx0..=bx1 {
                    let dst = &mut gbuf[py * s + px];
                    if dst.chart_id >= 0 {
                        continue;
                    }
                    let c = [px as f64 + 0.5, py as f64 + 0.5];
                    let (w, dist) = nearest_bary_2d(c, p[0], p[1], p[2]);
                    if dist > SLIVER_REACH_PX {
                        continue;
                    }
                    *dst = AtlasTexel {
                        mesh_idx: mi as u32,
                        tri_idx: ti as u32,
                        chart_id: cid,
                        bary: [w[0] as f32, w[1] as f32, w[2] as f32],
                        strict_inside: false,
                    };
                }
            }
        }
    }
}

/// Within one chart's box, give each free texel a copy of a neighbouring texel of chart `cid`,
/// ring by ring (left, right, up, down; each ring read from the one before), so the chart's own
/// texels reach the whole box.
fn fill_from_own_texels(gbuf: &mut [AtlasTexel], s: usize, cid: i32, rect: (usize, usize, usize, usize)) {
    let (x_lo, x_hi, y_lo, y_hi) = rect;
    let rings = (x_hi - x_lo).max(y_hi - y_lo) + 1;
    for _ in 0..rings {
        let mut changes: Vec<(usize, AtlasTexel)> = Vec::new();
        for py in y_lo..=y_hi {
            for px in x_lo..=x_hi {
                if gbuf[py * s + px].chart_id >= 0 {
                    continue;
                }
                let neighbours = [
                    (px > x_lo).then(|| py * s + px - 1),
                    (px < x_hi).then(|| py * s + px + 1),
                    (py > y_lo).then(|| (py - 1) * s + px),
                    (py < y_hi).then(|| (py + 1) * s + px),
                ];
                if let Some(src) = neighbours.into_iter().flatten().find(|&i| gbuf[i].chart_id == cid) {
                    let mut t = gbuf[src].clone();
                    t.strict_inside = false;
                    changes.push((py * s + px, t));
                }
            }
        }
        if changes.is_empty() {
            break;
        }
        for (i, t) in changes {
            gbuf[i] = t;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_bary_inside_and_outside() {
        let (w, d) = nearest_bary_2d([0.25, 0.25], [0.0, 0.0], [1.0, 0.0], [0.0, 1.0]);
        assert!(d == 0.0);
        assert!((w[0] - 0.5).abs() < 1e-9 && (w[1] - 0.25).abs() < 1e-9 && (w[2] - 0.25).abs() < 1e-9);
        // Below the bottom edge: nearest point is on edge a-b at x = 0.5.
        let (w, d) = nearest_bary_2d([0.5, -0.4], [0.0, 0.0], [1.0, 0.0], [0.0, 1.0]);
        assert!((d - 0.4).abs() < 1e-9);
        assert!((w[0] - 0.5).abs() < 1e-9 && (w[1] - 0.5).abs() < 1e-9 && w[2] == 0.0);
        // A degenerate (zero-area) sliver still gives the nearest point on its segment.
        let (w, d) = nearest_bary_2d([1.0, 0.3], [0.0, 0.0], [2.0, 0.0], [1.0, 0.0]);
        assert!((d - 0.3).abs() < 1e-9);
        assert!((w.iter().sum::<f64>() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn flat_and_thin_charts_are_treated_apart() {
        use crate::atlas::{AtlasLayout, PackedChart};
        let s = 32usize;
        let sf = s as f64;
        let chart = |id: usize, x: u32, y: u32, w: u32, h: u32| PackedChart {
            chart_id: id,
            rep_mesh_idx: 0,
            px_x: x,
            px_y: y,
            px_w: w,
            px_h: h,
            rotated: false,
            u_min: 0.0,
            v_min: 0.0,
            u_max: 0.1,
            v_max: 0.1,
            is_buried: false,
        };
        // Chart 0: a triangle with no area in the atlas (two corners on one point). Chart 1: a
        // thin chart holding one texel. Neither holds a texel from the cover's nearest points.
        let flat = [[2.2 / sf, 2.5 / sf], [12.0 / sf, 2.5 / sf], [12.0 / sf, 2.5 / sf]];
        let thin = [[2.0 / sf, 10.0 / sf], [14.0 / sf, 10.0 / sf], [8.0 / sf, 12.0 / sf]];
        let layout = AtlasLayout {
            atlas_size: s as u32,
            gutter_px: 1,
            texel_density_ppm: 100.0,
            packing_efficiency: 0.1,
            copy_groups: Vec::new(),
            charts: vec![chart(0, 2, 2, 11, 2), chart(1, 2, 10, 12, 2)],
            chart_tris: vec![vec![0], vec![1]],
            atlas_uvs: vec![vec![flat, thin]],
            tangents: Vec::new(),
            tri_chart_id: vec![vec![0, 1]],
            part_metrics: Vec::new(),
            visible_stretch: Vec::new(),
        };
        let empty = AtlasTexel { mesh_idx: 0, tri_idx: 0, chart_id: -1, bary: [0.0; 3], strict_inside: false };
        let mut gbuf = vec![empty; s * s];
        let held = AtlasTexel { mesh_idx: 0, tri_idx: 1, chart_id: 1, bary: [0.2, 0.3, 0.5], strict_inside: true };
        gbuf[10 * s + 8] = held.clone();
        cover_sliver_triangles(&layout, &mut gbuf);
        // The flat triangle takes nothing: the gutter fill handles it as before.
        assert!((2..4).all(|y| (2..13).all(|x| gbuf[y * s + x].chart_id < 0)));
        // The thin chart's box copies its own texel everywhere, and nothing outside it changes.
        for y in 10..12 {
            for x in 2..14 {
                let t = &gbuf[y * s + x];
                assert_eq!((t.chart_id, t.tri_idx, t.bary), (1, 1, held.bary), "({x}, {y})");
            }
        }
        assert_eq!(gbuf.iter().filter(|t| t.chart_id >= 0).count(), 24);
    }
}
