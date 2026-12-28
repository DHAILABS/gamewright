//! Slice 68 item 3: glTF 2.0 sparse morph target encoding and exact per-key GLB reporting.

use std::collections::{BTreeMap, HashMap};

use serde_json::{json, Value};

use crate::checks::CheckOutput;
use crate::gltf::parse_glb;
use crate::math::{round4, Vec3};
use crate::morph::PersonKeyReportEntry;
use crate::scene::SceneMesh;

/// Position deltas strictly below 0.05 mm are dropped in sparse morph targets.
pub const SPARSE_POS_DROP_M: f64 = 5e-5;
/// Normal deltas strictly below 1e-4 are dropped in sparse morph targets.
pub const SPARSE_NORM_DROP: f64 = 1e-4;
/// Vertices moving strictly more than 0.1 mm count toward `moved_vertices`.
pub const MOVED_VERTEX_THRESH_M: f64 = 1e-4;

const ARRAY_BUFFER: u32 = 34962;
const COMPONENT_UNSIGNED_SHORT: u32 = 5123;
const COMPONENT_UNSIGNED_INT: u32 = 5125;
const COMPONENT_FLOAT: u32 = 5126;

#[inline]
fn align4(bin: &mut Vec<u8>) {
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
}

/// Write one glTF morph target's `POSITION` and `NORMAL` accessors into `(bin, buffer_views, accessors)`,
/// using glTF 2.0 sparse accessors (no base `bufferView`) whenever `!dense_morphs` and sparse binary
/// storage is strictly smaller than dense storage.
pub fn write_morph_target_accessors(
    pos_deltas: &[Vec3],
    norm_deltas: &[Vec3],
    dense_morphs: bool,
    bin: &mut Vec<u8>,
    buffer_views: &mut Vec<Value>,
    accessors: &mut Vec<Value>,
) -> Value {
    let vert_count = pos_deltas.len();
    debug_assert_eq!(vert_count, norm_deltas.len());

    let use_u16 = vert_count <= 65535;
    let idx_bytes: usize = if use_u16 { 2 } else { 4 };

    let mut sparse_pos: Vec<(u32, [f32; 3])> = Vec::new();
    let mut sparse_nrm: Vec<(u32, [f32; 3])> = Vec::new();
    let use_sparse = if !dense_morphs && vert_count > 0 {
        let p_thresh2 = SPARSE_POS_DROP_M * SPARSE_POS_DROP_M;
        let n_thresh2 = SPARSE_NORM_DROP * SPARSE_NORM_DROP;
        for (i, &d) in pos_deltas.iter().enumerate() {
            if d.length_sq() >= p_thresh2 {
                sparse_pos.push((i as u32, d.to_f32_array()));
            }
        }
        for (i, &d) in norm_deltas.iter().enumerate() {
            if d.length_sq() >= n_thresh2 {
                sparse_nrm.push((i as u32, d.to_f32_array()));
            }
        }
        let dense_bin_bytes = vert_count * 12 * 2;
        let sparse_bin_bytes =
            (sparse_pos.len().max(1) + sparse_nrm.len().max(1)) * (12 + idx_bytes);
        sparse_bin_bytes < dense_bin_bytes
    } else {
        false
    };

    if use_sparse {
        let dp_acc = write_sparse_vec3_accessor(
            vert_count,
            &sparse_pos,
            true,
            use_u16,
            bin,
            buffer_views,
            accessors,
        );
        let dn_acc = write_sparse_vec3_accessor(
            vert_count,
            &sparse_nrm,
            false,
            use_u16,
            bin,
            buffer_views,
            accessors,
        );
        json!({
            "POSITION": dp_acc,
            "NORMAL": dn_acc
        })
    } else {
        // Dense POSITION delta (VEC3 FLOAT with required min/max)
        align4(bin);
        let dp_off = bin.len();
        let mut p_min = [f32::INFINITY; 3];
        let mut p_max = [f32::NEG_INFINITY; 3];
        for &d in pos_deltas {
            let a = d.to_f32_array();
            for k in 0..3 {
                p_min[k] = p_min[k].min(a[k]);
                p_max[k] = p_max[k].max(a[k]);
                bin.extend_from_slice(&a[k].to_le_bytes());
            }
        }
        if vert_count == 0 {
            p_min = [0.0; 3];
            p_max = [0.0; 3];
        }
        let dp_len = bin.len() - dp_off;
        let dp_bv = buffer_views.len();
        buffer_views.push(json!({
            "buffer": 0,
            "byteOffset": dp_off,
            "byteLength": dp_len,
            "target": ARRAY_BUFFER
        }));
        let dp_acc = accessors.len();
        accessors.push(json!({
            "bufferView": dp_bv,
            "componentType": COMPONENT_FLOAT,
            "count": vert_count,
            "type": "VEC3",
            "min": [p_min[0], p_min[1], p_min[2]],
            "max": [p_max[0], p_max[1], p_max[2]]
        }));

        // Dense NORMAL delta (VEC3 FLOAT)
        align4(bin);
        let dn_off = bin.len();
        for &d in norm_deltas {
            for comp in d.to_f32_array() {
                bin.extend_from_slice(&comp.to_le_bytes());
            }
        }
        let dn_len = bin.len() - dn_off;
        let dn_bv = buffer_views.len();
        buffer_views.push(json!({
            "buffer": 0,
            "byteOffset": dn_off,
            "byteLength": dn_len,
            "target": ARRAY_BUFFER
        }));
        let dn_acc = accessors.len();
        accessors.push(json!({
            "bufferView": dn_bv,
            "componentType": COMPONENT_FLOAT,
            "count": vert_count,
            "type": "VEC3"
        }));

        json!({
            "POSITION": dp_acc,
            "NORMAL": dn_acc
        })
    }
}

fn write_sparse_vec3_accessor(
    vert_count: usize,
    entries: &[(u32, [f32; 3])],
    with_minmax: bool,
    use_u16: bool,
    bin: &mut Vec<u8>,
    buffer_views: &mut Vec<Value>,
    accessors: &mut Vec<Value>,
) -> usize {
    // glTF 2.0 requires `sparse.count >= 1`; if no vertices moved, emit one zero entry at index 0.
    let fallback = [(0u32, [0.0f32, 0.0, 0.0])];
    let slice: &[(u32, [f32; 3])] = if entries.is_empty() {
        &fallback
    } else {
        entries
    };

    // 1. Sparse indices bufferView (NO `target` per glTF 2.0 §5.11).
    align4(bin);
    let idx_off = bin.len();
    if use_u16 {
        for &(vi, _) in slice {
            bin.extend_from_slice(&(vi as u16).to_le_bytes());
        }
    } else {
        for &(vi, _) in slice {
            bin.extend_from_slice(&vi.to_le_bytes());
        }
    }
    let idx_len = bin.len() - idx_off;
    let idx_bv = buffer_views.len();
    buffer_views.push(json!({
        "buffer": 0,
        "byteOffset": idx_off,
        "byteLength": idx_len
    }));

    // 2. Sparse values bufferView (NO `target` per glTF 2.0 §5.11).
    align4(bin);
    let val_off = bin.len();
    let mut p_min = if slice.len() < vert_count {
        [0.0f32; 3]
    } else {
        [f32::INFINITY; 3]
    };
    let mut p_max = if slice.len() < vert_count {
        [0.0f32; 3]
    } else {
        [f32::NEG_INFINITY; 3]
    };
    for &(_, a) in slice {
        for k in 0..3 {
            p_min[k] = p_min[k].min(a[k]);
            p_max[k] = p_max[k].max(a[k]);
            bin.extend_from_slice(&a[k].to_le_bytes());
        }
    }
    let val_len = bin.len() - val_off;
    let val_bv = buffer_views.len();
    buffer_views.push(json!({
        "buffer": 0,
        "byteOffset": val_off,
        "byteLength": val_len
    }));

    let mut acc = serde_json::Map::new();
    acc.insert("componentType".to_string(), json!(COMPONENT_FLOAT));
    acc.insert("count".to_string(), json!(vert_count));
    acc.insert("type".to_string(), json!("VEC3"));
    if with_minmax {
        acc.insert("min".to_string(), json!([p_min[0], p_min[1], p_min[2]]));
        acc.insert("max".to_string(), json!([p_max[0], p_max[1], p_max[2]]));
    }
    acc.insert(
        "sparse".to_string(),
        json!({
            "count": slice.len(),
            "indices": {
                "bufferView": idx_bv,
                "componentType": if use_u16 { COMPONENT_UNSIGNED_SHORT } else { COMPONENT_UNSIGNED_INT }
            },
            "values": {
                "bufferView": val_bv
            }
        }),
    );
    let acc_idx = accessors.len();
    accessors.push(Value::Object(acc));
    acc_idx
}

/// Measure one GLB accessor's exact contribution in bytes (binary bufferView byteLength(s) +
/// compact JSON bytes of the accessor and its bufferView(s)) and count how many VEC3 vertices
/// exceed `thresh_m` (when `count_moved` is true).
fn measure_glb_target_accessor(
    acc_idx: usize,
    accessors: &[Value],
    views: &[Value],
    bin: &[u8],
    count_moved: bool,
) -> (usize, bool, usize) {
    let Some(acc) = accessors.get(acc_idx) else {
        return (0, false, 0);
    };
    let mut bytes = serde_json::to_string(acc).map(|s| s.len()).unwrap_or(0);
    let mut is_sparse = false;
    let mut moved = 0usize;
    let thresh2 = (MOVED_VERTEX_THRESH_M * MOVED_VERTEX_THRESH_M) as f32;

    if let Some(sp) = acc.get("sparse") {
        is_sparse = true;
        let sc = sp["count"].as_u64().unwrap_or(0) as usize;
        if let Some(ibv) = sp["indices"]["bufferView"].as_u64().map(|x| x as usize) {
            if let Some(v) = views.get(ibv) {
                bytes += v["byteLength"].as_u64().unwrap_or(0) as usize;
                bytes += serde_json::to_string(v).map(|s| s.len()).unwrap_or(0);
            }
        }
        if let Some(vbv) = sp["values"]["bufferView"].as_u64().map(|x| x as usize) {
            if let Some(v) = views.get(vbv) {
                let vlen = v["byteLength"].as_u64().unwrap_or(0) as usize;
                bytes += vlen;
                bytes += serde_json::to_string(v).map(|s| s.len()).unwrap_or(0);
                if count_moved {
                    let start = v["byteOffset"].as_u64().unwrap_or(0) as usize
                        + sp["values"]["byteOffset"].as_u64().unwrap_or(0) as usize;
                    for i in 0..sc {
                        let o = start + i * 12;
                        if o + 12 <= bin.len() {
                            let x = f32::from_le_bytes(bin[o..o + 4].try_into().unwrap());
                            let y = f32::from_le_bytes(bin[o + 4..o + 8].try_into().unwrap());
                            let z = f32::from_le_bytes(bin[o + 8..o + 12].try_into().unwrap());
                            if x * x + y * y + z * z > thresh2 {
                                moved += 1;
                            }
                        }
                    }
                }
            }
        }
    } else if let Some(bv) = acc["bufferView"].as_u64().map(|x| x as usize) {
        if let Some(v) = views.get(bv) {
            bytes += v["byteLength"].as_u64().unwrap_or(0) as usize;
            bytes += serde_json::to_string(v).map(|s| s.len()).unwrap_or(0);
            if count_moved {
                let count = acc["count"].as_u64().unwrap_or(0) as usize;
                let start = v["byteOffset"].as_u64().unwrap_or(0) as usize
                    + acc["byteOffset"].as_u64().unwrap_or(0) as usize;
                let stride = v["byteStride"].as_u64().map(|s| s as usize).unwrap_or(12);
                for i in 0..count {
                    let o = start + i * stride;
                    if o + 12 <= bin.len() {
                        let x = f32::from_le_bytes(bin[o..o + 4].try_into().unwrap());
                        let y = f32::from_le_bytes(bin[o + 4..o + 8].try_into().unwrap());
                        let z = f32::from_le_bytes(bin[o + 8..o + 12].try_into().unwrap());
                        if x * x + y * y + z * z > thresh2 {
                            moved += 1;
                        }
                    }
                }
            }
        }
    }

    (bytes, is_sparse, moved)
}

/// Resolve the glTF mesh name under which `scene.meshes[mesh_idx]` is exported.
fn gltf_mesh_name_for_part(scene: &SceneMesh, mesh_idx: usize) -> String {
    let pm = &scene.meshes[mesh_idx];
    let Some(ref sd) = pm.skin_data else {
        return pm.name.clone();
    };
    let skel = &scene.skeletons[sd.skeleton_index];
    if !pm.tri_point_ids.is_empty() || pm.name.ends_with("_nipples") {
        if scene.skeletons.len() == 1 || skel.name == "rig" {
            "body".to_string()
        } else {
            format!("{}_body", skel.name)
        }
    } else if let Some(wname) = scene.wearable_meshes.get(&mesh_idx) {
        wname.clone()
    } else {
        format!("{}_mesh", skel.name)
    }
}

/// Largest position delta (mm) strictly below `SPARSE_POS_DROP_M` in a `ResolvedMorphTarget`.
pub fn max_dropped_pos_mm(tri_pos_deltas: &[[Vec3; 3]]) -> f64 {
    let mut worst = 0.0_f64;
    for dp in tri_pos_deltas {
        for &d in dp {
            let l = d.length();
            if l < SPARSE_POS_DROP_M && l > worst {
                worst = l;
            }
        }
    }
    round4(worst * 1000.0)
}

/// Populate exact GLB `bytes`, `sparse`, `moved_vertices`, `max_dropped_mm`, `asymmetry_mm`,
/// `max_joint_offset_mm` on `check.morphs` AND populate `check.person.keys` after GLB export.
pub fn populate_glb_morph_reports(glb: &[u8], scene: &SceneMesh, check: &mut CheckOutput) {
    let Ok((doc, bin)) = parse_glb(glb) else {
        return;
    };
    let accessors = doc["accessors"].as_array().cloned().unwrap_or_default();
    let views = doc["bufferViews"].as_array().cloned().unwrap_or_default();
    let meshes = doc["meshes"].as_array().cloned().unwrap_or_default();

    // Map (glb_mesh_name, target_name) -> (bytes, sparse, moved_vertices)
    let mut glb_stats: HashMap<(String, String), (usize, bool, usize)> = HashMap::new();
    for m in &meshes {
        let mname = m["name"].as_str().unwrap_or("").to_string();
        let Some(tnames) = m["extras"]["targetNames"].as_array() else {
            continue;
        };
        let Some(prims) = m["primitives"].as_array() else {
            continue;
        };
        for (ti, tv) in tnames.iter().enumerate() {
            let Some(tname) = tv.as_str() else {
                continue;
            };
            let mut total_bytes = 0usize;
            let mut any_sparse = false;
            let mut total_moved = 0usize;
            for prim in prims {
                let Some(targets) = prim["targets"].as_array() else {
                    continue;
                };
                let Some(tobj) = targets.get(ti).and_then(Value::as_object) else {
                    continue;
                };
                total_bytes += serde_json::to_string(tobj).map(|s| s.len()).unwrap_or(0);
                if let Some(pidx) = tobj.get("POSITION").and_then(Value::as_u64) {
                    let (b, sp, mv) =
                        measure_glb_target_accessor(pidx as usize, &accessors, &views, &bin, true);
                    total_bytes += b;
                    any_sparse |= sp;
                    total_moved += mv;
                }
                if let Some(nidx) = tobj.get("NORMAL").and_then(Value::as_u64) {
                    let (b, sp, _) =
                        measure_glb_target_accessor(nidx as usize, &accessors, &views, &bin, false);
                    total_bytes += b;
                    any_sparse |= sp;
                }
            }
            glb_stats.insert((mname.clone(), tname.to_string()), (total_bytes, any_sparse, total_moved));
        }
    }

    // Pull body asymmetry & joint offset maps from `check.person` (if present).
    let (asym_map, joff_map) = match check.person.as_ref() {
        Some(pr) => (pr.key_asymmetry_mm.clone(), pr.key_max_joint_offset_mm.clone()),
        None => (BTreeMap::new(), BTreeMap::new()),
    };

    // Map each `(part_name, target_name)` -> `(glb_mesh_name, is_body, is_internal_submesh, max_dropped_if_sparse, max_move_mm)`.
    let mut part_info: HashMap<(String, String), (String, bool, bool, f64, f64)> = HashMap::new();
    for (mi, pm) in scene.meshes.iter().enumerate() {
        let gname = gltf_mesh_name_for_part(scene, mi);
        let is_body = !pm.tri_point_ids.is_empty();
        let is_internal = pm.name.ends_with("_nipples")
            || pm.name.ends_with("_eyes")
            || pm.name.ends_with("_mouth_parts");
        for mt in &pm.morph_targets {
            let md = max_dropped_pos_mm(&mt.tri_pos_deltas);
            let mm = crate::math::round4(mt.max_displacement_m * 1000.0);
            part_info.insert(
                (pm.name.clone(), mt.name.clone()),
                (gname.clone(), is_body, is_internal, md, mm),
            );
        }
    }

    let is_person_asset = check.person.is_some();
    if let Some(ref mut reports) = check.morphs {
        for r in reports.iter_mut() {
            if let Some((gname, is_body, _is_nipple, drop_mm, max_mm)) =
                part_info.get(&(r.part.clone(), r.target.clone()))
            {
                if let Some(&(bytes, sparse, moved)) = glb_stats.get(&(gname.clone(), r.target.clone())) {
                    // Populate extended per-key report fields on person assets and any sparse key
                    // (preserving legacy 3-field dicts on non-person dense prop morphs like market_stall).
                    if is_person_asset || sparse {
                        r.bytes = Some(bytes);
                        r.sparse = Some(sparse);
                        r.moved_vertices = Some(moved);
                        r.max_move_mm = Some(*max_mm);
                        r.max_dropped_mm = Some(if sparse { *drop_mm } else { 0.0 });
                    }
                }
                if *is_body {
                    r.asymmetry_mm = asym_map.get(&r.target).copied();
                    r.max_joint_offset_mm = joff_map.get(&r.target).copied();
                }
            }
        }
    }

    // Build `check.person.keys`: keyed by target name, body entry + one entry per bound part.
    if let (Some(ref mut pr), Some(ref reports)) = (&mut check.person, &check.morphs) {
        let mut keys_out: BTreeMap<String, PersonKeyReportEntry> = BTreeMap::new();
        for r in reports {
            let Some((_, is_body, is_nipple, _, _)) = part_info.get(&(r.part.clone(), r.target.clone())) else {
                continue;
            };
            if *is_nipple {
                continue;
            }
            if *is_body {
                let entry = keys_out.entry(r.target.clone()).or_insert_with(|| PersonKeyReportEntry {
                    report: r.clone(),
                    parts: BTreeMap::new(),
                });
                entry.report = r.clone();
            }
        }
        for r in reports {
            let Some((gname, is_body, is_nipple, _, _)) = part_info.get(&(r.part.clone(), r.target.clone())) else {
                continue;
            };
            if *is_body || *is_nipple {
                continue;
            }
            if let Some(entry) = keys_out.get_mut(&r.target) {
                // Use the wearable mesh name (or part name) for bound parts.
                let key_part = if gname.is_empty() { r.part.clone() } else { gname.clone() };
                entry.parts.entry(key_part).or_insert_with(|| r.clone());
            }
        }
        pr.base.keys = keys_out;

        // Slice 74 (F3): populate `report["person"]["face"]["expressions"]` with exact GLB bytes
        // (body + mouth_parts) and furthest vertex movement (mm) for every active expression key.
        if let Some(ref mut face) = pr.base.face {
            if !pr.base.expression_names.is_empty() {
                let mut expr_reports = Vec::with_capacity(pr.base.expression_names.len());
                for ename in &pr.base.expression_names {
                    let mut total_bytes = 0usize;
                    let mut max_move_mm = 0.0_f64;
                    let mut moved_vertices = 0usize;
                    let mut any_sparse = false;
                    let mut seen_glb_meshes = std::collections::HashSet::new();
                    for r in reports {
                        if &r.target != ename {
                            continue;
                        }
                        let Some((gname, is_body, is_internal, _, _)) =
                            part_info.get(&(r.part.clone(), r.target.clone()))
                        else {
                            continue;
                        };
                        if !*is_body && !(*is_internal && r.part.ends_with("_mouth_parts")) {
                            continue;
                        }
                        if seen_glb_meshes.insert(gname.clone()) {
                            total_bytes += r.bytes.unwrap_or(0);
                        }
                        if *is_body {
                            max_move_mm = max_move_mm.max(r.max_move_mm.unwrap_or(round4(r.max_displacement_m * 1000.0)));
                            moved_vertices = r.moved_vertices.unwrap_or(0);
                            any_sparse |= r.sparse.unwrap_or(false);
                        }
                    }
                    expr_reports.push(crate::person_expr::FaceExpressionReport {
                        name: ename.clone(),
                        bytes: total_bytes,
                        max_move_mm: round4(max_move_mm),
                        moved_vertices,
                        sparse: any_sparse,
                    });
                }
                face.expressions = expr_reports;
            }
        }
    }
}
