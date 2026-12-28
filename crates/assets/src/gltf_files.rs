//! Project-local resources referenced by a glTF or GLB document.
use base64::{Engine, engine::general_purpose::STANDARD};
use gltf::binary::{Glb, Header};
use percent_encoding::percent_decode_str;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

/// Require a regular file under the canonical project root, including after
/// resolving symbolic links. All returned paths are local.
pub fn resolve(root: &Path, name: &str) -> Result<PathBuf, String> {
    if Path::new(name).has_root() {
        return Err("expected a project-relative source".into());
    }
    let path = root
        .join(name)
        .canonicalize()
        .map_err(|e| format!("{name}: {e}"))?;
    if !path.starts_with(root) || !path.is_file() {
        return Err(format!("source must be a file inside project: {name}"));
    }
    Ok(path)
}

pub(crate) fn external(source: &str, uri: &str) -> Result<String, String> {
    let name = percent_decode_str(uri)
        .decode_utf8()
        .map_err(|e| e.to_string())?;
    if name.is_empty()
        || name.starts_with('/')
        || name.contains([':', '\\', '\0'])
        || uri.contains(['?', '#'])
    {
        return Err("expected relative file URI without query or fragment".into());
    }
    let base = Path::new(source).parent().ok_or("invalid document name")?;
    Ok(base
        .join(name.as_ref())
        .to_str()
        .ok_or("non-UTF8 path")?
        // Names inside a document have forward slashes on every system.
        .replace(std::path::MAIN_SEPARATOR, "/"))
}

type Document<'a> = (Value, Option<std::borrow::Cow<'a, [u8]>>);
fn document(bytes: &[u8]) -> Result<Document<'_>, String> {
    let (raw, bin) = if bytes.starts_with(b"glTF") {
        if bytes.len() < 12
            || u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize != bytes.len()
        {
            return Err("inconsistent GLB length".into());
        }
        let glb = Glb::from_slice(bytes).map_err(|e| e.to_string())?;
        (glb.json, glb.bin)
    } else {
        (std::borrow::Cow::Borrowed(bytes), None)
    };
    let doc: Value = serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
    if doc["asset"]["version"] != "2.0" {
        return Err("expected glTF 2.0".into());
    }
    Ok((doc, bin))
}

/// Map document roles to paths relative to the project. Embedded data is
/// covered by hashing the document itself.
pub fn references(source: &str, bytes: &[u8]) -> Result<BTreeMap<String, String>, String> {
    let (doc, _) = document(bytes)?;
    let mut inputs = BTreeMap::new();
    for role in ["buffers", "images"] {
        let Some(resources) = doc.get(role) else {
            continue;
        };
        for (i, resource) in resources
            .as_array()
            .ok_or("expected resource list")?
            .iter()
            .enumerate()
        {
            if let Some(uri) = resource.get("uri") {
                let uri = uri.as_str().ok_or("expected URI")?;
                if !uri.starts_with("data:") {
                    inputs.insert(format!("{role}/{i}"), external(source, uri)?);
                }
            }
        }
    }
    Ok(inputs)
}

pub(crate) fn embedded(url: &str) -> Result<Vec<u8>, String> {
    let (meta, payload) = url.split_once(',').ok_or("missing data URI payload")?;
    let bytes = percent_decode_str(payload).collect::<Vec<_>>();
    if meta.ends_with(";base64") {
        STANDARD.decode(bytes).map_err(|e| e.to_string())
    } else {
        Ok(bytes)
    }
}

pub(crate) fn data(
    source: &str,
    uri: &str,
    read: &mut impl FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<Vec<u8>, String> {
    if let Some(url) = uri.strip_prefix("data:") {
        embedded(url)
    } else {
        read(&external(source, uri).map_err(|e| format!("{uri}: {e}"))?)
    }
}
fn append(blob: &mut Vec<u8>, bytes: &[u8]) -> Result<usize, String> {
    let at = blob.len().next_multiple_of(4);
    if at.saturating_add(bytes.len()) > u32::MAX as usize {
        return Err("GLB too large".into());
    }
    blob.resize(at, 0);
    blob.extend_from_slice(bytes);
    Ok(at)
}
fn size(value: &Value) -> Result<usize, String> {
    value
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| "expected byte count".into())
}

/// Rebase core buffer views and embed local PNG and JPEG images. Preserve
/// material, rig, animation, node and extras records in the source JSON.
pub fn bundle(
    source: &str,
    bytes: &[u8],
    mut read: impl FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<Vec<u8>, String> {
    let (mut doc, mut bin) = document(bytes)?;
    // A meshless scene (an empty LOD) needs no buffers to bundle.
    if ["buffers", "meshes", "images"].iter().all(|&key| {
        doc.get(key).is_none_or(|value| value.as_array().is_some_and(Vec::is_empty))
    }) {
        gltf::Gltf::from_slice(bytes).map_err(|e| e.to_string())?;
        let glb = Glb {
            header: Header { magic: *b"glTF", version: 2, length: 0 },
            json: serde_json::to_vec(&doc).map_err(|e| e.to_string())?.into(),
            bin: None,
        };
        return glb.to_vec().map_err(|e| e.to_string());
    }
    let mut blob = vec![];
    let mut locations = vec![];
    for (i, buffer) in doc["buffers"]
        .as_array()
        .ok_or("missing buffers")?
        .iter()
        .enumerate()
    {
        let bytes = match buffer.get("uri") {
            Some(uri) => data(source, uri.as_str().ok_or("invalid buffer URI")?, &mut read)?.into(),
            None if i == 0 => bin.take().ok_or("missing binary payload")?,
            _ => return Err("missing external buffer URI".into()),
        };
        let n = size(&buffer["byteLength"])?;
        let part = bytes.get(..n).ok_or("truncated buffer")?;
        locations.push((append(&mut blob, part)?, n));
    }
    let mut views = doc
        .as_object_mut()
        .unwrap()
        .remove("bufferViews")
        .unwrap_or_else(|| json!([]));
    let list = views.as_array_mut().ok_or("invalid buffer views")?;
    for view in list.iter_mut() {
        if !view["extensions"]["EXT_meshopt_compression"].is_null() {
            return Err("compressed buffer offsets require prior decompression".into());
        }
        let &(base, n) = locations
            .get(size(&view["buffer"])?)
            .ok_or("unknown buffer")?;
        let offset = view.get("byteOffset").map(size).transpose()?.unwrap_or(0);
        if offset
            .checked_add(size(&view["byteLength"])?)
            .is_none_or(|end| end > n)
        {
            return Err("buffer view exceeds source buffer".into());
        }
        view["buffer"] = json!(0);
        view["byteOffset"] = json!(base + offset);
    }
    if let Some(images) = doc.get_mut("images") {
        for image in images.as_array_mut().ok_or("invalid images")? {
            let Some(uri) = image.get("uri") else {
                continue;
            };
            if image.get("bufferView").is_some() {
                return Err("image declares both a URI and buffer view".into());
            }
            let bytes = data(source, uri.as_str().ok_or("invalid image URI")?, &mut read)?;
            let mime = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                "image/png"
            } else if bytes.starts_with(&[255, 216, 255]) {
                "image/jpeg"
            } else {
                return Err("expected PNG or JPEG image".into());
            };
            if image.get("mimeType").is_some_and(|v| v != mime) {
                return Err("image type disagrees with content".into());
            }
            let offset = append(&mut blob, &bytes)?;
            image.as_object_mut().unwrap().remove("uri");
            image["mimeType"] = json!(mime);
            image["bufferView"] = json!(list.len());
            list.push(json!({"buffer":0,"byteOffset":offset,"byteLength":bytes.len()}));
        }
    }
    doc["bufferViews"] = views;
    doc["buffers"] = json!([{"byteLength":blob.len()}]);
    let json = serde_json::to_vec(&doc).map_err(|e| e.to_string())?;
    if json.len() as u64 + blob.len() as u64 + 34 > u32::MAX as u64 {
        return Err("GLB too large".into());
    }
    let glb = Glb {
        header: Header {
            magic: *b"glTF",
            version: 2,
            length: 0,
        },
        json: json.into(),
        bin: Some(blob.into()),
    };
    let packed = glb.to_vec().map_err(|e| e.to_string())?;
    gltf::Gltf::from_slice(&packed).map_err(|e| e.to_string())?;
    Ok(packed)
}

#[test]
fn external_and_embedded_sources_are_rebased() {
    let doc = json!({"asset":{"version":"2.0"},"buffers":[
        {"uri":"data:application/octet-stream;base64,AQID","byteLength":3},
        {"uri":"mesh%20one.bin","byteLength":5}
    ],"bufferViews":[{"buffer":0,"byteLength":3},{"buffer":1,"byteOffset":1,"byteLength":4}],
    "images":[{"uri":"../maps/rock.png"}],"extras":{"origin":"fixture"}});
    let raw = serde_json::to_vec(&doc).unwrap();
    let name = "models/hut.gltf";
    let refs = references(name, &raw).unwrap();
    assert_eq!(refs.len(), 2);
    assert_eq!(refs["buffers/1"], "models/mesh one.bin");
    let packed = bundle(name, &raw, |path| match path {
        "models/mesh one.bin" => Ok(vec![4, 5, 6, 7, 8]),
        "models/../maps/rock.png" => Ok(b"\x89PNG\r\n\x1a\n".to_vec()),
        _ => panic!("unexpected {path}"),
    })
    .unwrap();
    assert!(references(name, &packed).unwrap().is_empty());
    let (value, blob) = document(&packed).unwrap();
    assert_eq!(&blob.unwrap()[..9], &[1, 2, 3, 0, 4, 5, 6, 7, 8]);
    assert_eq!(value["bufferViews"][1]["byteOffset"], 5);
    assert_eq!(value["bufferViews"][2]["byteOffset"], 12);
    assert_eq!(value["images"][0]["mimeType"], "image/png");
    assert_eq!(value["extras"]["origin"], "fixture");
}
#[test]
fn cannot_bleed_into_next_buffer_or_read_network() {
    for uri in [
        "%2Ftmp/file",
        "file:///etc/hosts",
        "https://example.org/a",
        "a%00b",
        "c:%5Ctemp",
    ] {
        assert!(external("hut.gltf", uri).is_err());
    }
    let raw=br#"{"asset":{"version":"2.0"},"buffers":[{"uri":"a","byteLength":3},{"uri":"b","byteLength":5}],"bufferViews":[{"buffer":0,"byteLength":4}]}"#;
    assert!(
        bundle("a.gltf", raw, |_| Ok(vec![1; 5]))
            .unwrap_err()
            .contains("exceeds")
    );
    assert!(
        bundle("a.gltf", raw, |_| Ok(vec![1; 2]))
            .unwrap_err()
            .contains("truncated")
    );
}

#[test]
fn reject_incomplete_document() {
    assert!(references("model.glb", b"glTF").is_err());
    assert!(references("model.glb", b"glTF\x02\x00\x00\x00\x00\x00\x00\x00").is_err());
}
