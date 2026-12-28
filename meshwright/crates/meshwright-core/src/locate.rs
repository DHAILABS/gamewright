//! Slice 30: notes on a model. Locate points clicked on a built glb (world coordinates, possibly
//! mid-clip) on the asset's parts: which part, group, joint, bone and material, the nearest named
//! side, the point in the rest pose and an anchor in the part's own frame. Also places marks
//! (numbered pins) at points or anchors on the model as built now.
//!
//! Locating builds the scene meshes only (no bakes, no renders): the same rest geometry the glb
//! carries, with each skinned part still separate (the glb merges them into `<rig>_mesh`).

use serde_json::{json, Value};

use crate::anim::{
    compute_skeleton_world_poses_moved, evaluate_clip_moves, evaluate_clip_pose,
    pose_scene_at_clip_time,
};
use crate::curves::ShadingMode;
use crate::math::{round4, Aabb, RigidTransform, Vec3};
use crate::rig::SkinBinding;
use crate::scene::{Asset, DetailReplay, JointKind, Part, PartMesh, SceneMesh};

/// Where parts were made: when switched on (`capture_origins(true)`, only while a script runs
/// for a locate), every new part id is handed to the hook, which records the script's call site
/// (the Python bindings install it). Off, it costs one atomic load per new part.
static CAPTURE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static ORIGIN_HOOK: std::sync::OnceLock<fn(u64)> = std::sync::OnceLock::new();

/// Install the hook that records where part `id` was made (once per process).
pub fn set_origin_hook(hook: fn(u64)) {
    let _ = ORIGIN_HOOK.set(hook);
}

/// Switch call-site recording on or off.
pub fn capture_origins(on: bool) {
    CAPTURE.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Called for every new part id (see `instancing::next_part_source_id`).
pub fn note_part_made(id: u64) {
    if CAPTURE.load(std::sync::atomic::Ordering::Relaxed) {
        if let Some(h) = ORIGIN_HOOK.get() {
            h(id);
        }
    }
}

/// One point to locate, in glb world coordinates.
#[derive(Debug, Clone)]
pub struct LocateQuery {
    pub point: Vec3,
    pub normal: Option<Vec3>,
    pub clip: Option<String>,
    pub time: f64,
}

/// A part's place on the model, kept by a note so it can follow its part in a later build.
#[derive(Debug, Clone)]
pub struct Anchor {
    pub part: String,
    pub local: Vec3,
    pub normal: Option<Vec3>,
    pub triangle: Option<usize>,
    pub bary: Option<[f64; 3]>,
    pub triangles: Option<usize>,
}

/// The closest point on triangle `(a, b, c)` to `p`, with its barycentric weights.
pub fn closest_on_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> (Vec3, [f64; 3]) {
    let ab = b.sub(a);
    let ac = c.sub(a);
    let ap = p.sub(a);
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, [1.0, 0.0, 0.0]);
    }
    let bp = p.sub(b);
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, [0.0, 1.0, 0.0]);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (a.add(ab.scale(v)), [1.0 - v, v, 0.0]);
    }
    let cp = p.sub(c);
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, [0.0, 0.0, 1.0]);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (a.add(ac.scale(w)), [1.0 - w, 0.0, w]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (b.add(c.sub(b).scale(w)), [0.0, 1.0 - w, w]);
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    (a.add(ab.scale(v)).add(ac.scale(w)), [1.0 - v - w, v, w])
}

fn bary_point(v: &[Vec3; 3], w: [f64; 3]) -> Vec3 {
    v[0].scale(w[0]).add(v[1].scale(w[1])).add(v[2].scale(w[2]))
}

fn tri_normal(v: &[Vec3; 3]) -> Vec3 {
    let n = v[1].sub(v[0]).cross(v[2].sub(v[0]));
    if n.length_sq() > 0.0 {
        n.normalize()
    } else {
        Vec3::new(0.0, 1.0, 0.0)
    }
}

#[derive(Debug, Clone, Copy)]
struct Hit {
    mesh: usize,
    tri: usize,
    bary: [f64; 3],
    point: Vec3,
    dist: f64,
}

/// Bounding-box distance (squared) from `p` to a mesh, for pruning.
fn box_dist_sq(pm: &PartMesh, p: Vec3) -> f64 {
    let b = &pm.bounds;
    let dx = (b.min.x - p.x).max(0.0).max(p.x - b.max.x);
    let dy = (b.min.y - p.y).max(0.0).max(p.y - b.max.y);
    let dz = (b.min.z - p.z).max(0.0).max(p.z - b.max.z);
    dx * dx + dy * dy + dz * dz
}

/// The nearest surface point in `meshes` (optionally only `only`), preferring a triangle that
/// faces along `normal` when two surfaces lie within `slack` of each other (thin parts).
fn nearest(meshes: &[PartMesh], p: Vec3, normal: Option<Vec3>, slack: f64, only: Option<usize>) -> Option<Hit> {
    let mut cands: Vec<Hit> = Vec::new();
    let mut best = f64::INFINITY;
    let mut order: Vec<(f64, usize)> = meshes
        .iter()
        .enumerate()
        .filter(|(i, _)| only.is_none_or(|o| o == *i))
        .map(|(i, pm)| (box_dist_sq(pm, p), i))
        .collect();
    order.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    for (bd, mi) in order {
        let reach = best + slack;
        if bd > reach * reach {
            break;
        }
        for (ti, tri) in meshes[mi].triangles.iter().enumerate() {
            let (q, w) = closest_on_triangle(p, tri.v[0], tri.v[1], tri.v[2]);
            let d = q.sub(p).length();
            if d <= best + slack {
                if d < best {
                    best = d;
                }
                cands.push(Hit { mesh: mi, tri: ti, bary: w, point: q, dist: d });
            }
        }
    }
    let limit = best + slack;
    cands.retain(|h| h.dist <= limit);
    let score = |h: &Hit| -> f64 {
        let facing = match normal {
            Some(n) => {
                let tn = tri_normal(&meshes[h.mesh].triangles[h.tri].v);
                (1.0 - tn.dot(n)) * 0.5 // 0 facing the same way, 1 facing away
            }
            None => 0.0,
        };
        h.dist + facing * slack
    };
    cands.into_iter().min_by(|a, b| {
        score(a)
            .total_cmp(&score(b))
            .then(a.mesh.cmp(&b.mesh))
            .then(a.tri.cmp(&b.tri))
    })
}

/// A rigid pose for one jointed group at `t` of its `<node>_open` / `<node>_spin` animation.
fn joint_pose(scene: &SceneMesh, clip: &str, t: f64) -> Option<(String, RigidTransform)> {
    let (node, spin) = if let Some(n) = clip.strip_suffix("_open") {
        (n, false)
    } else if let Some(n) = clip.strip_suffix("_spin") {
        (n, true)
    } else {
        return None;
    };
    let rj = scene.joints.iter().find(|j| j.node == node)?;
    let j = &rj.joint;
    let t = t.clamp(0.0, 1.0);
    let xf = match (j.kind, spin) {
        (JointKind::Spin, true) => {
            RigidTransform::IDENTITY.rotate_around(j.axis, 360.0 * t, j.pivot)
        }
        (JointKind::Hinge, false) => {
            RigidTransform::IDENTITY.rotate_around(j.axis, j.min + (j.max - j.min) * t, j.pivot)
        }
        (JointKind::Slider, false) => {
            RigidTransform::IDENTITY.translate(j.axis.scale(j.min + (j.max - j.min) * t))
        }
        _ => return None,
    };
    Some((node.to_string(), xf))
}

fn path_groups(path: &str) -> Vec<String> {
    let parts: Vec<&str> = path.split('/').collect();
    if parts.len() <= 2 {
        return Vec::new();
    }
    parts[1..parts.len() - 1].iter().map(|s| s.to_string()).collect()
}

/// How a scene is posed for one query: by a skeleton clip (a new scene), by one joint (a rigid
/// transform on the meshes under that group), or not at all.
enum Posed {
    Rest,
    Scene(Box<SceneMesh>),
    Joint { node: String, xf: RigidTransform },
}

fn pose_for(scene: &SceneMesh, clip: Option<&str>, time: f64) -> (Posed, Option<String>) {
    let Some(name) = clip else {
        return (Posed::Rest, None);
    };
    if let Some(c) = scene.clips.iter().find(|c| c.name == name) {
        return (Posed::Scene(Box::new(pose_scene_at_clip_time(scene, c, time))), None);
    }
    if let Some((node, xf)) = joint_pose(scene, name, time) {
        return (Posed::Joint { node, xf }, None);
    }
    (Posed::Rest, Some(format!("clip {name:?} is not in this build; located in the rest pose")))
}

fn mesh_under(pm: &PartMesh, node: &str) -> bool {
    path_groups(&pm.path).iter().any(|g| g == node)
}

/// The named side of a part a surface normal (in the part's own frame) points to.
pub fn side_name(n: Vec3) -> String {
    let n = if n.length_sq() > 0.0 { n.normalize() } else { return "unknown".into() };
    let vert = if n.y > 0.8 {
        return "top".into();
    } else if n.y < -0.8 {
        return "underside".into();
    } else if n.y > 0.4 {
        Some("top")
    } else if n.y < -0.4 {
        Some("underside")
    } else {
        None
    };
    let h = (n.x * n.x + n.z * n.z).sqrt().max(1e-9);
    let (x, z) = (n.x / h, n.z / h);
    let mut words: Vec<&str> = Vec::new();
    if let Some(v) = vert {
        words.push(v);
    }
    // The asset's own left is +X; front is +Z.
    let fz = if z > 0.38 { Some("front") } else if z < -0.38 { Some("back") } else { None };
    let fx = if x > 0.38 { Some("left") } else if x < -0.38 { Some("right") } else { None };
    if let Some(f) = fz {
        words.push(f);
    }
    if let Some(f) = fx {
        words.push(f);
    }
    words.join(" ")
}

fn v3(v: Vec3) -> Value {
    json!([round4(v.x), round4(v.y), round4(v.z)])
}

fn v3_fine(v: Vec3) -> Value {
    let r = |x: f64| (x * 1e6).round() / 1e6 + 0.0;
    json!([r(v.x), r(v.y), r(v.z)])
}

/// The deepest leaf of a `merge(...)` that holds `p` (asset space at the merged part's place).
fn merge_leaf_at<'a>(part: &'a Part, p: Vec3) -> Option<&'a Part> {
    let meta = part.baked_meta.as_ref()?;
    let Some(DetailReplay::Merge { parts }) = meta.detail_replay.as_ref() else {
        return None;
    };
    let q = part.transform.inverse().transform_point(p);
    let mut best: Option<(f64, usize)> = None;
    for (i, leaf) in parts.iter().enumerate() {
        let label = leaf.name.clone().unwrap_or_else(|| leaf.kind.prefix().to_string());
        let pm = leaf.build_mesh_with_options(label, String::new(), None, ShadingMode::Flat);
        if let Some(h) = nearest(std::slice::from_ref(&pm), q, None, 0.0, None) {
            if best.is_none_or(|(d, _)| h.dist < d) {
                best = Some((h.dist, i));
            }
        }
    }
    let leaf = &parts[best?.1];
    Some(merge_leaf_at(leaf, q).unwrap_or(leaf))
}

fn find_part<'a>(asset: &'a Asset, name: &str) -> Option<&'a Part> {
    asset.parts.iter().find(|p| p.name.as_deref() == Some(name))
}

/// The tolerance beyond which a note no longer touches the model: 1% of the asset's size,
/// at least 2 mm.
pub fn stale_tolerance(scene: &SceneMesh) -> f64 {
    let b = &scene.bounds;
    (b.max.sub(b.min).length() * 0.01).max(0.002)
}

/// Locate each query on `scene` (built from `asset` the way the glb is). Each answer is a JSON
/// object; `source_id` (and `source_ids` for merged leaves) let the caller add script lines.
pub fn locate(asset: &Asset, scene: &SceneMesh, queries: &[LocateQuery]) -> Vec<Value> {
    let tol = stale_tolerance(scene);
    let slack = (tol * 0.05).max(1e-4);
    // Pose once per distinct (clip, time).
    let mut poses: Vec<((Option<String>, u64), Posed, Option<String>)> = Vec::new();
    queries
        .iter()
        .map(|q| {
            let key = (q.clip.clone(), q.time.to_bits());
            let idx = match poses.iter().position(|(k, _, _)| *k == key) {
                Some(i) => i,
                None => {
                    let (posed, warn) = pose_for(scene, q.clip.as_deref(), q.time);
                    poses.push((key, posed, warn));
                    poses.len() - 1
                }
            };
            let (_, posed, warn) = &poses[idx];
            locate_one(asset, scene, posed, warn.clone(), q, tol, slack)
        })
        .collect()
}


/// The surface hit nearest `point` in the posed model and the same surface point and face
/// normal in the rest pose.
fn find_hit(scene: &SceneMesh, posed: &Posed, point: Vec3, normal: Option<Vec3>, slack: f64) -> Option<(Hit, Vec3, Vec3)> {
    // Find the hit in the posed model, then carry it back to the rest pose.
    Some(match posed {
        Posed::Rest => {
            let Some(h) = nearest(&scene.meshes, point, normal, slack, None) else {
                return None;
            };
            let tn = tri_normal(&scene.meshes[h.mesh].triangles[h.tri].v);
            (h, h.point, tn)
        }
        Posed::Scene(ps) => {
            let Some(h) = nearest(&ps.meshes, point, normal, slack, None) else {
                return None;
            };
            let rest_tri = &scene.meshes[h.mesh].triangles[h.tri];
            let rp = bary_point(&rest_tri.v, h.bary);
            (h, rp, tri_normal(&rest_tri.v))
        }
        Posed::Joint { node, xf } => {
            // Move the meshes under the jointed group, search all.
            let moved: Vec<PartMesh> = scene
                .meshes
                .iter()
                .map(|pm| {
                    if mesh_under(pm, node) {
                        let mut m = pm.clone();
                        for t in &mut m.triangles {
                            for v in &mut t.v {
                                *v = xf.transform_point(*v);
                            }
                        }
                        let pts: Vec<Vec3> =
                            m.triangles.iter().flat_map(|t| t.v.iter().copied()).collect();
                        if !pts.is_empty() {
                            m.bounds = Aabb::from_points(&pts);
                        }
                        m
                    } else {
                        pm.clone()
                    }
                })
                .collect();
            let Some(h) = nearest(&moved, point, normal, slack, None) else {
                return None;
            };
            let rest_tri = &scene.meshes[h.mesh].triangles[h.tri];
            let rp = bary_point(&rest_tri.v, h.bary);
            (h, rp, tri_normal(&rest_tri.v))
        }
    })
}

fn locate_one(
    asset: &Asset,
    scene: &SceneMesh,
    posed: &Posed,
    warn: Option<String>,
    q: &LocateQuery,
    tol: f64,
    slack: f64,
) -> Value {
    let normal = q.normal.filter(|n| n.length_sq() > 1e-12).map(|n| n.normalize());
    let Some((hit, rest_point, rest_normal)) = find_hit(scene, posed, q.point, normal, slack) else {
        return json!({"error": "the model has no triangles"});
    };
    let pm = &scene.meshes[hit.mesh];
    let groups = path_groups(&pm.path);
    let jointed = groups
        .iter()
        .rev()
        .find_map(|g| scene.joints.iter().find(|j| j.node == *g));
    let node = match &pm.skin_data {
        Some(sd) => scene
            .skeletons
            .get(sd.skeleton_index)
            .map(|s| format!("{}_mesh", s.name))
            .unwrap_or_else(|| pm.name.clone()),
        None => pm.name.clone(),
    };
    let bone = pm.skin_data.as_ref().and_then(|sd| {
        let skel = scene.skeletons.get(sd.skeleton_index)?;
        if let SkinBinding::OnBone(b) = &sd.binding {
            return Some(b.clone());
        }
        let js = sd.tri_joints.get(hit.tri)?;
        let ws = sd.tri_weights.get(hit.tri)?;
        let mut acc: Vec<(u16, f64)> = Vec::new();
        for vi in 0..3 {
            for s in 0..4 {
                let w = ws[vi][s] as f64 * hit.bary[vi];
                if w <= 0.0 {
                    continue;
                }
                match acc.iter_mut().find(|(j, _)| *j == js[vi][s]) {
                    Some(e) => e.1 += w,
                    None => acc.push((js[vi][s], w)),
                }
            }
        }
        let (j, _) = acc
            .into_iter()
            .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))?;
        skel.bones.get(j as usize).map(|b| b.name.clone())
    });
    let tri = &pm.triangles[hit.tri];
    let color = pm.colors.get(tri.color_idx).map(|c| c.hex.clone());
    let material = pm.triangle_material(hit.tri).map(|m| {
        let base = m.base.as_str();
        let name = m
            .name
            .clone()
            .or_else(|| m.principled.as_ref().map(|p| p.name.clone()))
            .unwrap_or_else(|| base.to_string());
        let mut o = json!({"name": name, "base": base});
        if let Some(c) = m.coating {
            o["coating"] = json!(c.as_str());
        }
        o
    });
    // The part's own frame.
    let inv = pm.part_transform.inverse();
    let local = inv.transform_point(rest_point);
    let local_n = inv.transform_normal(rest_normal);
    let side = side_name(local_n);
    let mut out = json!({
        "point": v3(q.point),
        "part": pm.name,
        "node": node,
        "path": pm.path,
        "groups": groups,
        "group": jointed.map(|j| j.node.clone()),
        "joint": jointed.map(|j| json!({
            "kind": match j.joint.kind { JointKind::Hinge => "hinge", JointKind::Slider => "slider", JointKind::Spin => "spin" },
            "pivot": v3(j.joint.pivot),
            "axis": v3(j.joint.axis),
            "min": round4(j.joint.min),
            "max": round4(j.joint.max),
        })),
        "bone": bone,
        "material": material,
        "color": color,
        "side": side,
        "surface_point": v3_fine(hit.point),
        "rest_point": v3_fine(rest_point),
        "rest_normal": v3(rest_normal),
        "anchor": {
            "part": pm.name,
            "path": pm.path,
            "local": v3_fine(local),
            "normal": v3(local_n),
            "triangle": hit.tri,
            "bary": [round4(hit.bary[0]), round4(hit.bary[1]), round4(hit.bary[2])],
            "triangles": pm.triangles.len(),
        },
        "distance": (hit.dist * 1e6).round() / 1e6,
        "stale": hit.dist > tol,
        "tolerance": round4(tol),
        "source_id": pm.source_id,
    });
    if let Some(c) = &q.clip {
        out["clip"] = json!(c);
        out["time"] = json!(q.time);
    }
    if let Some(w) = warn {
        out["warning"] = json!(w);
    }
    // A merged part: the leaf (source part) the point is on, deepest first.
    if let Some(part) = find_part(asset, &pm.name) {
        if let Some(leaf) = merge_leaf_at(part, rest_point) {
            out["source_part"] = json!(leaf.name.clone().unwrap_or_else(|| leaf.kind.prefix().to_string()));
            out["source_id"] = json!(leaf.game.source_id);
            out["merged_id"] = json!(pm.source_id);
        }
    }
    out
}

/// Where an anchor lands on `scene` as built now: the same triangle when the part kept its
/// mesh, else the anchor's local point carried by the part's current place and snapped onto the
/// part's surface. `None` when the part is gone.
pub fn place_anchor(scene: &SceneMesh, a: &Anchor) -> Option<RestHit> {
    let mi = scene.meshes.iter().position(|m| m.name == a.part)?;
    let pm = &scene.meshes[mi];
    if let (Some(ti), Some(w), Some(n)) = (a.triangle, a.bary, a.triangles) {
        if n == pm.triangles.len() {
            if let Some(tri) = pm.triangles.get(ti) {
                let p = bary_point(&tri.v, w);
                let moved = pm.part_transform.transform_point(a.local).sub(p).length();
                // The same mesh at the same place on the part (a part moved whole keeps it).
                if moved < 1e-3 {
                    return Some(RestHit { mesh: mi, tri: ti, bary: w, point: p, normal: tri_normal(&tri.v), distance: 0.0 });
                }
            }
        }
    }
    let p = pm.part_transform.transform_point(a.local);
    let n = a.normal.map(|n| pm.part_transform.transform_normal(n));
    let h = nearest(&scene.meshes, p, n, 1e-4, Some(mi))?;
    Some(RestHit {
        mesh: mi,
        tri: h.tri,
        bary: h.bary,
        point: h.point,
        normal: tri_normal(&pm.triangles[h.tri].v),
        distance: h.dist,
    })
}

/// Pose a rest point (on triangle `tri` of mesh `mesh` with weights `bary`) at `time` of `clip`,
/// for round-trip tests and for marks drawn on a posed view.
pub fn pose_rest_point(scene: &SceneMesh, clip: &str, time: f64, mesh: usize, tri: usize, bary: [f64; 3]) -> Option<Vec3> {
    if let Some(c) = scene.clips.iter().find(|c| c.name == clip) {
        let pm = scene.meshes.get(mesh)?;
        let Some(sd) = &pm.skin_data else {
            let posed = pose_scene_at_clip_time(scene, c, time);
            return Some(bary_point(&posed.meshes.get(mesh)?.triangles.get(tri)?.v, bary));
        };
        let skel = scene.skeletons.get(sd.skeleton_index)?;
        let (rots, _) = evaluate_clip_pose(c, skel, time);
        let moves = evaluate_clip_moves(c, skel, time);
        let (_, _, mats) = compute_skeleton_world_poses_moved(skel, &rots, &moves);
        let t = pm.triangles.get(tri)?;
        let mut v = [Vec3::ZERO; 3];
        for (vi, out) in v.iter_mut().enumerate() {
            let mut acc = Vec3::ZERO;
            for s in 0..4 {
                let w = sd.tri_weights[tri][vi][s] as f64;
                if w > 0.0 {
                    acc = acc.add(mats[sd.tri_joints[tri][vi][s] as usize].transform_point(t.v[vi]).scale(w));
                }
            }
            *out = acc;
        }
        return Some(bary_point(&v, bary));
    }
    let (node, xf) = joint_pose(scene, clip, time)?;
    let pm = scene.meshes.get(mesh)?;
    let p = bary_point(&pm.triangles.get(tri)?.v, bary);
    Some(if mesh_under(pm, &node) { xf.transform_point(p) } else { p })
}

/// A point placed on the rest model: mesh, triangle, weights, rest point and normal, and the
/// distance from the given point (in the posed model when `clip` is given).
#[derive(Debug, Clone)]
pub struct RestHit {
    pub mesh: usize,
    pub tri: usize,
    pub bary: [f64; 3],
    pub point: Vec3,
    pub normal: Vec3,
    pub distance: f64,
}

/// Locate one point on `scene` (posed by `clip` at `time` when given) and return it at rest.
pub fn rest_hit(scene: &SceneMesh, point: Vec3, normal: Option<Vec3>, clip: Option<&str>, time: f64) -> Option<RestHit> {
    let tol = stale_tolerance(scene);
    let slack = (tol * 0.05).max(1e-4);
    let (posed, _) = pose_for(scene, clip, time);
    let normal = normal.filter(|n| n.length_sq() > 1e-12).map(|n| n.normalize());
    let (h, rp, rn) = find_hit(scene, &posed, point, normal, slack)?;
    Some(RestHit { mesh: h.mesh, tri: h.tri, bary: h.bary, point: rp, normal: rn, distance: h.dist })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closest_point_on_a_triangle_covers_face_edges_and_corners() {
        let (a, b, c) = (Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0));
        let (q, w) = closest_on_triangle(Vec3::new(0.25, 0.25, 1.0), a, b, c);
        assert!(q.sub(Vec3::new(0.25, 0.25, 0.0)).length() < 1e-12);
        assert!((w[0] - 0.5).abs() < 1e-12 && (w[1] - 0.25).abs() < 1e-12);
        let (q, _) = closest_on_triangle(Vec3::new(2.0, -1.0, 0.0), a, b, c);
        assert!(q.sub(b).length() < 1e-12);
        let (q, w) = closest_on_triangle(Vec3::new(0.5, -1.0, 0.0), a, b, c);
        assert!(q.sub(Vec3::new(0.5, 0.0, 0.0)).length() < 1e-12 && w[2] == 0.0);
        let (q, _) = closest_on_triangle(Vec3::new(1.0, 1.0, 0.0), a, b, c);
        assert!(q.sub(Vec3::new(0.5, 0.5, 0.0)).length() < 1e-12);
    }

    #[test]
    fn sides_are_named_in_the_parts_own_frame() {
        assert_eq!(side_name(Vec3::new(0.0, 1.0, 0.0)), "top");
        assert_eq!(side_name(Vec3::new(0.0, -1.0, 0.0)), "underside");
        assert_eq!(side_name(Vec3::new(0.0, 0.0, 1.0)), "front");
        assert_eq!(side_name(Vec3::new(1.0, 0.0, 0.0)), "left");
        assert_eq!(side_name(Vec3::new(-0.7, 0.0, -0.7)), "back right");
        assert_eq!(side_name(Vec3::new(0.6, 0.6, 0.5)), "top front left");
    }

    #[test]
    fn mark_numbers_never_take_a_part_name() {
        assert_eq!(crate::marks::mark_number("mark 3"), Some(3));
        assert_eq!(crate::marks::mark_number(" Mark #12 "), Some(12));
        assert_eq!(crate::marks::mark_number("mark3"), None);
        assert_eq!(crate::marks::mark_number("markers"), None);
        assert_eq!(crate::marks::mark_number("mark 3 from back"), None);
    }
}
