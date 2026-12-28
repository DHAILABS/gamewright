//! Add missing vegetation weights without round-tripping through a geometry exporter.
use glam::{Mat4, Vec3};
use gltf::binary::Glb;
use serde_json::{Value, json};
use std::collections::HashSet;

struct Part {
    node: usize,
    mesh: usize,
    primitive: usize,
    name: String,
    positions: Vec<Vec3>,
}

/// Append float VEC4 _CUSTOM0 streams to rigid, self-contained GLBs. Existing
/// channels are preserved. The default scene is interpreted as one Y-up plant.
pub fn author_wind(bytes: &[u8]) -> Result<Vec<u8>, String> {
    // Use the same transform, index, buffer and scene validation as the renderer.
    crate::Asset::from_glb(bytes)?;
    let file = gltf::Gltf::from_slice(bytes).map_err(|e| e.to_string())?;
    let scene = file
        .default_scene()
        .or_else(|| file.scenes().next())
        .ok_or("missing scene")?;
    let mut nodes: Vec<_> = scene.nodes().map(|n| (n, Mat4::IDENTITY)).collect();
    let mut parts = vec![];
    let mut lo = Vec3::splat(f32::INFINITY);
    let mut hi = -lo;
    while let Some((node, parent)) = nodes.pop() {
        let world = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
        nodes.extend(node.children().map(|n| (n, world)));
        let Some(mesh) = node.mesh() else { continue };
        for p in mesh.primitives() {
            let reader = p.reader(|_| file.blob.as_deref());
            let mut positions = vec![];
            for xyz in reader.read_positions().ok_or("missing positions")? {
                let v = world.transform_point3(Vec3::from_array(xyz));
                if !v.is_finite() {
                    return Err("non-finite plant position".into());
                }
                lo = lo.min(v);
                hi = hi.max(v);
                positions.push(v);
            }
            let name = [node.name(), mesh.name(), p.material().name()]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase();
            parts.push(Part {
                node: node.index(),
                mesh: mesh.index(),
                primitive: p.index(),
                name,
                positions,
            });
        }
    }
    if parts.is_empty() {
        return Err("empty plant".into());
    }
    let mut glb = Glb::from_slice(bytes).map_err(|e| e.to_string())?;
    let mut doc: Value = serde_json::from_slice(&glb.json).map_err(|e| e.to_string())?;
    let bin = glb.bin.as_mut().ok_or("missing binary chunk")?.to_mut();
    let originals = doc["meshes"].clone();
    let mut used = HashSet::new();
    let mut added = false;
    let height = (hi.y - lo.y).max(1e-6);
    // Root centre at the base, even for a lopsided or translated canopy.
    let mut min = hi;
    let mut max = lo;
    for v in parts
        .iter()
        .flat_map(|p| &p.positions)
        .filter(|v| v.y <= lo.y + 0.03 * height)
    {
        min = min.min(*v);
        max = max.max(*v);
    }
    let root = (min + max) * 0.5;
    let radius = parts
        .iter()
        .flat_map(|p| &p.positions)
        .map(|p| (Vec3::new(p.x, root.y, p.z) - root).length())
        .fold(1e-6_f32, f32::max);
    for part in parts {
        let i = part.primitive;
        if i == 0 && !used.insert(part.mesh) {
            // Different placements may have different heights and part names.
            // Duplicate only the mesh descriptor, preserving all original accessors.
            let meshes = doc["meshes"].as_array_mut().ok_or("missing meshes")?;
            let index = meshes.len();
            meshes.push(originals[part.mesh].clone());
            doc["nodes"][part.node]["mesh"] = json!(index);
        }
        let mesh = doc["nodes"][part.node]["mesh"]
            .as_u64()
            .ok_or("missing node mesh")? as usize;
        if !doc["meshes"][mesh]["primitives"][i]["attributes"]["_CUSTOM0"].is_null() {
            continue;
        }
        added = true;
        let named = |words: &[&str]| words.iter().any(|word| part.name.contains(word));
        let leaf = named(&[
            "leaf", "leav", "needle", "frond", "foliage", "canopy", "grass", "petal",
        ]);
        let trunk = !leaf && named(&["bark", "trunk", "root", "stem", "wood"]);
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let offset = bin.len();
        for v in &part.positions {
            let h = ((v.y - lo.y) / height).clamp(0., 1.);
            let radial = ((Vec3::new(v.x, root.y, v.z) - root).length() / radius).min(1.);
            let branch = if trunk { 0. } else { h.sqrt() * radial };
            let flutter = if leaf {
                h.sqrt()
            } else {
                branch * radial * 0.5
            };
            let phase = ((*v - root).dot(Vec3::new(0.31, 0.19, 0.43)) / height).rem_euclid(1.);
            for channel in [h * h, branch, flutter, phase] {
                bin.extend(channel.to_le_bytes());
            }
        }
        let views = doc["bufferViews"]
            .as_array_mut()
            .ok_or("missing buffer views")?;
        let view = views.len();
        views.push(
            json!({"buffer":0,"byteOffset":offset,"byteLength":bin.len()-offset,"target":34962}),
        );
        let accessors = doc["accessors"].as_array_mut().ok_or("missing accessors")?;
        let accessor = accessors.len();
        accessors.push(json!({"bufferView":view,"componentType":5126,"count":part.positions.len(),"type":"VEC4"}));
        doc["meshes"][mesh]["primitives"][i]["attributes"]["_CUSTOM0"] = json!(accessor);
    }
    if !added {
        crate::rigid::vegetation(bytes)?;
        return Ok(bytes.to_vec());
    }
    doc["buffers"][0]["byteLength"] = json!(bin.len());
    glb.json = serde_json::to_vec(&doc).map_err(|e| e.to_string())?.into();
    let out = glb.to_vec().map_err(|e| e.to_string())?;
    crate::rigid::vegetation(&out)?;
    Ok(out)
}

#[test]
fn weighted_instances_keep_geometry_and_materials() {
    let bytes = crate::fixture::glb(false);
    let mut glb = Glb::from_slice(&bytes).unwrap();
    let mut doc: Value = serde_json::from_slice(&glb.json).unwrap();
    doc["nodes"] = json!([{"mesh":0,"name":"oak_bark"},
        {"mesh":0,"name":"leaves","translation":[0.,2.,0.]}]);
    doc["scenes"][0]["nodes"] = json!([0, 1]);
    glb.json = serde_json::to_vec(&doc).unwrap().into();
    let input = glb.to_vec().unwrap();
    let out = author_wind(&input).unwrap();
    let (model, weights) = crate::rigid::vegetation(&out).unwrap();
    assert_eq!(crate::rigid::import_painted(&input).unwrap(), model);
    assert_eq!(weights.len(), 18);
    assert_eq!(weights[0][..3], [0.; 3]);
    assert!(weights.iter().flatten().all(|x| (0.0..=1.).contains(x)));
    assert!(weights[..9].iter().all(|v| v[1] == 0. && v[2] == 0.));
    assert!(weights[9..].iter().all(|v| v[2] > 0.));
    assert_eq!(author_wind(&out).unwrap(), out);
    assert!(author_wind(&crate::fixture::glb(true)).is_err());
}
