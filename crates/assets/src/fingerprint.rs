//! Stable, inspectable asset and simulation dependency fingerprints.
//! Names are logical IDs. No absolute filesystem paths or timestamps enter the key.
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub struct Recipe {
    kind: String,
    sources: BTreeMap<String, [u8; 32]>,
}

impl Recipe {
    /// Include a version in the kind when changing the importer or output format.
    pub fn new(kind: impl Into<String>) -> Self {
        Self {
            kind: kind.into(),
            sources: BTreeMap::new(),
        }
    }
    pub fn add(&mut self, name: impl Into<String>, bytes: &[u8]) -> Result<(), String> {
        self.insert(name.into(), Sha256::digest(bytes).into())
    }
    pub fn include(&mut self, name: impl Into<String>, dependency: &Self) -> Result<(), String> {
        self.insert(name.into(), dependency.digest())
    }
    pub(crate) fn insert(&mut self, name: String, digest: [u8; 32]) -> Result<(), String> {
        if name.is_empty() || self.sources.contains_key(&name) {
            return Err(format!("invalid or duplicate input {name:?}"));
        }
        self.sources.insert(name, digest);
        Ok(())
    }
    fn digest(&self) -> [u8; 32] {
        fn field(hash: &mut Sha256, s: &str) {
            hash.update((s.len() as u64).to_le_bytes());
            hash.update(s.as_bytes());
        }
        let mut hash = Sha256::new();
        field(&mut hash, "gamewright.recipe.v1");
        field(&mut hash, &self.kind);
        for (name, digest) in &self.sources {
            field(&mut hash, name);
            hash.update(digest);
        }
        hash.finalize().into()
    }
    /// Form a narrower compatibility key from selected direct inputs. The
    /// caller versions this contract separately from the full build identity.
    pub fn subset(&self, kind: &str, names: &[&str]) -> Result<Self, String> {
        let mut result = Self::new(kind);
        for &name in names {
            let digest = self
                .sources
                .get(name)
                .ok_or_else(|| format!("undeclared input {name:?}"))?;
            result.insert(name.to_owned(), *digest)?;
        }
        Ok(result)
    }
    pub fn id(&self) -> String {
        hex(&self.digest())
    }
    pub fn inspect(&self) -> serde_json::Value {
        let inputs: BTreeMap<_, _> = self
            .sources
            .iter()
            .map(|(key, digest)| (key, hex(digest)))
            .collect();
        serde_json::json!({"kind":self.kind,"id":self.id(),"inputs":inputs})
    }
}
fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        write!(out, "{b:02x}").unwrap()
    }
    out
}

#[cfg(test)]
mod tests {
    use super::Recipe;
    #[test]
    fn order_is_irrelevant_but_boundaries_and_roles_are_part_of_key() {
        let mut first = Recipe::new("material.v1");
        first.add("color", b"ab").unwrap();
        first.add("normal", b"c").unwrap();
        let mut again = Recipe::new("material.v1");
        again.add("normal", b"c").unwrap();
        again.add("color", b"ab").unwrap();
        assert_eq!(first.id(), again.id());
        assert!(again.add("color", b"wrong").is_err());
        assert_eq!(first.inspect(), again.inspect());
        let mut split = Recipe::new("material.v1");
        split.add("color", b"a").unwrap();
        split.add("normal", b"bc").unwrap();
        assert_ne!(first.id(), split.id());
        assert_ne!(
            Recipe::new("material.v1").id(),
            Recipe::new("material.v2").id()
        );
    }
    #[test]
    fn only_consumers_of_changed_source_are_invalidated() {
        fn build(normal: &[u8]) -> [String; 3] {
            let mut door = Recipe::new("mesh.v1");
            door.add("door.glb", b"mesh").unwrap();
            let mut oak = Recipe::new("material.v1");
            oak.add("normal", normal).unwrap();
            let mut room = Recipe::new("scene.v1");
            room.include("door", &door).unwrap();
            room.include("oak", &oak).unwrap();
            [door.id(), oak.id(), room.id()]
        }
        let [mesh, material, scene] = build(b"old");
        let [next_mesh, next_material, next_scene] = build(b"new");
        assert_eq!(mesh, next_mesh);
        assert_ne!(material, next_material);
        assert_ne!(scene, next_scene);
    }
}

#[test]
fn simulation_contract_excludes_render_only_dependencies() {
    fn build(shader: &[u8], rules: &[u8]) -> Recipe {
        let mut recipe = Recipe::new("sample.v1");
        recipe.add("shader", shader).unwrap();
        recipe.add("rules", rules).unwrap();
        recipe
    }
    let a = build(b"red", b"tick");
    let b = build(b"blue", b"tick");
    let c = build(b"blue", b"step");
    let sim = |r: &Recipe| r.subset("sim.v1", &["rules"]).unwrap().id();
    assert_ne!(a.id(), b.id());
    assert_eq!(sim(&a), sim(&b));
    assert_ne!(sim(&a), sim(&c));
    assert!(a.subset("sim.v1", &["missing"]).is_err());
    assert!(a.subset("sim.v1", &["rules", "rules"]).is_err());
}
