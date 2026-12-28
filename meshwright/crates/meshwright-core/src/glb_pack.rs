//! Slice 28: welded and packed glbs.
//!
//! - [`weld_glb`] runs on every export: corners of a primitive that are identical in every
//!   attribute (position, normal, UVs, colour, joints, weights, tangent and every morph target
//!   delta) are stored once, with an index buffer (16-bit when the primitive has fewer than
//!   65,536 corners). The triangles, in order, are exactly the same bytes as before.
//! - [`pack_web_glb`] is `--pack web`: `KHR_mesh_quantization` for normals (8 bits), tangents
//!   (8 bits, only where the material has a normal map; dropped elsewhere), UVs in `[0, 1]`
//!   (16 bits), colours (16 bits), joints (8 bits when there are fewer than 256) and weights
//!   (8 bits, summing to 255); positions and morph deltas stay 32-bit floats; PNG normal maps are
//!   stored as JPEG at a stated quality. Corners are welded again after quantising.
//!
//! Both rebuild the binary chunk from the accessors still in use, so the layout is compact and
//! deterministic.

use std::collections::{BTreeSet, HashMap};

use serde_json::{json, Value};

use crate::gltf::parse_glb;

pub const COMPONENT_BYTE: u64 = 5120;
pub const COMPONENT_UNSIGNED_BYTE: u64 = 5121;
pub const COMPONENT_SHORT: u64 = 5122;
pub const COMPONENT_UNSIGNED_SHORT: u64 = 5123;
pub const COMPONENT_UNSIGNED_INT: u64 = 5125;
pub const COMPONENT_FLOAT: u64 = 5126;

const TARGET_ARRAY_BUFFER: u64 = 34962;
const TARGET_ELEMENT_ARRAY_BUFFER: u64 = 34963;

/// JPEG quality for normal maps under `--pack web`.
pub const WEB_JPEG_QUALITY: u8 = 88;

/// What `--pack web` did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PackStats {
    pub bytes_before: usize,
    pub bytes_after: usize,
    /// Corners (vertices) in all primitives after packing.
    pub vertices: usize,
    pub normal_maps_jpeg: usize,
    pub tangents_dropped: usize,
}

fn comp_size(ct: u64) -> usize {
    match ct {
        COMPONENT_BYTE | COMPONENT_UNSIGNED_BYTE => 1,
        COMPONENT_SHORT | COMPONENT_UNSIGNED_SHORT => 2,
        _ => 4,
    }
}

fn type_count(t: &str) -> usize {
    match t {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        "MAT2" => 4,
        "MAT3" => 9,
        "MAT4" => 16,
        _ => 1,
    }
}

fn type_name(n: usize) -> &'static str {
    match n {
        1 => "SCALAR",
        2 => "VEC2",
        3 => "VEC3",
        _ => "VEC4",
    }
}

/// One vertex attribute (or morph target attribute), decoded to tightly packed element bytes.
#[derive(Debug, Clone)]
struct Attr {
    comp: u64,
    ncomp: usize,
    normalized: bool,
    /// `elem` bytes per vertex, tightly packed.
    data: Vec<u8>,
    elem: usize,
    /// Whether the accessor needs `min`/`max` (POSITION, morph POSITION).
    minmax: bool,
    /// Slice 68 item 3: preserve glTF 2.0 sparse accessor encoding across welding/packing.
    was_sparse: bool,
}

impl Attr {
    fn count(&self) -> usize {
        if self.elem == 0 {
            0
        } else {
            self.data.len() / self.elem
        }
    }

    fn floats(&self, i: usize) -> Vec<f32> {
        let mut out = Vec::with_capacity(self.ncomp);
        let base = i * self.elem;
        for c in 0..self.ncomp {
            let o = base + c * comp_size(self.comp);
            let v = match self.comp {
                COMPONENT_FLOAT => f32::from_le_bytes(self.data[o..o + 4].try_into().unwrap()),
                COMPONENT_UNSIGNED_SHORT => {
                    let u = u16::from_le_bytes(self.data[o..o + 2].try_into().unwrap()) as f32;
                    if self.normalized {
                        u / 65535.0
                    } else {
                        u
                    }
                }
                COMPONENT_SHORT => {
                    let u = i16::from_le_bytes(self.data[o..o + 2].try_into().unwrap()) as f32;
                    if self.normalized {
                        (u / 32767.0).max(-1.0)
                    } else {
                        u
                    }
                }
                COMPONENT_UNSIGNED_BYTE => {
                    let u = self.data[o] as f32;
                    if self.normalized {
                        u / 255.0
                    } else {
                        u
                    }
                }
                COMPONENT_BYTE => {
                    let u = self.data[o] as i8 as f32;
                    if self.normalized {
                        (u / 127.0).max(-1.0)
                    } else {
                        u
                    }
                }
                _ => f32::from_bits(u32::from_le_bytes(self.data[o..o + 4].try_into().unwrap())),
            };
            out.push(v);
        }
        out
    }

    fn uints(&self, i: usize) -> Vec<u32> {
        let mut out = Vec::with_capacity(self.ncomp);
        let base = i * self.elem;
        for c in 0..self.ncomp {
            let o = base + c * comp_size(self.comp);
            let v = match self.comp {
                COMPONENT_UNSIGNED_BYTE | COMPONENT_BYTE => self.data[o] as u32,
                COMPONENT_UNSIGNED_SHORT | COMPONENT_SHORT => {
                    u16::from_le_bytes(self.data[o..o + 2].try_into().unwrap()) as u32
                }
                _ => u32::from_le_bytes(self.data[o..o + 4].try_into().unwrap()),
            };
            out.push(v);
        }
        out
    }
}

fn accessor_elem_bytes(acc: &Value, views: &[Value], bin: &[u8]) -> Result<(Attr, usize), String> {
    let comp = acc["componentType"].as_u64().ok_or("accessor without componentType")?;
    let ncomp = type_count(acc["type"].as_str().unwrap_or("SCALAR"));
    let count = acc["count"].as_u64().unwrap_or(0) as usize;
    let elem = comp_size(comp) * ncomp;
    let normalized = acc["normalized"].as_bool().unwrap_or(false);
    let mut data = vec![0u8; elem * count];
    if let Some(bv) = acc["bufferView"].as_u64() {
        let view = views.get(bv as usize).ok_or("bufferView out of range")?;
        let start = view["byteOffset"].as_u64().unwrap_or(0) as usize
            + acc["byteOffset"].as_u64().unwrap_or(0) as usize;
        let stride = view["byteStride"].as_u64().map(|s| s as usize).unwrap_or(elem);
        for i in 0..count {
            let o = start + i * stride;
            if o + elem > bin.len() {
                return Err("accessor reads past the binary chunk".to_string());
            }
            data[i * elem..(i + 1) * elem].copy_from_slice(&bin[o..o + elem]);
        }
    }
    let was_sparse = if let Some(sp) = acc.get("sparse") {
        let sc = sp["count"].as_u64().unwrap_or(0) as usize;
        let idx_obj = &sp["indices"];
        let idx_bv = idx_obj["bufferView"]
            .as_u64()
            .ok_or("sparse indices without bufferView")? as usize;
        let idx_comp = idx_obj["componentType"]
            .as_u64()
            .ok_or("sparse indices without componentType")?;
        let idx_view = views
            .get(idx_bv)
            .ok_or("sparse indices bufferView out of range")?;
        let idx_start = idx_view["byteOffset"].as_u64().unwrap_or(0) as usize
            + idx_obj["byteOffset"].as_u64().unwrap_or(0) as usize;
        let idx_step = comp_size(idx_comp);

        let val_obj = &sp["values"];
        let val_bv = val_obj["bufferView"]
            .as_u64()
            .ok_or("sparse values without bufferView")? as usize;
        let val_view = views
            .get(val_bv)
            .ok_or("sparse values bufferView out of range")?;
        let val_start = val_view["byteOffset"].as_u64().unwrap_or(0) as usize
            + val_obj["byteOffset"].as_u64().unwrap_or(0) as usize;

        for k in 0..sc {
            let io = idx_start + k * idx_step;
            let vo = val_start + k * elem;
            if io + idx_step > bin.len() || vo + elem > bin.len() {
                return Err("sparse accessor reads past the binary chunk".to_string());
            }
            let vi = match idx_comp {
                COMPONENT_UNSIGNED_BYTE => bin[io] as usize,
                COMPONENT_UNSIGNED_SHORT => {
                    u16::from_le_bytes(bin[io..io + 2].try_into().unwrap()) as usize
                }
                _ => u32::from_le_bytes(bin[io..io + 4].try_into().unwrap()) as usize,
            };
            if vi >= count {
                return Err("sparse index out of range".to_string());
            }
            data[vi * elem..(vi + 1) * elem].copy_from_slice(&bin[vo..vo + elem]);
        }
        true
    } else {
        false
    };
    Ok((
        Attr {
            comp,
            ncomp,
            normalized,
            data,
            elem,
            minmax: acc.get("min").is_some() && acc.get("max").is_some(),
            was_sparse,
        },
        count,
    ))
}

/// The new binary chunk under construction.
struct Out {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Out {
    fn push_view(&mut self, data: &[u8], stride: Option<usize>, target: Option<u64>) -> usize {
        while self.bin.len() % 4 != 0 {
            self.bin.push(0);
        }
        let mut v = serde_json::Map::new();
        v.insert("buffer".into(), json!(0));
        v.insert("byteOffset".into(), json!(self.bin.len()));
        v.insert("byteLength".into(), json!(data.len()));
        if let Some(s) = stride {
            v.insert("byteStride".into(), json!(s));
        }
        if let Some(t) = target {
            v.insert("target".into(), json!(t));
        }
        self.bin.extend_from_slice(data);
        self.views.push(Value::Object(v));
        self.views.len() - 1
    }

    /// Write a vertex attribute; elements that are not a multiple of 4 bytes are padded.
    /// Preserves glTF 2.0 sparse accessor encoding (no base `bufferView`) for sparse morph targets.
    fn push_attr(&mut self, a: &Attr) -> usize {
        let count = a.count();
        if a.was_sparse && a.comp == COMPONENT_FLOAT && a.ncomp == 3 && count > 0 {
            let mut entries: Vec<(u32, [f32; 3])> = Vec::new();
            for i in 0..count {
                let o = i * 12;
                let x = f32::from_le_bytes(a.data[o..o + 4].try_into().unwrap());
                let y = f32::from_le_bytes(a.data[o + 4..o + 8].try_into().unwrap());
                let z = f32::from_le_bytes(a.data[o + 8..o + 12].try_into().unwrap());
                if x != 0.0 || y != 0.0 || z != 0.0 {
                    entries.push((i as u32, [x, y, z]));
                }
            }
            if entries.is_empty() {
                entries.push((0, [0.0, 0.0, 0.0]));
            }
            let use_u16 = count <= 65535;
            let idx_bytes: Vec<u8> = if use_u16 {
                entries
                    .iter()
                    .flat_map(|&(vi, _)| (vi as u16).to_le_bytes())
                    .collect()
            } else {
                entries
                    .iter()
                    .flat_map(|&(vi, _)| vi.to_le_bytes())
                    .collect()
            };
            let val_bytes: Vec<u8> = entries
                .iter()
                .flat_map(|&(_, v)| {
                    v.into_iter().flat_map(|c| c.to_le_bytes())
                })
                .collect();
            let idx_bv = self.push_view(&idx_bytes, None, None);
            let val_bv = self.push_view(&val_bytes, None, None);
            let mut acc = serde_json::Map::new();
            acc.insert("componentType".into(), json!(COMPONENT_FLOAT));
            acc.insert("count".into(), json!(count));
            acc.insert("type".into(), json!("VEC3"));
            if a.minmax {
                let mut mn = if entries.len() < count { [0.0f32; 3] } else { [f32::INFINITY; 3] };
                let mut mx = if entries.len() < count { [0.0f32; 3] } else { [f32::NEG_INFINITY; 3] };
                for &(_, v) in &entries {
                    for c in 0..3 {
                        mn[c] = mn[c].min(v[c]);
                        mx[c] = mx[c].max(v[c]);
                    }
                }
                acc.insert("min".into(), json!(mn));
                acc.insert("max".into(), json!(mx));
            }
            acc.insert(
                "sparse".into(),
                json!({
                    "count": entries.len(),
                    "indices": {
                        "bufferView": idx_bv,
                        "componentType": if use_u16 { COMPONENT_UNSIGNED_SHORT } else { COMPONENT_UNSIGNED_INT }
                    },
                    "values": {
                        "bufferView": val_bv
                    }
                }),
            );
            self.accessors.push(Value::Object(acc));
            return self.accessors.len() - 1;
        }
        let (bytes, stride) = if a.elem % 4 == 0 {
            (a.data.clone(), None)
        } else {
            let padded = a.elem.div_ceil(4) * 4;
            let mut b = vec![0u8; padded * count];
            for i in 0..count {
                b[i * padded..i * padded + a.elem]
                    .copy_from_slice(&a.data[i * a.elem..(i + 1) * a.elem]);
            }
            (b, Some(padded))
        };
        let bv = self.push_view(&bytes, stride, Some(TARGET_ARRAY_BUFFER));
        let mut acc = serde_json::Map::new();
        acc.insert("bufferView".into(), json!(bv));
        acc.insert("componentType".into(), json!(a.comp));
        if a.normalized {
            acc.insert("normalized".into(), json!(true));
        }
        acc.insert("count".into(), json!(count));
        acc.insert("type".into(), json!(type_name(a.ncomp)));
        if a.minmax && a.comp == COMPONENT_FLOAT && count > 0 {
            let mut mn = vec![f32::INFINITY; a.ncomp];
            let mut mx = vec![f32::NEG_INFINITY; a.ncomp];
            for i in 0..count {
                for (c, v) in a.floats(i).into_iter().enumerate() {
                    mn[c] = mn[c].min(v);
                    mx[c] = mx[c].max(v);
                }
            }
            acc.insert("min".into(), json!(mn));
            acc.insert("max".into(), json!(mx));
        }
        self.accessors.push(Value::Object(acc));
        self.accessors.len() - 1
    }

    fn push_indices(&mut self, idx: &[u32], vertex_count: usize) -> usize {
        let (comp, bytes): (u64, Vec<u8>) = if vertex_count <= 65535 {
            (
                COMPONENT_UNSIGNED_SHORT,
                idx.iter().flat_map(|&i| (i as u16).to_le_bytes()).collect(),
            )
        } else {
            (
                COMPONENT_UNSIGNED_INT,
                idx.iter().flat_map(|&i| i.to_le_bytes()).collect(),
            )
        };
        let bv = self.push_view(&bytes, None, Some(TARGET_ELEMENT_ARRAY_BUFFER));
        self.accessors.push(json!({
            "bufferView": bv,
            "componentType": comp,
            "count": idx.len(),
            "type": "SCALAR"
        }));
        self.accessors.len() - 1
    }

    /// Copy an accessor that is not changed (animation keys, inverse bind matrices).
    fn copy_accessor(&mut self, acc: &Value, views: &[Value], bin: &[u8]) -> Result<usize, String> {
        let (a, count) = accessor_elem_bytes(acc, views, bin)?;
        let mut obj = acc.as_object().cloned().unwrap_or_default();
        obj.remove("byteOffset");
        if acc["bufferView"].as_u64().is_some() {
            let (bytes, stride) = if a.elem % 4 == 0 {
                (a.data.clone(), None)
            } else {
                let padded = a.elem.div_ceil(4) * 4;
                let mut b = vec![0u8; padded * count];
                for i in 0..count {
                    b[i * padded..i * padded + a.elem]
                        .copy_from_slice(&a.data[i * a.elem..(i + 1) * a.elem]);
                }
                (b, Some(padded))
            };
            let bv = self.push_view(&bytes, stride, None);
            obj.insert("bufferView".into(), json!(bv));
        }
        self.accessors.push(Value::Object(obj));
        Ok(self.accessors.len() - 1)
    }
}

/// A primitive's corners, decoded: named attributes (morph target attributes are named
/// `"#<target>/<NAME>"`) and the triangle-corner index list.
struct Corners {
    names: Vec<String>,
    attrs: Vec<Attr>,
    indices: Vec<u32>,
}

fn decode_primitive(prim: &Value, accessors: &[Value], views: &[Value], bin: &[u8]) -> Result<Corners, String> {
    let mut names = Vec::new();
    let mut attrs = Vec::new();
    let mut vcount: Option<usize> = None;
    let attr_obj = prim["attributes"].as_object().ok_or("primitive without attributes")?;
    for (name, idx) in attr_obj {
        let acc = accessors
            .get(idx.as_u64().ok_or("bad attribute index")? as usize)
            .ok_or("attribute accessor out of range")?;
        let (a, count) = accessor_elem_bytes(acc, views, bin)?;
        if let Some(vc) = vcount {
            if vc != count {
                return Err(format!("attribute {name} has {count} corners, expected {vc}"));
            }
        }
        vcount = Some(count);
        names.push(name.clone());
        attrs.push(a);
    }
    if let Some(targets) = prim["targets"].as_array() {
        for (ti, t) in targets.iter().enumerate() {
            if let Some(tobj) = t.as_object() {
                for (name, idx) in tobj {
                    let acc = accessors
                        .get(idx.as_u64().ok_or("bad target index")? as usize)
                        .ok_or("target accessor out of range")?;
                    let (a, count) = accessor_elem_bytes(acc, views, bin)?;
                    if Some(count) != vcount {
                        return Err("morph target length differs from the primitive".to_string());
                    }
                    names.push(format!("#{ti}/{name}"));
                    attrs.push(a);
                }
            }
        }
    }
    let n = vcount.unwrap_or(0);
    let indices = match prim["indices"].as_u64() {
        Some(i) => {
            let acc = accessors.get(i as usize).ok_or("indices accessor out of range")?;
            let (a, count) = accessor_elem_bytes(acc, views, bin)?;
            (0..count).map(|k| a.uints(k)[0]).collect()
        }
        None => (0..n as u32).collect(),
    };
    Ok(Corners {
        names,
        attrs,
        indices,
    })
}

/// Keep the first copy of every distinct corner (by the bytes of all its attributes),
/// hashing slices in place with zero per-corner heap allocations (crucial when a mesh carries
/// 15-40 morph targets at high detail).
fn weld_corners(c: &Corners) -> (Vec<Attr>, Vec<u32>) {
    let n = c.attrs.first().map(|a| a.count()).unwrap_or(0);
    // Open-chained hash table keyed by 64-bit FNV-1a over all attribute bytes.
    let n_buckets = (n.next_power_of_two()).max(64);
    let mask = n_buckets - 1;
    let mut head = vec![u32::MAX; n_buckets];
    let mut next_chain: Vec<u32> = Vec::with_capacity(n / 2 + 1);
    let mut order: Vec<usize> = Vec::with_capacity(n / 2 + 1);
    let mut remap = vec![0u32; n];

    let hash_corner = |i: usize| -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        for a in &c.attrs {
            let slice = &a.data[i * a.elem..(i + 1) * a.elem];
            for &b in slice {
                h ^= b as u64;
                h = h.wrapping_mul(0x100000001b3);
            }
        }
        h
    };
    let same_corner = |i: usize, j: usize| -> bool {
        for a in &c.attrs {
            let s1 = &a.data[i * a.elem..(i + 1) * a.elem];
            let s2 = &a.data[j * a.elem..(j + 1) * a.elem];
            if s1 != s2 {
                return false;
            }
        }
        true
    };

    for (i, slot) in remap.iter_mut().enumerate() {
        let b = (hash_corner(i) as usize) & mask;
        let mut cur = head[b];
        let mut found = u32::MAX;
        while cur != u32::MAX {
            if same_corner(order[cur as usize], i) {
                found = cur;
                break;
            }
            cur = next_chain[cur as usize];
        }
        if found != u32::MAX {
            *slot = found;
        } else {
            let id = order.len() as u32;
            order.push(i);
            next_chain.push(head[b]);
            head[b] = id;
            *slot = id;
        }
    }
    let attrs = c
        .attrs
        .iter()
        .map(|a| {
            let mut data = Vec::with_capacity(order.len() * a.elem);
            for &i in &order {
                data.extend_from_slice(&a.data[i * a.elem..(i + 1) * a.elem]);
            }
            Attr {
                data,
                ..a.clone()
            }
        })
        .collect();
    let indices = c.indices.iter().map(|&i| remap[i as usize]).collect();
    (attrs, indices)
}

/// Rewrite a glb: every primitive goes through `prim_fn` (which may change attributes), then is
/// welded; everything else still referenced is copied. Returns the new glb and the corner count.
fn rebuild<F>(bytes: &[u8], mut prim_fn: F) -> Result<(Vec<u8>, usize, Value), String>
where
    F: FnMut(&Value, &mut Corners) -> Result<(), String>,
{
    let (mut doc, bin) = parse_glb(bytes)?;
    let accessors: Vec<Value> = doc["accessors"].as_array().cloned().unwrap_or_default();
    let views: Vec<Value> = doc["bufferViews"].as_array().cloned().unwrap_or_default();
    let materials: Value = doc["materials"].clone();
    let mut out = Out {
        bin: Vec::new(),
        views: Vec::new(),
        accessors: Vec::new(),
    };
    let mut corners_total = 0usize;
    // Same primitive (same accessors) seen before -> same new accessors.
    let mut done: HashMap<String, (serde_json::Map<String, Value>, Option<Vec<Value>>, usize)> =
        HashMap::new();

    if let Some(meshes) = doc.get_mut("meshes").and_then(Value::as_array_mut) {
        for mesh in meshes.iter_mut() {
            let Some(prims) = mesh["primitives"].as_array_mut() else {
                continue;
            };
            for prim in prims.iter_mut() {
                let sig = format!(
                    "{}|{}|{}|{}",
                    prim["attributes"], prim["indices"], prim["targets"], prim["material"]
                );
                if let Some((attrs, targets, idx)) = done.get(&sig) {
                    prim["attributes"] = Value::Object(attrs.clone());
                    if let Some(t) = targets {
                        prim["targets"] = Value::Array(t.clone());
                    }
                    prim["indices"] = json!(idx);
                    continue;
                }
                let mut c = decode_primitive(prim, &accessors, &views, &bin)?;
                let mat = prim["material"]
                    .as_u64()
                    .map(|m| materials[m as usize].clone())
                    .unwrap_or(Value::Null);
                prim_fn(&mat, &mut c)?;
                let (welded, indices) = weld_corners(&c);
                let vcount = welded.first().map(|a| a.count()).unwrap_or(0);
                corners_total += vcount;
                let mut attr_map = serde_json::Map::new();
                let mut target_maps: Vec<serde_json::Map<String, Value>> = Vec::new();
                for (name, a) in c.names.iter().zip(welded.iter()) {
                    let acc = out.push_attr(a);
                    if let Some(rest) = name.strip_prefix('#') {
                        let (ti, tname) = rest.split_once('/').unwrap_or(("0", rest));
                        let ti: usize = ti.parse().unwrap_or(0);
                        while target_maps.len() <= ti {
                            target_maps.push(serde_json::Map::new());
                        }
                        target_maps[ti].insert(tname.to_string(), json!(acc));
                    } else {
                        attr_map.insert(name.clone(), json!(acc));
                    }
                }
                let idx_acc = out.push_indices(&indices, vcount);
                prim["attributes"] = Value::Object(attr_map.clone());
                let targets = if prim.get("targets").is_some() {
                    let t: Vec<Value> = target_maps.into_iter().map(Value::Object).collect();
                    prim["targets"] = Value::Array(t.clone());
                    Some(t)
                } else {
                    None
                };
                prim["indices"] = json!(idx_acc);
                done.insert(sig, (attr_map, targets, idx_acc));
            }
        }
    }

    // Accessors outside meshes: skins and animations.
    let mut copied: HashMap<u64, usize> = HashMap::new();
    let mut copy = |old: u64, out: &mut Out| -> Result<usize, String> {
        if let Some(&n) = copied.get(&old) {
            return Ok(n);
        }
        let acc = accessors.get(old as usize).ok_or("accessor out of range")?;
        let n = out.copy_accessor(acc, &views, &bin)?;
        copied.insert(old, n);
        Ok(n)
    };
    if let Some(skins) = doc.get_mut("skins").and_then(Value::as_array_mut) {
        for skin in skins.iter_mut() {
            if let Some(i) = skin["inverseBindMatrices"].as_u64() {
                skin["inverseBindMatrices"] = json!(copy(i, &mut out)?);
            }
        }
    }
    if let Some(anims) = doc.get_mut("animations").and_then(Value::as_array_mut) {
        for anim in anims.iter_mut() {
            if let Some(samplers) = anim["samplers"].as_array_mut() {
                for s in samplers.iter_mut() {
                    for key in ["input", "output"] {
                        if let Some(i) = s[key].as_u64() {
                            s[key] = json!(copy(i, &mut out)?);
                        }
                    }
                }
            }
        }
    }
    // Images keep their bytes (packing may replace them before this point).
    if let Some(images) = doc.get_mut("images").and_then(Value::as_array_mut) {
        for img in images.iter_mut() {
            if let Some(bv) = img["bufferView"].as_u64() {
                let view = views.get(bv as usize).ok_or("image bufferView out of range")?;
                let start = view["byteOffset"].as_u64().unwrap_or(0) as usize;
                let len = view["byteLength"].as_u64().unwrap_or(0) as usize;
                let data = bin
                    .get(start..start + len)
                    .ok_or("image reads past the binary chunk")?
                    .to_vec();
                img["bufferView"] = json!(out.push_view(&data, None, None));
            }
        }
    }
    while out.bin.len() % 4 != 0 {
        out.bin.push(0);
    }
    let obj = doc.as_object_mut().ok_or("glTF JSON is not an object")?;
    obj.insert("accessors".into(), Value::Array(out.accessors));
    obj.insert("bufferViews".into(), Value::Array(out.views));
    obj.insert("buffers".into(), json!([{ "byteLength": out.bin.len() }]));
    let glb = write_glb(&doc, &out.bin);
    Ok((glb, corners_total, doc))
}

fn write_glb(doc: &Value, bin: &[u8]) -> Vec<u8> {
    let mut json_bytes = serde_json::to_vec(doc).expect("glTF JSON serialization failed");
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total);
    glb.extend_from_slice(&0x4654_6C67u32.to_le_bytes());
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total as u32).to_le_bytes());
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    glb.extend_from_slice(&json_bytes);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    glb.extend_from_slice(bin);
    glb
}

/// Weld identical corners of every primitive and give each an index buffer. Every export does
/// this; the triangles (expanded through the indices) are byte-for-byte the same as before.
pub fn weld_glb(bytes: &[u8]) -> Result<Vec<u8>, String> {
    rebuild(bytes, |_, _| Ok(())).map(|(glb, _, _)| glb)
}

thread_local! {
    static WELD_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Run `f` with the export weld switched off on this thread (tests compare both outputs).
/// The environment variable `MESHWRIGHT_NO_WELD=1` does the same for a whole process.
pub fn with_weld_disabled<T>(f: impl FnOnce() -> T) -> T {
    WELD_OFF.with(|w| w.set(true));
    let out = f();
    WELD_OFF.with(|w| w.set(false));
    out
}

fn weld_disabled() -> bool {
    WELD_OFF.with(|w| w.get())
        || std::env::var_os("MESHWRIGHT_NO_WELD").is_some_and(|v| v == "1")
}

/// The weld, or the input unchanged if it cannot be read (never fails an export).
pub fn weld_glb_or_keep(bytes: Vec<u8>) -> Vec<u8> {
    if weld_disabled() {
        return bytes;
    }
    match weld_glb(&bytes) {
        Ok(w) => w,
        Err(_) => bytes,
    }
}

fn quantize_snorm8(v: f32) -> u8 {
    ((v.clamp(-1.0, 1.0) * 127.0).round() as i32) as i8 as u8
}

/// Quantise one primitive's attributes for the web.
fn quantize_for_web(material: &Value, c: &mut Corners, stats: &mut PackStats) {
    let has_normal_map = material.get("normalTexture").is_some();
    let mut keep_names = Vec::with_capacity(c.names.len());
    let mut keep_attrs = Vec::with_capacity(c.attrs.len());
    for (name, a) in c.names.drain(..).zip(c.attrs.drain(..)) {
        let n = a.count();
        let is_target = name.starts_with('#');
        let new = if is_target || a.comp != COMPONENT_FLOAT && !name.starts_with("JOINTS_") {
            Some(a)
        } else if name == "NORMAL" {
            let mut data = Vec::with_capacity(n * 3);
            for i in 0..n {
                for v in a.floats(i) {
                    data.push(quantize_snorm8(v));
                }
            }
            Some(Attr {
                comp: COMPONENT_BYTE,
                ncomp: 3,
                normalized: true,
                data,
                elem: 3,
                minmax: false,
                was_sparse: false,
            })
        } else if name == "TANGENT" {
            if !has_normal_map {
                stats.tangents_dropped += 1;
                None
            } else {
                let mut data = Vec::with_capacity(n * 4);
                for i in 0..n {
                    for v in a.floats(i) {
                        data.push(quantize_snorm8(v));
                    }
                }
                Some(Attr {
                    comp: COMPONENT_BYTE,
                    ncomp: 4,
                    normalized: true,
                    data,
                    elem: 4,
                    minmax: false,
                    was_sparse: false,
                })
            }
        } else if name.starts_with("TEXCOORD_") {
            let in_unit = (0..n).all(|i| a.floats(i).iter().all(|&v| (0.0..=1.0).contains(&v)));
            if in_unit {
                let mut data = Vec::with_capacity(n * 4);
                for i in 0..n {
                    for v in a.floats(i) {
                        data.extend_from_slice(&((v * 65535.0).round() as u16).to_le_bytes());
                    }
                }
                Some(Attr {
                    comp: COMPONENT_UNSIGNED_SHORT,
                    ncomp: 2,
                    normalized: true,
                    data,
                    elem: 4,
                    minmax: false,
                    was_sparse: false,
                })
            } else {
                Some(a)
            }
        } else if name.starts_with("COLOR_") {
            let mut data = Vec::with_capacity(n * a.ncomp * 2);
            for i in 0..n {
                for v in a.floats(i) {
                    data.extend_from_slice(
                        &((v.clamp(0.0, 1.0) * 65535.0).round() as u16).to_le_bytes(),
                    );
                }
            }
            Some(Attr {
                comp: COMPONENT_UNSIGNED_SHORT,
                ncomp: a.ncomp,
                normalized: true,
                data,
                elem: a.ncomp * 2,
                minmax: false,
                was_sparse: false,
            })
        } else if name.starts_with("JOINTS_") {
            let max = (0..n).flat_map(|i| a.uints(i)).max().unwrap_or(0);
            if max < 256 {
                let data = (0..n).flat_map(|i| a.uints(i)).map(|j| j as u8).collect();
                Some(Attr {
                    comp: COMPONENT_UNSIGNED_BYTE,
                    ncomp: 4,
                    normalized: false,
                    data,
                    elem: 4,
                    minmax: false,
                    was_sparse: false,
                })
            } else {
                Some(a)
            }
        } else if name.starts_with("WEIGHTS_") {
            let mut data = Vec::with_capacity(n * 4);
            for i in 0..n {
                let w = a.floats(i);
                let mut b: Vec<i32> = w.iter().map(|&x| (x.clamp(0.0, 1.0) * 255.0).round() as i32).collect();
                let sum: i32 = b.iter().sum();
                if sum > 0 {
                    let (k, _) = b
                        .iter()
                        .enumerate()
                        .max_by_key(|&(k, &v)| (v, std::cmp::Reverse(k)))
                        .unwrap();
                    b[k] += 255 - sum;
                }
                data.extend(b.into_iter().map(|v| v.clamp(0, 255) as u8));
            }
            Some(Attr {
                comp: COMPONENT_UNSIGNED_BYTE,
                ncomp: 4,
                normalized: true,
                data,
                elem: 4,
                minmax: false,
                was_sparse: false,
            })
        } else {
            Some(a)
        };
        if let Some(a) = new {
            keep_names.push(name);
            keep_attrs.push(a);
        }
    }
    c.names = keep_names;
    c.attrs = keep_attrs;
}

/// Re-encode PNG normal maps as JPEG at `quality`, in place in the glb's JSON and binary chunk.
/// Returns the glb and the number of images changed.
fn jpeg_normal_maps(bytes: &[u8], quality: u8) -> Result<(Vec<u8>, usize), String> {
    let (mut doc, bin) = parse_glb(bytes)?;
    let mut normal_images: BTreeSet<u64> = BTreeSet::new();
    if let Some(mats) = doc["materials"].as_array() {
        for m in mats {
            if let Some(t) = m["normalTexture"]["index"].as_u64() {
                if let Some(src) = doc["textures"][t as usize]["source"].as_u64() {
                    normal_images.insert(src);
                }
            }
        }
    }
    if normal_images.is_empty() {
        return Ok((bytes.to_vec(), 0));
    }
    let views: Vec<Value> = doc["bufferViews"].as_array().cloned().unwrap_or_default();
    let mut new_bin = bin.clone();
    let mut changed = 0usize;
    for &src in &normal_images {
        let img = &doc["images"][src as usize];
        if img["mimeType"].as_str() != Some("image/png") {
            continue;
        }
        let Some(bv) = img["bufferView"].as_u64() else {
            continue;
        };
        let view = &views[bv as usize];
        let start = view["byteOffset"].as_u64().unwrap_or(0) as usize;
        let len = view["byteLength"].as_u64().unwrap_or(0) as usize;
        let png_bytes = &bin[start..start + len];
        let (w, h, rgb) = decode_png_rgb(png_bytes)?;
        let mut jpg = Vec::new();
        let enc = jpeg_encoder::Encoder::new(&mut jpg, quality);
        let mut enc = enc;
        enc.set_sampling_factor(jpeg_encoder::SamplingFactor::R_4_4_4);
        enc.encode(&rgb, w as u16, h as u16, jpeg_encoder::ColorType::Rgb)
            .map_err(|e| format!("jpeg: {e}"))?;
        // Append the JPEG and point the image at it; the rebuild drops the PNG bytes.
        while new_bin.len() % 4 != 0 {
            new_bin.push(0);
        }
        let off = new_bin.len();
        new_bin.extend_from_slice(&jpg);
        let new_bv = doc["bufferViews"].as_array().map(|v| v.len()).unwrap_or(0);
        doc["bufferViews"]
            .as_array_mut()
            .ok_or("no bufferViews")?
            .push(json!({"buffer": 0, "byteOffset": off, "byteLength": jpg.len()}));
        doc["images"][src as usize]["bufferView"] = json!(new_bv);
        doc["images"][src as usize]["mimeType"] = json!("image/jpeg");
        changed += 1;
    }
    while new_bin.len() % 4 != 0 {
        new_bin.push(0);
    }
    doc["buffers"] = json!([{ "byteLength": new_bin.len() }]);
    Ok((write_glb(&doc, &new_bin), changed))
}

fn decode_png_rgb(data: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let mut dec = png::Decoder::new(data);
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec.read_info().map_err(|e| format!("png: {e}"))?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).map_err(|e| format!("png: {e}"))?;
    let (w, h) = (info.width, info.height);
    let px = (w * h) as usize;
    let rgb = match info.color_type {
        png::ColorType::Rgb => buf[..px * 3].to_vec(),
        png::ColorType::Rgba => buf[..px * 4]
            .chunks_exact(4)
            .flat_map(|c| [c[0], c[1], c[2]])
            .collect(),
        png::ColorType::Grayscale => buf[..px].iter().flat_map(|&g| [g, g, g]).collect(),
        png::ColorType::GrayscaleAlpha => buf[..px * 2]
            .chunks_exact(2)
            .flat_map(|c| [c[0], c[0], c[0]])
            .collect(),
        png::ColorType::Indexed => return Err("png: indexed colour not expanded".to_string()),
    };
    Ok((w, h, rgb))
}

/// `--pack web`: quantise attributes (`KHR_mesh_quantization`), drop tangents the material does
/// not need, store PNG normal maps as JPEG at `jpeg_quality`, weld again.
pub fn pack_web_glb(bytes: &[u8], jpeg_quality: u8) -> Result<(Vec<u8>, PackStats), String> {
    let mut stats = PackStats {
        bytes_before: bytes.len(),
        ..Default::default()
    };
    let (with_jpeg, n_jpeg) = jpeg_normal_maps(bytes, jpeg_quality.clamp(1, 100))?;
    stats.normal_maps_jpeg = n_jpeg;
    let mut local = PackStats::default();
    let (glb, corners, mut doc) = rebuild(&with_jpeg, |mat, c| {
        quantize_for_web(mat, c, &mut local);
        Ok(())
    })?;
    stats.tangents_dropped = local.tangents_dropped;
    stats.vertices = corners;
    // Declare the extension as used (core glTF has no 8-bit normals). Not as required: Godot 4.8
    // refuses any file that requires an extension it has no plugin for, yet reads normalised
    // 8-bit normals and tangents correctly; three.js (model-viewer) reads them either way.
    let (_, bin) = parse_glb(&glb)?;
    for field in ["extensionsUsed"] {
        let mut set: BTreeSet<String> = doc[field]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        set.insert("KHR_mesh_quantization".to_string());
        doc[field] = json!(set.into_iter().collect::<Vec<_>>());
    }
    let out = write_glb(&doc, &bin);
    stats.bytes_after = out.len();
    Ok((out, stats))
}

/// Expand a glb's primitives into triangle corner positions (through the indices), in order.
/// Used by tests to show that welding keeps every triangle.
pub fn expanded_corner_bytes(bytes: &[u8]) -> Result<Vec<Vec<Vec<u8>>>, String> {
    let (doc, bin) = parse_glb(bytes)?;
    let accessors: Vec<Value> = doc["accessors"].as_array().cloned().unwrap_or_default();
    let views: Vec<Value> = doc["bufferViews"].as_array().cloned().unwrap_or_default();
    let mut out = Vec::new();
    for mesh in doc["meshes"].as_array().cloned().unwrap_or_default() {
        for prim in mesh["primitives"].as_array().cloned().unwrap_or_default() {
            let c = decode_primitive(&prim, &accessors, &views, &bin)?;
            let mut corners = Vec::with_capacity(c.indices.len());
            for &i in &c.indices {
                let mut key = Vec::new();
                for a in &c.attrs {
                    key.extend_from_slice(&a.data[i as usize * a.elem..(i as usize + 1) * a.elem]);
                }
                corners.push(key);
            }
            out.push(corners);
        }
    }
    Ok(out)
}

/// Total number of stored corners (vertices) over all primitives of a glb.
pub fn vertex_count(bytes: &[u8]) -> Result<usize, String> {
    let (doc, _) = parse_glb(bytes)?;
    let mut n = 0usize;
    for mesh in doc["meshes"].as_array().cloned().unwrap_or_default() {
        for prim in mesh["primitives"].as_array().cloned().unwrap_or_default() {
            if let Some(p) = prim["attributes"]["POSITION"].as_u64() {
                n += doc["accessors"][p as usize]["count"].as_u64().unwrap_or(0) as usize;
            }
        }
    }
    Ok(n)
}
