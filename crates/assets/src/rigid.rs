//! Cooked position/RGB triangles for the flat, rigid scenery renderer.
//! Preserve the GLB for sockets, hierarchy, normals and animation consumers.
//! `import_painted` adds texture coordinates and the images they sample.
pub use crate::cache::Status;
use crate::cache::{checksum, publish, read};
use crate::{Asset, fingerprint::Recipe, motion::{Heat, Motion}};
use std::{collections::BTreeMap, fs, ops::Range, path::Path};

pub type Mesh = Vec<[f32; 6]>;
const LIMIT: usize = 64 * 1024 * 1024;
const STRIDE: usize = 6 * 4;
pub fn import(bytes: &[u8]) -> Result<Mesh, String> {
    import_painted(bytes).map(|painted| painted.mesh)
}
/// A rigid mesh with a texture coordinate per vertex. Each section is a run of
/// vertices and the material in `materials` that paints it, or none for flat
/// colour. The sections follow each other and cover the whole mesh.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Painted {
    pub mesh: Mesh,
    pub uv: Vec<[f32; 2]>,
    /// Empty for single-UV models. Otherwise parallel to mesh.
    pub uv1: Vec<[f32; 2]>,
    /// A normal per vertex when the model was authored with rounded shading, for
    /// a renderer that is asked to shade it smooth. Empty when every triangle is
    /// faceted, which needs none.
    pub normals: Vec<[f32; 3]>,
    pub sections: Vec<(Range<u32>, Option<u32>)>,
    pub materials: Vec<crate::Material>,
    /// The images the materials name, still encoded.
    pub textures: Vec<crate::Texture>,
}
impl Painted {
    /// Some section has a material: an image, a glow or a see-through surface.
    pub fn textured(&self) -> bool {
        self.sections.iter().any(|(_, material)| material.is_some())
    }
    /// The vertices that `keep` takes, moved by `-origin`, with all materials. It takes whole triangles.
    pub fn part(&self, origin: [f32; 3], keep: impl Fn(usize) -> bool) -> Self {
        let mut out = Self { materials: self.materials.clone(), textures: self.textures.clone(), ..Self::default() };
        for (run, material) in &self.sections {
            let first = out.mesh.len() as u32;
            for i in (run.start as usize..run.end as usize).filter(|&i| keep(i)) {
                let [x, y, z, r, g, b] = self.mesh[i];
                out.mesh.push([x - origin[0], y - origin[1], z - origin[2], r, g, b]);
                out.uv.extend(self.uv.get(i));
                out.uv1.extend(self.uv1.get(i));
                out.normals.extend(self.normals.get(i));
            }
            let end = out.mesh.len() as u32;
            if end > first {
                out.sections.push((first..end, *material));
            }
        }
        out
    }
}
/// Extract a contiguous part without copying the complete model's image and
/// material tables into every moving node. Preserve the order of its sections.
fn extract(whole: &Painted, origin: [f32; 3], ranges: &[Range<usize>]) -> Painted {
    let mut out = Painted::default();
    let mut materials = BTreeMap::new();
    let mut images = BTreeMap::new();
    for span in ranges {
        for (run, material) in &whole.sections {
            let from = span.start.max(run.start as usize);
            let to = span.end.min(run.end as usize);
            if from >= to { continue; }
            let first = out.mesh.len() as u32;
            for i in from..to {
                let [x, y, z, r, g, b] = whole.mesh[i];
                out.mesh.push([x-origin[0], y-origin[1], z-origin[2], r, g, b]);
                out.uv.extend(whole.uv.get(i));
                out.uv1.extend(whole.uv1.get(i));
                out.normals.extend(whole.normals.get(i));
            }
            let slot = material.map(|index| *materials.entry(index).or_insert_with(|| {
                let mut m = whole.materials[index as usize].clone();
                for image in [&mut m.base, &mut m.normal, &mut m.rough, &mut m.occlusion, &mut m.glow, &mut m.overlay]
                    .into_iter().flatten() {
                    let source = *image;
                    *image = *images.entry(source).or_insert_with(|| {
                        out.textures.push(whole.textures[source as usize].clone());
                        (out.textures.len()-1) as u32
                    });
                }
                out.materials.push(m);
                (out.materials.len()-1) as u32
            }));
            let end = out.mesh.len() as u32;
            match out.sections.last_mut() {
                Some((run, old)) if *old == slot => run.end = end,
                _ => out.sections.push((first..end, slot)),
            }
        }
    }
    out
}

/// A part of a model that moves by itself, about its node's origin.
#[derive(Clone, Debug)]
pub struct Moving {
    /// The node's name.
    pub name: String,
    pub model: Painted,
    /// The node's origin in the model.
    pub pivot: [f32; 3],
    pub motion: Motion,
}
fn root_extras(bytes: &[u8]) -> Result<Option<serde_json::Value>, String> {
    let file = gltf::Gltf::from_slice_without_validation(bytes).map_err(|e| e.to_string())?;
    extras_of(&file)
}

fn extras_of(file: &gltf::Gltf) -> Result<Option<serde_json::Value>, String> {
    let Some(raw) = &file.document.as_json().extras else { return Ok(None) };
    serde_json::from_str(raw.get()).map(Some).map_err(|e| e.to_string())
}
/// The nodes a GLB lets move, by name, from its root extras:
/// `"extras": {"gamewright": {"moves": {"rotor": {"turn": {"axis": [0,0,1], "turns": 5}}}}}`.
/// Each takes what hangs on it along. None for a file without them.
pub fn moves(bytes: &[u8]) -> Result<BTreeMap<String, Motion>, String> {
    Ok(animations(bytes)?.moves)
}

/// Named rigid parts, including ones cut out solely to glow.
#[derive(Default)]
pub struct Animations {
    pub moves: BTreeMap<String, Motion>,
    pub heat: BTreeMap<String, Heat>,
}

/// A node in gamewright.moves may have the same {motion, heat} as a placed model,
/// or the original bare motion with optional heat alongside it. gamewright.heat
/// also accepts a map by node name for files authored separately from the moves.
pub fn animations(bytes: &[u8]) -> Result<Animations, String> {
    animation_extras(root_extras(bytes)?)
}

fn animation_extras(extras: Option<serde_json::Value>) -> Result<Animations, String> {
    let mut out = Animations::default();
    let Some(mut extras) = extras else { return Ok(out) };
    for key in ["moves", "heat"] {
        let Some(list) = extras.pointer_mut(&format!("/gamewright/{key}")) else { continue };
        let serde_json::Value::Object(nodes) = list.take() else { return Err(format!("{key}: expected a map of node names")) };
        for (name, mut value) in nodes {
            let error = |e: serde_json::Error| format!("{key}: {name}: {e}");
            let heat = if key == "heat" {
                Some(value)
            } else {
                let fields = value.as_object_mut().ok_or_else(|| format!("moves: {name}: expected a motion"))?;
                let heat = fields.remove("heat");
                let motion = match fields.remove("motion") {
                    Some(_) if !fields.is_empty() => return Err(format!("moves: {name}: unexpected fields beside motion")),
                    Some(m) => Some(m),
                    None if fields.is_empty() && heat.is_some() => None,
                    None => Some(value),
                };
                if let Some(motion) = motion {
                    let motion: Motion = serde_json::from_value(motion).map_err(error)?;
                    if let Some(fault) = motion.fault() { return Err(format!("moves: {name}: {fault}")); }
                    out.moves.insert(name.clone(), motion);
                }
                heat
            };
            if let Some(heat) = heat {
                let heat: Heat = serde_json::from_value(heat).map_err(error)?;
                heat.check().map_err(|e| format!("heat: {name}: {e}"))?;
                if out.heat.insert(name.clone(), heat).is_some() {
                    return Err(format!("heat: {name}: given twice"));
                }
                out.moves.entry(name).or_insert(Motion::Still);
            }
        }
    }
    Ok(out)
}
/// Cut the nodes that move out of `whole`, which is this GLB as `import_painted` reads it. Gives
/// what stands still (possibly empty) and the parts. A lighter version may omit any
/// or all of them. Only the original must supply geometry for every named motion.
pub fn split(bytes: &[u8], whole: &Painted, moves: &BTreeMap<String, Motion>, all: bool) -> Result<(Painted, Vec<Moving>), String> {
    if !all && whole.mesh.is_empty() { return Ok((Painted::default(), vec![])); }
    let (again, parts) = grouped(bytes, moves, all)?;
    if again.mesh.len() != whole.mesh.len() {
        return Err("moves: the model is read in two ways".into());
    }
    let still = whole.part([0.; 3], |i| !parts.iter().any(|(_, run, ..)| run.contains(&i)));
    let parts = parts.into_iter()
        .map(|(name, run, pivot, motion)| Moving { name, model: whole.part(pivot, |i| run.contains(&i)), pivot, motion })
        .collect();
    Ok((still, parts))
}

type Group = (String, Range<usize>, [f32; 3], Motion);

fn grouped(bytes: &[u8], moves: &BTreeMap<String, Motion>, all: bool) -> Result<(Painted, Vec<Group>), String> {
    let file = gltf::Gltf::from_slice_without_validation(bytes).map_err(|e| e.to_string())?;
    let there = |name: &str| file.document.nodes().any(|n| n.name() == Some(name));
    let names: Vec<_> = moves.keys().map(String::as_str).filter(|name| all || there(name)).collect();
    if let Some(gone) = names.iter().find(|name| !there(name)) {
        return Err(format!("moves: no node {gone:?}"));
    }
    let mut parts = vec![];
    drop(file);
    let whole = groups_in(bytes, &names, !all, |name, run, pivot| {
        if let Some(motion) = moves.get(name) { parts.push((name.to_owned(), run, pivot, *motion)); }
    }).map_err(|e| format!("moves: {e}"))?;
    Ok((whole, parts))
}

/// Import once, using the very same node traversal for geometry and its ranges.
pub fn import_moving(bytes: &[u8], moves: &BTreeMap<String, Motion>, lod: bool) -> Result<(Painted, Vec<Moving>), String> {
    if moves.is_empty() {
        let model = if lod { import_lod(bytes)? } else { import_painted(bytes)? };
        return Ok((model, vec![]));
    }
    if lod {
        let file = gltf::Gltf::from_slice(bytes).map_err(|e| e.to_string())?;
        if file.meshes().len() == 0 && file.buffers().len() == 0 && file.scenes().len() != 0 {
            return Ok((Painted::default(), vec![]));
        }
    }
    let (whole, parts) = grouped(bytes, moves, !lod)?;
    let mut keep = vec![];
    let mut first = 0;
    let mut moving = vec![];
    for (name, run, pivot, motion) in parts {
        if first < run.start { keep.push(first..run.start); }
        first = run.end;
        moving.push(Moving { name, model: extract(&whole, pivot, &[run]), pivot, motion });
    }
    if first < whole.mesh.len() { keep.push(first..whole.mesh.len()); }
    Ok((extract(&whole, [0.; 3], &keep), moving))
}
/// A box of solid matter inside a model. Whatever lies wholly behind it, seen
/// from the eye, need not be drawn.
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HidingBox {
    /// Its middle in the model's metres, Y up.
    pub middle: [f32; 3],
    pub size: [f32; 3],
    /// Degrees about +Y, right-handed.
    #[serde(default)]
    pub turn: f32,
}
/// The boxes a GLB names in its root extras:
/// `"extras": {"gamewright": {"hides": [{"middle": [0,4,0], "size": [8,8,1.2]}]}}`.
/// None for a file without them.
pub fn hiding_boxes(bytes: &[u8]) -> Result<Vec<HidingBox>, String> {
    boxes_in(root_extras(bytes)?.as_ref())
}

/// Inspect skin, movement and optional wall metadata with one validated read.
/// A bad hiding box need not prevent the model itself from being drawn.
pub struct ModelInfo {
    pub skinned: bool,
    pub animation: Animations,
    pub hides: Result<Vec<HidingBox>, String>,
}

pub fn model_info(bytes: &[u8]) -> Result<ModelInfo, String> {
    let file = gltf::Gltf::from_slice(bytes).map_err(|e| e.to_string())?;
    let skinned = file.nodes().any(|n| n.skin().is_some() && n.mesh().is_some());
    let extras = extras_of(&file)?;
    let hides = boxes_in(extras.as_ref());
    Ok(ModelInfo { skinned, animation: animation_extras(extras)?, hides })
}

fn boxes_in(extras: Option<&serde_json::Value>) -> Result<Vec<HidingBox>, String> {
    let Some(extras) = extras else { return Ok(vec![]) };
    let Some(list) = extras.pointer("/gamewright/hides") else { return Ok(vec![]) };
    let boxes: Vec<HidingBox> = serde_json::from_value(list.clone()).map_err(|e| format!("hides: {e}"))?;
    for b in &boxes {
        if !b.middle.iter().chain([&b.turn]).all(|v| v.is_finite()) || !b.size.iter().all(|v| v.is_finite() && *v > 0.) {
            return Err(format!("hides: expected finite numbers and sizes above 0, got {b:?}"));
        }
    }
    Ok(boxes)
}
/// As `import`, keeping texture coordinates, materials and their embedded images.
/// The mesh is the one `import` returns. `load_painted` is the cached form.
pub fn import_painted(bytes: &[u8]) -> Result<Painted, String> {
    import_nodes(bytes, |_, _| {})
}
/// As `import_painted`, allowing a lighter version to have no triangles at all.
/// A scene with no meshes may also omit the binary buffer.
pub fn import_lod(bytes: &[u8]) -> Result<Painted, String> {
    let file = gltf::Gltf::from_slice(bytes).map_err(|e| e.to_string())?;
    if file.meshes().len() == 0 && file.buffers().len() == 0 && file.scenes().len() != 0 {
        return Ok(Painted::default());
    }
    drop(file);
    paint_asset(Asset::from_glb(bytes)?, |_, _| {}, true)
}

/// Return the authored name for each retained material in the imported order.
/// This lets a project select shader graphs without depending on GLB ordering.
pub fn import_named(bytes: &[u8]) -> Result<(Painted, Vec<String>), String> {
    let mut names = Vec::new();
    let asset = Asset::read_document(bytes, None, None, Some(&mut names))?;
    let model = paint_nodes(asset, |_, _| {})?;
    Ok((model, names))
}
/// Report the painted vertex range of each mesh-bearing node in scene order.
/// Ranges refer to the expanded triangles in model space.
pub fn import_nodes(
    bytes: &[u8],
    node: impl FnMut(&str, Range<usize>),
) -> Result<Painted, String> {
    paint_nodes(Asset::from_glb(bytes)?, node)
}

/// As import_nodes, combining selected subtrees into independent rigid parts.
/// The pivot is the authored node origin in model space. Nested selections
/// are rejected to avoid applying two independent poses to the same vertex.
pub fn import_groups(
    bytes: &[u8],
    groups: &[&str],
    report: impl FnMut(&str, Range<usize>, [f32; 3]),
) -> Result<Painted, String> {
    groups_in(bytes, groups, false, report)
}

fn groups_in(
    bytes: &[u8],
    groups: &[&str],
    allow_empty: bool,
    mut report: impl FnMut(&str, Range<usize>, [f32; 3]),
) -> Result<Painted, String> {
    let asset = Asset::from_glb(bytes)?;
    let mut selected = std::collections::HashSet::new();
    for &name in groups {
        if name.is_empty() || !selected.insert(name) {
            return Err("empty or duplicate group".into());
        }
    }
    let mut rows = vec![];
    let mut offset = 0;
    let mut stack = asset.roots.iter().rev().collect::<Vec<_>>();
    while let Some(n) = stack.pop() {
        let start = offset;
        if selected.remove(n.name.as_str()) {
            n.visit(&mut |child| offset += child.triangles.len() * 3);
            if offset == start && !allow_empty {
                return Err(format!("empty group {}", n.name));
            }
        } else {
            offset += n.triangles.len() * 3;
            stack.extend(n.children.iter().rev());
        }
        if offset > start {
            rows.push((
                n.name.clone(),
                start..offset,
                n.world.w_axis.truncate().to_array(),
            ));
        }
    }
    if !selected.is_empty() {
        return Err("missing or nested assembly group".into());
    }
    for &name in groups {
        let mut count = 0;
        for root in &asset.roots {
            root.visit(&mut |n| count += usize::from(n.name == name));
        }
        if count != 1 {
            return Err(format!("ambiguous group {name}"));
        }
    }
    let model = paint_asset(asset, |_, _| {}, allow_empty)?;
    for (name, range, pivot) in rows {
        report(&name, range, pivot);
    }
    Ok(model)
}

/// Path-aware import for GLBs with embedded geometry and shared image files.
pub fn import_painted_path(root: &Path, source: &str) -> Result<Painted, String> {
    paint_nodes(Asset::from_path(root, source)?, |_, _| {})
}

fn paint_nodes(asset: Asset, node: impl FnMut(&str, Range<usize>)) -> Result<Painted, String> {
    paint_asset(asset, node, false)
}

fn paint_asset(asset: Asset, mut node: impl FnMut(&str, Range<usize>), allow_empty: bool) -> Result<Painted, String> {
    let mut out = Painted::default();
    let second = asset
        .materials
        .iter()
        .any(|m| m.overlay.is_some() || m.occlusion_uv1);
    let mut rounded = false;
    for root in &asset.roots {
        root.visit(&mut |n| {
            let first = out.mesh.len();
            out.mesh.reserve(n.triangles.len() * 3);
            for (triangle, &paint) in n.triangles.iter().zip(&n.paints) {
                let start = out.mesh.len() as u32;
                rounded |=
                    !crate::faceted(triangle.map(|v| v.position), triangle.map(|v| v.normal));
                for v in triangle {
                    let [x, y, z] = v.position.to_array();
                    let [r, g, b, _] = v.color;
                    out.mesh.push([x, y, z, r, g, b]);
                    out.uv.push(v.uv);
                    if second {
                        out.uv1.push(v.uv1);
                    }
                    out.normals.push(v.normal.to_array());
                }
                match out.sections.last_mut() {
                    Some((run, image)) if *image == paint => run.end = start + 3,
                    _ => out.sections.push((start..start + 3, paint)),
                }
            }
            if out.mesh.len() > first {
                node(&n.name, first..out.mesh.len());
            }
        });
    }
    if (!allow_empty && out.mesh.is_empty()) || !out.mesh.iter().flatten().all(|v| v.is_finite()) {
        return Err("empty or non-finite rigid mesh".into());
    }
    if !rounded {
        out.normals.clear();
    }
    out.materials = asset.materials;
    out.textures = asset.textures;
    Ok(out)
}

pub fn key(source: &[u8]) -> String {
    let mut recipe = Recipe::new("gamewright.rigid.xyzrgb.le.v1");
    recipe.add("glb", source).unwrap();
    recipe.id()
}

fn decode(bytes: &[u8], id: &str) -> Option<Mesh> {
    let (digest, body) = bytes.split_at_checked(32)?;
    if body.is_empty()
        || body.len() > LIMIT
        || !body.len().is_multiple_of(STRIDE * 3)
        || digest != checksum(body, id)
    {
        return None;
    }
    let mesh: Mesh = body
        .as_chunks::<STRIDE>()
        .0
        .iter()
        .map(|v| {
            v.as_chunks::<4>()
                .0
                .try_into()
                .map(|values: [[u8; 4]; 6]| values.map(f32::from_le_bytes))
                .unwrap()
        })
        .collect();
    mesh.iter().flatten().all(|v| v.is_finite()).then_some(mesh)
}
fn encode(mesh: &Mesh, id: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(32 + mesh.len() * STRIDE);
    bytes.resize(32, 0);
    for v in mesh.iter().flatten() {
        bytes.extend(v.to_le_bytes());
    }
    let digest = checksum(&bytes[32..], id);
    bytes[..32].copy_from_slice(&digest);
    bytes
}
/// A failed cache read or publication never prevents an otherwise valid import.
pub fn load(dir: &Path, source: &[u8]) -> Result<(Mesh, Status), String> {
    load_keyed(dir, source, &key(source))
}
/// Require publication for an offline cook. Include a stable key for comparing manifests.
pub fn cook(dir: &Path, source: &[u8]) -> Result<serde_json::Value, String> {
    let id = key(source);
    let (mesh, status) = load_keyed(dir, source, &id)?;
    if status == Status::Uncached {
        return Err(format!(
            "unable to cache rigid asset {id} in {}",
            dir.display()
        ));
    }
    Ok(
        serde_json::json!({"id":id,"hit":status==Status::Hit,"vertices":mesh.len(),"bytes":mesh.len()*STRIDE+32}),
    )
}
fn load_keyed(dir: &Path, source: &[u8], id: &str) -> Result<(Mesh, Status), String> {
    let path = dir.join(format!("{id}.gwr"));
    if let Some(bytes) = read(&path, LIMIT + 32)
        && let Some(mesh) = decode(&bytes, id)
    {
        return Ok((mesh, Status::Hit));
    }
    let mesh = import(source)?;
    let stored = mesh.len() <= LIMIT / STRIDE
        && fs::create_dir_all(dir).is_ok()
        && publish(&path, &encode(&mesh, id)).is_ok();
    Ok((
        mesh,
        if stored {
            Status::Built
        } else {
            Status::Uncached
        },
    ))
}

const PAINTED_LIMIT: usize = 256 * 1024 * 1024;
const NONE: u32 = u32::MAX;
pub fn painted_key(source: &[u8]) -> String {
    let mut recipe = Recipe::new("gamewright.rigid.painted.le.v4");
    recipe.add("glb", source).unwrap();
    recipe.id()
}
fn wraps() -> [crate::Wrap; 3] {
    [crate::Wrap::Repeat, crate::Wrap::Mirror, crate::Wrap::Clamp]
}
/// Counts first, then the mesh, coordinates, normals, sections, materials and images.
fn encode_painted(model: &Painted, id: &str) -> Vec<u8> {
    let mut bytes = vec![0; 32];
    let mut put = |value: u32| bytes.extend(value.to_le_bytes());
    for count in [
        model.mesh.len(),
        model.sections.len(),
        model.materials.len(),
        model.textures.len(),
        model.normals.len(),
        model.uv1.len(),
    ] {
        put(count as u32);
    }
    let floats = model.mesh.iter().flatten().chain(model.uv.iter().flatten());
    for v in floats
        .chain(model.uv1.iter().flatten())
        .chain(model.normals.iter().flatten())
    {
        put(v.to_bits());
    }
    for (run, material) in &model.sections {
        for value in [run.start, run.end, material.unwrap_or(NONE)] {
            put(value);
        }
    }
    for m in &model.materials {
        for image in m.all_images() {
            put(image.unwrap_or(NONE));
        }
        for v in [
            m.normal_scale,
            m.roughness,
            m.metallic,
            m.occlusion_strength,
            m.cutoff.unwrap_or(-1.),
            m.glow_color[0],
            m.glow_color[1],
            m.glow_color[2],
            m.alpha,
            m.flow[0],
            m.flow[1],
        ] {
            put(v.to_bits());
        }
        put(m.glow_by as u32);
        put(m.unlit as u32);
        put(m.blend as u32);
        put(m.occlusion_uv1 as u32);
        put(m.includes_occlusion as u32);
    }
    for t in &model.textures {
        for wrap in t.wrap {
            bytes.extend((wrap as u32).to_le_bytes());
        }
        bytes.extend((t.bytes.len() as u32).to_le_bytes());
        bytes.extend(&t.bytes);
    }
    let digest = checksum(&bytes[32..], id);
    bytes[..32].copy_from_slice(&digest);
    bytes
}
struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn f32(&mut self) -> Option<f32> {
        self.u32().map(f32::from_bits).filter(|v| v.is_finite())
    }
    fn index(&mut self, below: u32) -> Option<Option<u32>> {
        match self.u32()? {
            NONE => Some(None),
            i if i < below => Some(Some(i)),
            _ => None,
        }
    }
}
fn decode_painted(bytes: &[u8], id: &str) -> Option<Painted> {
    let (digest, body) = bytes.split_at_checked(32)?;
    if body.len() > PAINTED_LIMIT || digest != checksum(body, id) {
        return None;
    }
    let mut r = Reader(body);
    let [vertices, sections, materials, textures, normals] =
        [r.u32()?, r.u32()?, r.u32()?, r.u32()?, r.u32()?];
    let second = r.u32()?;
    if second != 0 && second != vertices {
        return None;
    }
    if vertices == 0 || !vertices.is_multiple_of(3) || (normals != 0 && normals != vertices) {
        return None;
    }
    let mut out = Painted::default();
    for _ in 0..vertices {
        out.mesh
            .push([r.f32()?, r.f32()?, r.f32()?, r.f32()?, r.f32()?, r.f32()?]);
    }
    for _ in 0..vertices {
        out.uv.push([r.f32()?, r.f32()?]);
    }
    for _ in 0..second {
        out.uv1.push([r.f32()?, r.f32()?]);
    }
    for _ in 0..normals {
        out.normals.push([r.f32()?, r.f32()?, r.f32()?]);
    }
    let mut next = 0;
    for _ in 0..sections {
        let (start, end) = (r.u32()?, r.u32()?);
        if start != next || end <= start || end > vertices || !end.is_multiple_of(3) {
            return None;
        }
        next = end;
        out.sections.push((start..end, r.index(materials)?));
    }
    if next != vertices {
        return None;
    }
    for _ in 0..materials {
        let mut image = || r.index(textures);
        let [base, normal, rough, occlusion, glow, overlay] =
            [image()?, image()?, image()?, image()?, image()?, image()?];
        let [
            normal_scale,
            roughness,
            metallic,
            occlusion_strength,
            cutoff,
        ] = [r.f32()?, r.f32()?, r.f32()?, r.f32()?, r.f32()?];
        let glow_color = [r.f32()?, r.f32()?, r.f32()?];
        let alpha = r.f32()?;
        let flow = [r.f32()?, r.f32()?];
        let glow_by = match r.u32()? {
            0 => crate::GlowBy::Always,
            1 => crate::GlowBy::Placement,
            2 => crate::GlowBy::Day,
            _ => return None,
        };
        if glow_color.iter().any(|v| *v < 0.) || !(0. ..=1.).contains(&alpha) {
            return None;
        }
        let mut flag = || match r.u32()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        };
        out.materials.push(crate::Material {
            base,
            normal,
            normal_scale,
            rough,
            roughness,
            metallic,
            occlusion,
            occlusion_strength,
            cutoff: (cutoff >= 0.).then_some(cutoff),
            unlit: flag()?,
            blend: flag()?,
            occlusion_uv1: flag()?,
            includes_occlusion: flag()?,
            overlay,
            glow,
            glow_color,
            glow_by,
            flow,
            alpha,
        });
    }
    if second == 0
        && out
            .materials
            .iter()
            .any(|m| m.overlay.is_some() || m.occlusion_uv1)
    {
        return None;
    }
    for _ in 0..textures {
        let mut wrap = || wraps().get(r.u32().ok_or(())? as usize).copied().ok_or(());
        let wrap = [wrap().ok()?, wrap().ok()?];
        let length = r.u32()? as usize;
        let bytes = r.take(length).filter(|b| !b.is_empty())?.to_vec();
        out.textures.push(crate::Texture { bytes, wrap });
    }
    r.0.is_empty().then_some(out)
}
/// As `load` for `import_painted`: the mesh, coordinates, materials and the still
/// encoded images in one checked file. A failed read or write never prevents an
/// otherwise valid import.
pub fn load_painted(dir: &Path, source: &[u8]) -> Result<(Painted, Status), String> {
    let id = painted_key(source);
    let path = dir.join(format!("{id}.gwp"));
    if let Some(bytes) = read(&path, PAINTED_LIMIT + 32)
        && let Some(model) = decode_painted(&bytes, &id)
    {
        return Ok((model, Status::Hit));
    }
    let model = import_painted(source)?;
    let bytes = encode_painted(&model, &id);
    let stored = bytes.len() <= PAINTED_LIMIT + 32
        && fs::create_dir_all(dir).is_ok()
        && publish(&path, &bytes).is_ok();
    Ok((
        model,
        if stored {
            Status::Built
        } else {
            Status::Uncached
        },
    ))
}
/// As `cook` for the textured form. A model without textures needs none and reports null.
pub fn cook_painted(dir: &Path, source: &[u8]) -> Result<serde_json::Value, String> {
    let id = painted_key(source);
    let (model, status) = load_painted(dir, source)?;
    if !model.textured() {
        let _ = fs::remove_file(dir.join(format!("{id}.gwp")));
        return Ok(serde_json::Value::Null);
    }
    if status == Status::Uncached {
        return Err(format!(
            "unable to cache painted asset {id} in {}",
            dir.display()
        ));
    }
    Ok(serde_json::json!({
        "id": id,
        "hit": status == Status::Hit,
        "materials": model.materials.len(),
        "images": model.textures.len(),
        "image_bytes": model.textures.iter().map(|t| t.bytes.len()).sum::<usize>(),
    }))
}

#[test]
fn reject_wrong_source_corruption_and_bad_vertices() {
    let mesh = vec![[1., 2., 3., 0., 0., 0.]; 3];
    let mut bytes = encode(&mesh, "a");
    assert_eq!(decode(&bytes, "a").unwrap(), mesh);
    assert!(decode(&bytes, "b").is_none());
    assert!(decode(&bytes[..31], "a").is_none());
    bytes[60] ^= 1;
    assert!(decode(&bytes, "a").is_none());
    assert!(decode(&encode(&vec![[f32::NAN; 6]; 3], "a"), "a").is_none());
    assert!(decode(&encode(&vec![[0.; 6]; 2], "a"), "a").is_none());
}

#[test]
fn painted_import_keeps_coordinates_images_and_the_plain_mesh() {
    use crate::{Texture, Wrap, fixture};
    let source = fixture::glb(false);
    let painted = import_painted(&source).unwrap();
    assert_eq!(painted.mesh, import(&source).unwrap());
    assert_eq!(painted.mesh.len(), 9);
    // The factor still tints a textured primitive. The flat one keeps its red.
    assert_eq!(painted.mesh[1], [1., 0., 0., 0.5, 1., 1.]);
    assert_eq!(painted.mesh[3][3..], [1., 0., 0.]);
    assert_eq!(painted.uv[..3], [[0., 0.], [1., 0.], [0., 1.]]);
    assert_eq!(painted.uv.len(), 9);
    assert_eq!(
        painted.sections,
        [(0..3, Some(0)), (3..6, None), (6..9, Some(1))]
    );
    // One image under two samplers is two textures, each kept once.
    let texture = |wrap| Texture {
        bytes: fixture::IMAGE.to_vec(),
        wrap,
    };
    assert_eq!(
        painted.textures,
        [
            texture([Wrap::Clamp, Wrap::Mirror]),
            texture([Wrap::Repeat; 2])
        ]
    );
    assert_eq!(
        painted.materials,
        [
            crate::Material {
                base: Some(0),
                normal: Some(1),
                normal_scale: 2.,
                rough: Some(0),
                roughness: 0.4,
                metallic: 0.2,
                occlusion: Some(0),
                occlusion_strength: 0.5,
                // A cutoff of 0.25 under a base-colour alpha of 0.5.
                cutoff: Some(0.5),
                unlit: true,
                ..Default::default()
            },
            crate::Material {
                base: Some(1),
                ..Default::default()
            },
        ]
    );
    assert!(painted.textured());
}

#[test]
fn painted_cache_returns_the_import_and_refuses_damage() {
    use crate::fixture;
    let source = fixture::glb(false);
    let model = import_painted(&source).unwrap();
    let bytes = encode_painted(&model, "a");
    assert_eq!(decode_painted(&bytes, "a").unwrap(), model);
    assert!(decode_painted(&bytes, "b").is_none());
    assert!(decode_painted(&bytes[..bytes.len() - 1], "a").is_none());
    for at in [40, 300, bytes.len() - 1] {
        let mut damaged = bytes.clone();
        damaged[at] ^= 1;
        assert!(decode_painted(&damaged, "a").is_none());
    }
    // A correct checksum over wrong contents is still refused.
    let resealed = |change: &dyn Fn(&mut Painted)| {
        let mut wrong = model.clone();
        change(&mut wrong);
        decode_painted(&encode_painted(&wrong, "a"), "a")
    };
    assert!(resealed(&|m| m.sections[1].1 = Some(2)).is_none());
    assert!(resealed(&|m| m.sections[2].0 = 6..12).is_none());
    assert!(resealed(&|m| m.sections.truncate(2)).is_none());
    assert!(resealed(&|m| m.materials[1].base = Some(2)).is_none());
    assert!(resealed(&|m| m.materials[0].roughness = f32::NAN).is_none());
    assert!(resealed(&|m| m.uv[4][1] = f32::INFINITY).is_none());
    assert!(resealed(&|m| m.textures[0].bytes.clear()).is_none());
    assert!(resealed(&|m| m.materials[0].unlit = false).is_some());

    let dir = std::env::temp_dir().join(format!("gw-painted-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    assert_eq!(
        load_painted(&dir, &source).unwrap(),
        (model.clone(), Status::Built)
    );
    assert_eq!(
        load_painted(&dir, &source).unwrap(),
        (model.clone(), Status::Hit)
    );
    let path = dir.join(format!("{}.gwp", painted_key(&source)));
    fs::write(&path, b"damaged").unwrap();
    assert_eq!(load_painted(&dir, &source).unwrap(), (model, Status::Built));
    assert!(cook_painted(&dir, &source).unwrap()["hit"] == true);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn glow_see_through_and_rounded_shading_are_kept() {
    use crate::fixture;
    use serde_json::json;
    let materials = json!([
        {
            "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}, "baseColorFactor": [1., 1., 1., 0.4]},
            "alphaMode": "BLEND",
            "emissiveFactor": [1., 0.5, 0.],
            "emissiveTexture": {"index": 1},
            "extensions": {"KHR_materials_emissive_strength": {"emissiveStrength": 4.}}
        },
        {"pbrMetallicRoughness": {"baseColorFactor": [1., 0., 0., 1.]}, "alphaMode": "BLEND"},
        {"pbrMetallicRoughness": {"baseColorFactor": [0., 0., 1., 0.25]}, "alphaMode": "BLEND", "emissiveFactor": [0., 0., 2.]}
    ]);
    let flat = [0., 0., 1., 0., 0., 1., 0., 0., 1.];
    let lamp = import_painted(&fixture::glb_with(false, true, flat, Some(materials.clone()))).unwrap();
    assert!(lamp.normals.is_empty());
    assert_eq!(lamp.sections, [(0..3, Some(0)), (3..6, None), (6..9, Some(1))]);
    assert_eq!(
        lamp.materials,
        [
            crate::Material {
                base: Some(0),
                glow: Some(1),
                glow_color: [4., 2., 0.],
                blend: true,
                alpha: 0.4,
                ..Default::default()
            },
            // Opaque red asked to blend hides everything behind it, so it stays plain.
            crate::Material {
                glow_color: [0., 0., 2.],
                blend: true,
                alpha: 0.25,
                ..Default::default()
            },
        ]
    );
    // Without texture coordinates the images go and the glow and the glass stay.
    let bare = import_painted(&fixture::glb_with(false, false, flat, Some(materials))).unwrap();
    assert_eq!(bare.textures, []);
    assert_eq!(
        bare.materials[0],
        crate::Material {
            glow_color: [4., 2., 0.],
            blend: true,
            alpha: 0.4,
            ..Default::default()
        }
    );
    assert_eq!(bare.sections, lamp.sections);
    // Normals that lean apart are kept, and survive the cache.
    let lean = [0., 0., 1., 0.6, 0., 0.8, 0., 0.6, 0.8];
    let round = import_painted(&fixture::glb_with(false, true, lean, None)).unwrap();
    assert_eq!(round.normals.len(), 9);
    assert_eq!(round.normals[1], [0.6, 0., 0.8]);
    // So are normals that agree with each other and not with the face.
    let up = [0., 1., 0., 0., 1., 0., 0., 1., 0.];
    assert_eq!(import_painted(&fixture::glb_with(false, true, up, None)).unwrap().normals.len(), 9);
    for model in [&lamp, &bare, &round] {
        assert_eq!(decode_painted(&encode_painted(model, "a"), "a").as_ref(), Some(model));
    }
    let resealed = |change: &dyn Fn(&mut Painted)| {
        let mut wrong = round.clone();
        change(&mut wrong);
        decode_painted(&encode_painted(&wrong, "a"), "a")
    };
    assert!(resealed(&|m| m.normals.truncate(6)).is_none());
    assert!(resealed(&|m| m.normals[0][0] = f32::NAN).is_none());
    assert!(resealed(&|m| m.materials[0].alpha = 1.5).is_none());
    assert!(resealed(&|m| m.materials[0].glow_color[1] = -1.).is_none());
    assert!(resealed(&|m| m.materials[0].glow = Some(9)).is_none());
    // Skins tell the same two apart.
    let skin = |normals| {
        let mut skin = crate::skin::Skin::default();
        skin.append(&fixture::glb_with(true, true, normals, None), |_, c| c).unwrap();
        skin.rounded()
    };
    assert!(!skin(flat));
    assert!(skin(lean));
}

/// Expanded painted triangles with Meshwright trunk, branch, leaf and phase
/// weights in the same order, including reflected instances.
pub fn vegetation(bytes: &[u8]) -> Result<(Painted, Vec<[f32; 4]>), String> {
    let mut weights = vec![];
    let asset = Asset::read_document(bytes, None, Some(&mut weights), None)?;
    Ok((paint_nodes(asset, |_, _| {})?, weights))
}

#[test]
fn hiding_boxes_come_from_the_root_extras() {
    let glb = |extras: &str| {
        let mut json = format!(r#"{{"asset":{{"version":"2.0"}}{extras}}}"#).into_bytes();
        json.resize(json.len().next_multiple_of(4), b' ');
        let mut out = b"glTF".to_vec();
        for n in [2, 20 + json.len() as u32, json.len() as u32, 0x4e4f534a] {
            out.extend(n.to_le_bytes());
        }
        out.extend(json);
        out
    };
    let read = |hides: &str| hiding_boxes(&glb(&format!(r#","extras":{{"gamewright":{{"hides":{hides}}}}}"#)));
    assert_eq!(hiding_boxes(&glb("")), Ok(vec![]));
    assert_eq!(hiding_boxes(&glb(r#","extras":{"author":"x"}"#)), Ok(vec![]));
    let two = read(r#"[{"middle":[0,4,0],"size":[8,8,1.2]},{"middle":[1,2,3],"size":[1,1,1],"turn":30}]"#).unwrap();
    assert_eq!(two[0], HidingBox { middle: [0., 4., 0.], size: [8., 8., 1.2], turn: 0. });
    assert_eq!(two[1].turn, 30.);
    for wrong in [r#"[{"middle":[0,0,0],"size":[1,0,1]}]"#, r#"[{"middle":[0,0,0]}]"#,
                  r#"[{"middle":[0,0,0],"size":[1,1,1],"yaw":3}]"#, "7"] {
        assert!(read(wrong).unwrap_err().starts_with("hides"), "{wrong}");
    }
}
