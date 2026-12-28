//! Slice 23: build-time checks and the report for scattered copies.
//!
//! - `scatter_floating`: a copy does not touch the surface it was scattered on, or its base
//!   stands off it (a defect).
//! - `scatter_overlap`: copies of one scatter pass through each other (a defect).
//! - `scatter_empty`: a scatter placed nothing (a defect) or under half of what its density or
//!   count asked for (advice), with the reasons points were turned down.
//!
//! `report["scatter"]` lists every scatter (copies, kinds, meshes, triangles, points tried and
//! turned down), and `repeated_copy_triangles` lets the budget count each copy mesh once.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::checks::{CheckOutput, ClusterInfo, ReportIssue, GROUND_TOLERANCE_M};
use crate::math::{round4, Aabb, Vec3};
use crate::scatter::{any_scatter, lookup_copy, lookup_empty, CopyPartInfo, PlacedFindings, ScatterRecord, TriGrid};
use crate::scene::{Asset, SceneMesh, SceneNode};

/// A copy touches its surface when some triangle comes within this of it.
pub const CONTACT_TOL_M: f64 = 0.0015;
/// Copies pass through each other when a corner of one lies this deep inside another.
pub const OVERLAP_TOL_M: f64 = 0.001;

/// How far a copy's base may stand off its surface before it floats.
fn base_gap_limit(height: f64) -> f64 {
    (0.05 * height).max(0.002)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ScatterEntryReport {
    pub name: String,
    pub on: String,
    pub copies: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wanted: Option<usize>,
    pub kinds: BTreeMap<String, usize>,
    pub merged: bool,
    /// Distinct meshes the copies use (1 when merged).
    pub meshes: usize,
    /// Triangles of every copy.
    pub triangles: usize,
    /// Triangles counting each distinct copy mesh once (what the budget counts).
    pub unique_triangles: usize,
    pub tried: usize,
    pub rejected: BTreeMap<String, usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usable_area_m2: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path_length_m: Option<f64>,
    pub floating: usize,
    pub overlapping: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ScatterReport {
    /// Copies placed by every scatter in the asset.
    pub copies: usize,
    /// Triangles of every copy.
    pub copy_triangles: usize,
    /// Copy triangles counting each distinct copy mesh once.
    pub unique_triangles: usize,
    pub scatters: Vec<ScatterEntryReport>,
}

/// Triangles of scattered copies beyond the first copy of each mesh: the budget leaves them out
/// (they are counted apart, in `report["scatter"]`). Zero when the asset has no scatter.
pub fn repeated_copy_triangles(scene: &SceneMesh) -> usize {
    if !any_scatter() {
        return 0;
    }
    let mut seen: HashSet<u64> = HashSet::new();
    let mut repeated = 0;
    for pm in &scene.meshes {
        if let Some(info) = lookup_copy(pm.source_id) {
            if info.record.merged {
                continue;
            }
            if !seen.insert(pm.source_id) {
                repeated += pm.triangles.len();
            }
        }
    }
    repeated
}

/// `floating_parts` treats each contact cluster as its own piece. Copies scattered on the ground
/// stand apart by design, so once an asset has a ground scatter, the ground holds every cluster
/// resting on it (lowest point at or below 1 mm): they join into one. Assets without a ground
/// scatter keep their clusters as before.
pub fn join_clusters_on_scattered_ground(scene: &SceneMesh, clusters: Vec<ClusterInfo>) -> Vec<ClusterInfo> {
    if clusters.len() < 2 || !any_scatter() {
        return clusters;
    }
    let has_ground_scatter = scene
        .meshes
        .iter()
        .any(|pm| lookup_copy(pm.source_id).is_some_and(|info| info.record.ground));
    if !has_ground_scatter {
        return clusters;
    }
    let resting: HashSet<&str> = scene
        .meshes
        .iter()
        .filter(|pm| pm.bounds.min.y <= GROUND_TOLERANCE_M + 1e-9)
        .map(|pm| pm.name.as_str())
        .collect();
    let mut out: Vec<ClusterInfo> = Vec::new();
    let mut ground_at: Option<usize> = None;
    for c in clusters {
        if c.parts.iter().any(|p| resting.contains(p.as_str())) {
            match ground_at {
                Some(i) => {
                    let g = &mut out[i];
                    g.parts.extend(c.parts);
                    g.nearest_cluster_distance_m = g.nearest_cluster_distance_m.min(c.nearest_cluster_distance_m);
                }
                None => {
                    ground_at = Some(out.len());
                    out.push(c);
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// One copy found in the scene: its meshes and where its base is.
struct FoundCopy {
    label: String,
    parts: Vec<String>,
    tris: Vec<[Vec3; 3]>,
    base: Vec3,
    up: Vec3,
    height: f64,
    kind: usize,
}

fn solid_angle(p: Vec3, t: &[Vec3; 3]) -> f64 {
    let a = t[0].sub(p);
    let b = t[1].sub(p);
    let c = t[2].sub(p);
    let (la, lb, lc) = (a.length(), b.length(), c.length());
    let num = a.dot(b.cross(c));
    let den = la * lb * lc + a.dot(b) * lc + b.dot(c) * la + c.dot(a) * lb;
    2.0 * num.atan2(den)
}

/// True when `p` is inside the (closed or nearly closed) triangle soup.
fn inside(p: Vec3, tris: &[[Vec3; 3]]) -> bool {
    let w: f64 = tris.iter().map(|t| solid_angle(p, t)).sum::<f64>() / (4.0 * std::f64::consts::PI);
    // Either winding: copies built by mirroring or lathes may face their triangles inwards.
    w.abs() > 0.5
}

fn tris_aabb(tris: &[[Vec3; 3]]) -> Aabb {
    let pts: Vec<Vec3> = tris.iter().flat_map(|t| t.iter().copied()).collect();
    if pts.is_empty() {
        return Aabb { min: Vec3::ZERO, max: Vec3::ZERO };
    }
    Aabb::from_points(&pts)
}

/// Deepest point of `a` inside `b` (beyond `OVERLAP_TOL_M`), if any. Corners alone miss copies of
/// one height side by side (their corners lie on each other's top and bottom), so edge midpoints
/// and triangle centres are tried as well.
fn penetration(a: &[[Vec3; 3]], b: &[[Vec3; 3]], b_box: Aabb) -> Option<f64> {
    let mut seen: HashSet<(i64, i64, i64)> = HashSet::new();
    let mut deepest: Option<f64> = None;
    for t in a {
        let mid = |p: Vec3, q: Vec3| p.add(q).scale(0.5);
        let samples = [
            t[0],
            t[1],
            t[2],
            mid(t[0], t[1]),
            mid(t[1], t[2]),
            mid(t[2], t[0]),
            t[0].add(t[1]).add(t[2]).scale(1.0 / 3.0),
        ];
        for v in samples {
            let k = ((v.x * 1e5).round() as i64, (v.y * 1e5).round() as i64, (v.z * 1e5).round() as i64);
            if !seen.insert(k) {
                continue;
            }
            if v.x < b_box.min.x || v.x > b_box.max.x || v.y < b_box.min.y || v.y > b_box.max.y || v.z < b_box.min.z || v.z > b_box.max.z {
                continue;
            }
            if !inside(v, b) {
                continue;
            }
            let d2 = b
                .iter()
                .map(|bt| crate::math::point_triangle_dist_sq(v, bt[0], bt[1], bt[2]))
                .fold(f64::INFINITY, f64::min);
            let d = d2.sqrt();
            if d > OVERLAP_TOL_M && deepest.map_or(true, |x| d > x) {
                deepest = Some(d);
            }
        }
    }
    deepest
}

/// How far a copy floats off its surface (`None`: it rests on it, or there is nothing to test).
fn floating_gap(tris: &[[Vec3; 3]], base: Vec3, up: Vec3, height: f64, grid: Option<&TriGrid>, ground: bool) -> Option<f64> {
    if grid.is_none() && !ground {
        return None;
    }
    // Lowest triangles first: a resting copy touches near its base.
    let mut order: Vec<usize> = (0..tris.len()).collect();
    let lift = |t: &[Vec3; 3]| t[0].add(t[1]).add(t[2]).scale(1.0 / 3.0).sub(base).dot(up);
    order.sort_by(|&a, &b| lift(&tris[a]).total_cmp(&lift(&tris[b])));
    let touching = match grid {
        Some(g) => order.iter().any(|&i| g.touches(tris[i], CONTACT_TOL_M)),
        None => tris.iter().any(|t| t.iter().any(|v| v.y <= CONTACT_TOL_M)),
    };
    if !touching {
        // Report the smallest distance from the copy's corners to the surface.
        let mut best = f64::INFINITY;
        for t in tris {
            for &v in t {
                let d = match grid {
                    Some(g) => g.nearest_within(v, 1.0).unwrap_or(1.0),
                    None => v.y.max(0.0),
                };
                best = best.min(d);
            }
        }
        return Some(if best.is_finite() { best } else { 1.0 });
    }
    let reach = height + 0.05;
    let gap = match grid {
        Some(g) => g.ray(base.add(up.scale(reach)), up.scale(-1.0), reach * 2.0).map(|t| t - reach),
        None => {
            if up.y > 1e-6 {
                Some(base.y / up.y)
            } else {
                None
            }
        }
    };
    match gap {
        Some(g) if g > base_gap_limit(height) => Some(g),
        _ => None,
    }
}

/// Floating copies and overlapping pairs among `copies` (label, triangles, base, up, height).
pub fn measure_copies(
    copies: &[(String, Vec<[Vec3; 3]>, Vec3, Vec3, f64)],
    grid: Option<&TriGrid>,
    ground: bool,
) -> PlacedFindings {
    let mut out = PlacedFindings::default();
    for (label, tris, base, up, h) in copies {
        if let Some(g) = floating_gap(tris, *base, *up, *h, grid, ground) {
            out.floating.push((label.clone(), g));
        }
    }
    let boxes: Vec<Aabb> = copies.iter().map(|c| tris_aabb(&c.1)).collect();
    let mut order: Vec<usize> = (0..copies.len()).collect();
    order.sort_by(|&a, &b| boxes[a].min.x.total_cmp(&boxes[b].min.x));
    for (oi, &i) in order.iter().enumerate() {
        for &j in &order[oi + 1..] {
            if boxes[j].min.x > boxes[i].max.x - OVERLAP_TOL_M {
                break;
            }
            let (a, b) = (boxes[i], boxes[j]);
            if a.max.y < b.min.y + OVERLAP_TOL_M
                || b.max.y < a.min.y + OVERLAP_TOL_M
                || a.max.z < b.min.z + OVERLAP_TOL_M
                || b.max.z < a.min.z + OVERLAP_TOL_M
            {
                continue;
            }
            let d1 = penetration(&copies[i].1, &copies[j].1, b);
            let d2 = penetration(&copies[j].1, &copies[i].1, a);
            if let Some(d) = match (d1, d2) {
                (Some(x), Some(y)) => Some(x.max(y)),
                (x, y) => x.or(y),
            } {
                let (p, q) = if i < j { (i, j) } else { (j, i) };
                out.overlapping.push((copies[p].0.clone(), copies[q].0.clone(), d));
            }
        }
    }
    out.overlapping.sort_by(|a, b| (a.0.as_str(), a.1.as_str()).cmp(&(b.0.as_str(), b.1.as_str())));
    out
}

fn collect_empty_groups(nodes: &[SceneNode], out: &mut Vec<String>) {
    for n in nodes {
        if let SceneNode::Group(g) = n {
            if g.children.is_empty() {
                out.push(g.name.clone());
            } else {
                collect_empty_groups(&g.children, out);
            }
        }
    }
}

fn rejected_map(r: &crate::scatter::Rejections) -> BTreeMap<String, usize> {
    let mut m = BTreeMap::new();
    for (k, v) in [
        ("facing", r.facing),
        ("height", r.height),
        ("mask", r.mask),
        ("cluster", r.cluster),
        ("avoid", r.avoid),
        ("crowded", r.crowded),
        ("off_path", r.off_path),
        ("ground", r.ground),
        ("covered", r.covered),
        ("edge", r.edge),
    ] {
        if v > 0 {
            m.insert(k.to_string(), v);
        }
    }
    m
}

/// "of 8192 points tried, 61% faced away (facing='up', within=30), ..." for `scatter_empty`.
fn reasons_text(rec: &ScatterRecord) -> String {
    let r = &rec.rejected;
    let tried = rec.tried.max(1) as f64;
    let pct = |n: usize| (100.0 * n as f64 / tried).round() as i64;
    let mut parts: Vec<(usize, String)> = Vec::new();
    if r.facing > 0 {
        let what = match &rec.facing {
            Some(f) => format!("facing={f:?}, within={}", round4(rec.within)),
            None => "slope=".to_string(),
        };
        parts.push((r.facing, format!("{}% faced the wrong way ({what})", pct(r.facing))));
    }
    if r.height > 0 {
        parts.push((r.height, format!("{}% were outside height=", pct(r.height))));
    }
    if r.mask > 0 {
        parts.push((r.mask, format!("{}% were outside mask={:?}", pct(r.mask), rec.masks.join(", "))));
    }
    if r.cluster > 0 {
        parts.push((r.cluster, format!("{}% were outside the clusters", pct(r.cluster))));
    }
    if r.avoid > 0 {
        parts.push((r.avoid, format!("{}% were too near an avoid= part", pct(r.avoid))));
    }
    if r.crowded > 0 {
        // Slice 23c: when crowding turned down most points, the surface is simply full.
        let usable = rec.tried.saturating_sub(r.facing + r.height + r.mask + r.cluster + r.covered);
        let full = r.crowded * 2 > usable.max(1);
        parts.push((
            r.crowded,
            if full {
                format!(
                    "{}% were too near another copy (spacing={}): the surface is full, {} copies of this size fill its {} m²",
                    pct(r.crowded),
                    round4(rec.spacing),
                    rec.placed,
                    round4(rec.usable_area)
                )
            } else {
                format!("{}% were too near another copy (spacing={})", pct(r.crowded), round4(rec.spacing))
            },
        ));
    }
    if r.covered > 0 {
        parts.push((r.covered, format!("{}% lay under another part of the terrain (a cliff)", pct(r.covered))));
    }
    if r.edge > 0 {
        parts.push((r.edge, format!("{}% would have stood with their foot past the surface's edge", pct(r.edge))));
    }
    if r.off_path > 0 {
        parts.push((r.off_path, format!("{}% did not fit on the path", pct(r.off_path))));
    }
    if r.ground > 0 {
        parts.push((r.ground, format!("{}% would have gone too deep below the ground", pct(r.ground))));
    }
    parts.sort_by(|a, b| b.0.cmp(&a.0));
    let list: Vec<String> = parts.into_iter().map(|p| p.1).collect();
    if list.is_empty() {
        format!("{} points tried", rec.tried)
    } else {
        format!("of {} points tried, {}", rec.tried, list.join(", "))
    }
}

fn empty_issue(rec: &ScatterRecord, placed: usize) -> Option<ReportIssue> {
    let asked = match rec.wanted {
        Some(w) => w,
        None => {
            if placed > 0 {
                return None;
            }
            1
        }
    };
    if placed > 0 && placed * 2 >= asked {
        return None;
    }
    let area = match rec.path_length {
        Some(l) => format!("{} m of path", round4(l)),
        None => format!("{} m² it may use", round4(rec.usable_area)),
    };
    let asked_text = match (rec.wanted, rec.density) {
        (Some(w), Some(d)) => format!("{w} copies (density {} over {area})", round4(d)),
        (Some(w), None) => format!("{w} copies"),
        (None, _) => "copies".to_string(),
    };
    let msg = format!(
        "Scatter '{}' placed {placed} of {asked_text} on '{}': {}. Widen facing=/within=, height= or mask=, lower spacing= or scale=, or give more clusters=.",
        rec.name,
        rec.on,
        reasons_text(rec)
    );
    let mut issue = ReportIssue::new("scatter_empty", msg);
    issue.node = Some(rec.name.clone());
    issue.part = Some(rec.name.clone());
    issue.issue_class = Some(if placed == 0 { "defect" } else { "advice" }.to_string());
    Some(issue)
}

/// Run the scatter checks and fill `report["scatter"]`.
pub fn apply_scatter_checks(out: &mut CheckOutput, asset: &Asset, scene: &SceneMesh) {
    if !any_scatter() {
        return;
    }
    // Copies in the scene, grouped by scatter (records in order of first appearance).
    let mut records: Vec<Arc<ScatterRecord>> = Vec::new();
    let mut rec_index: HashMap<usize, usize> = HashMap::new();
    let mut copies_by_rec: Vec<Vec<FoundCopy>> = Vec::new();
    let mut copy_key: Vec<HashMap<(i64, i64, i64), usize>> = Vec::new();
    let mut tri_stats: Vec<(usize, HashSet<u64>, usize)> = Vec::new(); // (all tris, ids, unique tris)
    for pm in &scene.meshes {
        let Some(info) = lookup_copy(pm.source_id) else {
            continue;
        };
        let rk = Arc::as_ptr(&info.record) as usize;
        let ri = *rec_index.entry(rk).or_insert_with(|| {
            records.push(info.record.clone());
            copies_by_rec.push(Vec::new());
            copy_key.push(HashMap::new());
            tri_stats.push((0, HashSet::new(), 0));
            records.len() - 1
        });
        let ts = &mut tri_stats[ri];
        ts.0 += pm.triangles.len();
        if ts.1.insert(pm.source_id) {
            ts.2 += pm.triangles.len();
        }
        if info.record.merged {
            continue;
        }
        let info: &CopyPartInfo = &info;
        let base = pm.part_transform.transform_point(info.local_base);
        let up = pm.part_transform.rot.mul_vec(info.local_up).normalize();
        let key = ((base.x * 1e4).round() as i64, (base.y * 1e4).round() as i64, (base.z * 1e4).round() as i64);
        let tris: Vec<[Vec3; 3]> = pm.triangles.iter().map(|t| t.v).collect();
        match copy_key[ri].get(&key) {
            Some(&ci) => {
                let c = &mut copies_by_rec[ri][ci];
                c.parts.push(pm.name.clone());
                c.tris.extend(tris);
            }
            None => {
                copy_key[ri].insert(key, copies_by_rec[ri].len());
                copies_by_rec[ri].push(FoundCopy {
                    label: pm.name.clone(),
                    parts: vec![pm.name.clone()],
                    tris,
                    base,
                    up,
                    height: info.height,
                    kind: info.kind,
                });
            }
        }
    }
    // Scatters that placed nothing: empty groups in the asset with a record.
    let mut empty_names = Vec::new();
    collect_empty_groups(&asset.children, &mut empty_names);
    let empty_records: Vec<Arc<ScatterRecord>> = empty_names.iter().filter_map(|n| lookup_empty(n)).collect();
    if records.is_empty() && empty_records.is_empty() {
        return;
    }

    let mut report = ScatterReport {
        copies: 0,
        copy_triangles: 0,
        unique_triangles: 0,
        scatters: Vec::new(),
    };
    for (ri, rec) in records.iter().enumerate() {
        let (all_tris, ids, unique_tris) = &tri_stats[ri];
        let (findings, copies, kinds): (PlacedFindings, usize, BTreeMap<String, usize>) = if rec.merged {
            let mut kinds = BTreeMap::new();
            for (k, n) in rec.kinds.iter().zip(rec.per_kind.iter()) {
                if *n > 0 {
                    *kinds.entry(k.clone()).or_insert(0) += *n;
                }
            }
            (rec.placed_findings.clone(), rec.placed, kinds)
        } else {
            let found = &copies_by_rec[ri];
            let mut kinds = BTreeMap::new();
            for c in found {
                *kinds.entry(rec.kinds.get(c.kind).cloned().unwrap_or_default()).or_insert(0) += 1;
            }
            let targets: Vec<[Vec3; 3]> = scene
                .meshes
                .iter()
                .filter(|m| rec.target_names.iter().any(|n| n == &m.name))
                .flat_map(|m| m.triangles.iter().map(|t| t.v))
                .collect();
            let grid = if targets.is_empty() { None } else { Some(TriGrid::new(targets)) };
            let list: Vec<(String, Vec<[Vec3; 3]>, Vec3, Vec3, f64)> = found
                .iter()
                .map(|c| (c.label.clone(), c.tris.clone(), c.base, c.up, c.height))
                .collect();
            (measure_copies(&list, grid.as_ref(), rec.ground), found.len(), kinds)
        };
        let mut findings = findings;
        // Slice 23c: a piled copy floats only when it touches neither the surface nor a copy.
        if rec.pile && !rec.merged {
            let targets: Vec<[Vec3; 3]> = scene
                .meshes
                .iter()
                .filter(|m| rec.target_names.iter().any(|n| n == &m.name))
                .flat_map(|m| m.triangles.iter().map(|t| t.v))
                .collect();
            let grid = if targets.is_empty() { None } else { Some(TriGrid::new(targets)) };
            let list: Vec<(String, Vec<[Vec3; 3]>)> = copies_by_rec[ri].iter().map(|c| (c.label.clone(), c.tris.clone())).collect();
            findings.floating = crate::scatter_pile::loose_copies(&list, grid.as_ref(), CONTACT_TOL_M);
        }
        // Name every part of an offending copy, so allow(check, group) covers it.
        let parts_of: HashMap<String, Vec<String>> = if rec.merged {
            HashMap::new()
        } else {
            copies_by_rec[ri].iter().map(|c| (c.label.clone(), c.parts.clone())).collect()
        };
        let expand = |label: &str| -> Vec<String> {
            match parts_of.get(label) {
                Some(v) => v.clone(),
                None => vec![rec.merged_part.clone().unwrap_or_else(|| label.to_string())],
            }
        };

        if !findings.floating.is_empty() {
            let worst = findings
                .floating
                .iter()
                .fold(&findings.floating[0], |w, f| if f.1 > w.1 { f } else { w });
            let mut parts: Vec<String> = Vec::new();
            for (l, _) in &findings.floating {
                parts.extend(expand(l));
            }
            let msg = format!(
                "Scatter '{}': {} of {} copies float off '{}' (worst '{}', {} mm off it). Lower align= so copies stand flatter on curved or steep places, raise sink=, or keep them off edges with facing=/within=.",
                rec.name,
                findings.floating.len(),
                copies,
                rec.on,
                worst.0,
                round4(worst.1 * 1000.0)
            );
            let mut issue = ReportIssue::new("scatter_floating", msg);
            issue.node = Some(rec.name.clone());
            issue.part = Some(if rec.merged { rec.merged_part.clone().unwrap_or_default() } else { worst.0.clone() });
            issue.parts = Some(parts);
            issue.distance_m = Some(round4(worst.1));
            issue.issue_class = Some("defect".to_string());
            out.warnings.push(issue);
        }
        if !findings.overlapping.is_empty() {
            let deepest = findings
                .overlapping
                .iter()
                .fold(&findings.overlapping[0], |w, f| if f.2 > w.2 { f } else { w });
            let mut parts: Vec<String> = Vec::new();
            for (a, b, _) in &findings.overlapping {
                for l in [a, b] {
                    for p in expand(l) {
                        if !parts.contains(&p) {
                            parts.push(p);
                        }
                    }
                }
            }
            let msg = format!(
                "Scatter '{}': {} pairs of copies pass through each other (deepest '{}' and '{}', {} mm). Raise spacing= (now {} m), or lower tilt=/align= where copies lean together on curved surfaces.",
                rec.name,
                findings.overlapping.len(),
                deepest.0,
                deepest.1,
                round4(deepest.2 * 1000.0),
                round4(rec.spacing)
            );
            let mut issue = ReportIssue::new("scatter_overlap", msg);
            issue.node = Some(rec.name.clone());
            issue.part = Some(if rec.merged { rec.merged_part.clone().unwrap_or_default() } else { deepest.0.clone() });
            issue.parts = Some(parts);
            issue.distance_m = Some(round4(deepest.2));
            issue.issue_class = Some("defect".to_string());
            out.warnings.push(issue);
        }
        if let Some(issue) = empty_issue(rec, copies) {
            out.warnings.push(issue);
        } else if let Some(issue) = crate::scatter_short::short_issue(rec, copies) {
            out.warnings.push(issue);
        }
        report.copies += copies;
        report.copy_triangles += *all_tris;
        report.unique_triangles += *unique_tris;
        report.scatters.push(ScatterEntryReport {
            name: rec.name.clone(),
            on: rec.on.clone(),
            copies,
            wanted: rec.wanted,
            kinds,
            merged: rec.merged,
            meshes: ids.len(),
            triangles: *all_tris,
            unique_triangles: *unique_tris,
            tried: rec.tried,
            rejected: rejected_map(&rec.rejected),
            usable_area_m2: if rec.path_length.is_none() { Some(round4(rec.usable_area)) } else { None },
            path_length_m: rec.path_length.map(round4),
            floating: findings.floating.len(),
            overlapping: findings.overlapping.len(),
        });
    }
    for rec in &empty_records {
        if let Some(issue) = empty_issue(rec, 0) {
            out.warnings.push(issue);
        }
        report.scatters.push(ScatterEntryReport {
            name: rec.name.clone(),
            on: rec.on.clone(),
            copies: 0,
            wanted: rec.wanted,
            kinds: BTreeMap::new(),
            merged: rec.merged,
            meshes: 0,
            triangles: 0,
            unique_triangles: 0,
            tried: rec.tried,
            rejected: rejected_map(&rec.rejected),
            usable_area_m2: if rec.path_length.is_none() { Some(round4(rec.usable_area)) } else { None },
            path_length_m: rec.path_length.map(round4),
            floating: 0,
            overlapping: 0,
        });
    }
    out.scatter = Some(report);
}
