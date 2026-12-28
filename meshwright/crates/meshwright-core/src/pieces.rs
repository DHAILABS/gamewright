//! `floating_pieces`: disconnected pieces inside one part (usually a `merge`) that float.
//!
//! `floating_parts` compares whole parts, so an arch merged with the wall it should stand on is
//! one part and passes even when the arch hangs 0.12 m above the blocks. This check splits each
//! part into its pieces (triangles joined by shared corners, then pieces within 1 mm of each
//! other), groups every piece of the scene by 1 mm contact, and reports the pieces of a split part
//! whose group touches neither the ground nor the rest of that part's anchored geometry.

use crate::checks::{ClusterInfo, ReportIssue, CONTACT_TOLERANCE_M};
use crate::math::{point_triangle_dist_sq, triangle_triangle_dist_sq, Aabb, Vec3};
use crate::scene::{Joint, MeshNode, SceneMesh};
use std::collections::HashMap;

/// Parts with more welded components than this are skipped (scatter, gravel, particles).
const MAX_COMPONENTS_PER_PART: usize = 400;
/// Above this many pieces in the scene the check is skipped (cost guard).
const MAX_PIECES: usize = 4000;
/// A piece counts as floating only when its gap to the nearest other geometry is wider than
/// this: hairline gaps inside one merged part do not read in a game (`examples/snowy_roof.py`
/// has two icicles 2 mm under the eave; `tests/test_curves.py` merges a strap 9.2 mm off a tube).
const FLOAT_GAP_M: f64 = 0.010;
/// ... and wider than this share of the piece's smallest size, so a wall of blocks cut short to
/// leave joints (the web session's stone ruin: 12 mm joints between 0.29 m courses) is not
/// called floating, while an arch stone 0.12 m above its wall is.
const FLOAT_GAP_FRACTION: f64 = 0.05;

struct Piece {
    part: usize,
    tris: Vec<[Vec3; 3]>,
    boxes: Vec<Aabb>,
    bounds: Aabb,
}

fn find(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

fn union(parent: &mut [usize], a: usize, b: usize) {
    let ra = find(parent, a);
    let rb = find(parent, b);
    if ra != rb {
        if ra < rb {
            parent[rb] = ra;
        } else {
            parent[ra] = rb;
        }
    }
}

fn pieces_touch(a: &Piece, b: &Piece, tol: f64) -> bool {
    let limit = tol + 1e-9;
    if a.bounds.distance_to(b.bounds) > limit {
        return false;
    }
    let limit_sq = limit * limit;
    for (ta, ba) in a.tris.iter().zip(a.boxes.iter()) {
        if ba.distance_sq_to(b.bounds) > limit_sq {
            continue;
        }
        for (tb, bb) in b.tris.iter().zip(b.boxes.iter()) {
            if ba.distance_sq_to(*bb) > limit_sq {
                continue;
            }
            if triangle_triangle_dist_sq(*ta, *tb) <= limit_sq {
                return true;
            }
        }
    }
    false
}

fn piece_distance(a: &Piece, b: &Piece, upper: f64) -> f64 {
    if a.bounds.distance_to(b.bounds) >= upper {
        return upper;
    }
    let mut best_sq = upper * upper;
    for (ta, ba) in a.tris.iter().zip(a.boxes.iter()) {
        if ba.distance_sq_to(b.bounds) >= best_sq {
            continue;
        }
        for (tb, bb) in b.tris.iter().zip(b.boxes.iter()) {
            if ba.distance_sq_to(*bb) >= best_sq {
                continue;
            }
            let d2 = triangle_triangle_dist_sq(*ta, *tb);
            if d2 < best_sq {
                best_sq = d2;
            }
        }
    }
    best_sq.sqrt()
}

fn make_piece(part: usize, tris: Vec<[Vec3; 3]>) -> Piece {
    let boxes: Vec<Aabb> = tris.iter().map(|t| Aabb::from_points(t)).collect();
    let mut bounds = boxes[0];
    for b in &boxes[1..] {
        bounds = bounds.union(*b);
    }
    Piece {
        part,
        tris,
        boxes,
        bounds,
    }
}

/// Split one part's triangles into pieces: triangles sharing a corner (welded at 1e-6 m), then
/// components within `CONTACT_TOLERANCE_M` of each other. `None` when the part is one piece or
/// has too many components to judge.
fn split_part(part: usize, tris: &[[Vec3; 3]]) -> Option<Vec<Piece>> {
    let n = tris.len();
    if n < 2 {
        return None;
    }
    let mut parent: Vec<usize> = (0..n).collect();
    let mut seen: HashMap<(i64, i64, i64), usize> = HashMap::with_capacity(n * 2);
    let q = |v: Vec3| {
        (
            (v.x * 1e6).round() as i64,
            (v.y * 1e6).round() as i64,
            (v.z * 1e6).round() as i64,
        )
    };
    for (ti, t) in tris.iter().enumerate() {
        for v in t {
            match seen.get(&q(*v)) {
                Some(&other) => union(&mut parent, ti, other),
                None => {
                    seen.insert(q(*v), ti);
                }
            }
        }
    }
    let mut comp_of_root: HashMap<usize, usize> = HashMap::new();
    let mut comps: Vec<Vec<[Vec3; 3]>> = Vec::new();
    for ti in 0..n {
        let r = find(&mut parent, ti);
        let ci = *comp_of_root.entry(r).or_insert_with(|| {
            comps.push(Vec::new());
            comps.len() - 1
        });
        comps[ci].push(tris[ti]);
    }
    if comps.len() < 2 || comps.len() > MAX_COMPONENTS_PER_PART {
        return None;
    }
    let comps: Vec<Piece> = comps.into_iter().map(|c| make_piece(part, c)).collect();
    // Components that touch within the contact tolerance form one piece (a lid resting on its
    // box, courses on a mortar core).
    let m = comps.len();
    let mut cp: Vec<usize> = (0..m).collect();
    for i in 0..m {
        for j in (i + 1)..m {
            if find(&mut cp, i) == find(&mut cp, j) {
                continue;
            }
            if pieces_touch(&comps[i], &comps[j], CONTACT_TOLERANCE_M) {
                union(&mut cp, i, j);
            }
        }
    }
    let mut grouped: HashMap<usize, Vec<[Vec3; 3]>> = HashMap::new();
    let mut order: Vec<usize> = Vec::new();
    for (i, c) in comps.into_iter().enumerate() {
        let r = find(&mut cp, i);
        if !grouped.contains_key(&r) {
            order.push(r);
        }
        grouped.entry(r).or_default().extend(c.tris);
    }
    if order.len() < 2 {
        return None;
    }
    Some(
        order
            .into_iter()
            .map(|r| make_piece(part, grouped.remove(&r).unwrap()))
            .collect(),
    )
}

/// Run the `floating_pieces` check (a `defect`).
pub fn check_floating_pieces(scene: &SceneMesh) -> Vec<ReportIssue> {
    let mut pieces: Vec<Piece> = Vec::new();
    let mut any_split = false;
    for (pi, mesh) in scene.meshes.iter().enumerate() {
        if mesh.triangles.is_empty() {
            continue;
        }
        let tris: Vec<[Vec3; 3]> = mesh.triangles.iter().map(|t| t.v).collect();
        match split_part(pi, &tris) {
            Some(ps) => {
                any_split = true;
                pieces.extend(ps);
            }
            None => pieces.push(make_piece(pi, tris)),
        }
        if pieces.len() > MAX_PIECES {
            return Vec::new();
        }
    }
    if !any_split {
        return Vec::new();
    }

    // Group every piece of the scene by contact.
    let n = pieces.len();
    let mut parent: Vec<usize> = (0..n).collect();
    for i in 0..n {
        for j in (i + 1)..n {
            if find(&mut parent, i) == find(&mut parent, j) {
                continue;
            }
            if pieces_touch(&pieces[i], &pieces[j], CONTACT_TOLERANCE_M) {
                union(&mut parent, i, j);
            }
        }
    }
    let roots: Vec<usize> = (0..n).map(|i| find(&mut parent, i)).collect();

    // Anchored groups: those resting on the ground; when nothing reaches the ground, the group
    // with the most triangles.
    let mut anchored: Vec<usize> = roots
        .iter()
        .enumerate()
        .filter(|(i, _)| pieces[*i].bounds.min.y <= CONTACT_TOLERANCE_M + 1e-9)
        .map(|(_, r)| *r)
        .collect();
    if anchored.is_empty() {
        let mut tri_count: HashMap<usize, usize> = HashMap::new();
        for (i, r) in roots.iter().enumerate() {
            *tri_count.entry(*r).or_default() += pieces[i].tris.len();
        }
        if let Some((r, _)) = tri_count.iter().max_by_key(|(r, c)| (**c, std::cmp::Reverse(**r))) {
            anchored.push(*r);
        }
    }

    let mut issues = Vec::new();
    for (pi, mesh) in scene.meshes.iter().enumerate() {
        let mine: Vec<usize> = (0..n).filter(|&i| pieces[i].part == pi).collect();
        if mine.len() < 2 {
            continue;
        }
        let mut groups: Vec<usize> = mine.iter().map(|&i| roots[i]).collect();
        groups.sort_unstable();
        groups.dedup();
        if groups.len() < 2 {
            continue;
        }
        // The part's own anchor: an anchored group it reaches, else its largest group (the
        // whole part floating is `floating_parts`' finding, not this one's).
        let keep: Vec<usize> = if groups.iter().any(|g| anchored.contains(g)) {
            groups.iter().copied().filter(|g| anchored.contains(g)).collect()
        } else {
            let mut best = (0usize, groups[0]);
            for g in &groups {
                let c: usize = mine
                    .iter()
                    .filter(|&&i| roots[i] == *g)
                    .map(|&i| pieces[i].tris.len())
                    .sum();
                if c > best.0 {
                    best = (c, *g);
                }
            }
            vec![best.1]
        };
        let floating: Vec<usize> = mine
            .iter()
            .copied()
            .filter(|&i| !keep.contains(&roots[i]))
            .collect();
        if floating.is_empty() {
            continue;
        }
        // The outer head encloses the person's closed mouth cavity.
        let is_person_mesh = !mesh.tri_point_ids.is_empty();
        let main_bounds = mine
            .iter()
            .filter(|&&i| keep.contains(&roots[i]))
            .map(|&i| pieces[i].bounds)
            .reduce(|a, b| a.union(b));
        let mut descs = Vec::new();
        let mut worst_gap = 0.0_f64;
        let mut first_point: Option<[f64; 3]> = None;
        let mut reported = 0usize;
        for &fi in &floating {
            if is_person_mesh {
                if let Some(mb) = main_bounds {
                    let b = pieces[fi].bounds;
                    if b.min.x >= mb.min.x
                        && b.max.x <= mb.max.x
                        && b.min.y >= mb.min.y
                        && b.max.y <= mb.max.y
                        && b.min.z >= mb.min.z
                        && b.max.z <= mb.max.z
                    {
                        continue;
                    }
                }
            }
            let mut gap = 10.0_f64;
            for j in 0..n {
                if roots[j] == roots[fi] {
                    continue;
                }
                gap = piece_distance(&pieces[fi], &pieces[j], gap);
            }
            gap = gap.min(pieces[fi].bounds.min.y.max(0.0));
            let (sx, sy, sz) = pieces[fi].bounds.size();
            let smallest = sx.min(sy).min(sz);
            if gap <= FLOAT_GAP_M.max(FLOAT_GAP_FRACTION * smallest) {
                continue;
            }
            reported += 1;
            worst_gap = worst_gap.max(gap);
            let b = pieces[fi].bounds;
            let c = Vec3::new(
                (b.min.x + b.max.x) * 0.5,
                (b.min.y + b.max.y) * 0.5,
                (b.min.z + b.max.z) * 0.5,
            );
            if first_point.is_none() {
                first_point = Some([r4(c.x), r4(c.y), r4(c.z)]);
            }
            if descs.len() < 4 {
                descs.push(format!(
                    "a piece of {} triangles centred at ({:.3}, {:.3}, {:.3}) m, {:.4} m from the nearest other geometry",
                    pieces[fi].tris.len(),
                    c.x,
                    c.y,
                    c.z,
                    gap
                ));
            }
        }
        if reported == 0 {
            continue;
        }
        let more = if reported > descs.len() {
            format!(" and {} more", reported - descs.len())
        } else {
            String::new()
        };
        let mut issue = ReportIssue::new(
            "floating_pieces",
            format!(
                "Part '{}' holds {} piece(s) that float: merged geometry touching no other piece, part or the ground: {}{}. Move them to rest on what holds them (seat, place), or allow it with a reason.",
                mesh.name,
                reported,
                descs.join("; "),
                more
            ),
        );
        issue.part = Some(mesh.name.clone());
        issue.distance_m = Some(r4(worst_gap));
        issue.point_m = first_point;
        issues.push(issue);
    }
    issues
}

/// How close a joint's pivot must be to another part's geometry for that part to hold the
/// jointed part (a door hung in its frame with a fitting gap, from `flush(gap=...)`).
pub const JOINT_HOLD_M: f64 = 0.01;

fn collect_meshes(node: &MeshNode, out: &mut Vec<usize>) {
    match node {
        MeshNode::Part { mesh_index, .. } => out.push(*mesh_index),
        MeshNode::Group { children, .. } => {
            for c in children {
                collect_meshes(c, out);
            }
        }
        MeshNode::Socket { .. } => {}
    }
}

fn collect_jointed(node: &MeshNode, out: &mut Vec<(Joint, Vec<usize>)>) {
    let joint = match node {
        MeshNode::Part { joint, .. } | MeshNode::Group { joint, .. } => joint.clone(),
        MeshNode::Socket { .. } => None,
    };
    if let Some(j) = joint {
        let mut ms = Vec::new();
        collect_meshes(node, &mut ms);
        out.push((j, ms));
    }
    if let MeshNode::Group { children, .. } = node {
        for c in children {
            collect_jointed(c, out);
        }
    }
}

fn mesh_point_distance(scene: &SceneMesh, mi: usize, p: Vec3, upper: f64) -> f64 {
    let m = &scene.meshes[mi];
    if m.bounds.distance_to_point(p) > upper {
        return upper;
    }
    let mut best = upper * upper;
    for t in &m.triangles {
        let d2 = point_triangle_dist_sq(p, t.v[0], t.v[1], t.v[2]);
        if d2 < best {
            best = d2;
        }
    }
    best.sqrt()
}

/// Join contact clusters that a joint holds together: the jointed part (or group) and a part
/// whose geometry lies within `JOINT_HOLD_M` of the joint's pivot. A hinged door fitted with a
/// gap touches nothing, yet its hinge holds it to the frame, so it does not float. Used for the
/// at-rest `floating_parts` verdict only.
pub fn join_clusters_by_joints(scene: &SceneMesh, clusters: &[ClusterInfo]) -> Vec<ClusterInfo> {
    if clusters.len() < 2 || scene.joints.is_empty() {
        return clusters.to_vec();
    }
    let mut cluster_of: HashMap<&str, usize> = HashMap::new();
    for (ci, c) in clusters.iter().enumerate() {
        for p in &c.parts {
            cluster_of.insert(p.as_str(), ci);
        }
    }
    let mut jointed = Vec::new();
    for node in &scene.root_children {
        collect_jointed(node, &mut jointed);
    }
    let mut parent: Vec<usize> = (0..clusters.len()).collect();
    for (joint, moving) in &jointed {
        let pivot = joint.pivot;
        let near_moving = moving
            .iter()
            .any(|&mi| mesh_point_distance(scene, mi, pivot, JOINT_HOLD_M * 2.0) <= JOINT_HOLD_M);
        if !near_moving {
            continue;
        }
        let Some(&moving_cluster) = moving
            .first()
            .and_then(|&mi| cluster_of.get(scene.meshes[mi].name.as_str()))
        else {
            continue;
        };
        for mi in 0..scene.meshes.len() {
            if moving.contains(&mi) {
                continue;
            }
            if mesh_point_distance(scene, mi, pivot, JOINT_HOLD_M * 2.0) <= JOINT_HOLD_M {
                if let Some(&ci) = cluster_of.get(scene.meshes[mi].name.as_str()) {
                    union(&mut parent, moving_cluster, ci);
                }
            }
        }
    }
    let mut merged: Vec<(usize, ClusterInfo)> = Vec::new();
    for (ci, c) in clusters.iter().enumerate() {
        let r = find(&mut parent, ci);
        match merged.iter_mut().find(|(rr, _)| *rr == r) {
            Some((_, m)) => {
                m.parts.extend(c.parts.iter().cloned());
                m.nearest_cluster_distance_m =
                    m.nearest_cluster_distance_m.min(c.nearest_cluster_distance_m);
            }
            None => merged.push((r, c.clone())),
        }
    }
    merged.into_iter().map(|(_, c)| c).collect()
}

fn r4(v: f64) -> f64 {
    let r = (v * 10000.0).round() / 10000.0;
    if r == 0.0 {
        0.0
    } else {
        r
    }
}
