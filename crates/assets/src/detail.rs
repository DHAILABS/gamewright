//! Optional, versioned level sidecars. Geometry stays in individually loadable
//! GLBs. Distances, camera selection and fitted motion are runtime concerns.
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    io::Read,
    path::{Component, Path, PathBuf},
};
type Result<T> = std::result::Result<T, String>;

#[derive(Deserialize)]
struct Document {
    version: u32,
    asset_id: String,
    units: String,
    up: String,
    origin: [f32; 3],
    source_sha256: String,
    resolved_sha256: String,
    appearance_key: Option<String>,
    levels: Vec<Level>,
}
#[derive(Deserialize)]
struct Source {
    uri: String,
    sha256: String,
    file_bytes: u64,
    requires: Vec<String>,
}
#[derive(Deserialize)]
struct Level {
    id: String,
    #[serde(flatten)]
    source: Source,
    texture_free: Option<Source>,
    triangles: u64,
    vertices: u64,
    decoded_bytes: u64,
    decoded_texture_bytes: u64,
    bounds: Bounds,
    fit: String,
    appearance_key: Option<String>,
    rig: Option<Rig>,
}
#[derive(Deserialize)]
struct Bounds {
    min: [f32; 3],
    max: [f32; 3],
}
#[derive(Deserialize)]
struct Rig {
    joint_count: usize,
    hierarchy_sha256: String,
    bind_sha256: String,
}

pub struct Manifest {
    root: PathBuf,
    doc: Document,
}
/// Only created after compatibility and path checks. Read and hash in the worker.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Representation {
    path: PathBuf,
    digest: String,
    bytes: u64,
    decoded: u64,
    images: u64,
    triangles: u64,
    role: String,
    fit: Option<String>,
    joints: Option<usize>,
    rgb: bool,
}
fn digest(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}
fn read(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let f = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut data = Vec::new();
    f.take(limit + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    if data.len() as u64 > limit {
        return Err("detail input exceeded byte limit".into());
    }
    Ok(data)
}
impl Manifest {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().canonicalize().map_err(|e| e.to_string())?;
        let doc: Document =
            serde_json::from_slice(&read(&path, 4 << 20)?).map_err(|e| e.to_string())?;
        if doc.version != 1
            || doc.asset_id.is_empty()
            || doc.units != "m"
            || doc.up != "Y"
            || !doc.origin.iter().all(|v| v.is_finite())
            || !digest(&doc.source_sha256)
            || !digest(&doc.resolved_sha256)
            || doc.levels.len() > 32
            || !doc.levels.iter().any(|l| l.id == "close")
        {
            return Err("unsupported v1 manifest, coordinates or source".into());
        }
        let mut ids = std::collections::BTreeSet::new();
        if !doc.levels.iter().all(|l| ids.insert(l.id.as_str())) {
            return Err("duplicate detail role".into());
        }
        Ok(Self {
            root: path.parent().ok_or("manifest root")?.to_path_buf(),
            doc,
        })
    }
    pub fn asset_id(&self) -> &str {
        &self.doc.asset_id
    }
    pub fn origin(&self) -> [f32; 3] {
        self.doc.origin
    }
    pub fn appearance_key(&self) -> Option<&str> {
        self.doc.appearance_key.as_deref()
    }
    /// Callers keep their last good level on any error. A requested fitted
    /// appearance must match both the document and the selected level.
    pub fn select(
        &self,
        id: &str,
        compact: bool,
        appearance: Option<&str>,
    ) -> Result<Representation> {
        let l = self
            .doc
            .levels
            .iter()
            .find(|l| l.id == id)
            .ok_or("missing detail role")?;
        if self.appearance_key() != appearance
            || l.appearance_key.as_deref() != appearance
            || !matches!(
                (l.fit.as_str(), appearance),
                ("none", None) | ("baked", Some(_))
            )
        {
            return Err("fitted appearance mismatch or unsupported live mapping".into());
        }
        let joints = match (&l.rig, appearance) {
            (Some(r), Some(k))
                if !k.is_empty()
                    && r.joint_count > 0
                    && digest(&r.hierarchy_sha256)
                    && digest(&r.bind_sha256) =>
            {
                Some(r.joint_count)
            }
            (None, None) => None,
            _ => return Err("invalid fitted rig".into()),
        };
        let rgb = compact && l.texture_free.is_some();
        let f = if rgb {
            l.texture_free.as_ref().unwrap()
        } else {
            &l.source
        };
        if !f.requires.iter().all(|s| match s.as_str() {
            "vertex_colour" => true,
            "painted-base" => !compact,
            "skin4" | "uv1_vertex_colour" => joints.is_some(),
            _ => false,
        }) {
            return Err("unsupported material or rig requirement".into());
        }
        let path = Path::new(&f.uri);
        if f.uri.contains('\\')
            || path.extension().and_then(|s| s.to_str()) != Some("glb")
            || !path.components().all(|c| matches!(c, Component::Normal(_)))
        {
            return Err("invalid relative level URI".into());
        }
        let path = self
            .root
            .join(path)
            .canonicalize()
            .map_err(|e| e.to_string())?;
        if !path.starts_with(&self.root)
            || !digest(&f.sha256)
            || f.file_bytes == 0
            || f.file_bytes > 512 << 20
            || l.decoded_bytes > 1 << 30
            || l.decoded_texture_bytes > 1 << 30
            || !(1..=16_000_000).contains(&l.vertices)
            || !(1..=16_000_000).contains(&l.triangles)
            || !(0..3).all(|i| {
                l.bounds.min[i].is_finite()
                    && l.bounds.max[i].is_finite()
                    && l.bounds.min[i] <= l.bounds.max[i]
            })
        {
            return Err("invalid detail path, bounds or size".into());
        }
        Ok(Representation {
            path,
            digest: f.sha256.to_ascii_lowercase(),
            bytes: f.file_bytes,
            decoded: l.decoded_bytes,
            images: if rgb { 0 } else { l.decoded_texture_bytes },
            triangles: l.triangles,
            role: id.to_owned(),
            fit: appearance.map(str::to_owned),
            joints,
            rgb,
        })
    }
}

impl Representation {
    pub fn id(&self) -> &str {
        &self.digest
    }
    pub fn level(&self) -> &str {
        &self.role
    }
    pub fn texture_free(&self) -> bool {
        self.rgb
    }
    pub fn file_bytes(&self) -> u64 {
        self.bytes
    }
    pub fn triangles(&self) -> u64 {
        self.triangles
    }
    pub fn texture_bytes(&self) -> u64 {
        self.images
    }
    /// The rigid importer expands indices into pos/RGB, normals and UV streams.
    pub fn rigid_budget(&self) -> Result<(u64, u64)> {
        if self.joints.is_some() {
            return Err("expected a rigid representation".into());
        }
        let expanded = self.triangles * 3 * 56;
        let gpu = expanded + self.images;
        Ok((2 * self.bytes + self.decoded + expanded + self.images, gpu))
    }
    pub fn read(&self) -> Result<Vec<u8>> {
        let data = read(&self.path, self.bytes)?;
        if data.len() as u64 != self.bytes || format!("{:x}", Sha256::digest(&data)) != self.digest
        {
            return Err(format!("detail size or hash mismatch for {}", self.role));
        }
        Ok(data)
    }
    pub fn rigid(&self) -> Result<crate::rigid::Painted> {
        self.rigid_budget()?;
        let a = crate::rigid::import_painted(&self.read()?)?;
        if a.mesh.len() as u64 != self.triangles * 3 || (self.rgb && !a.textures.is_empty()) {
            return Err("rigid payload differs from manifest".into());
        }
        Ok(a)
    }
    pub fn fitted(&self, appearance: &str) -> Result<crate::skin::Skin> {
        if self.fit.as_deref() != Some(appearance) {
            return Err("stale appearance".into());
        }
        let mut skin = crate::skin::Skin::default();
        skin.append(&self.read()?, |_, rgb| rgb)?;
        if Some(skin.joint_names().len()) != self.joints
            || skin.indices.len() as u64 != self.triangles * 3
        {
            return Err("fitted payload differs from manifest".into());
        }
        Ok(skin)
    }
}

#[test]
fn cannot_escape_or_substitute_content() {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let n = std::fs::metadata(&src).unwrap().len();
    let mut r = Representation {
        path: src,
        digest: "0".repeat(64),
        bytes: n,
        decoded: 0,
        images: 0,
        triangles: 1,
        role: "mid".into(),
        fit: None,
        joints: None,
        rgb: false,
    };
    assert!(r.read().is_err());
    r.bytes = n - 1;
    assert!(r.read().is_err());
    assert!(r.fitted("missing").is_err());
}
