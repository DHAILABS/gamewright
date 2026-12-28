//! Slice 25: importing an existing model (glb or OBJ) as a part.
//!
//! `parse_model` reads a binary glTF (`.glb`) or Wavefront OBJ from bytes (never from the
//! network, never from any other file), `analyze_model` measures what the import json reports
//! (triangles, bounds, holes, scale), and `build_mesh_part` turns the triangles into a normal
//! baked [`Part`] (anchors, sockets, materials, `split`, `reduce`, `merge` all work on it).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use serde::Serialize;
use serde_json::Value;

use crate::material::MaterialSpec;
use crate::math::{srgb_u8_to_linear, Aabb, Color, RigidTransform, Vec3};
use crate::outline::OutlineOverride;
use crate::scene::{ChipRole, Part, PartGameMeta, PartKind, Primitive, Triangle};
use crate::smooth::compute_smooth_normals;
use crate::toon::DetailTag;
use crate::uv::box_project_tri;

/// Longest side (metres) above which an un-sized model is very likely in the wrong unit.
pub const MESH_SCALE_TOO_BIG_M: f64 = 50.0;
/// Longest side (metres) below which an un-sized model is very likely in the wrong unit.
pub const MESH_SCALE_TOO_SMALL_M: f64 = 0.02;
/// Triangle count above which an imported model is heavy when the asset has no budget.
pub const MESH_HEAVY_DEFAULT_TRIANGLES: usize = 10_000;
/// Largest model accepted (triangles), to keep a build inside its memory limit.
pub const MESH_MAX_TRIANGLES: usize = 2_000_000;

/// One material read from the model file.
#[derive(Debug, Clone)]
pub struct ImportedMaterial {
    pub name: String,
    /// Linear RGBA base colour factor.
    pub color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    /// Decoded base colour texture (RGBA8, sRGB), sampled per vertex when present.
    pub texture: Option<ImportedTexture>,
}

#[derive(Debug, Clone)]
pub struct ImportedTexture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// Average colour of the texture (sRGB bytes).
    pub average: [u8; 3],
}

impl ImportedTexture {
    fn sample_linear(&self, u: f32, v: f32) -> [f32; 3] {
        let w = self.width.max(1) as f32;
        let h = self.height.max(1) as f32;
        let uu = u - u.floor();
        let vv = v - v.floor();
        let x = ((uu * w).floor() as i64).clamp(0, self.width as i64 - 1) as usize;
        let y = ((vv * h).floor() as i64).clamp(0, self.height as i64 - 1) as usize;
        let i = (y * self.width as usize + x) * 4;
        [
            srgb_u8_to_linear(self.rgba[i]),
            srgb_u8_to_linear(self.rgba[i + 1]),
            srgb_u8_to_linear(self.rgba[i + 2]),
        ]
    }
}

/// One triangle read from the model file, already in model space (node transforms applied).
#[derive(Debug, Clone, Copy)]
pub struct ImportedTri {
    pub v: [Vec3; 3],
    pub n: Option<[Vec3; 3]>,
    pub uv: Option<[[f32; 2]; 3]>,
    /// Optional per-vertex linear RGB colour (`COLOR_0` or OBJ `v x y z r g b`).
    pub vc: Option<[[f32; 3]; 3]>,
    pub material: usize,
    /// Index into `ImportedModel::nodes` of the node (glb) or object/group (OBJ) it came from.
    pub node: usize,
}

#[derive(Debug, Clone)]
pub struct ImportedNode {
    pub name: String,
    /// Index of the parent node, if any.
    pub parent: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct ImportedModel {
    pub format: &'static str,
    pub tris: Vec<ImportedTri>,
    pub materials: Vec<ImportedMaterial>,
    pub nodes: Vec<ImportedNode>,
    /// Things in the file the import does not carry over (skins, animations, lines, ...).
    pub ignored: Vec<String>,
}

impl ImportedModel {
    /// Names of nodes (glb) or objects/groups (OBJ) that carry triangles, in file order.
    pub fn node_names(&self) -> Vec<String> {
        let mut seen: Vec<bool> = vec![false; self.nodes.len()];
        for t in &self.tris {
            let mut cur = Some(t.node);
            while let Some(i) = cur {
                if i >= seen.len() || seen[i] {
                    break;
                }
                seen[i] = true;
                cur = self.nodes[i].parent;
            }
        }
        let mut out = Vec::new();
        for (i, n) in self.nodes.iter().enumerate() {
            if seen[i] && !n.name.is_empty() && !out.contains(&n.name) {
                out.push(n.name.clone());
            }
        }
        out
    }

    /// Keep only triangles under the node (or OBJ object/group) named `name`.
    pub fn select_node(&self, name: &str) -> Result<Self, String> {
        let roots: Vec<usize> = self
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.name == name)
            .map(|(i, _)| i)
            .collect();
        if roots.is_empty() {
            let names = self.node_names();
            return Err(format!(
                "node: the model has no node named {name:?}; its nodes are [{}]",
                names
                    .iter()
                    .map(|n| format!("{n:?}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        let under = |mut i: usize| -> bool {
            loop {
                if roots.contains(&i) {
                    return true;
                }
                match self.nodes.get(i).and_then(|n| n.parent) {
                    Some(p) => i = p,
                    None => return false,
                }
            }
        };
        let tris: Vec<ImportedTri> = self.tris.iter().copied().filter(|t| under(t.node)).collect();
        if tris.is_empty() {
            return Err(format!("node: node {name:?} holds no triangles"));
        }
        Ok(Self {
            format: self.format,
            tris,
            materials: self.materials.clone(),
            nodes: self.nodes.clone(),
            ignored: self.ignored.clone(),
        })
    }

    pub fn bounds(&self) -> Option<Aabb> {
        let pts: Vec<Vec3> = self.tris.iter().flat_map(|t| t.v).collect();
        if pts.is_empty() {
            None
        } else {
            Some(Aabb::from_points(&pts))
        }
    }

    /// Distinct material indices actually used by triangles, in first-use order.
    pub fn used_materials(&self) -> Vec<usize> {
        let mut out: Vec<usize> = Vec::new();
        for t in &self.tris {
            if !out.contains(&t.material) {
                out.push(t.material);
            }
        }
        out
    }
}

/// Detect the format from the bytes: glb starts with `glTF`, anything else is read as OBJ text.
pub fn detect_format(bytes: &[u8]) -> &'static str {
    if bytes.len() >= 4 && &bytes[0..4] == b"glTF" {
        "glb"
    } else {
        "obj"
    }
}

pub fn parse_model(bytes: &[u8]) -> Result<ImportedModel, String> {
    let model = match detect_format(bytes) {
        "glb" => parse_glb(bytes)?,
        _ => parse_obj(bytes)?,
    };
    if model.tris.is_empty() {
        return Err(format!(
            "model: the {} file holds no triangles (points, lines and empty meshes are not imported)",
            model.format
        ));
    }
    if model.tris.len() > MESH_MAX_TRIANGLES {
        return Err(format!(
            "model: {} triangles is more than the {MESH_MAX_TRIANGLES} an import accepts; reduce it in the tool that made it",
            model.tris.len()
        ));
    }
    Ok(model)
}

// ---------------------------------------------------------------------------
// glb
// ---------------------------------------------------------------------------

type Mat4 = [[f64; 4]; 4];

const MAT4_IDENTITY: Mat4 = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

fn mat4_mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut r = [[0.0; 4]; 4];
    for (i, row) in r.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            *cell = (0..4).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    r
}

fn mat4_point(m: &Mat4, p: [f64; 3]) -> Vec3 {
    Vec3::new(
        m[0][0] * p[0] + m[0][1] * p[1] + m[0][2] * p[2] + m[0][3],
        m[1][0] * p[0] + m[1][1] * p[1] + m[1][2] * p[2] + m[1][3],
        m[2][0] * p[0] + m[2][1] * p[1] + m[2][2] * p[2] + m[2][3],
    )
}

/// Inverse-transpose of the upper 3x3 (for normals); `None` when singular.
fn normal_matrix(m: &Mat4) -> Option<[[f64; 3]; 3]> {
    let a = [
        [m[0][0], m[0][1], m[0][2]],
        [m[1][0], m[1][1], m[1][2]],
        [m[2][0], m[2][1], m[2][2]],
    ];
    let det = det3(&a);
    if det.abs() < 1e-18 {
        return None;
    }
    // cofactor matrix / det == inverse transpose
    let c = |r0: usize, c0: usize, r1: usize, c1: usize| a[r0][c0] * a[r1][c1] - a[r0][c1] * a[r1][c0];
    Some([
        [c(1, 1, 2, 2) / det, -c(1, 0, 2, 2) / det, c(1, 0, 2, 1) / det],
        [-c(0, 1, 2, 2) / det, c(0, 0, 2, 2) / det, -c(0, 0, 2, 1) / det],
        [c(0, 1, 1, 2) / det, -c(0, 0, 1, 2) / det, c(0, 0, 1, 1) / det],
    ])
}

fn det3(a: &[[f64; 3]; 3]) -> f64 {
    a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1]) - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
        + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0])
}

fn node_local_matrix(node: &Value) -> Mat4 {
    if let Some(arr) = node.get("matrix").and_then(|m| m.as_array()) {
        if arr.len() == 16 {
            let f: Vec<f64> = arr.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect();
            // glTF matrices are column-major.
            let mut m = [[0.0; 4]; 4];
            for col in 0..4 {
                for row in 0..4 {
                    m[row][col] = f[col * 4 + row];
                }
            }
            return m;
        }
    }
    let get3 = |key: &str, def: [f64; 3]| -> [f64; 3] {
        node.get(key)
            .and_then(|v| v.as_array())
            .filter(|a| a.len() == 3)
            .map(|a| {
                [
                    a[0].as_f64().unwrap_or(def[0]),
                    a[1].as_f64().unwrap_or(def[1]),
                    a[2].as_f64().unwrap_or(def[2]),
                ]
            })
            .unwrap_or(def)
    };
    let t = get3("translation", [0.0, 0.0, 0.0]);
    let s = get3("scale", [1.0, 1.0, 1.0]);
    let q = node
        .get("rotation")
        .and_then(|v| v.as_array())
        .filter(|a| a.len() == 4)
        .map(|a| {
            [
                a[0].as_f64().unwrap_or(0.0),
                a[1].as_f64().unwrap_or(0.0),
                a[2].as_f64().unwrap_or(0.0),
                a[3].as_f64().unwrap_or(1.0),
            ]
        })
        .unwrap_or([0.0, 0.0, 0.0, 1.0]);
    let qlen = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    let (x, y, z, w) = if qlen > 1e-12 {
        (q[0] / qlen, q[1] / qlen, q[2] / qlen, q[3] / qlen)
    } else {
        (0.0, 0.0, 0.0, 1.0)
    };
    let r = [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - z * w), 2.0 * (x * z + y * w)],
        [2.0 * (x * y + z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - x * w)],
        [2.0 * (x * z - y * w), 2.0 * (y * z + x * w), 1.0 - 2.0 * (x * x + y * y)],
    ];
    [
        [r[0][0] * s[0], r[0][1] * s[1], r[0][2] * s[2], t[0]],
        [r[1][0] * s[0], r[1][1] * s[1], r[1][2] * s[2], t[1]],
        [r[2][0] * s[0], r[2][1] * s[1], r[2][2] * s[2], t[2]],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

struct Glb<'a> {
    json: Value,
    bin: &'a [u8],
}

fn read_u32(b: &[u8], off: usize) -> Option<u32> {
    b.get(off..off + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn split_glb(bytes: &[u8]) -> Result<Glb<'_>, String> {
    if bytes.len() < 20 {
        return Err("glb: file is too short to be a glb".to_string());
    }
    let version = read_u32(bytes, 4).unwrap_or(0);
    if version != 2 {
        return Err(format!("glb: version {version} is not supported (only glTF 2.0)"));
    }
    let total = (read_u32(bytes, 8).unwrap_or(0) as usize).min(bytes.len());
    let mut off = 12;
    let mut json: Option<Value> = None;
    let mut bin: &[u8] = &[];
    while off + 8 <= total {
        let len = read_u32(bytes, off).unwrap_or(0) as usize;
        let kind = read_u32(bytes, off + 4).unwrap_or(0);
        let start = off + 8;
        let end = start.checked_add(len).filter(|&e| e <= total).ok_or_else(|| {
            "glb: a chunk runs past the end of the file (truncated download?)".to_string()
        })?;
        match kind {
            0x4E4F_534A => {
                let text = std::str::from_utf8(&bytes[start..end])
                    .map_err(|_| "glb: JSON chunk is not UTF-8".to_string())?;
                json = Some(
                    serde_json::from_str(text.trim_end_matches(['\0', ' ']))
                        .map_err(|e| format!("glb: JSON chunk does not parse: {e}"))?,
                );
            }
            0x004E_4942 => {
                if bin.is_empty() {
                    bin = &bytes[start..end];
                }
            }
            _ => {}
        }
        off = end + ((4 - (len % 4)) % 4);
    }
    let json = json.ok_or_else(|| "glb: no JSON chunk".to_string())?;
    Ok(Glb { json, bin })
}

fn arr<'v>(v: &'v Value, key: &str) -> &'v [Value] {
    v.get(key).and_then(|x| x.as_array()).map(|a| a.as_slice()).unwrap_or(&[])
}

fn uidx(v: &Value, key: &str) -> Option<usize> {
    v.get(key).and_then(|x| x.as_u64()).map(|x| x as usize)
}

fn buffer_view_bytes<'a>(g: &Glb<'a>, view_idx: usize) -> Result<(&'a [u8], Option<usize>), String> {
    let view = arr(&g.json, "bufferViews")
        .get(view_idx)
        .ok_or_else(|| format!("glb: bufferView {view_idx} does not exist"))?;
    let buffer = uidx(view, "buffer").unwrap_or(0);
    if buffer != 0 {
        return Err(
            "glb: data in a second buffer or an external .bin file is not imported; export one self-contained .glb"
                .to_string(),
        );
    }
    if let Some(b0) = arr(&g.json, "buffers").first() {
        if b0.get("uri").is_some() {
            return Err(
                "glb: the buffer points at an outside file; export one self-contained .glb".to_string(),
            );
        }
    }
    let off = uidx(view, "byteOffset").unwrap_or(0);
    let len = uidx(view, "byteLength").unwrap_or(0);
    let end = off
        .checked_add(len)
        .filter(|&e| e <= g.bin.len())
        .ok_or_else(|| format!("glb: bufferView {view_idx} runs past the binary chunk"))?;
    Ok((&g.bin[off..end], uidx(view, "byteStride")))
}

fn comp_count(ty: &str) -> usize {
    match ty {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        "MAT2" => 4,
        "MAT3" => 9,
        "MAT4" => 16,
        _ => 0,
    }
}

fn comp_size(ct: u64) -> usize {
    match ct {
        5120 | 5121 => 1,
        5122 | 5123 => 2,
        5125 | 5126 => 4,
        _ => 0,
    }
}

fn read_comp(b: &[u8], ct: u64, normalized: bool) -> f64 {
    match ct {
        5120 => {
            let v = b[0] as i8 as f64;
            if normalized { (v / 127.0).max(-1.0) } else { v }
        }
        5121 => {
            let v = b[0] as f64;
            if normalized { v / 255.0 } else { v }
        }
        5122 => {
            let v = i16::from_le_bytes([b[0], b[1]]) as f64;
            if normalized { (v / 32767.0).max(-1.0) } else { v }
        }
        5123 => {
            let v = u16::from_le_bytes([b[0], b[1]]) as f64;
            if normalized { v / 65535.0 } else { v }
        }
        5125 => u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64,
        5126 => f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64,
        _ => 0.0,
    }
}

/// Read an accessor as `count` rows of `n` f64 components.
fn read_accessor(g: &Glb<'_>, idx: usize) -> Result<(Vec<f64>, usize), String> {
    let acc = arr(&g.json, "accessors")
        .get(idx)
        .ok_or_else(|| format!("glb: accessor {idx} does not exist"))?;
    if acc.get("sparse").is_some() {
        return Err("glb: sparse accessors are not imported; export without sparse data".to_string());
    }
    let count = uidx(acc, "count").unwrap_or(0);
    let ty = acc.get("type").and_then(|t| t.as_str()).unwrap_or("");
    let n = comp_count(ty);
    let ct = acc.get("componentType").and_then(|c| c.as_u64()).unwrap_or(5126);
    let cs = comp_size(ct);
    if n == 0 || cs == 0 {
        return Err(format!("glb: accessor {idx} has an unknown type {ty:?} / {ct}"));
    }
    let normalized = acc.get("normalized").and_then(|x| x.as_bool()).unwrap_or(false);
    let mut out = vec![0.0; count * n];
    let Some(view_idx) = uidx(acc, "bufferView") else {
        return Ok((out, n));
    };
    let (data, stride) = buffer_view_bytes(g, view_idx)?;
    let base = uidx(acc, "byteOffset").unwrap_or(0);
    let elem = n * cs;
    let stride = stride.filter(|&s| s >= elem).unwrap_or(elem);
    for i in 0..count {
        let start = base + i * stride;
        if start + elem > data.len() {
            return Err(format!("glb: accessor {idx} runs past its bufferView"));
        }
        for c in 0..n {
            out[i * n + c] = read_comp(&data[start + c * cs..], ct, normalized);
        }
    }
    Ok((out, n))
}

fn decode_texture(g: &Glb<'_>, tex_idx: usize) -> Option<ImportedTexture> {
    let tex = arr(&g.json, "textures").get(tex_idx)?;
    let src = uidx(tex, "source")?;
    let img = arr(&g.json, "images").get(src)?;
    let view = uidx(img, "bufferView")?;
    let (data, _) = buffer_view_bytes(g, view).ok()?;
    let dec = crate::image::decode_image_bytes(data).ok()?;
    let mut sum = [0u64; 3];
    let px = (dec.width as usize) * (dec.height as usize);
    for i in 0..px {
        for (c, s) in sum.iter_mut().enumerate() {
            *s += dec.rgba[i * 4 + c] as u64;
        }
    }
    let px_u = px.max(1) as u64;
    Some(ImportedTexture {
        width: dec.width,
        height: dec.height,
        average: [
            (sum[0] / px_u) as u8,
            (sum[1] / px_u) as u8,
            (sum[2] / px_u) as u8,
        ],
        rgba: dec.rgba,
    })
}

fn parse_glb(bytes: &[u8]) -> Result<ImportedModel, String> {
    let g = split_glb(bytes)?;
    let mut ignored: Vec<String> = Vec::new();
    for ext in arr(&g.json, "extensionsRequired") {
        let name = ext.as_str().unwrap_or("");
        match name {
            "KHR_draco_mesh_compression" | "EXT_meshopt_compression" => {
                return Err(format!(
                    "glb: the file is compressed with {name}; export it again without mesh compression"
                ));
            }
            "KHR_mesh_quantization" | "KHR_texture_transform" | "KHR_materials_emissive_strength" => {}
            other => ignored.push(format!("required extension {other}")),
        }
    }
    if !arr(&g.json, "skins").is_empty() {
        ignored.push("skins (the model is imported in its rest pose)".to_string());
    }
    if !arr(&g.json, "animations").is_empty() {
        ignored.push("animations".to_string());
    }

    // Materials.
    let mut materials: Vec<ImportedMaterial> = Vec::new();
    for (mi, m) in arr(&g.json, "materials").iter().enumerate() {
        let name = m
            .get("name")
            .and_then(|n| n.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("material_{mi}"));
        let pbr = m.get("pbrMetallicRoughness");
        let mut color = [1.0_f32, 1.0, 1.0, 1.0];
        if let Some(f) = pbr.and_then(|p| p.get("baseColorFactor")).and_then(|f| f.as_array()) {
            for (c, val) in color.iter_mut().zip(f.iter()) {
                *c = val.as_f64().unwrap_or(1.0).clamp(0.0, 1.0) as f32;
            }
        }
        let metallic = pbr
            .and_then(|p| p.get("metallicFactor"))
            .and_then(|f| f.as_f64())
            .unwrap_or(1.0) as f32;
        let roughness = pbr
            .and_then(|p| p.get("roughnessFactor"))
            .and_then(|f| f.as_f64())
            .unwrap_or(1.0) as f32;
        let texture = pbr
            .and_then(|p| p.get("baseColorTexture"))
            .and_then(|t| uidx(t, "index"))
            .and_then(|ti| decode_texture(&g, ti));
        materials.push(ImportedMaterial {
            name,
            color,
            metallic,
            roughness,
            texture,
        });
    }
    let default_mat = materials.len();
    let mut need_default = false;

    // Node hierarchy.
    let nodes_json = arr(&g.json, "nodes");
    let mut nodes: Vec<ImportedNode> = nodes_json
        .iter()
        .enumerate()
        .map(|(i, n)| ImportedNode {
            name: n
                .get("name")
                .and_then(|s| s.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("node_{i}")),
            parent: None,
        })
        .collect();
    for (i, n) in nodes_json.iter().enumerate() {
        for c in arr(n, "children") {
            if let Some(ci) = c.as_u64().map(|x| x as usize) {
                if ci < nodes.len() && ci != i {
                    nodes[ci].parent = Some(i);
                }
            }
        }
    }
    let roots: Vec<usize> = {
        let scene_idx = uidx(&g.json, "scene").unwrap_or(0);
        let scene_nodes: Vec<usize> = arr(&g.json, "scenes")
            .get(scene_idx)
            .map(|s| arr(s, "nodes").iter().filter_map(|x| x.as_u64().map(|v| v as usize)).collect())
            .unwrap_or_default();
        if scene_nodes.is_empty() {
            (0..nodes.len()).filter(|&i| nodes[i].parent.is_none()).collect()
        } else {
            scene_nodes
        }
    };

    let meshes_json = arr(&g.json, "meshes");
    let mut tris: Vec<ImportedTri> = Vec::new();
    let mut warned_modes = false;
    // Depth-first traversal with an explicit stack (guards against cycles).
    let mut stack: Vec<(usize, Mat4, usize)> = roots.iter().rev().map(|&r| (r, MAT4_IDENTITY, 0)).collect();
    let mut visits = 0usize;
    while let Some((ni, parent_m, depth)) = stack.pop() {
        visits += 1;
        if ni >= nodes_json.len() || depth > 64 || visits > 100_000 {
            continue;
        }
        let node = &nodes_json[ni];
        let world = mat4_mul(&parent_m, &node_local_matrix(node));
        if let Some(mesh_idx) = uidx(node, "mesh") {
            let mesh = meshes_json
                .get(mesh_idx)
                .ok_or_else(|| format!("glb: node {ni} uses missing mesh {mesh_idx}"))?;
            let nmat = normal_matrix(&world);
            let flip = det3(&[
                [world[0][0], world[0][1], world[0][2]],
                [world[1][0], world[1][1], world[1][2]],
                [world[2][0], world[2][1], world[2][2]],
            ]) < 0.0;
            for prim in arr(mesh, "primitives") {
                if prim.get("extensions").and_then(|e| e.get("KHR_draco_mesh_compression")).is_some() {
                    return Err("glb: a mesh is Draco-compressed; export it again without mesh compression".to_string());
                }
                let mode = prim.get("mode").and_then(|m| m.as_u64()).unwrap_or(4);
                if !matches!(mode, 4..=6) {
                    if !warned_modes {
                        ignored.push("points and lines".to_string());
                        warned_modes = true;
                    }
                    continue;
                }
                let attrs = prim.get("attributes").cloned().unwrap_or(Value::Null);
                let Some(pos_idx) = uidx(&attrs, "POSITION") else {
                    continue;
                };
                let (pos, pn) = read_accessor(&g, pos_idx)?;
                if pn != 3 {
                    return Err("glb: POSITION must be VEC3".to_string());
                }
                let vcount = pos.len() / 3;
                let normals = match uidx(&attrs, "NORMAL") {
                    Some(i) => Some(read_accessor(&g, i)?),
                    None => None,
                }
                .filter(|(d, n)| *n == 3 && d.len() / 3 == vcount);
                let uvs = match uidx(&attrs, "TEXCOORD_0") {
                    Some(i) => Some(read_accessor(&g, i)?),
                    None => None,
                }
                .filter(|(d, n)| *n == 2 && d.len() / 2 == vcount);
                let cols = match uidx(&attrs, "COLOR_0") {
                    Some(i) => Some(read_accessor(&g, i)?),
                    None => None,
                }
                .filter(|(d, n)| (*n == 3 || *n == 4) && d.len() / n == vcount);
                let indices: Vec<usize> = match uidx(prim, "indices") {
                    Some(i) => read_accessor(&g, i)?.0.into_iter().map(|x| x as usize).collect(),
                    None => (0..vcount).collect(),
                };
                let mut faces: Vec<[usize; 3]> = Vec::new();
                match mode {
                    4 => {
                        for c in indices.chunks_exact(3) {
                            faces.push([c[0], c[1], c[2]]);
                        }
                    }
                    5 => {
                        for i in 2..indices.len() {
                            if i % 2 == 0 {
                                faces.push([indices[i - 2], indices[i - 1], indices[i]]);
                            } else {
                                faces.push([indices[i - 1], indices[i - 2], indices[i]]);
                            }
                        }
                    }
                    _ => {
                        for i in 2..indices.len() {
                            faces.push([indices[0], indices[i - 1], indices[i]]);
                        }
                    }
                }
                let mat = match uidx(prim, "material") {
                    Some(m) if m < materials.len() => m,
                    _ => {
                        need_default = true;
                        default_mat
                    }
                };
                for f in faces {
                    if f.iter().any(|&i| i >= vcount) {
                        return Err("glb: an index points past the vertex list".to_string());
                    }
                    let p = |i: usize| mat4_point(&world, [pos[i * 3], pos[i * 3 + 1], pos[i * 3 + 2]]);
                    let mut v = [p(f[0]), p(f[1]), p(f[2])];
                    let mut n = normals.as_ref().and_then(|(d, _)| {
                        let nm = nmat?;
                        let tn = |i: usize| {
                            let x = d[i * 3];
                            let y = d[i * 3 + 1];
                            let z = d[i * 3 + 2];
                            Vec3::new(
                                nm[0][0] * x + nm[0][1] * y + nm[0][2] * z,
                                nm[1][0] * x + nm[1][1] * y + nm[1][2] * z,
                                nm[2][0] * x + nm[2][1] * y + nm[2][2] * z,
                            )
                            .normalize()
                        };
                        Some([tn(f[0]), tn(f[1]), tn(f[2])])
                    });
                    let mut uv = uvs.as_ref().map(|(d, _)| {
                        let t = |i: usize| [d[i * 2] as f32, d[i * 2 + 1] as f32];
                        [t(f[0]), t(f[1]), t(f[2])]
                    });
                    let mut vc = cols.as_ref().map(|(d, n)| {
                        let t = |i: usize| [d[i * n] as f32, d[i * n + 1] as f32, d[i * n + 2] as f32];
                        [t(f[0]), t(f[1]), t(f[2])]
                    });
                    if flip {
                        v.swap(1, 2);
                        if let Some(ref mut nn) = n {
                            nn.swap(1, 2);
                        }
                        if let Some(ref mut u) = uv {
                            u.swap(1, 2);
                        }
                        if let Some(ref mut c) = vc {
                            c.swap(1, 2);
                        }
                    }
                    tris.push(ImportedTri {
                        v,
                        n,
                        uv,
                        vc,
                        material: mat,
                        node: ni,
                    });
                }
            }
        }
        for c in arr(node, "children").iter().rev() {
            if let Some(ci) = c.as_u64().map(|x| x as usize) {
                stack.push((ci, world, depth + 1));
            }
        }
    }
    if need_default {
        materials.push(ImportedMaterial {
            name: "default".to_string(),
            color: [0.6, 0.6, 0.6, 1.0],
            metallic: 0.0,
            roughness: 0.8,
            texture: None,
        });
    }
    // Rename duplicate node names deterministically is unnecessary: selection takes all matches.
    let _ = &mut nodes;
    Ok(ImportedModel {
        format: "glb",
        tris,
        materials,
        nodes,
        ignored,
    })
}

// ---------------------------------------------------------------------------
// OBJ
// ---------------------------------------------------------------------------

fn parse_obj(bytes: &[u8]) -> Result<ImportedModel, String> {
    let text = String::from_utf8_lossy(bytes);
    let mut positions: Vec<Vec3> = Vec::new();
    let mut pos_colors: Vec<Option<[f32; 3]>> = Vec::new();
    let mut normals: Vec<Vec3> = Vec::new();
    let mut uvs: Vec<[f32; 2]> = Vec::new();
    let mut materials: Vec<ImportedMaterial> = Vec::new();
    let mut mat_lookup: HashMap<String, usize> = HashMap::new();
    let mut nodes: Vec<ImportedNode> = vec![ImportedNode {
        name: "default".to_string(),
        parent: None,
    }];
    let mut node_lookup: HashMap<String, usize> = HashMap::new();
    let mut cur_node = 0usize;
    let mut cur_mat: Option<usize> = None;
    let mut tris: Vec<ImportedTri> = Vec::new();
    let mut ignored: Vec<String> = Vec::new();
    let mut saw_any = false;

    let resolve = |raw: &str, len: usize| -> Option<usize> {
        let i: i64 = raw.parse().ok()?;
        if i > 0 && (i as usize) <= len {
            Some(i as usize - 1)
        } else if i < 0 && ((-i) as usize) <= len {
            Some((len as i64 + i) as usize)
        } else {
            None
        }
    };

    for (line_no, raw_line) in text.lines().enumerate() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut it = line.split_whitespace();
        let tag = it.next().unwrap_or("");
        let rest: Vec<&str> = it.collect();
        let nums = |r: &[&str]| -> Vec<f64> { r.iter().filter_map(|s| s.parse::<f64>().ok()).collect() };
        match tag {
            "v" => {
                let f = nums(&rest);
                if f.len() < 3 {
                    return Err(format!("obj: line {}: a vertex needs x y z", line_no + 1));
                }
                positions.push(Vec3::new(f[0], f[1], f[2]));
                pos_colors.push(if f.len() >= 6 {
                    Some([f[3] as f32, f[4] as f32, f[5] as f32])
                } else {
                    None
                });
                saw_any = true;
            }
            "vn" => {
                let f = nums(&rest);
                if f.len() >= 3 {
                    normals.push(Vec3::new(f[0], f[1], f[2]).normalize());
                }
            }
            "vt" => {
                let f = nums(&rest);
                if f.len() >= 2 {
                    uvs.push([f[0] as f32, f[1] as f32]);
                } else if f.len() == 1 {
                    uvs.push([f[0] as f32, 0.0]);
                }
            }
            "o" | "g" => {
                let name = rest.join(" ");
                let name = if name.is_empty() { "default".to_string() } else { name };
                cur_node = *node_lookup.entry(name.clone()).or_insert_with(|| {
                    nodes.push(ImportedNode { name, parent: None });
                    nodes.len() - 1
                });
            }
            "usemtl" => {
                let name = rest.join(" ");
                let name = if name.is_empty() { "default".to_string() } else { name };
                let idx = *mat_lookup.entry(name.clone()).or_insert_with(|| {
                    materials.push(ImportedMaterial {
                        name,
                        color: [0.6, 0.6, 0.6, 1.0],
                        metallic: 0.0,
                        roughness: 0.8,
                        texture: None,
                    });
                    materials.len() - 1
                });
                cur_mat = Some(idx);
            }
            "f" => {
                let mut corners: Vec<(usize, Option<usize>, Option<usize>)> = Vec::new();
                for tok in &rest {
                    let mut parts = tok.split('/');
                    let vi = parts
                        .next()
                        .and_then(|s| resolve(s, positions.len()))
                        .ok_or_else(|| format!("obj: line {}: face index {tok:?} is out of range", line_no + 1))?;
                    let ti = parts.next().filter(|s| !s.is_empty()).and_then(|s| resolve(s, uvs.len()));
                    let nidx = parts.next().filter(|s| !s.is_empty()).and_then(|s| resolve(s, normals.len()));
                    corners.push((vi, ti, nidx));
                }
                if corners.len() < 3 {
                    continue;
                }
                let mat = match cur_mat {
                    Some(m) => m,
                    None => *mat_lookup.entry("default".to_string()).or_insert_with(|| {
                        materials.push(ImportedMaterial {
                            name: "default".to_string(),
                            color: [0.6, 0.6, 0.6, 1.0],
                            metallic: 0.0,
                            roughness: 0.8,
                            texture: None,
                        });
                        materials.len() - 1
                    }),
                };
                for k in 2..corners.len() {
                    let c = [corners[0], corners[k - 1], corners[k]];
                    let v = [positions[c[0].0], positions[c[1].0], positions[c[2].0]];
                    let n = if c.iter().all(|x| x.2.is_some()) {
                        Some([normals[c[0].2.unwrap()], normals[c[1].2.unwrap()], normals[c[2].2.unwrap()]])
                    } else {
                        None
                    };
                    let uv = if c.iter().all(|x| x.1.is_some()) {
                        Some([uvs[c[0].1.unwrap()], uvs[c[1].1.unwrap()], uvs[c[2].1.unwrap()]])
                    } else {
                        None
                    };
                    let vc = match (pos_colors[c[0].0], pos_colors[c[1].0], pos_colors[c[2].0]) {
                        (Some(a), Some(b), Some(d)) => {
                            let lin = |x: [f32; 3]| {
                                [
                                    srgb_f32_to_linear(x[0]),
                                    srgb_f32_to_linear(x[1]),
                                    srgb_f32_to_linear(x[2]),
                                ]
                            };
                            Some([lin(a), lin(b), lin(d)])
                        }
                        _ => None,
                    };
                    tris.push(ImportedTri {
                        v,
                        n,
                        uv,
                        vc,
                        material: mat,
                        node: cur_node,
                    });
                }
            }
            "mtllib" => ignored.push(
                "mtllib (material files are not read; materials keep their names with a neutral grey, replace them with materials={...})"
                    .to_string(),
            ),
            "l" | "p" => {
                if !ignored.iter().any(|s| s == "points and lines") {
                    ignored.push("points and lines".to_string());
                }
            }
            "s" | "vp" | "cstype" | "deg" | "curv" | "surf" => {}
            _ => {}
        }
    }
    if !saw_any {
        return Err(
            "model: not a glb (no 'glTF' header) and no OBJ vertices found; import a .glb or .obj file"
                .to_string(),
        );
    }
    ignored.dedup();
    Ok(ImportedModel {
        format: "obj",
        tris,
        materials,
        nodes,
        ignored,
    })
}

fn srgb_f32_to_linear(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb_byte(c: f32) -> u8 {
    crate::math::linear_to_srgb_u8(c.clamp(0.0, 1.0))
}

// ---------------------------------------------------------------------------
// Analysis
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct ModelProblem {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModelMaterialReport {
    pub name: String,
    pub color: String,
    pub metallic: f64,
    pub roughness: f64,
    pub textured: bool,
    pub triangles: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModelAnalysis {
    pub format: String,
    pub triangles: usize,
    pub size_m: [f64; 3],
    pub bounds_m: [[f64; 3]; 2],
    pub longest_side_m: f64,
    /// Edges used by one triangle only (holes), after welding coincident vertices.
    pub open_edges: usize,
    /// Edges used by more than two triangles.
    pub nonmanifold_edges: usize,
    pub degenerate_triangles: usize,
    pub has_normals: bool,
    pub has_uvs: bool,
    pub nodes: Vec<String>,
    pub materials: Vec<ModelMaterialReport>,
    pub ignored: Vec<String>,
    pub problems: Vec<ModelProblem>,
}

/// Serialize a report value to JSON text (for the Python bindings, which do not link serde).
pub fn to_json<T: Serialize>(value: &T) -> Result<String, String> {
    serde_json::to_string(value).map_err(|e| format!("json: {e}"))
}

fn round4(x: f64) -> f64 {
    let r = (x * 10_000.0).round() / 10_000.0;
    if r == 0.0 {
        0.0
    } else {
        r
    }
}

/// Count open (boundary) and non-manifold edges after welding vertices that share a position.
pub fn count_open_edges(tris: &[[Vec3; 3]]) -> (usize, usize, usize) {
    if tris.is_empty() {
        return (0, 0, 0);
    }
    let pts: Vec<Vec3> = tris.iter().flat_map(|t| *t).collect();
    let b = Aabb::from_points(&pts);
    let (sx, sy, sz) = b.size();
    let diag = (sx * sx + sy * sy + sz * sz).sqrt().max(1e-9);
    let q = diag * 1e-6;
    let mut ids: HashMap<(i64, i64, i64), usize> = HashMap::new();
    let mut key = |p: Vec3| -> usize {
        let k = (
            (p.x / q).round() as i64,
            (p.y / q).round() as i64,
            (p.z / q).round() as i64,
        );
        let next = ids.len();
        *ids.entry(k).or_insert(next)
    };
    let mut edges: HashMap<(usize, usize), u32> = HashMap::new();
    let mut degenerate = 0usize;
    for t in tris {
        let a = key(t[0]);
        let bb = key(t[1]);
        let c = key(t[2]);
        if a == bb || bb == c || a == c {
            degenerate += 1;
            continue;
        }
        for (x, y) in [(a, bb), (bb, c), (c, a)] {
            let e = if x < y { (x, y) } else { (y, x) };
            *edges.entry(e).or_insert(0) += 1;
        }
    }
    let open = edges.values().filter(|&&c| c == 1).count();
    let nonman = edges.values().filter(|&&c| c > 2).count();
    (open, nonman, degenerate)
}

pub fn analyze_model(model: &ImportedModel) -> ModelAnalysis {
    let b = model.bounds().unwrap_or(Aabb {
        min: Vec3::ZERO,
        max: Vec3::ZERO,
    });
    let (sx, sy, sz) = b.size();
    let longest = sx.max(sy).max(sz);
    let tri_pos: Vec<[Vec3; 3]> = model.tris.iter().map(|t| t.v).collect();
    let (open, nonman, degenerate) = count_open_edges(&tri_pos);
    let mut per_mat: BTreeMap<usize, usize> = BTreeMap::new();
    for t in &model.tris {
        *per_mat.entry(t.material).or_insert(0) += 1;
    }
    let materials: Vec<ModelMaterialReport> = model
        .used_materials()
        .into_iter()
        .map(|mi| {
            let m = &model.materials[mi];
            let rgb = material_srgb(m);
            ModelMaterialReport {
                name: m.name.clone(),
                color: format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]),
                metallic: round4(m.metallic as f64),
                roughness: round4(m.roughness as f64),
                textured: m.texture.is_some(),
                triangles: per_mat.get(&mi).copied().unwrap_or(0),
            }
        })
        .collect();
    let mut problems = Vec::new();
    if open > 0 {
        problems.push(ModelProblem {
            code: "mesh_open".to_string(),
            message: format!(
                "the model has {open} open edges (holes); fine for a part seen from one side or set into another, otherwise close it in the tool that made it"
            ),
        });
    }
    if nonman > 0 {
        problems.push(ModelProblem {
            code: "mesh_nonmanifold".to_string(),
            message: format!("{nonman} edges are shared by more than two triangles"),
        });
    }
    if longest > MESH_SCALE_TOO_BIG_M {
        problems.push(ModelProblem {
            code: "mesh_scale".to_string(),
            message: format!(
                "the model is {longest:.1} m on its longest side, probably centimetres or millimetres; give mw.mesh(..., size=<longest side in metres>)"
            ),
        });
    } else if longest < MESH_SCALE_TOO_SMALL_M {
        problems.push(ModelProblem {
            code: "mesh_scale".to_string(),
            message: format!(
                "the model is {:.4} m on its longest side, probably in a larger unit; give mw.mesh(..., size=<longest side in metres>)",
                longest
            ),
        });
    }
    // Signed volume: a closed model whose faces point inward renders inside out (back faces culled).
    let signed_volume: f64 = tri_pos
        .iter()
        .map(|t| t[0].dot(t[1].cross(t[2])) / 6.0)
        .sum();
    if open == 0 && signed_volume < 0.0 {
        problems.push(ModelProblem {
            code: "mesh_inside_out".to_string(),
            message: "the model's faces point inward, so it renders inside out; flip its normals in the tool that made it".to_string(),
        });
    }
    if degenerate > 0 {
        problems.push(ModelProblem {
            code: "mesh_degenerate".to_string(),
            message: format!("{degenerate} triangles have no area and are dropped"),
        });
    }
    ModelAnalysis {
        format: model.format.to_string(),
        triangles: model.tris.len(),
        size_m: [round4(sx), round4(sy), round4(sz)],
        bounds_m: [
            [round4(b.min.x), round4(b.min.y), round4(b.min.z)],
            [round4(b.max.x), round4(b.max.y), round4(b.max.z)],
        ],
        longest_side_m: round4(longest),
        open_edges: open,
        nonmanifold_edges: nonman,
        degenerate_triangles: degenerate,
        has_normals: model.tris.iter().all(|t| t.n.is_some()),
        has_uvs: model.tris.iter().all(|t| t.uv.is_some()),
        nodes: model.node_names(),
        materials,
        ignored: model.ignored.clone(),
        problems,
    }
}

/// Once a size or scale is given at import, the unit question is settled: replace the raw
/// `mesh_scale` problem with one about the scaled size (only if that is still out of range).
pub fn settle_scale_problem(analysis: &mut ModelAnalysis, factor: f64) {
    analysis.problems.retain(|p| p.code != "mesh_scale");
    let scaled = analysis.longest_side_m * factor;
    if scaled > MESH_SCALE_TOO_BIG_M || scaled < MESH_SCALE_TOO_SMALL_M {
        analysis.problems.push(ModelProblem {
            code: "mesh_scale".to_string(),
            message: format!("after scaling the model is {scaled:.4} m on its longest side"),
        });
    }
}

fn material_srgb(m: &ImportedMaterial) -> [u8; 3] {
    let tex_avg = m.texture.as_ref().map(|t| {
        [
            srgb_u8_to_linear(t.average[0]),
            srgb_u8_to_linear(t.average[1]),
            srgb_u8_to_linear(t.average[2]),
        ]
    });
    let base = match tex_avg {
        Some(a) => [a[0] * m.color[0], a[1] * m.color[1], a[2] * m.color[2]],
        None => [m.color[0], m.color[1], m.color[2]],
    };
    [
        linear_to_srgb_byte(base[0]),
        linear_to_srgb_byte(base[1]),
        linear_to_srgb_byte(base[2]),
    ]
}

fn sanitize_slot_name(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    if s.is_empty() {
        "material".to_string()
    } else {
        s
    }
}

// ---------------------------------------------------------------------------
// Building a Part
// ---------------------------------------------------------------------------

/// How to place and scale the model's triangles in the part.
#[derive(Debug, Clone)]
pub struct MeshOptions {
    pub name: String,
    /// Longest side in metres (wins over `scale`).
    pub size: Option<f64>,
    pub scale: Option<f64>,
    /// `true`: centre the model's bounds on the origin (like every other primitive);
    /// `false`: keep the file's own coordinates (for pieces of one kit that must line up).
    pub center: bool,
    /// `None`: keep every material; `Some(m)` replaces them all.
    pub material: Option<MaterialSpec>,
    /// Replace single materials by their name in the file.
    pub materials: Vec<(String, MaterialSpec)>,
}

/// The scale factor `mw.mesh` applies for the given options.
pub fn effective_scale(model: &ImportedModel, size: Option<f64>, scale: Option<f64>) -> Result<f64, String> {
    if let Some(s) = size {
        if !s.is_finite() || s <= 0.0 {
            return Err(format!("size: invalid value {s}; must be a finite number > 0"));
        }
        let b = model.bounds().ok_or("model: no triangles")?;
        let (x, y, z) = b.size();
        let longest = x.max(y).max(z);
        if longest <= 1e-12 {
            return Err("size: the model is flat to a point and cannot be sized".to_string());
        }
        return Ok(s / longest);
    }
    match scale {
        Some(s) if !s.is_finite() || s <= 0.0 => {
            Err(format!("scale: invalid value {s}; must be a finite number > 0"))
        }
        Some(s) => Ok(s),
        None => Ok(1.0),
    }
}

/// Model-space triangles after `size`/`scale` and centring (used for parts and references).
pub fn placed_positions(model: &ImportedModel, factor: f64, center: bool) -> Vec<[Vec3; 3]> {
    let offset = if center {
        model.bounds().map(|b| b.center()).unwrap_or(Vec3::ZERO)
    } else {
        Vec3::ZERO
    };
    model
        .tris
        .iter()
        .map(|t| {
            [
                t.v[0].sub(offset).scale(factor),
                t.v[1].sub(offset).scale(factor),
                t.v[2].sub(offset).scale(factor),
            ]
        })
        .collect()
}

pub fn build_mesh_part(model: &ImportedModel, opts: &MeshOptions) -> Result<Part, String> {
    crate::scene::validate_name("name", &opts.name)?;
    for (mname, _) in &opts.materials {
        if !model.materials.iter().any(|m| &m.name == mname) {
            let names: Vec<String> = model
                .used_materials()
                .into_iter()
                .map(|i| format!("{:?}", model.materials[i].name))
                .collect();
            return Err(format!(
                "materials: the model has no material named {mname:?}; its materials are [{}]",
                names.join(", ")
            ));
        }
    }
    let factor = effective_scale(model, opts.size, opts.scale)?;
    let positions = placed_positions(model, factor, opts.center);

    // One colour per used material (named after the material so slots keep their names).
    let used = model.used_materials();
    let mut colors: Vec<Color> = Vec::new();
    let mut color_of_mat: HashMap<usize, usize> = HashMap::new();
    for &mi in &used {
        let m = &model.materials[mi];
        let rgb = material_srgb(m);
        let hex = format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]);
        let c = Color::parse_named(sanitize_slot_name(&m.name), &hex)?;
        color_of_mat.insert(mi, colors.len());
        colors.push(c);
    }

    let all_have_normals = model.tris.iter().all(|t| t.n.is_some());
    let mut triangles: Vec<Triangle> = Vec::with_capacity(model.tris.len());
    let mut tri_mat_src: Vec<usize> = Vec::with_capacity(model.tris.len());
    for (t, v) in model.tris.iter().zip(positions.iter()) {
        let e1 = v[1].sub(v[0]);
        let e2 = v[2].sub(v[0]);
        let raw = e1.cross(e2);
        let len = raw.length();
        if !(len > 1e-14) {
            continue; // degenerate
        }
        let n = raw.scale(1.0 / len);
        let v_normals = match (all_have_normals, t.n) {
            (true, Some(nn)) => {
                let fix = |x: Vec3| if x.length_sq() > 1e-12 { x } else { n };
                [fix(nn[0]), fix(nn[1]), fix(nn[2])]
            }
            _ => [n, n, n],
        };
        let mat = &model.materials[t.material];
        let vertex_colors = match (&mat.texture, t.uv, t.vc) {
            (Some(tex), Some(uv), vc) => {
                let mut out = [[0.0_f32; 3]; 3];
                for k in 0..3 {
                    let s = tex.sample_linear(uv[k][0], uv[k][1]);
                    let f = vc.map(|c| c[k]).unwrap_or([1.0, 1.0, 1.0]);
                    out[k] = [
                        s[0] * mat.color[0] * f[0],
                        s[1] * mat.color[1] * f[1],
                        s[2] * mat.color[2] * f[2],
                    ];
                }
                Some(out)
            }
            (_, _, Some(vc)) => {
                let mut out = [[0.0_f32; 3]; 3];
                for k in 0..3 {
                    out[k] = [
                        vc[k][0] * mat.color[0],
                        vc[k][1] * mat.color[1],
                        vc[k][2] * mat.color[2],
                    ];
                }
                Some(out)
            }
            _ => None,
        };
        triangles.push(Triangle {
            v: *v,
            normal: n,
            v_normals,
            color_idx: color_of_mat[&t.material],
            vertex_colors,
            uv: box_project_tri(*v, n),
            texture_idx: None,
            chip_role: ChipRole::None,
        });
        tri_mat_src.push(t.material);
    }
    if triangles.is_empty() {
        return Err("model: every triangle has zero area".to_string());
    }
    if !all_have_normals {
        compute_smooth_normals(&mut triangles, 40.0);
    }

    // Material replacement: all, or by name.
    let (material, baked_materials, baked_tri_materials) = if let Some(ref m) = opts.material {
        (Some(m.clone()), Vec::new(), Vec::new())
    } else if !opts.materials.is_empty() {
        let mut specs: Vec<MaterialSpec> = Vec::new();
        let mut spec_of: HashMap<usize, usize> = HashMap::new();
        for (mname, spec) in &opts.materials {
            for (mi, m) in model.materials.iter().enumerate() {
                if &m.name == mname {
                    let pos = specs.iter().position(|s| s == spec).unwrap_or_else(|| {
                        specs.push(spec.clone());
                        specs.len() - 1
                    });
                    spec_of.insert(mi, pos);
                }
            }
        }
        let per_tri: Vec<Option<usize>> = tri_mat_src.iter().map(|mi| spec_of.get(mi).copied()).collect();
        if per_tri.iter().all(|x| *x == Some(0)) && specs.len() == 1 {
            (Some(specs[0].clone()), Vec::new(), Vec::new())
        } else {
            // Triangles that keep their file material get a plain matte material of their colour
            // so the part can mix them with replaced ones.
            let mut specs = specs;
            let mut fallback_of: HashMap<usize, usize> = HashMap::new();
            let mut out: Vec<Option<usize>> = Vec::with_capacity(per_tri.len());
            for (ti, slot) in per_tri.iter().enumerate() {
                match slot {
                    Some(s) => out.push(Some(*s)),
                    None => {
                        let mi = tri_mat_src[ti];
                        let idx = *fallback_of.entry(mi).or_insert_with(|| {
                            let c = colors[color_of_mat[&mi]].clone();
                            specs.push(MaterialSpec::from_plain_color(&c, 0));
                            specs.len() - 1
                        });
                        out.push(Some(idx));
                    }
                }
            }
            (None, specs, out)
        }
    } else {
        (None, Vec::new(), Vec::new())
    };

    let primary = colors[triangles[0].color_idx].clone();
    let palette_colors = colors.clone();
    Ok(Part {
        name: Some(opts.name.clone()),
        kind: PartKind::Merged,
        primitive: Primitive::Baked {
            triangles,
            colors,
            palette_colors,
            textures: Vec::new(),
            has_baked_smooth: true,
            pinch_points: Vec::new(),
            curved_info: Vec::new(),
        },
        color: primary,
        transform: RigidTransform::IDENTITY,
        joint: None,
        texture: None,
        material,
        baked_materials,
        baked_tri_materials,
        from_copy_op: false,
        is_mirrored_copy: false,
        deforms: Vec::new(),
        smooth_crease: None,
        skin_binding: None,
        detail_tag: DetailTag::Main,
        outline: OutlineOverride::Inherit,
        glow: None,
        needs_general_unwrap: true,
        is_displaced: false,
        split_volume_ratio: None,
        bake_source: None,
        soft_covers: Vec::new(),
        cover_shell: None,
        baked_meta: None::<Arc<crate::scene::BakedMeta>>,
        decals: Vec::new(),
        stains: Vec::new(),
        auto_far_budget: None,
        game: PartGameMeta::fresh(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CUBE_OBJ: &str = concat!(
        "o cube\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nv 0 0 1\nv 1 0 1\nv 1 1 1\nv 0 1 1\n",
        "usemtl paint\nf 1 4 3 2\nf 5 6 7 8\nf 1 2 6 5\nf 4 8 7 3\nf 1 5 8 4\nf 2 3 7 6\n",
    );

    fn codes(a: &ModelAnalysis) -> Vec<&str> {
        a.problems.iter().map(|p| p.code.as_str()).collect()
    }

    fn scaled_obj(text: &str, k: f64) -> String {
        text.lines()
            .map(|l| match l.strip_prefix("v ") {
                Some(rest) => {
                    let v: Vec<String> = rest.split_whitespace().map(|n| format!("{}", n.parse::<f64>().unwrap() * k)).collect();
                    format!("v {}", v.join(" "))
                }
                None => l.to_string(),
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn obj_cube_parses_closed_and_metric() {
        assert_eq!(detect_format(CUBE_OBJ.as_bytes()), "obj");
        let m = parse_model(CUBE_OBJ.as_bytes()).unwrap();
        let a = analyze_model(&m);
        assert_eq!(a.triangles, 12);
        assert_eq!(a.open_edges, 0);
        assert_eq!(a.nonmanifold_edges, 0);
        assert_eq!(a.size_m, [1.0, 1.0, 1.0]);
        assert!(a.nodes.contains(&"cube".to_string()), "{:?}", a.nodes);
        assert!(codes(&a).is_empty(), "{:?}", codes(&a));
    }

    #[test]
    fn open_box_in_centimetres_is_reported_and_scale_settles_it() {
        let open = scaled_obj(&CUBE_OBJ.replace("f 4 8 7 3\n", ""), 100.0);
        let m = parse_model(open.as_bytes()).unwrap();
        let mut a = analyze_model(&m);
        assert_eq!(a.open_edges, 4);
        assert!(codes(&a).contains(&"mesh_open"));
        assert!(codes(&a).contains(&"mesh_scale"));
        settle_scale_problem(&mut a, 0.01);
        assert!(!codes(&a).contains(&"mesh_scale"));
        assert!((effective_scale(&m, Some(0.5), None).unwrap() - 0.005).abs() < 1e-12);
    }

    #[test]
    fn garbage_is_rejected_and_unknown_material_names_the_choices() {
        assert!(parse_model(b"glTF\x02\x00\x00\x00nonsense").is_err());
        let m = parse_model(CUBE_OBJ.as_bytes()).unwrap();
        let grey = Color { r: 128, g: 128, b: 128, hex: "#808080".into(), name: None };
        let opts = MeshOptions {
            name: "cube".into(),
            size: None,
            scale: None,
            center: true,
            material: None,
            materials: vec![("nope".into(), MaterialSpec::from_plain_color(&grey, 0))],
        };
        let err = build_mesh_part(&m, &opts).err().expect("unknown material must fail");
        assert!(err.contains("paint"), "{err}");
    }
}
