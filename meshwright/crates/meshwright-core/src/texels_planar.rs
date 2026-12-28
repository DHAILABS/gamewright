//! Slice 35: faces of one part that lie side by side in one plane share one chart.
//!
//! A merged row of blocks gave every block face its own chart and every chart its own gutter;
//! on a castle at 17 px/m a 0.3 m block face is 5 px with a 6 px gutter, so gutters took about
//! 60% of the sheet. Flat charts of one part that face the same way, lie within 5 cm of one plane
//! and sit within 3 cm of each other (the joints between blocks) are laid out together as they
//! stand, projected onto their common plane, as long as the shared box wastes little.

use crate::atlas::RawChart;
use crate::math::Vec3;
use crate::scene::PartMesh;

/// Faces this far apart (metres, in the plane) still join one chart.
const JOIN_GAP_M: f64 = 0.03;
/// Faces this far apart along the normal still count as one plane.
const PLANE_TOL_M: f64 = 0.05;
/// The joined chart's box may be at most this much larger than its members' boxes together.
const MAX_WASTE: f64 = 1.35;

type Uv3 = [[f64; 2]; 3];

struct Flat {
    idx: usize,
    n: Vec3,
    offset: f64,
    rect: [f64; 4],
    area: f64,
}

fn flat_normal(pm: &PartMesh, tris: &[usize]) -> Option<Vec3> {
    let mut sum = Vec3::ZERO;
    for &t in tris {
        let tri = &pm.triangles[t];
        sum = sum.add(tri.v[1].sub(tri.v[0]).cross(tri.v[2].sub(tri.v[0])));
    }
    if sum.length_sq() < 1e-24 {
        return None;
    }
    let n = sum.normalize();
    for &t in tris {
        let tri = &pm.triangles[t];
        let tn = tri.v[1].sub(tri.v[0]).cross(tri.v[2].sub(tri.v[0]));
        let l = tn.length();
        if l > 1e-14 && tn.scale(1.0 / l).dot(n) < 0.99985 {
            return None;
        }
    }
    Some(n)
}

fn basis(n: Vec3) -> (Vec3, Vec3) {
    let up = if n.y.abs() < 0.9 { Vec3::new(0.0, 1.0, 0.0) } else { Vec3::new(1.0, 0.0, 0.0) };
    let t1 = up.cross(n).normalize();
    let t2 = n.cross(t1).normalize();
    (t1, t2)
}

fn rects_touch(a: [f64; 4], b: [f64; 4], gap: f64) -> bool {
    a[0] <= b[2] + gap && b[0] <= a[2] + gap && a[1] <= b[3] + gap && b[1] <= a[3] + gap
}

fn rects_overlap(a: [f64; 4], b: [f64; 4]) -> bool {
    let e = 1e-6;
    a[0] < b[2] - e && b[0] < a[2] - e && a[1] < b[3] - e && b[1] < a[3] - e
}

fn union(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

fn rect_area(r: [f64; 4]) -> f64 {
    (r[2] - r[0]).max(0.0) * (r[3] - r[1]).max(0.0)
}

/// Join side-by-side coplanar charts of `pm` (only charts marked in `eligible`).
pub(crate) fn join_planar_charts(rep_mesh_idx: usize, pm: &PartMesh, charts: Vec<RawChart>, eligible: &[bool]) -> Vec<RawChart> {
    if charts.len() < 2 {
        return charts;
    }
    // Bucket flat charts by quantised normal.
    let mut flats: Vec<Flat> = Vec::new();
    for (i, c) in charts.iter().enumerate() {
        if !eligible[i] || c.is_buried || c.density_scale != 1.0 {
            continue;
        }
        let Some(n) = flat_normal(pm, &c.tri_indices) else { continue };
        let (t1, t2) = basis(n);
        let mut r = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
        for &t in &c.tri_indices {
            for v in pm.triangles[t].v {
                let (x, y) = (v.dot(t1), v.dot(t2));
                r = [r[0].min(x), r[1].min(y), r[2].max(x), r[3].max(y)];
            }
        }
        let offset = pm.triangles[c.tri_indices[0]].v[0].dot(n);
        flats.push(Flat { idx: i, n, offset, rect: r, area: rect_area(r) });
    }
    if flats.len() < 2 {
        return charts;
    }
    let key = |n: Vec3| ((n.x * 2000.0).round() as i64, (n.y * 2000.0).round() as i64, (n.z * 2000.0).round() as i64);
    flats.sort_by(|a, b| key(a.n).cmp(&key(b.n)).then(a.rect[0].total_cmp(&b.rect[0])).then(a.rect[1].total_cmp(&b.rect[1])).then(a.idx.cmp(&b.idx)));

    // Clusters: (normal, offset of first member, members, rect, member area).
    struct Cluster {
        n: Vec3,
        offset: f64,
        members: Vec<usize>,
        rects: Vec<[f64; 4]>,
        rect: [f64; 4],
        area: f64,
    }
    let mut clusters: Vec<Cluster> = Vec::new();
    let mut start = 0;
    while start < flats.len() {
        let k = key(flats[start].n);
        let mut end = start;
        while end < flats.len() && key(flats[end].n) == k {
            end += 1;
        }
        let first_cluster = clusters.len();
        for f in &flats[start..end] {
            let mut joined = false;
            for cl in clusters[first_cluster..].iter_mut() {
                if (cl.offset - f.offset).abs() > PLANE_TOL_M || !rects_touch(cl.rect, f.rect, JOIN_GAP_M) {
                    continue;
                }
                if cl.rects.iter().any(|r| rects_overlap(*r, f.rect)) {
                    continue;
                }
                let u = union(cl.rect, f.rect);
                if rect_area(u) > MAX_WASTE * (cl.area + f.area) + 1e-9 {
                    continue;
                }
                cl.members.push(f.idx);
                cl.rects.push(f.rect);
                cl.rect = u;
                cl.area += f.area;
                joined = true;
                break;
            }
            if !joined {
                clusters.push(Cluster { n: f.n, offset: f.offset, members: vec![f.idx], rects: vec![f.rect], rect: f.rect, area: f.area });
            }
        }
        start = end;
    }
    if clusters.iter().all(|c| c.members.len() == 1) {
        return charts;
    }
    let mut taken = vec![false; charts.len()];
    let mut joined: Vec<(usize, RawChart)> = Vec::new();
    for cl in &clusters {
        if cl.members.len() < 2 {
            continue;
        }
        let (t1, t2) = basis(cl.n);
        let mut tris = Vec::new();
        let mut uvs: Vec<Uv3> = Vec::new();
        for &m in &cl.members {
            taken[m] = true;
            for &t in &charts[m].tri_indices {
                let v = pm.triangles[t].v;
                tris.push(t);
                uvs.push([[v[0].dot(t1), v[0].dot(t2)], [v[1].dot(t1), v[1].dot(t2)], [v[2].dot(t1), v[2].dot(t2)]]);
            }
        }
        let first = *cl.members.iter().min().unwrap_or(&0);
        joined.push((first, crate::atlas::build_raw_chart_with_uvs(rep_mesh_idx, pm, tris, Some(uvs))));
    }
    // Keep the original order: each joined chart takes its first member's place.
    let mut out: Vec<RawChart> = Vec::with_capacity(charts.len());
    let mut joined_iter: std::collections::HashMap<usize, RawChart> = joined.into_iter().collect();
    for (i, c) in charts.into_iter().enumerate() {
        if let Some(j) = joined_iter.remove(&i) {
            out.push(j);
        } else if !taken[i] {
            out.push(c);
        }
    }
    out
}
