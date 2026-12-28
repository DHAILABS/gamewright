//! Slice 11b: blending painted atlases across seams.
//!
//! In `painted`, two triangles that meet on one continuous surface but sit in different atlas
//! charts are painted from different neighbourhoods: occlusion and crevice masks are filtered
//! inside each chart, moss and lichen read those masks through sharp thresholds, and brushwork on
//! parts without a world-space unwrap is laid out in chart coordinates. So the colour stepped at
//! the seam (the `atlas_seam` advice on merged walls, fallen blocks and field stones). After the
//! atlas is composed and before its gutters are dilated, each such seam is blended: the colour
//! just inside each side is sampled along the edge, and both sides are pulled towards their
//! average, fully at the edge and fading to nothing [`SEAM_BLEND_REACH_PX`] texels in. Texture
//! detail away from the seam is untouched. Seams are found as `check_atlas_seams` finds them:
//! coplanar faces of flat parts or smooth-continuous faces of smooth parts, with one material and
//! colour.

use std::collections::HashMap;

use crate::atlas::AtlasLayout;
use crate::scene::SceneMesh;

/// How far into each chart (texels of a 1024 atlas) the blend reaches.
pub const SEAM_BLEND_REACH_PX: f64 = 2.5;

struct Side {
    p0: [f64; 2],
    dir: [f64; 2],
    len: f64,
    inward: [f64; 2],
    inset: f64,
    chart: i32,
}

impl Side {
    fn new(uv: [[f64; 2]; 3], c0: usize, c1: usize, chart: usize, sf: f64) -> Option<Side> {
        let opp = 3 - c0 - c1;
        let p0 = [uv[c0][0] * sf, uv[c0][1] * sf];
        let p1 = [uv[c1][0] * sf, uv[c1][1] * sf];
        let po = [uv[opp][0] * sf, uv[opp][1] * sf];
        let d = [p1[0] - p0[0], p1[1] - p0[1]];
        let len = d[0].hypot(d[1]);
        if len < 1e-6 {
            return None;
        }
        let dir = [d[0] / len, d[1] / len];
        let mut inward = [-dir[1], dir[0]];
        let alt = (po[0] - p0[0]) * inward[0] + (po[1] - p0[1]) * inward[1];
        if alt < 0.0 {
            inward = [-inward[0], -inward[1]];
        }
        let alt = alt.abs();
        if alt < 1e-6 {
            return None;
        }
        Some(Side { p0, dir, len, inward, inset: (0.4 * alt).min(0.6), chart: chart as i32 })
    }

    fn inner_point(&self, t: f64) -> [f64; 2] {
        [
            self.p0[0] + self.dir[0] * self.len * t + self.inward[0] * self.inset,
            self.p0[1] + self.dir[1] * self.len * t + self.inward[1] * self.inset,
        ]
    }
}

/// Bilinear sample at pixel coordinates `p` from texels of chart `chart` only.
fn sample_chart(src: &[f32], mask_chart_id: &[i32], s: usize, chart: i32, p: [f64; 2]) -> Option<[f32; 3]> {
    let fx = p[0] - 0.5;
    let fy = p[1] - 0.5;
    let x0 = fx.floor();
    let y0 = fy.floor();
    let tx = (fx - x0) as f32;
    let ty = (fy - y0) as f32;
    let mut acc = [0.0_f32; 3];
    let mut wsum = 0.0_f32;
    for (dx, dy, w) in [(0, 0, (1.0 - tx) * (1.0 - ty)), (1, 0, tx * (1.0 - ty)), (0, 1, (1.0 - tx) * ty), (1, 1, tx * ty)] {
        let x = x0 as i64 + dx;
        let y = y0 as i64 + dy;
        if x < 0 || y < 0 || x >= s as i64 || y >= s as i64 || w <= 0.0 {
            continue;
        }
        let i = y as usize * s + x as usize;
        if mask_chart_id[i] != chart {
            continue;
        }
        for c in 0..3 {
            acc[c] += src[i * 3 + c] * w;
        }
        wsum += w;
    }
    if wsum < 0.05 {
        return None;
    }
    Some([acc[0] / wsum, acc[1] / wsum, acc[2] / wsum])
}

fn quant(p: crate::math::Vec3) -> (i64, i64, i64) {
    ((p.x * 10000.0).round() as i64, (p.y * 10000.0).round() as i64, (p.z * 10000.0).round() as i64)
}

/// Blend the composed painted base colour (`s * s * 3`, sRGB bytes) across atlas seams.
pub(crate) fn blend_atlas_seams(scene: &SceneMesh, layout: &AtlasLayout, rgb: &mut [u8], mask_chart_id: &[i32], s: usize) {
    let sf = s as f64;
    let reach = (SEAM_BLEND_REACH_PX * sf / 1024.0).max(2.0);
    let uv_seam_tol = 1.5 / sf;
    let src: Vec<f32> = rgb.iter().map(|&v| v as f32).collect();
    let mut corr = vec![0.0_f32; s * s * 3];
    let mut wsum = vec![0.0_f32; s * s];
    let mut is_rep = vec![false; scene.meshes.len()];
    for c in &layout.charts {
        if let Some(r) = is_rep.get_mut(c.rep_mesh_idx) {
            *r = true;
        }
    }

    for (mi, pm) in scene.meshes.iter().enumerate() {
        let tris = &pm.triangles;
        if !is_rep[mi] || tris.len() < 2 {
            continue;
        }
        let uvs = &layout.atlas_uvs[mi];
        let cids = &layout.tri_chart_id[mi];
        type Key3 = ((i64, i64, i64), (i64, i64, i64));
        let mut edge_map: HashMap<Key3, Vec<(usize, usize, usize)>> = HashMap::with_capacity(tris.len() * 2);
        for (ti, tri) in tris.iter().enumerate() {
            for e in 0..3 {
                let (c0, c1) = (e, (e + 1) % 3);
                let (p0, p1) = (quant(tri.v[c0]), quant(tri.v[c1]));
                if p0 == p1 {
                    continue;
                }
                let (key, lo, hi) = if p0 < p1 { ((p0, p1), c0, c1) } else { ((p1, p0), c1, c0) };
                edge_map.entry(key).or_default().push((ti, lo, hi));
            }
        }
        let mut keys: Vec<&Key3> = edge_map.keys().collect();
        keys.sort_unstable();
        for key in keys {
            let entries = &edge_map[key];
            if entries.len() != 2 {
                continue;
            }
            let (ta, a0, a1) = entries[0];
            let (tb, b0, b1) = entries[1];
            let (tri_a, tri_b) = (&tris[ta], &tris[tb]);
            if pm.is_smooth {
                if tri_a.normal.dot(tri_b.normal) < 0.85
                    || tri_a.v_normals[a0].dot(tri_b.v_normals[b0]) < 0.90
                    || tri_a.v_normals[a1].dot(tri_b.v_normals[b1]) < 0.90
                {
                    continue;
                }
            } else if tri_a.normal.dot(tri_b.normal) < 0.995 {
                continue;
            }
            if pm.triangle_material(ta) != pm.triangle_material(tb) || tri_a.color_idx != tri_b.color_idx {
                continue;
            }
            let (ua0, ua1, ub0, ub1) = (uvs[ta][a0], uvs[ta][a1], uvs[tb][b0], uvs[tb][b1]);
            let d0 = (ua0[0] - ub0[0]).hypot(ua0[1] - ub0[1]);
            let d1 = (ua1[0] - ub1[0]).hypot(ua1[1] - ub1[1]);
            if cids[ta] == cids[tb] && d0 <= uv_seam_tol && d1 <= uv_seam_tol {
                continue;
            }
            let (Some(sa), Some(sb)) = (
                Side::new(uvs[ta], a0, a1, cids[ta], sf),
                Side::new(uvs[tb], b0, b1, cids[tb], sf),
            ) else {
                continue;
            };
            let n = ((sa.len.max(sb.len) / 0.5).ceil() as usize + 1).clamp(2, 4096);
            let mut da = vec![[0.0_f32; 3]; n];
            let mut db = vec![[0.0_f32; 3]; n];
            for i in 0..n {
                let t = i as f64 / (n - 1) as f64;
                let ca = sample_chart(&src, mask_chart_id, s, sa.chart, sa.inner_point(t));
                let cb = sample_chart(&src, mask_chart_id, s, sb.chart, sb.inner_point(t));
                if let (Some(ca), Some(cb)) = (ca, cb) {
                    for c in 0..3 {
                        let mid = 0.5 * (ca[c] + cb[c]);
                        da[i][c] = mid - ca[c];
                        db[i][c] = mid - cb[c];
                    }
                }
            }
            for (side, d) in [(&sa, &da), (&sb, &db)] {
                accumulate(side, d, reach, mask_chart_id, s, &mut corr, &mut wsum);
            }
        }
    }

    for i in 0..s * s {
        let w = wsum[i];
        if w <= 0.0 {
            continue;
        }
        let k = 1.0 / w.max(1.0);
        for c in 0..3 {
            rgb[i * 3 + c] = (src[i * 3 + c] + corr[i * 3 + c] * k).round().clamp(0.0, 255.0) as u8;
        }
    }
}

fn accumulate(side: &Side, d: &[[f32; 3]], reach: f64, mask_chart_id: &[i32], s: usize, corr: &mut [f32], wsum: &mut [f32]) {
    let p1 = [side.p0[0] + side.dir[0] * side.len, side.p0[1] + side.dir[1] * side.len];
    let pad = reach + 1.0;
    let x0 = (side.p0[0].min(p1[0]) - pad).floor().max(0.0) as usize;
    let x1 = ((side.p0[0].max(p1[0]) + pad).ceil() as usize).min(s - 1);
    let y0 = (side.p0[1].min(p1[1]) - pad).floor().max(0.0) as usize;
    let y1 = ((side.p0[1].max(p1[1]) + pad).ceil() as usize).min(s - 1);
    let n = d.len();
    for py in y0..=y1 {
        for px in x0..=x1 {
            let idx = py * s + px;
            if mask_chart_id[idx] != side.chart {
                continue;
            }
            let rel = [px as f64 + 0.5 - side.p0[0], py as f64 + 0.5 - side.p0[1]];
            let along = rel[0] * side.dir[0] + rel[1] * side.dir[1];
            let depth = rel[0] * side.inward[0] + rel[1] * side.inward[1];
            if along < -0.5 || along > side.len + 0.5 || depth < -0.75 || depth > reach {
                continue;
            }
            let f = (1.0 - depth.max(0.0) / reach).clamp(0.0, 1.0);
            let w = (f * f * (3.0 - 2.0 * f)) as f32;
            if w <= 1e-4 {
                continue;
            }
            let ft = (along / side.len).clamp(0.0, 1.0) * (n - 1) as f64;
            let i0 = (ft.floor() as usize).min(n - 1);
            let i1 = (i0 + 1).min(n - 1);
            let lt = (ft - i0 as f64) as f32;
            for c in 0..3 {
                corr[idx * 3 + c] += w * (d[i0][c] + (d[i1][c] - d[i0][c]) * lt);
            }
            wsum[idx] += w;
        }
    }
}
