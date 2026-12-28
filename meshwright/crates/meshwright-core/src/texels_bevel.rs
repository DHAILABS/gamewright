//! Slice 35: bevels packed with their neighbour faces.
//!
//! A bevelled box whose bevel is large enough to stretch its box-projected charts was split into
//! one chart per facet: 6 faces, 12 strips and the corners (22 to 26 charts, each with its own
//! gutter). Here each thin facet group is folded flat about the edge it shares with a larger
//! chart (a hinge, so it keeps its exact size) and joins that chart, corners riding on a strip.
//! A fold that would overlap the chart is not made. A bevelled box costs about what a plain one does.

use std::collections::HashMap;

use crate::atlas::RawChart;
use crate::math::Vec3;
use crate::scene::PartMesh;

/// A facet group is thin when its narrow side is at most this share of its root chart's.
const THIN_SHARE: f64 = 0.5;
/// ... and at most this wide (metres).
const THIN_MAX_M: f64 = 0.08;

type Uv3 = [[f64; 2]; 3];

fn q(p: Vec3) -> (i64, i64, i64) {
    ((p.x * 1e5).round() as i64, (p.y * 1e5).round() as i64, (p.z * 1e5).round() as i64)
}

fn uvs_of(pm: &PartMesh, rc: &RawChart) -> Vec<Uv3> {
    match &rc.override_uvs {
        Some(ov) => ov.clone(),
        None => rc.tri_indices.iter().map(|&t| pm.triangles[t].uv).collect(),
    }
}

/// Exact flat layout of a planar facet group in its own plane (counter-clockwise seen from outside).
fn planar_layout(pm: &PartMesh, tris: &[usize]) -> Option<Vec<Uv3>> {
    let mut n = Vec3::ZERO;
    for &t in tris {
        let tri = &pm.triangles[t];
        n = n.add(tri.v[1].sub(tri.v[0]).cross(tri.v[2].sub(tri.v[0])));
    }
    if n.length_sq() < 1e-24 {
        return None;
    }
    let n = n.normalize();
    // Planar within 0.1 mm.
    let p0 = pm.triangles[tris[0]].v[0];
    for &t in tris {
        for v in pm.triangles[t].v {
            if v.sub(p0).dot(n).abs() > 1e-4 {
                return None;
            }
        }
    }
    let up = if n.y.abs() < 0.9 { Vec3::new(0.0, 1.0, 0.0) } else { Vec3::new(1.0, 0.0, 0.0) };
    let t1 = up.cross(n).normalize();
    let t2 = n.cross(t1).normalize();
    Some(
        tris.iter()
            .map(|&t| {
                let v = pm.triangles[t].v;
                [[v[0].dot(t1), v[0].dot(t2)], [v[1].dot(t1), v[1].dot(t2)], [v[2].dot(t1), v[2].dot(t2)]]
            })
            .collect(),
    )
}

fn signed_area(uv: &Uv3) -> f64 {
    (uv[1][0] - uv[0][0]) * (uv[2][1] - uv[0][1]) - (uv[1][1] - uv[0][1]) * (uv[2][0] - uv[0][0])
}

fn narrow_side(uvs: &[Uv3]) -> f64 {
    let (mut a, mut b, mut c, mut d) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for uv in uvs {
        for p in uv {
            a = a.min(p[0]);
            b = b.min(p[1]);
            c = c.max(p[0]);
            d = d.max(p[1]);
        }
    }
    (c - a).min(d - b)
}

fn shrink(uv: &Uv3) -> Uv3 {
    let cx = (uv[0][0] + uv[1][0] + uv[2][0]) / 3.0;
    let cy = (uv[0][1] + uv[1][1] + uv[2][1]) / 3.0;
    let s = 0.995;
    [
        [cx + (uv[0][0] - cx) * s, cy + (uv[0][1] - cy) * s],
        [cx + (uv[1][0] - cx) * s, cy + (uv[1][1] - cy) * s],
        [cx + (uv[2][0] - cx) * s, cy + (uv[2][1] - cy) * s],
    ]
}

/// Separating-axis test for two 2D triangles (shrunk slightly so shared edges do not count).
fn overlap(a: &Uv3, b: &Uv3) -> bool {
    let a = shrink(a);
    let b = shrink(b);
    for tri in [&a, &b] {
        for e in 0..3 {
            let p = tri[e];
            let q = tri[(e + 1) % 3];
            let axis = [-(q[1] - p[1]), q[0] - p[0]];
            let proj = |t: &Uv3| {
                let mut lo = f64::INFINITY;
                let mut hi = f64::NEG_INFINITY;
                for v in t {
                    let d = v[0] * axis[0] + v[1] * axis[1];
                    lo = lo.min(d);
                    hi = hi.max(d);
                }
                (lo, hi)
            };
            let (alo, ahi) = proj(&a);
            let (blo, bhi) = proj(&b);
            if ahi <= blo || bhi <= alo {
                return false;
            }
        }
    }
    true
}

struct Work {
    tris: Vec<usize>,
    uvs: Vec<Uv3>,
}

/// Fold thin facet groups (bevel strips and corners) onto their larger neighbours.
pub(crate) fn fold_bevel_charts(rep_mesh_idx: usize, pm: &PartMesh, charts: Vec<RawChart>) -> Vec<RawChart> {
    if charts.len() < 3 {
        return charts;
    }
    let n = charts.len();
    let uvs: Vec<Vec<Uv3>> = charts.iter().map(|c| uvs_of(pm, c)).collect();
    let layouts: Vec<Option<Vec<Uv3>>> = charts.iter().map(|c| planar_layout(pm, &c.tri_indices)).collect();
    let narrow: Vec<f64> = (0..n).map(|i| narrow_side(layouts[i].as_ref().unwrap_or(&uvs[i]))).collect();
    let area: Vec<f64> = charts
        .iter()
        .map(|c| {
            c.tri_indices
                .iter()
                .map(|&t| {
                    let tri = &pm.triangles[t];
                    0.5 * tri.v[1].sub(tri.v[0]).cross(tri.v[2].sub(tri.v[0])).length()
                })
                .sum::<f64>()
        })
        .collect();
    let mut chart_of_tri: HashMap<usize, (usize, usize)> = HashMap::new();
    for (ci, c) in charts.iter().enumerate() {
        for (li, &t) in c.tri_indices.iter().enumerate() {
            chart_of_tri.insert(t, (ci, li));
        }
    }
    // 3D edge -> triangles on it.
    let mut edges: HashMap<((i64, i64, i64), (i64, i64, i64)), Vec<(usize, usize)>> = HashMap::new();
    for c in &charts {
        for &t in &c.tri_indices {
            let v = pm.triangles[t].v;
            for e in 0..3 {
                let (a, b) = (q(v[e]), q(v[(e + 1) % 3]));
                let key = if a <= b { (a, b) } else { (b, a) };
                edges.entry(key).or_default().push((t, e));
            }
        }
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| area[b].total_cmp(&area[a]).then_with(|| a.cmp(&b)));

    let mut owner: Vec<Option<usize>> = vec![None; n];
    let mut roots: Vec<(usize, Work)> = Vec::new();
    for &r in &order {
        if owner[r].is_some() {
            continue;
        }
        owner[r] = Some(r);
        let mut work = Work { tris: charts[r].tri_indices.clone(), uvs: uvs[r].clone() };
        // uv of each placed (triangle, corner) in the root's frame.
        let mut placed: HashMap<usize, Uv3> = work.tris.iter().copied().zip(work.uvs.iter().copied()).collect();
        let root_sign = work.uvs.iter().map(signed_area).sum::<f64>().signum();
        let mut queue = vec![r];
        let mut head = 0;
        while head < queue.len() {
            let qc = queue[head];
            head += 1;
            let q_tris = if qc == r { charts[r].tri_indices.clone() } else { charts[qc].tri_indices.clone() };
            for &pt in &q_tris {
                let pv = pm.triangles[pt].v;
                for e in 0..3 {
                    let (a, b) = (q(pv[e]), q(pv[(e + 1) % 3]));
                    let key = if a <= b { (a, b) } else { (b, a) };
                    let Some(list) = edges.get(&key) else { continue };
                    for &(ct, ce) in list {
                        let Some(&(cc, _)) = chart_of_tri.get(&ct) else { continue };
                        if owner[cc].is_some() || narrow[cc] > THIN_MAX_M || narrow[cc] > THIN_SHARE * narrow[r] {
                            continue;
                        }
                        let Some(local) = layouts[cc].as_ref() else { continue };
                        let Some(puv) = placed.get(&pt) else { continue };
                        if let Some(new_uvs) = hinge(pm, &charts[cc].tri_indices, local, ct, ce, pt, e, puv, root_sign) {
                            if new_uvs.iter().any(|nu| work.uvs.iter().any(|w| overlap(nu, w))) {
                                continue;
                            }
                            owner[cc] = Some(r);
                            for (k, &t) in charts[cc].tri_indices.iter().enumerate() {
                                placed.insert(t, new_uvs[k]);
                                work.tris.push(t);
                                work.uvs.push(new_uvs[k]);
                            }
                            queue.push(cc);
                        }
                    }
                }
            }
        }
        roots.push((r, work));
    }
    if roots.len() == n {
        return charts;
    }
    roots.sort_by_key(|(r, _)| *r);
    roots
        .into_iter()
        .map(|(r, w)| {
            if w.tris.len() == charts[r].tri_indices.len() {
                // Untouched: keep the chart as it was (its own UVs, override or analytic).
                crate::atlas::build_raw_chart_with_uvs(rep_mesh_idx, pm, w.tris, charts[r].override_uvs.clone())
            } else {
                crate::atlas::build_raw_chart_with_uvs(rep_mesh_idx, pm, w.tris, Some(w.uvs))
            }
        })
        .collect()
}

/// Place a child facet group (`local` layout) so its edge `ce` of triangle `ct` lands on the
/// parent's edge `pe` of triangle `pt` (parent uv `puv`), folded to the far side of that edge.
#[allow(clippy::too_many_arguments)]
fn hinge(
    pm: &PartMesh,
    child_tris: &[usize],
    local: &[Uv3],
    ct: usize,
    ce: usize,
    pt: usize,
    pe: usize,
    puv: &Uv3,
    root_sign: f64,
) -> Option<Vec<Uv3>> {
    let ci = child_tris.iter().position(|&t| t == ct)?;
    let mirror = root_sign < 0.0;
    let fix = |p: [f64; 2]| if mirror { [-p[0], p[1]] } else { p };
    let local: Vec<Uv3> = local.iter().map(|uv| [fix(uv[0]), fix(uv[1]), fix(uv[2])]).collect();
    let pv = pm.triangles[pt].v;
    let cv = pm.triangles[ct].v;
    // Parent edge endpoints in the root frame, matched to the child's corners by position.
    let (p_a, p_b) = (puv[pe], puv[(pe + 1) % 3]);
    let (pa3, pb3) = (pv[pe], pv[(pe + 1) % 3]);
    let (c_a, c_b) = if q(cv[ce]) == q(pa3) {
        (local[ci][ce], local[ci][(ce + 1) % 3])
    } else if q(cv[(ce + 1) % 3]) == q(pa3) {
        (local[ci][(ce + 1) % 3], local[ci][ce])
    } else {
        return None;
    };
    let _ = pb3;
    let dp = [p_b[0] - p_a[0], p_b[1] - p_a[1]];
    let dc = [c_b[0] - c_a[0], c_b[1] - c_a[1]];
    let lp = (dp[0] * dp[0] + dp[1] * dp[1]).sqrt();
    let lc = (dc[0] * dc[0] + dc[1] * dc[1]).sqrt();
    if lp < 1e-9 || lc < 1e-9 || (lp / lc - 1.0).abs() > 0.02 {
        return None;
    }
    let ang = dp[1].atan2(dp[0]) - dc[1].atan2(dc[0]);
    let (s, c) = ang.sin_cos();
    let map = |p: [f64; 2]| {
        let x = p[0] - c_a[0];
        let y = p[1] - c_a[1];
        [p_a[0] + c * x - s * y, p_a[1] + s * x + c * y]
    };
    let out: Vec<Uv3> = local.iter().map(|uv| [map(uv[0]), map(uv[1]), map(uv[2])]).collect();
    // The child's far corner must lie on the other side of the edge from the parent's.
    let side = |p: [f64; 2]| dp[0] * (p[1] - p_a[1]) - dp[1] * (p[0] - p_a[0]);
    let p_far = puv[(pe + 2) % 3];
    let c_tri = out[ci];
    let c_far = (0..3)
        .map(|k| c_tri[k])
        .max_by(|a, b| side(*a).abs().total_cmp(&side(*b).abs()))?;
    if side(p_far) * side(c_far) >= 0.0 {
        return None;
    }
    // Winding must match the root's.
    if out.iter().any(|uv| signed_area(uv) * root_sign < 0.0) {
        return None;
    }
    Some(out)
}
