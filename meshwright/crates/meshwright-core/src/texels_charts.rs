//! Slice 35: charts the atlas need not hold at full density.
//!
//! `adjust_charts` runs on every representative part's charts before packing:
//! - the part's `texels(weight=)` scales its charts' density (`weight=0`: a token chart);
//! - faces no view can see (inside another part, or pressed flat against one) leave their charts
//!   for one token chart per part (a few texels);
//! - side-by-side coplanar charts of one part join (`texels_planar`), and slanted charts turn
//!   upright when that saves a quarter of their box.

use crate::atlas::{CopyGroup, RawChart};
use crate::scene::{PartMesh, SceneMesh};
use crate::texels::TOKEN_DENSITY_SCALE;

/// Which triangles of which parts no view can see (filled in by `for_scene`).
#[derive(Default)]
pub(crate) struct HiddenFaces {
    /// Per mesh, per triangle: true when hidden in every copy that shares it.
    pub(crate) hidden: Vec<Vec<bool>>,
}

impl HiddenFaces {
    pub(crate) fn for_scene(scene: &SceneMesh, groups: &[CopyGroup]) -> Self {
        crate::texels_hidden::find_hidden_faces(scene, groups)
    }

}

type Uv3 = [[f64; 2]; 3];

/// Developer aid: with `MW_DEBUG_TEXELS=<file>`, append a line to that file.
pub(crate) fn debug_line(line: &str) {
    if let Some(path) = std::env::var_os("MW_DEBUG_TEXELS") {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(f, "{line}");
        }
    }
}

/// Developer aid: per part, the atlas pixels its charts (gutters included) take.
pub(crate) fn debug_atlas_use(scene: &SceneMesh, charts: &[crate::atlas::PackedChart], gutter: u32) {
    if std::env::var_os("MW_DEBUG_TEXELS").is_none() {
        return;
    }
    let mut per: std::collections::HashMap<usize, (u64, u64, usize)> = std::collections::HashMap::new();
    for c in charts {
        let e = per.entry(c.rep_mesh_idx).or_insert((0, 0, 0));
        e.0 += (c.px_w as u64) * (c.px_h as u64);
        e.1 += ((c.px_w + gutter) as u64) * ((c.px_h + gutter) as u64);
        e.2 += 1;
    }
    let mut v: Vec<_> = per.into_iter().collect();
    v.sort_by(|a, b| b.1 .1.cmp(&a.1 .1));
    for (mi, (inner, outer, n)) in v.into_iter().take(60) {
        debug_line(&format!("use {} charts {} inner {} with_gutter {}", scene.meshes[mi].name, n, inner, outer));
    }
}

fn cross2(o: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

/// Turn a slanted chart so its smallest bounding rectangle is upright (film findings 3, item 3:
/// a 12.8 m slanted stair stringer took about 350 m² of atlas room, packed by its upright box).
/// Only when that saves at least a quarter of the chart's box.
fn turn_upright(pm: &PartMesh, rc: &RawChart) -> Option<Vec<Uv3>> {
    let uvs: Vec<Uv3> = match &rc.override_uvs {
        Some(ov) => ov.clone(),
        None => rc.tri_indices.iter().map(|&t| pm.triangles[t].uv).collect(),
    };
    let mut pts: Vec<[f64; 2]> = uvs.iter().flat_map(|u| u.iter().copied()).collect();
    if pts.len() < 3 {
        return None;
    }
    let box_area = (rc.u_max - rc.u_min) * (rc.v_max - rc.v_min);
    if !(box_area > 1e-6) {
        return None;
    }
    pts.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    pts.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9);
    if pts.len() < 3 {
        return None;
    }
    // Monotone chain convex hull.
    let mut hull: Vec<[f64; 2]> = Vec::with_capacity(pts.len() + 1);
    for &p in pts.iter().chain(pts.iter().rev().skip(1)) {
        while hull.len() >= 2 && cross2(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0.0 {
            hull.pop();
        }
        hull.push(p);
    }
    hull.pop();
    if hull.len() < 3 {
        return None;
    }
    let mut best = (box_area, 0.0_f64, 1.0_f64);
    for i in 0..hull.len() {
        let a = hull[i];
        let b = hull[(i + 1) % hull.len()];
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l = (dx * dx + dy * dy).sqrt();
        if l < 1e-9 {
            continue;
        }
        let (c, s) = (dx / l, dy / l);
        let (mut x0, mut x1, mut y0, mut y1) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
        for p in &hull {
            let x = p[0] * c + p[1] * s;
            let y = -p[0] * s + p[1] * c;
            x0 = x0.min(x);
            x1 = x1.max(x);
            y0 = y0.min(y);
            y1 = y1.max(y);
        }
        let area = (x1 - x0) * (y1 - y0);
        if area < best.0 - 1e-12 {
            best = (area, c, s);
        }
    }
    if best.0 > 0.75 * box_area {
        return None;
    }
    let (c, s) = (best.1, best.2);
    let rot = |p: [f64; 2]| [p[0] * c + p[1] * s, -p[0] * s + p[1] * c];
    Some(uvs.iter().map(|u| [rot(u[0]), rot(u[1]), rot(u[2])]).collect())
}

fn chart_uvs(pm: &PartMesh, rc: &RawChart) -> Vec<Uv3> {
    match &rc.override_uvs {
        Some(ov) => ov.clone(),
        None => rc.tri_indices.iter().map(|&t| pm.triangles[t].uv).collect(),
    }
}

/// One token chart (a few texels) holding `tris` (their layouts may overlap: nobody sees them).
fn token_chart(rep: usize, pm: &PartMesh, tris: Vec<usize>, uvs: Vec<Uv3>) -> RawChart {
    let mut rc = crate::atlas::build_raw_chart_with_uvs(rep, pm, tris, Some(uvs));
    rc.density_scale = TOKEN_DENSITY_SCALE;
    rc.is_buried = false;
    rc
}

pub(crate) fn adjust_charts(scene: &SceneMesh, group: &CopyGroup, charts: &mut Vec<RawChart>, hidden: &HiddenFaces) {
    let rep = group.rep_mesh_idx;
    let pm = &scene.meshes[rep];
    if charts.is_empty() {
        return;
    }
    let factor = pm.texels.density_factor();
    let plain = !crate::cards::is_card_mesh(pm)
        && !crate::transparent::part_is_cutout(pm)
        && pm.soft_meta.is_none();
    // weight=0: the whole part is one token chart.
    if pm.texels.weight <= 0.0 && plain {
        let mut tris = Vec::new();
        let mut uvs = Vec::new();
        for rc in charts.iter() {
            tris.extend_from_slice(&rc.tri_indices);
            uvs.extend(chart_uvs(pm, rc));
        }
        *charts = vec![token_chart(rep, pm, tris, uvs)];
        return;
    }
    // Faces no view sees: split them out of their charts into one token chart for the part.
    let mut hidden_tris = Vec::new();
    let mut hidden_uvs = Vec::new();
    if plain {
        if let Some(h) = hidden.hidden.get(rep).filter(|h| !h.is_empty()) {
            let old = std::mem::take(charts);
            for rc in old {
                if rc.is_canonical_head || !rc.tri_indices.iter().any(|&t| h[t]) {
                    charts.push(rc);
                    continue;
                }
                let uvs = chart_uvs(pm, &rc);
                let (mut vt, mut vu) = (Vec::new(), Vec::new());
                for (k, &t) in rc.tri_indices.iter().enumerate() {
                    if h[t] {
                        hidden_tris.push(t);
                        hidden_uvs.push(uvs[k]);
                    } else {
                        vt.push(t);
                        vu.push(uvs[k]);
                    }
                }
                if !vt.is_empty() {
                    let (scale, buried) = (rc.density_scale, rc.is_buried);
                    let mut nc = crate::atlas::build_raw_chart_with_uvs(rep, pm, vt, Some(vu));
                    nc.density_scale = scale;
                    nc.is_buried = buried;
                    charts.push(nc);
                }
            }
            debug_line(&format!("hidden {} tris of {} in {}", hidden_tris.len(), pm.triangles.len(), pm.name));
        }
    }
    if plain && charts.len() > 1 {
        let eligible: Vec<bool> = charts.iter().map(|c| !c.is_canonical_head).collect();
        let taken = std::mem::take(charts);
        *charts = crate::texels_planar::join_planar_charts(rep, pm, taken, &eligible);
    }
    for rc in charts.iter_mut() {
        if plain && !rc.is_canonical_head {
            if let Some(turned) = turn_upright(pm, rc) {
                let (scale, buried) = (rc.density_scale, rc.is_buried);
                let tris = std::mem::take(&mut rc.tri_indices);
                *rc = crate::atlas::build_raw_chart_with_uvs(rep, pm, tris, Some(turned));
                rc.density_scale = scale;
                rc.is_buried = buried;
            }
        }
        if factor != 1.0 {
            rc.density_scale *= factor;
        }
    }
    if !hidden_tris.is_empty() {
        charts.push(token_chart(rep, pm, hidden_tris, hidden_uvs));
    }
}
