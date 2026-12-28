//! Content-addressed asset distribution. Opening the package pins a complete
//! generation. Publishing another generation never invalidates a reader.
use crate::{cache, dependencies::Graph};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

type Names = BTreeMap<String, String>;
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub kind: String,
    pub recipe: String,
    pub children: Names,
    pub files: Names,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Index {
    version: u32,
    nodes: BTreeMap<String, Entry>,
}
pub struct Package {
    root: PathBuf,
    pub generation: String,
    index: Index,
}
/// The SHA-256 of some bytes, as packages write it.
pub fn digest(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
fn read(root: &Path, id: &str) -> Result<Vec<u8>, String> {
    if id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("invalid package digest".into());
    }
    let bytes =
        fs::read(root.join("objects").join(id)).map_err(|e| format!("package object {id}: {e}"))?;
    if digest(&bytes) != id {
        return Err(format!("damaged package object {id}"));
    }
    Ok(bytes)
}
impl Package {
    pub fn open(root: &Path) -> Result<Self, String> {
        let generation = fs::read_to_string(root.join("current")).map_err(|e| e.to_string())?;
        let index: Index =
            serde_json::from_slice(&read(root, &generation)?).map_err(|e| e.to_string())?;
        if index.version != 1 {
            return Err("unknown package version".into());
        }
        let mut graph = Graph::default();
        for (id, entry) in &index.nodes {
            graph.add(
                id.clone(),
                entry.kind.clone(),
                entry.files.clone(),
                entry.children.clone(),
            )?;
        }
        graph.scan(|_| Ok(vec![]))?;
        Ok(Self {
            root: root.to_owned(),
            generation,
            index,
        })
    }
    pub fn entry(&self, id: &str) -> Result<&Entry, String> {
        self.index
            .nodes
            .get(id)
            .ok_or_else(|| format!("missing package node {id}"))
    }
    pub fn child(&self, id: &str, role: &str) -> Result<&str, String> {
        self.entry(id)?
            .children
            .get(role)
            .map(String::as_str)
            .ok_or_else(|| format!("missing package child {id}/{role}"))
    }
    pub fn load(&self, id: &str, role: &str) -> Result<Vec<u8>, String> {
        let hash = self
            .entry(id)?
            .files
            .get(role)
            .ok_or_else(|| format!("missing package file {id}/{role}"))?;
        read(&self.root, hash).map_err(|e| format!("{id}/{role}: {e}"))
    }
    pub fn verify(&self) -> Result<usize, String> {
        let mut unique = BTreeSet::new();
        for (id, entry) in &self.index.nodes {
            for (role, hash) in &entry.files {
                if unique.insert(hash) {
                    self.load(id, role)?;
                }
            }
        }
        Ok(unique.len())
    }
}
#[derive(Serialize)]
pub struct Report {
    pub generation: String,
    pub built: Vec<String>,
    pub reused: Vec<String>,
    pub removed: Vec<String>,
    pub written: usize,
}
pub struct Builder {
    root: PathBuf,
    old: Option<Package>,
    index: Index,
    report: Report,
    failed: bool,
    changed: BTreeSet<String>,
}
impl Builder {
    pub fn new(root: &Path) -> Result<Self, String> {
        let current = root.join("current");
        if current.is_symlink()
            || root.join("objects").is_symlink()
            || (current.exists()
                && !fs::read_to_string(&current)
                    .is_ok_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())))
        {
            return Err("output conflicts with an existing file or symlink".into());
        }
        fs::create_dir_all(root.join("objects")).map_err(|e| e.to_string())?;
        let old = Package::open(root).ok();
        Ok(Self {
            root: root.to_owned(),
            old,
            failed: false,
            changed: BTreeSet::new(),
            index: Index {
                version: 1,
                nodes: BTreeMap::new(),
            },
            report: Report {
                generation: String::new(),
                built: vec![],
                reused: vec![],
                removed: vec![],
                written: 0,
            },
        })
    }
    fn object(&mut self, bytes: &[u8]) -> Result<String, String> {
        let hash = digest(bytes);
        if read(&self.root, &hash).is_err() {
            cache::publish(&self.root.join("objects").join(&hash), bytes)
                .map_err(|e| e.to_string())?;
            self.report.written += 1;
        }
        Ok(hash)
    }
    /// Supply nodes in dependency order. The caller's recipe must include
    /// every source, import setting and format version used by the closure.
    pub fn add(
        &mut self,
        id: &str,
        kind: &str,
        recipe: &str,
        children: Names,
        build: impl FnOnce() -> Result<BTreeMap<String, Vec<u8>>, String>,
    ) -> Result<(), String> {
        if self.failed {
            return Err("package build already failed".into());
        }
        self.failed = true;
        if id.is_empty()
            || kind.is_empty()
            || recipe.is_empty()
            || self.index.nodes.contains_key(id)
            || children
                .iter()
                .any(|(k, name)| k.is_empty() || !self.index.nodes.contains_key(name))
        {
            return Err(format!(
                "invalid package node or unresolved dependency {id}"
            ));
        }
        let dirty = children.values().any(|child| self.changed.contains(child));
        let entry = if !dirty
            && let Some(old) = &self.old
            && let Ok(node) = old.entry(id)
            && node.recipe == recipe
            && node.kind == kind
            && node.children == children
            && node
                .files
                .values()
                .all(|hash| read(&self.root, hash).is_ok())
        {
            self.report.reused.push(id.to_owned());
            node.clone()
        } else {
            let mut files = Names::new();
            for (role, bytes) in build()? {
                if role.is_empty() || children.contains_key(&role) {
                    return Err(format!("invalid role {id}/{role}"));
                }
                files.insert(role, self.object(&bytes)?);
            }
            self.report.built.push(id.to_owned());
            Entry {
                kind: kind.into(),
                recipe: recipe.into(),
                children,
                files,
            }
        };
        if dirty || self.old.as_ref().and_then(|p| p.index.nodes.get(id)) != Some(&entry) {
            self.changed.insert(id.to_owned());
        }
        self.index.nodes.insert(id.to_owned(), entry);
        self.failed = false;
        Ok(())
    }
    pub fn finish(mut self) -> Result<Report, String> {
        if self.failed {
            return Err("cannot publish an incomplete package".into());
        }
        let generation =
            self.object(&serde_json::to_vec(&self.index).map_err(|e| e.to_string())?)?;
        if let Some(old) = &self.old {
            self.report.removed = old
                .index
                .nodes
                .keys()
                .filter(|n| !self.index.nodes.contains_key(*n))
                .cloned()
                .collect()
        }
        if self
            .old
            .as_ref()
            .is_none_or(|old| old.generation != generation)
        {
            cache::publish(&self.root.join("current"), generation.as_bytes())
                .map_err(|e| e.to_string())?;
        }
        self.report.generation = generation;
        Ok(self.report)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn put(dir: &Path, value: &str) -> Result<Report, String> {
        let mut builder = Builder::new(dir)?;
        builder.add("door", "model", value, Names::new(), || {
            Ok(BTreeMap::from([(
                "mesh".to_string(),
                value.as_bytes().to_vec(),
            )]))
        })?;
        builder.add(
            "room",
            "scene",
            "fixed",
            Names::from([("front".into(), "door".into())]),
            || Ok(BTreeMap::new()),
        )?;
        builder.finish()
    }
    #[test]
    fn atomic_package_switch_repair_and_failure() -> Result<(), String> {
        let dir = std::env::temp_dir().join(format!(
            "gw-pack-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let first = put(&dir, "first")?;
        let before = Package::open(&dir)?;
        assert_eq!(before.verify()?, 1);
        assert_eq!(put(&dir, "first")?.written, 0);
        let mut fail = Builder::new(&dir)?;
        fail.add("door", "model", "v2", Names::new(), || {
            Ok(BTreeMap::from([("mesh".into(), vec![1, 2, 3])]))
        })?;
        assert!(
            fail.add("room", "scene", "v2", Names::new(), || Err(
                "incomplete model".into()
            ))
            .is_err()
        );
        assert!(fail.finish().is_err());
        assert_eq!(first.generation, Package::open(&dir)?.generation);
        let current = put(&dir, "second")?;
        assert_eq!(current.built, ["door", "room"]);
        let after = Package::open(&dir)?;
        assert_eq!(
            before.load(before.child("room", "front")?, "mesh")?,
            b"first"
        );
        assert_eq!(after.load("door", "mesh")?, b"second");
        fs::write(
            dir.join("objects")
                .join(&after.entry("door")?.files["mesh"]),
            b"damage",
        )
        .unwrap();
        assert!(after.verify().is_err());
        let repaired = put(&dir, "second")?;
        assert_eq!(repaired.generation, current.generation);
        assert_eq!(repaired.built, ["door"]);
        assert_eq!(repaired.written, 1);
        assert_eq!(after.verify()?, 1);
        fs::write(dir.join("current"), b"unrelated file").unwrap();
        assert!(Builder::new(&dir).is_err());
        assert_eq!(fs::read(dir.join("current")).unwrap(), b"unrelated file");
        fs::remove_dir_all(dir).unwrap();
        Ok(())
    }
}
