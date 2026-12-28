//! Slice 32b: separate things standing on the ground (`mw.asset(..., apart=...)`).
//!
//! `floating_parts` reports every set of parts that touch nothing else. A still life, a sample
//! board or a row of letters is a fair asset made of separate things on the ground, so the script
//! can say so with one word: `apart=True` makes each of the asset's own items (the parts and groups
//! passed to `mw.asset`) a separate object, and `apart=["letters", ...]` does the same for the items
//! of the named groups. The ground then holds every contact cluster that rests on it (its lowest
//! point within 1 mm of `y = 0`) and contains the whole of at least one such item, and with them the
//! asset's main body (its largest cluster on the ground: the table the cups stand beside).
//!
//! What is still caught: an item that does not hold together on its own (a chair group whose leg
//! has come off: neither the chair's cluster nor the leg's contains the whole chair), anything
//! floating above the ground, and every asset that does not say `apart`.

use std::collections::HashSet;

use crate::checks::{ClusterInfo, GROUND_TOLERANCE_M};
use crate::scene::{Asset, SceneMesh, SceneNode};

/// Which items stand apart: the asset's own (`all`) and those of the named groups.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ApartSpec {
    pub all: bool,
    pub groups: Vec<String>,
}

impl ApartSpec {
    pub fn is_empty(&self) -> bool {
        !self.all && self.groups.is_empty()
    }
}

fn node_name(n: &SceneNode) -> Option<&str> {
    match n {
        SceneNode::Part(p) => p.name.as_deref(),
        SceneNode::Group(g) => Some(g.name.as_str()),
        _ => None,
    }
}

fn collect_group_names(nodes: &[SceneNode], out: &mut Vec<String>) {
    for n in nodes {
        if let SceneNode::Group(g) = n {
            out.push(g.name.clone());
            collect_group_names(&g.children, out);
        }
    }
}

/// The names of every group in the asset (for the error on an unknown `apart` name).
pub fn group_names(children: &[SceneNode]) -> Vec<String> {
    let mut out = Vec::new();
    collect_group_names(children, &mut out);
    out
}

/// Check that every named group exists; the error lists the asset's groups.
pub fn validate(spec: &ApartSpec, children: &[SceneNode]) -> Result<(), String> {
    let names = group_names(children);
    for g in &spec.groups {
        if !names.iter().any(|n| n == g) {
            let list = if names.is_empty() { "none".to_string() } else { names.join(", ") };
            return Err(format!(
                "apart: no group named {g:?} in this asset (its groups: {list}); pass apart=True for the asset's own items"
            ));
        }
    }
    Ok(())
}

fn items_under(prefix: &str, nodes: &[SceneNode], out: &mut Vec<String>) {
    for n in nodes {
        if let Some(name) = node_name(n) {
            out.push(format!("{prefix}/{name}"));
        }
    }
}

fn find_groups(prefix: &str, nodes: &[SceneNode], wanted: &HashSet<&str>, out: &mut Vec<String>) {
    for n in nodes {
        if let SceneNode::Group(g) = n {
            let path = format!("{prefix}/{}", g.name);
            if wanted.contains(g.name.as_str()) {
                items_under(&path, &g.children, out);
            }
            find_groups(&path, &g.children, wanted, out);
        }
    }
}

/// Paths of every item that stands apart (`asset/item`, `asset/group/item`, ...).
pub fn item_paths(asset: &Asset) -> Vec<String> {
    let mut out = Vec::new();
    if asset.apart.all {
        items_under(&asset.name, &asset.children, &mut out);
    }
    if !asset.apart.groups.is_empty() {
        let wanted: HashSet<&str> = asset.apart.groups.iter().map(|s| s.as_str()).collect();
        find_groups(&asset.name, &asset.children, &wanted, &mut out);
    }
    out
}

/// Join the clusters the ground holds (see the module doc). Without `apart`, or with fewer than two
/// clusters, the clusters come back unchanged.
pub fn join_clusters_held_by_ground(asset: &Asset, scene: &SceneMesh, clusters: Vec<ClusterInfo>) -> Vec<ClusterInfo> {
    if clusters.len() < 2 || asset.apart.is_empty() {
        return clusters;
    }
    let items = item_paths(asset);
    if items.is_empty() {
        return clusters;
    }
    // Meshes of each item, by mesh name.
    let mut item_meshes: Vec<HashSet<&str>> = vec![HashSet::new(); items.len()];
    let mut resting: HashSet<&str> = HashSet::new();
    for pm in &scene.meshes {
        if pm.bounds.min.y <= GROUND_TOLERANCE_M + 1e-9 {
            resting.insert(pm.name.as_str());
        }
        for (i, it) in items.iter().enumerate() {
            if pm.path == *it || pm.path.starts_with(&format!("{it}/")) {
                item_meshes[i].insert(pm.name.as_str());
            }
        }
    }
    let grounded = |c: &ClusterInfo| c.parts.iter().any(|p| resting.contains(p.as_str()));
    let holds_item = |c: &ClusterInfo| -> bool {
        let names: HashSet<&str> = c.parts.iter().map(|s| s.as_str()).collect();
        item_meshes.iter().any(|m| !m.is_empty() && m.iter().all(|p| names.contains(p)))
    };
    let mut held: Vec<bool> = clusters.iter().map(|c| grounded(c) && holds_item(c)).collect();
    if !held.iter().any(|h| *h) {
        return clusters;
    }
    // The asset's main body (its largest grounded cluster, by the diagonal of its bounds) stands on
    // the same ground: a table among cups that stand apart. Other loose pieces stay as they are.
    let extent = |c: &ClusterInfo| -> f64 {
        let names: HashSet<&str> = c.parts.iter().map(|s| s.as_str()).collect();
        let mut lo = [f64::MAX; 3];
        let mut hi = [f64::MIN; 3];
        for pm in scene.meshes.iter().filter(|pm| names.contains(pm.name.as_str())) {
            let (a, b) = (pm.bounds.min, pm.bounds.max);
            lo = [lo[0].min(a.x), lo[1].min(a.y), lo[2].min(a.z)];
            hi = [hi[0].max(b.x), hi[1].max(b.y), hi[2].max(b.z)];
        }
        ((hi[0] - lo[0]).powi(2) + (hi[1] - lo[1]).powi(2) + (hi[2] - lo[2]).powi(2)).sqrt()
    };
    if let Some((i, _)) = clusters
        .iter()
        .enumerate()
        .filter(|(_, c)| grounded(c))
        .map(|(i, c)| (i, extent(c)))
        .fold(None::<(usize, f64)>, |best, (i, e)| match best {
            Some((_, be)) if be >= e => best,
            _ => Some((i, e)),
        })
    {
        held[i] = true;
    }
    let mut out: Vec<ClusterInfo> = Vec::new();
    let mut ground_at: Option<usize> = None;
    for (c, h) in clusters.into_iter().zip(held) {
        if h {
            match ground_at {
                Some(i) => {
                    let g = &mut out[i];
                    g.parts.extend(c.parts);
                    g.nearest_cluster_distance_m = g.nearest_cluster_distance_m.min(c.nearest_cluster_distance_m);
                }
                None => {
                    ground_at = Some(out.len());
                    out.push(c);
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}
