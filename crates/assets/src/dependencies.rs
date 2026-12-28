//! Resolve a declared import graph in dependency order. A failed scan never
//! mutates the last successful snapshot, so callers can retain live resources.
use crate::fingerprint::Recipe;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub struct Graph {
    nodes: BTreeMap<String, Node>,
}
struct Node {
    kind: String,
    files: BTreeMap<String, String>,
    children: BTreeMap<String, String>,
}
#[derive(Default)]
pub struct Snapshot {
    pub order: Vec<String>,
    pub recipes: BTreeMap<String, Recipe>,
}
impl Snapshot {
    pub fn ids(&self) -> BTreeMap<String, String> {
        self.recipes
            .iter()
            .map(|(name, r)| (name.clone(), r.id()))
            .collect()
    }
    pub fn changed(&self, previous: &BTreeMap<String, String>) -> Vec<&str> {
        self.order
            .iter()
            .filter(|name| previous.get(*name) != Some(&self.recipes[*name].id()))
            .map(String::as_str)
            .collect()
    }
}
impl Graph {
    pub fn add(
        &mut self,
        id: String,
        kind: String,
        files: BTreeMap<String, String>,
        children: BTreeMap<String, String>,
    ) -> Result<(), String> {
        if id.is_empty() || kind.is_empty() || self.nodes.contains_key(&id) {
            return Err(format!("invalid or duplicate recipe {id:?}"));
        }
        if files
            .iter()
            .chain(&children)
            .any(|(role, key)| role.is_empty() || key.is_empty())
            || files.keys().any(|role| children.contains_key(role))
        {
            return Err(format!("invalid or ambiguous input for {id}"));
        }
        self.nodes.insert(
            id,
            Node {
                kind,
                files,
                children,
            },
        );
        Ok(())
    }
    /// Describe the immediate cause at each changed node. Follow "child"
    /// links through this report to reach the changed source. Never expand
    /// all possible paths through a shared subgraph.
    pub fn explain(
        &self,
        current: &Snapshot,
        previous: &BTreeMap<String, String>,
        details: &BTreeMap<String, serde_json::Value>,
    ) -> Result<BTreeMap<String, serde_json::Value>, String> {
        use serde_json::json;
        let mut out = BTreeMap::new();
        for name in current.changed(previous) {
            let Some(node) = self.nodes.get(name) else {
                return Err(format!("unknown snapshot node {name}"));
            };
            let mut reasons = vec![];
            if let Some(id) = previous.get(name) {
                if let Some(before) = details.get(name) {
                    let old = before["inputs"]
                        .as_object()
                        .ok_or_else(|| format!("missing previous inputs for {name}"))?;
                    if before["id"].as_str() != Some(id.as_str()) {
                        return Err(format!("inconsistent previous recipe for {name}"));
                    }
                    if before["kind"] != node.kind {
                        reasons.push(
                            json!({"cause":"importer","before":before["kind"],"after":node.kind}),
                        );
                    }
                    let now = current.recipes[name].inspect();
                    let inputs = now["inputs"].as_object().unwrap();
                    for (role, hash) in inputs {
                        if old.get(role) == Some(hash) {
                            continue;
                        }
                        let mut cause = if let Some(path) = node.files.get(role) {
                            json!({"cause":"file","path":path})
                        } else if let Some(child) = node.children.get(role) {
                            json!({"cause":"child","node":child})
                        } else {
                            return Err(format!("missing source for {name}/{role}"));
                        };
                        cause["role"] = json!(role);
                        cause["before"] = json!(old.get(role));
                        cause["after"] = hash.clone();
                        reasons.push(cause);
                    }
                    for (role, hash) in old {
                        if !inputs.contains_key(role) {
                            reasons.push(json!({"cause":"removed","role":role,"before":hash}));
                        }
                    }
                }
                if reasons.is_empty() {
                    reasons
                        .push(json!({"cause":"id","before":id,"after":current.recipes[name].id()}));
                }
            } else {
                reasons.push(json!({"cause":"new"}));
            }
            out.insert(name.to_string(), json!(reasons));
        }
        Ok(out)
    }
    /// Read each logical file at most once. Process ready nodes in ID order.
    pub fn scan(
        &self,
        mut read: impl FnMut(&str) -> Result<Vec<u8>, String>,
    ) -> Result<Snapshot, String> {
        let mut parents: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        let mut remaining = BTreeMap::new();
        let mut ready = BTreeSet::new();
        for (name, node) in &self.nodes {
            remaining.insert(name.as_str(), node.children.len());
            if node.children.is_empty() {
                ready.insert(name.as_str());
            }
            for child in node.children.values() {
                if !self.nodes.contains_key(child) {
                    return Err(format!("{name} references unknown recipe {child}"));
                }
                parents.entry(child).or_default().push(name);
            }
        }
        let mut files = BTreeMap::new();
        let mut out = Snapshot::default();
        while let Some(name) = ready.pop_first() {
            let node = &self.nodes[name];
            let mut recipe = Recipe::new(&node.kind);
            for (role, path) in &node.files {
                if !files.contains_key(path) {
                    let bytes = read(path).map_err(|e| format!("{name}/{role} ({path}): {e}"))?;
                    files.insert(path, <[u8; 32]>::from(Sha256::digest(bytes)));
                }
                recipe.insert(role.clone(), files[path])?;
            }
            for (role, child) in &node.children {
                recipe.include(role, &out.recipes[child])?;
            }
            out.order.push(name.to_owned());
            out.recipes.insert(name.to_owned(), recipe);
            for parent in parents.get(name).into_iter().flatten() {
                let count = remaining.get_mut(parent).unwrap();
                *count -= 1;
                if *count == 0 {
                    ready.insert(parent);
                }
            }
        }
        if out.order.len() != self.nodes.len() {
            let blocked = remaining
                .iter()
                .filter_map(|(name, &count)| (count > 0).then_some(*name))
                .collect::<Vec<_>>();
            return Err(format!("dependency cycle blocks {}", blocked.join(", ")));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn link(input: &str) -> BTreeMap<String, String> {
        BTreeMap::from([("input".into(), input.into())])
    }
    #[test]
    fn selective_invalidation_and_bad_edits() {
        let mut graph = Graph::default();
        for (id, file) in [("oak", "wood"), ("bench", "wood"), ("floor", "stone")] {
            graph
                .add(id.into(), "material".into(), link(file), Default::default())
                .unwrap();
        }
        graph
            .add(
                "room".into(),
                "scene".into(),
                Default::default(),
                link("bench"),
            )
            .unwrap();
        graph
            .add(
                "world".into(),
                "world".into(),
                Default::default(),
                link("room"),
            )
            .unwrap();
        let mut reads = 0;
        let first = graph
            .scan(|_| {
                reads += 1;
                Ok(vec![0])
            })
            .unwrap();
        assert_eq!(reads, 2);
        assert!(
            graph
                .scan(|_| Err("missing".into()))
                .err()
                .unwrap()
                .contains("missing")
        );
        let next = graph
            .scan(|path| Ok(vec![u8::from(path == "wood")]))
            .unwrap();
        assert_eq!(
            next.changed(&first.ids()),
            ["bench", "oak", "room", "world"]
        );
        assert!(first.changed(&first.ids()).is_empty());
    }
    #[test]
    fn detect_invalid_connections() {
        let mut g = Graph::default();
        assert!(
            g.add("x".into(), "asset".into(), link("file"), link("y"))
                .is_err()
        );
        g.add("x".into(), "asset".into(), Default::default(), link("y"))
            .unwrap();
        assert!(
            g.scan(|_| unreachable!())
                .err()
                .unwrap()
                .contains("unknown")
        );
        g.add("y".into(), "asset".into(), Default::default(), link("x"))
            .unwrap();
        assert!(g.scan(|_| unreachable!()).err().unwrap().contains("cycle"));
    }
    #[test]
    fn reasons_link_changed_files_to_each_consumer() {
        let build = |kind: &str, extra: bool| {
            let mut g = Graph::default();
            let mut inputs = link("wood.png");
            if extra {
                inputs.insert("mask".into(), "mask.png".into());
            }
            g.add("wood".into(), kind.into(), inputs, Default::default())
                .unwrap();
            for id in ["gate", "bench"] {
                g.add(id.into(), "prop".into(), Default::default(), link("wood"))
                    .unwrap();
            }
            g
        };
        let old = build("material.v1", true).scan(|_| Ok(vec![0])).unwrap();
        let ids = old.ids();
        let details = old
            .recipes
            .iter()
            .map(|(id, r)| (id.clone(), r.inspect()))
            .collect();
        let graph = build("material.v2", false);
        let current = graph.scan(|_| Ok(vec![1])).unwrap();
        let causes = graph.explain(&current, &ids, &details).unwrap();
        assert_eq!(causes["wood"][0]["cause"], "importer");
        assert_eq!(causes["wood"][1]["path"], "wood.png");
        assert_eq!(causes["wood"][2]["cause"], "removed");
        for name in ["gate", "bench"] {
            assert_eq!(causes[name][0]["node"], "wood");
        }
        let legacy = graph.explain(&current, &ids, &BTreeMap::new()).unwrap();
        assert_eq!(legacy["wood"][0]["cause"], "id");
        assert!(
            graph
                .explain(&current, &current.ids(), &details)
                .unwrap()
                .is_empty()
        );
    }
}

/// A failed read or cook leaves both the previous dependency ids and live assets intact.
pub struct Live<T> {
    ids: BTreeMap<String, String>,
    assets: BTreeMap<String, std::sync::Arc<T>>,
}
impl<T> Default for Live<T> {
    fn default() -> Self {
        Self {
            ids: BTreeMap::new(),
            assets: BTreeMap::new(),
        }
    }
}
pub struct Inputs<'a, T> {
    pub kind: &'a str,
    pub files: BTreeMap<&'a str, &'a [u8]>,
    pub children: BTreeMap<&'a str, &'a T>,
}
impl<T> Live<T> {
    pub fn get(&self, name: &str) -> Option<&T> {
        self.assets.get(name).map(|a| a.as_ref())
    }
    pub fn reload(
        &mut self,
        graph: &Graph,
        mut read: impl FnMut(&str) -> Result<Vec<u8>, String>,
        mut cook: impl FnMut(&str, Inputs<'_, T>) -> Result<T, String>,
    ) -> Result<Vec<String>, String> {
        let mut files = BTreeMap::new();
        let snapshot = graph.scan(|path| {
            let bytes = read(path)?;
            files.insert(path.to_owned(), bytes.clone());
            Ok(bytes)
        })?;
        let ids = snapshot.ids();
        let mut changed = vec![];
        let mut next = BTreeMap::<String, std::sync::Arc<T>>::new();
        for name in &snapshot.order {
            let asset = if self.ids.get(name) == ids.get(name) {
                self.assets[name].clone()
            } else {
                let n = &graph.nodes[name];
                let input = Inputs {
                    kind: &n.kind,
                    files: n
                        .files
                        .iter()
                        .map(|(role, path)| (role.as_str(), files[path].as_slice()))
                        .collect(),
                    children: n
                        .children
                        .iter()
                        .map(|(role, child)| (role.as_str(), next[child].as_ref()))
                        .collect(),
                };
                changed.push(name.clone());
                std::sync::Arc::new(cook(name, input).map_err(|e| format!("cook {name}: {e}"))?)
            };
            next.insert(name.clone(), asset);
        }
        changed.extend(self.ids.keys().filter(|id| !ids.contains_key(*id)).cloned());
        self.assets = next;
        self.ids = ids;
        Ok(changed)
    }
}
#[test]
fn reload_has_no_mixed_generations_after_failure() {
    let mut g = Graph::default();
    g.add(
        "src".into(),
        "image".into(),
        BTreeMap::from([("file".into(), "albedo".into())]),
        Default::default(),
    )
    .unwrap();
    g.add(
        "mesh".into(),
        "model".into(),
        Default::default(),
        BTreeMap::from([("color".into(), "src".into())]),
    )
    .unwrap();
    let mut live = Live::<u8>::default();
    let cook = |id: &str, input: Inputs<'_, u8>| {
        if id == "src" {
            Ok(input.files["file"][0])
        } else {
            let v = *input.children["color"];
            if v == 0 {
                Err("bad image".into())
            } else {
                Ok(v)
            }
        }
    };
    assert_eq!(
        live.reload(&g, |_| Ok(vec![1]), cook).unwrap(),
        ["src", "mesh"]
    );
    assert!(live.reload(&g, |_| Ok(vec![0]), cook).is_err());
    assert_eq!(live.get("src"), Some(&1));
    assert!(
        live.reload(&g, |_| Ok(vec![1]), |_, _| panic!())
            .unwrap()
            .is_empty()
    );
    live.reload(&g, |_| Ok(vec![2]), cook).unwrap();
    assert_eq!(live.get("mesh"), Some(&2));
}
