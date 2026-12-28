//! CPU-side import of trusted rigid GLBs. No renderer or game dependencies.
//! Geometry and socket transforms are in scene space at the rest pose.
//! Material images stay encoded: the renderer decodes them.
pub mod animation;
pub mod morph;
pub mod motion;
mod inspection;
pub use inspection::inspect_glb;
mod wind;
pub use wind::author_wind;
pub mod cache;
pub mod dependencies;
pub mod detail;
pub mod fingerprint;
pub mod gltf_files;
pub mod package;
pub mod compact;
pub mod preview;
pub mod rigid;
mod thumbnail;
pub use thumbnail::{Picture, thumbnail, thumbnail_at, thumbnail_painted};
pub mod batch;
pub mod blockout;
pub mod zone_ground;
pub mod primitive;
pub mod queue;
pub mod residency;
pub mod region;
pub mod streaming;
pub mod travel;
pub mod skin;
use glam::{Mat3, Mat4, Vec3};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

pub struct Asset {
    pub roots: Vec<Node>,
    pub clips: Vec<String>,
    /// The textured materials that `Node::paints` refers to.
    pub materials: Vec<Material>,
    /// The images those materials name.
    pub textures: Vec<Texture>,
}
pub struct Node {
    pub name: String,
    pub world: Mat4,
    pub meshwright: Value,
    pub triangles: Vec<[Vertex; 3]>,
    /// For each triangle, its material in `Asset::materials`, if it has a textured one.
    pub paints: Vec<Option<u32>>,
    pub children: Vec<Node>,
}
#[derive(Clone, Copy)]
pub struct Vertex {
    pub position: Vec3,
    pub normal: Vec3,
    /// The material's base-colour factor times the vertex colour, linear.
    pub color: [f32; 4],
    /// First texture coordinate set, or zero without one.
    pub uv: [f32; 2],
    /// Unique secondary unwrap for overlay and AO.
    pub uv1: [f32; 2],
}
/// Whether a triangle was authored faceted: its three normals agree with each
/// other and with the face. A triangle too thin to have a face counts as faceted.
pub(crate) fn faceted(points: [Vec3; 3], normals: [Vec3; 3]) -> bool {
    const SAME: f32 = 0.9995;
    let Some(face) = (points[1] - points[0]).cross(points[2] - points[0]).try_normalize() else {
        return true;
    };
    normals.iter().all(|n| n.dot(normals[0]) > SAME && n.dot(face).abs() > SAME)
}
/// How a texture continues outside the unit square.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Wrap {
    #[default]
    Repeat,
    Mirror,
    Clamp,
}
/// An image as the GLB embeds it: PNG or JPEG bytes. Whether it holds sRGB colour
/// or plain numbers depends on the material field that names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Texture {
    pub bytes: Vec<u8>,
    /// Along u, then v.
    pub wrap: [Wrap; 2],
}
/// When a surface gives off its light.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GlowBy {
    #[default]
    Always,
    /// As much as the thing it belongs to is given where it is placed.
    Placement,
    /// As much as it is day.
    Day,
}
/// How a GLB material paints its triangles. The image fields index the textures
/// kept beside the materials.
#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    /// sRGB colour, multiplied with the vertex colour. Its alpha feeds `cutoff`.
    pub base: Option<u32>,
    /// Tangent-space normals with +Y up, tilted `normal_scale` times as far.
    pub normal: Option<u32>,
    pub normal_scale: f32,
    /// Roughness in green and metalness in blue, each multiplied by its factor.
    pub rough: Option<u32>,
    pub roughness: f32,
    pub metallic: f32,
    /// Occlusion in red, applied by `occlusion_strength` from 0 to 1.
    pub occlusion: Option<u32>,
    pub occlusion_strength: f32,
    pub occlusion_uv1: bool,
    /// Meshwright multiply_2x, stored in sRGB and sampled on TEXCOORD_1.
    pub overlay: Option<u32>,
    pub includes_occlusion: bool,
    /// Where the base image's alpha is below this, nothing is drawn. None draws
    /// every texel.
    pub cutoff: Option<f32>,
    /// Show the colour as it is, without light or shadow on it.
    pub unlit: bool,
    /// sRGB light the surface gives off, multiplied by `glow_color`.
    pub glow: Option<u32>,
    /// Linear light the surface gives off whatever falls on it: glTF's emissive
    /// factor times its strength. Black gives off none.
    pub glow_color: [f32; 3],
    /// From the material's extras, `"glow_by": "placement"` or `"day"`: a pane is dark until
    /// somebody lights it, and one seen from inside is as bright as the day.
    pub glow_by: GlowBy,
    /// From the material's extras, `"flow": [u, v]`: how many repeats a second its pictures run
    /// by themselves, as water does.
    pub flow: [f32; 2],
    /// See-through: the surface is mixed over what is behind it by the base
    /// image's alpha times `alpha`.
    pub blend: bool,
    pub alpha: f32,
}
impl Default for Material {
    fn default() -> Self {
        Self {
            base: None,
            normal: None,
            normal_scale: 1.,
            rough: None,
            roughness: 1.,
            metallic: 1.,
            occlusion: None,
            occlusion_strength: 1.,
            occlusion_uv1: false,
            overlay: None,
            includes_occlusion: false,
            cutoff: None,
            unlit: false,
            glow: None,
            glow_color: [0.; 3],
            glow_by: GlowBy::Always,
            flow: [0.; 2],
            blend: false,
            alpha: 1.,
        }
    }
}
impl Material {
    /// The four maps that shape how light falls on the surface, in a fixed order.
    pub fn images(&self) -> [Option<u32>; 4] {
        [self.base, self.normal, self.rough, self.occlusion]
    }
    /// Every image this material names: `images`, then glow and overlay.
    pub fn all_images(&self) -> [Option<u32>; 6] {
        [
            self.base,
            self.normal,
            self.rough,
            self.occlusion,
            self.glow,
            self.overlay,
        ]
    }
    /// Renumber the images after the textures moved `by` places down a longer list.
    pub fn shifted(mut self, by: u32) -> Self {
        for image in [
            &mut self.base,
            &mut self.normal,
            &mut self.rough,
            &mut self.occlusion,
            &mut self.glow,
            &mut self.overlay,
        ] {
            *image = image.map(|i| i + by);
        }
        self
    }
}
/// Collects the materials one GLB paints with and their images, each image once
/// per wrap mode.
#[derive(Default)]
pub(crate) struct Materials<'a> {
    external: HashMap<usize, Vec<u8>>,
    source: Vec<gltf::Texture<'a>>,
    pub(crate) list: Vec<Material>,
    pub(crate) textures: Vec<Texture>,
    seen: HashMap<(Option<usize>, bool, bool), Option<u32>>,
    images: HashMap<(usize, [Wrap; 2]), Option<u32>>,
}
impl<'a> Materials<'a> {
    fn new(doc: &'a gltf::Document) -> Self {
        Self {
            source: doc.textures().collect(),
            ..Default::default()
        }
    }
    /// The material of a primitive, whose images count only when it is `mapped`:
    /// when it has texture coordinates. A material with no usable image that
    /// neither glows nor is see-through gives none, and the primitive keeps its
    /// flat colour. An image is usable when it is an embedded PNG or JPEG read
    /// with UV0, or UV1 for the overlay and occlusion.
    pub(crate) fn of(
        &mut self,
        material: &gltf::Material,
        blob: &[u8],
        mapped: bool,
        second: bool,
    ) -> Result<Option<u32>, String> {
        let key = (material.index(), mapped, second);
        if let Some(&known) = self.seen.get(&key) {
            return Ok(known);
        }
        let pbr = material.pbr_metallic_roughness();
        let mut out = Material {
            roughness: pbr.roughness_factor(),
            metallic: pbr.metallic_factor(),
            unlit: material.unlit(),
            ..Default::default()
        };
        let strength = material.emissive_strength().unwrap_or(1.);
        let glow = material.emissive_factor().map(|v| v * strength);
        if glow.iter().all(|v| v.is_finite() && *v >= 0.) {
            out.glow_color = glow;
        }
        if mapped {
            if let Some(info) = pbr.base_color_texture() {
                out.base = self.image(info.texture(), info.tex_coord(), blob)?;
            }
            if let Some(info) = material.normal_texture() {
                out.normal = self.image(info.texture(), info.tex_coord(), blob)?;
                out.normal_scale = info.scale();
            }
            if let Some(info) = pbr.metallic_roughness_texture() {
                out.rough = self.image(info.texture(), info.tex_coord(), blob)?;
            }
            if let Some(info) = material.occlusion_texture() {
                out.occlusion_uv1 = info.tex_coord() == 1 && second;
                if info.tex_coord() == 0 || out.occlusion_uv1 {
                    out.occlusion = self.image(info.texture(), 0, blob)?;
                }
                out.occlusion_strength = info.strength();
            }
            if out.glow_color != [0.; 3]
                && let Some(info) = material.emissive_texture()
            {
                out.glow = self.image(info.texture(), info.tex_coord(), blob)?;
            }
        }
        if let Some(raw) = material.extras() {
            let extras: Value = serde_json::from_str(raw.get()).map_err(|e| e.to_string())?;
            out.glow_by = match extras["glow_by"].as_str() {
                Some("placement") => GlowBy::Placement,
                Some("day") => GlowBy::Day,
                None => GlowBy::Always,
                Some(other) => return Err(format!("glow_by {other} is not known")),
            };
            if !extras["flow"].is_null() {
                out.flow = serde_json::from_value(extras["flow"].clone()).map_err(|e| format!("flow: {e}"))?;
            }
            if let Some(meta) = extras.pointer("/meshwright/overlay") {
                if !mapped
                    || !second
                    || meta["texCoord"] != 1
                    || meta["blend"] != "multiply_2x"
                    || meta.get("version").is_some_and(|v| v != 1)
                {
                    return Err("expected Meshwright multiply_2x overlay and TEXCOORD_1".into());
                }
                let texture = meta["texture"]
                    .as_u64()
                    .and_then(|i| usize::try_from(i).ok())
                    .and_then(|i| self.source.get(i))
                    .cloned()
                    .ok_or("bad overlay texture index")?;
                out.overlay = Some(
                    self.image(texture, 0, blob)?
                        .ok_or("missing embedded overlay image")?,
                );
                out.includes_occlusion = meta["includes_occlusion"].as_bool().unwrap_or(false);
                if let Some(lit) = meta["lit"].as_bool() {
                    out.unlit = !lit;
                }
            }
        }
        // The mesh carries no alpha, so the factor's alpha travels with the material.
        let alpha = pbr.base_color_factor()[3];
        match material.alpha_mode() {
            gltf::material::AlphaMode::Opaque => {}
            gltf::material::AlphaMode::Mask => {
                if out.base.is_some() {
                    out.cutoff = Some(material.alpha_cutoff().unwrap_or(0.5) / alpha.max(1e-3));
                }
            }
            // Without an image a factor of one hides nothing behind it.
            gltf::material::AlphaMode::Blend => {
                if out.base.is_some() || alpha < 1. {
                    out.blend = true;
                    out.alpha = if alpha.is_finite() { alpha.clamp(0., 1.) } else { 1. };
                }
            }
        }
        let shown = out.all_images().iter().any(Option::is_some) || out.blend || out.glow_color != [0.; 3];
        let found = shown.then(|| {
            self.list.push(out);
            self.list.len() as u32 - 1
        });
        self.seen.insert(key, found);
        Ok(found)
    }
    fn image(
        &mut self,
        texture: gltf::Texture,
        coordinates: u32,
        blob: &[u8],
    ) -> Result<Option<u32>, String> {
        use gltf::texture::WrappingMode;
        if coordinates != 0 {
            return Ok(None);
        }
        let sampler = texture.sampler();
        let wrap = [sampler.wrap_s(), sampler.wrap_t()].map(|mode| match mode {
            WrappingMode::Repeat => Wrap::Repeat,
            WrappingMode::MirroredRepeat => Wrap::Mirror,
            WrappingMode::ClampToEdge => Wrap::Clamp,
        });
        let image = texture.source();
        let key = (image.index(), wrap);
        if let Some(&known) = self.images.get(&key) {
            return Ok(known);
        }
        let mut found = None;
        if let gltf::image::Source::View { view, mime_type } = image.source()
            && matches!(mime_type, "image/png" | "image/jpeg")
            && view.buffer().index() == 0
        {
            let bytes = blob
                .get(view.offset()..)
                .and_then(|rest| rest.get(..view.length()))
                .filter(|bytes| !bytes.is_empty())
                .ok_or("material image outside GLB")?;
            self.textures.push(Texture {
                bytes: bytes.to_vec(),
                wrap,
            });
            found = Some(self.textures.len() as u32 - 1);
        }
        if let Some(bytes) = self.external.get(&image.index()) {
            self.textures.push(Texture { bytes: bytes.clone(), wrap });
            found = Some(self.textures.len() as u32 - 1);
        }
        self.images.insert(key, found);
        Ok(found)
    }
}

impl Asset {
    /// Resolve a unique authored meshwright socket in asset space.
    pub fn socket(&self, name: &str) -> Result<Mat4, String> {
        let mut pose = None;
        let mut ambiguous = false;
        for root in &self.roots {
            root.visit(&mut |node| {
                if node.name == name
                    && node.meshwright["socket"] == true
                    && pose.replace(node.world).is_some()
                {
                    ambiguous = true;
                }
            });
        }
        if ambiguous {
            return Err(format!("ambiguous socket {name}"));
        }
        let pose = pose.ok_or_else(|| format!("missing socket {name}"))?;
        if !pose.is_finite() || !pose.inverse().is_finite() {
            return Err(format!("invalid socket {name}"));
        }
        Ok(pose)
    }
    pub fn from_glb(bytes: &[u8]) -> Result<Self, String> {
        Self::read_document(bytes, None, None, None)
    }

    /// Load a rigid GLB and its relative image URIs, confined to the project.
    pub fn from_path(root: &std::path::Path, source: &str) -> Result<Self, String> {
        let root = root
            .canonicalize()
            .map_err(|e| format!("{}: {e}", root.display()))?;
        let bytes = std::fs::read(gltf_files::resolve(&root, source)?)
            .map_err(|e| format!("{source}: {e}"))?;
        Self::read_document(&bytes, Some((&root, source)), None, None).map_err(|e| format!("{source}: {e}"))
    }

    fn read_document(
        bytes: &[u8],
        location: Option<(&std::path::Path, &str)>,
        mut wind: Option<&mut Vec<[f32; 4]>>,
        names: Option<&mut Vec<String>>,
    ) -> Result<Self, String> {
        let file = gltf::Gltf::from_slice(bytes).map_err(|e| e.to_string())?;
        let blob = file.blob.as_deref().ok_or("expected embedded GLB buffer")?;
        if file.buffers().len() != 1
            || file.buffers().any(|b| {
                !matches!(b.source(), gltf::buffer::Source::Bin) || b.length() > blob.len()
            })
        {
            return Err("expected one complete embedded buffer".into());
        }
        if file
            .views()
            .any(|v| v.offset().saturating_add(v.length()) > blob.len())
        {
            return Err("buffer view outside GLB".into());
        }
        let scene = file
            .default_scene()
            .or_else(|| file.scenes().next())
            .ok_or("missing scene")?;
        let mut seen = HashSet::new();
        let mut textures = Materials::new(&file);
        if let Some((root, source)) = location {
            for image in file.images() {
                if let gltf::image::Source::Uri { uri, .. } = image.source() {
                    let bytes = gltf_files::data(source, uri, &mut |name| {
                        std::fs::read(gltf_files::resolve(root, name)?)
                            .map_err(|e| format!("{name}: {e}"))
                    })?;
                    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n")
                        && !bytes.starts_with(&[255, 216, 255])
                    {
                        return Err(format!("{uri}: expected PNG or JPEG"));
                    }
                    textures.external.insert(image.index(), bytes);
                }
            }
        }
        let roots = scene
            .nodes()
            .map(|n| decode(n, blob, Mat4::IDENTITY, &mut seen, &mut textures, 0, &mut wind))
            .collect::<Result<Vec<_>, _>>()?;
        // Primitive order can differ from document order. Import drops
        // unused materials and splits mapped/unmapped variants.
        if let Some(names) = names {
            let labels: Vec<_> = file.materials().map(|m| m.name().unwrap_or_default()).collect();
            names.resize(textures.list.len(), String::new());
            for (&(source, _, _), &slot) in &textures.seen {
                if let (Some(source), Some(slot)) = (source, slot) {
                    names[slot as usize] = labels[source].to_owned();
                }
            }
        }
        let clips = file
            .animations()
            .map(|a| a.name().unwrap_or_default().to_owned())
            .collect();
        Ok(Self {
            roots,
            clips,
            materials: textures.list,
            textures: textures.textures,
        })
    }

    /// Compact JSON for agents, including attachment points even on empty nodes.
    pub fn inspect(&self) -> Value {
        let mut count = 0usize;
        let mut nodes = Vec::new();
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = -min;
        for root in &self.roots {
            root.visit(&mut |n|{
                count+=n.triangles.len();
                for v in n.triangles.iter().flatten(){
                    min=min.min(v.position);
                    max=max.max(v.position);
                }
                nodes.push(json!({"name":n.name,"triangles":n.triangles.len(),"origin":n.world.w_axis.truncate().to_array(),"meshwright":n.meshwright}));
            });
        }
        json!({"version":1,"triangles":count,"bounds":(count>0).then(||[min.to_array(),max.to_array()]),"clips":self.clips,"nodes":nodes})
    }
}
impl Node {
    pub fn visit(&self, f: &mut impl FnMut(&Node)) {
        f(self);
        for child in &self.children {
            child.visit(f);
        }
    }
}
fn decode(
    node: gltf::Node,
    blob: &[u8],
    parent: Mat4,
    seen: &mut HashSet<usize>,
    textures: &mut Materials,
    depth: usize,
    wind: &mut Option<&mut Vec<[f32; 4]>>,
) -> Result<Node, String> {
    let name = node.name().unwrap_or_default().to_owned();
    if depth > 128 || !seen.insert(node.index()) {
        return Err(format!("{name}: repeated node or excessive depth"));
    }
    if node.skin().is_some() {
        return Err(format!("{name}: skinned mesh unsupported"));
    }
    let world = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
    let basis = Mat3::from_mat4(world);
    let normals = basis.inverse().transpose();
    if !world.is_finite() || !normals.is_finite() {
        return Err(format!("{name}: invalid transform"));
    }
    let mut triangles = Vec::new();
    let mut paints = Vec::new();
    if let Some(mesh) = node.mesh() {
        for p in mesh.primitives() {
            // Shape keys are a skin's business. A rigid import takes the shape at rest.
            if p.mode() != gltf::mesh::Mode::Triangles {
                return Err(format!("{name}: expected triangles"));
            }
            let reader = p.reader(|_| Some(blob));
            let positions = reader
                .read_positions()
                .ok_or_else(|| format!("{name}: missing positions"))?;
            let mut ns = reader.read_normals();
            if p.get(&gltf::Semantic::Normals).is_some()
                && ns.as_ref().is_none_or(|n| n.len() != positions.len())
            {
                return Err(format!("{name}: invalid normals"));
            }
            let color = p.material().pbr_metallic_roughness().base_color_factor();
            let mut tint = reader.read_colors(0).map(|c| c.into_rgba_f32());
            let mut uvs = reader.read_tex_coords(0).map(|t| t.into_f32());
            let mut uv1 = reader.read_tex_coords(1).map(|t| t.into_f32());
            if uv1.as_ref().is_some_and(|it| it.len() != positions.len()) {
                return Err(format!("{name}: bad TEXCOORD_1 length"));
            }
            let paint = textures
                .of(&p.material(), blob, uvs.is_some(), uv1.is_some())
                .map_err(|e| format!("{name}: {e}"))?;
            let vertices: Vec<_> = positions
                .map(|point| Vertex {
                    position: world.transform_point3(point.into()),
                    normal: ns.as_mut().and_then(Iterator::next)
                        .map_or(Vec3::ZERO, |n| (normals * Vec3::from(n)).normalize()),
                    color: {
                        let rgba = tint.as_mut().and_then(Iterator::next).unwrap_or([1.; 4]);
                        std::array::from_fn(|i| color[i] * rgba[i])
                    },
                    uv1: uv1.as_mut().and_then(Iterator::next).unwrap_or_default(),
                    uv: uvs.as_mut().and_then(Iterator::next).unwrap_or([0.; 2]),
                })
                .collect();
            if vertices.iter().any(|v| {
                !v.position.is_finite()
                    || !v.normal.is_finite()
                    || !v.uv1.iter().all(|v| v.is_finite())
                    || !v.uv[0].is_finite()
                    || !v.uv[1].is_finite()
            }) {
                return Err(format!("{name}: invalid vertex"));
            }
            let indices: Vec<u32> = match reader.read_indices() {
                Some(i) => i.into_u32().collect(),
                None => (0..vertices.len() as u32).collect(),
            };
            let (faces, tail) = indices.as_chunks::<3>();
            if !tail.is_empty() || indices.iter().any(|&i| i as usize >= vertices.len()) {
                return Err(format!("{name}: invalid triangle indices"));
            }
            if let Some(output) = wind.as_deref_mut() {
                let attr = p.get(&gltf::Semantic::Extras("CUSTOM0".into()))
                    .ok_or_else(|| format!("{name}: missing _CUSTOM0, generate weights with gw import --wind INPUT.glb NEW.glb"))?;
                if attr.data_type() != gltf::accessor::DataType::F32
                    || attr.dimensions() != gltf::accessor::Dimensions::Vec4
                    || attr.count() != vertices.len()
                {
                    return Err(format!("{name}: invalid wind channel"));
                }
                let weights: Vec<_> = gltf::accessor::Iter::<[f32; 4]>::new(attr, |_| Some(blob))
                    .ok_or("invalid wind data")?.collect();
                if weights.len() != vertices.len() || weights.iter().flatten().any(|v| !v.is_finite()) {
                    return Err(format!("{name}: invalid wind weights"));
                }
                for face in faces {
                    let mut tri = face.map(|i| weights[i as usize]);
                    if basis.determinant() < 0. { tri.swap(1, 2); }
                    output.extend(tri);
                }
            }
            for face in faces {
                let mut tri = face.map(|i| vertices[i as usize]);
                if basis.determinant() < 0. {
                    tri.swap(1, 2);
                }
                // glTF without NORMAL uses flat shading, even for shared vertices.
                if ns.is_none() {
                    let [a, b, c] = tri.map(|v| v.position);
                    let face = (b - a).cross(c - a).try_normalize().unwrap_or(Vec3::Y);
                    for v in &mut tri {
                        v.normal = face;
                    }
                }
                triangles.push(tri);
                paints.push(paint);
            }
        }
    }
    let extras: Value = match node.extras() {
        Some(raw) => serde_json::from_str(raw.get()).map_err(|e| e.to_string())?,
        None => Value::Null,
    };
    let children = node
        .children()
        .map(|n| decode(n, blob, world, seen, textures, depth + 1, wind))
        .collect::<Result<_, _>>()?;
    Ok(Node {
        name,
        world,
        meshwright: extras["meshwright"].clone(),
        triangles,
        paints,
        children,
    })
}

/// Small GLBs for tests: one triangle drawn three times. First with every kind of
/// map, a cutout and a base image that clamps and mirrors, then with flat colour,
/// then with the same image repeating as its only map.
#[cfg(test)]
pub(crate) mod fixture {
    use serde_json::json;
    pub(crate) const IMAGE: &[u8] = b"fakepng!";
    pub(crate) fn glb(skinned: bool) -> Vec<u8> {
        glb_with(skinned, true, [0., 0., 1., 0., 0., 1., 0., 0., 1.], None)
    }
    /// The same triangles with other normals, with or without texture
    /// coordinates, and with other materials for the three primitives.
    pub(crate) fn glb_with(
        skinned: bool,
        mapped: bool,
        normals: [f32; 9],
        materials: Option<serde_json::Value>,
    ) -> Vec<u8> {
        let mut bin = Vec::new();
        let floats = |bin: &mut Vec<u8>, values: &[f32]| {
            bin.extend(values.iter().flat_map(|v| v.to_le_bytes()))
        };
        floats(&mut bin, &[0., 0., 0., 1., 0., 0., 0., 1., 0.]);
        floats(&mut bin, &normals);
        floats(&mut bin, &[0., 0., 1., 0., 0., 1.]);
        bin.extend(IMAGE);
        bin.extend([0u8; 24]);
        floats(&mut bin, &[1., 0., 0., 0., 1., 0., 0., 0., 1., 0., 0., 0.]);
        bin.extend([0u32, 1, 2].iter().flat_map(|v| v.to_le_bytes()));
        floats(&mut bin, &glam::Mat4::IDENTITY.to_cols_array());
        let mut attributes = json!({"POSITION": 0, "NORMAL": 1});
        if mapped {
            attributes["TEXCOORD_0"] = json!(2);
        }
        if skinned {
            attributes["JOINTS_0"] = json!(3);
            attributes["WEIGHTS_0"] = json!(4);
        }
        let primitive = |material: u32| {
            let mut p = json!({"attributes": attributes, "material": material});
            if skinned {
                p["indices"] = json!(5);
            }
            p
        };
        let mut doc = json!({
            "asset": {"version": "2.0"},
            "scene": 0,
            "scenes": [{"nodes": [0]}],
            "nodes": [{"mesh": 0}],
            "meshes": [{"primitives": [primitive(0), primitive(1), primitive(2)]}],
            "materials": [
                {
                    "pbrMetallicRoughness": {
                        "baseColorTexture": {"index": 0},
                        "baseColorFactor": [0.5, 1., 1., 0.5],
                        "metallicRoughnessTexture": {"index": 0},
                        "roughnessFactor": 0.4,
                        "metallicFactor": 0.2
                    },
                    "normalTexture": {"index": 1, "scale": 2.},
                    "occlusionTexture": {"index": 0, "strength": 0.5},
                    "alphaMode": "MASK",
                    "alphaCutoff": 0.25,
                    "extensions": {"KHR_materials_unlit": {}}
                },
                {"pbrMetallicRoughness": {"baseColorFactor": [1., 0., 0., 1.]}},
                {"pbrMetallicRoughness": {"baseColorTexture": {"index": 1}}}
            ],
            "textures": [{"source": 0, "sampler": 0}, {"source": 0}],
            "samplers": [{"wrapS": 33071, "wrapT": 33648}],
            "images": [{"bufferView": 3, "mimeType": "image/png"}],
            "accessors": [
                {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0., 0., 0.], "max": [1., 1., 0.]},
                {"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3"},
                {"bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC2"},
                {"bufferView": 4, "componentType": 5123, "count": 3, "type": "VEC4"},
                {"bufferView": 5, "componentType": 5126, "count": 3, "type": "VEC4"},
                {"bufferView": 6, "componentType": 5125, "count": 3, "type": "SCALAR"},
                {"bufferView": 7, "componentType": 5126, "count": 1, "type": "MAT4"}
            ],
            "bufferViews": [
                {"buffer": 0, "byteOffset": 0, "byteLength": 36},
                {"buffer": 0, "byteOffset": 36, "byteLength": 36},
                {"buffer": 0, "byteOffset": 72, "byteLength": 24},
                {"buffer": 0, "byteOffset": 96, "byteLength": 8},
                {"buffer": 0, "byteOffset": 104, "byteLength": 24},
                {"buffer": 0, "byteOffset": 128, "byteLength": 48},
                {"buffer": 0, "byteOffset": 176, "byteLength": 12},
                {"buffer": 0, "byteOffset": 188, "byteLength": 64}
            ],
            "buffers": [{"byteLength": bin.len()}],
            "extensionsUsed": ["KHR_materials_unlit"]
        });
        if let Some(materials) = materials {
            doc["materials"] = materials;
            doc["extensionsUsed"] = json!(["KHR_materials_emissive_strength"]);
        }
        if skinned {
            doc["scenes"][0]["nodes"] = json!([0, 1]);
            doc["nodes"] = json!([{"mesh": 0, "skin": 0}, {"name": "root"}]);
            doc["skins"] = json!([{"joints": [1], "inverseBindMatrices": 6}]);
        }
        let mut text = doc.to_string().into_bytes();
        while !text.len().is_multiple_of(4) {
            text.push(b' ');
        }
        let mut out = Vec::new();
        out.extend(b"glTF");
        out.extend(2u32.to_le_bytes());
        out.extend((28 + text.len() as u32 + bin.len() as u32).to_le_bytes());
        out.extend((text.len() as u32).to_le_bytes());
        out.extend(b"JSON");
        out.extend(text);
        out.extend((bin.len() as u32).to_le_bytes());
        out.extend(b"BIN\0");
        out.extend(bin);
        out
    }
}
