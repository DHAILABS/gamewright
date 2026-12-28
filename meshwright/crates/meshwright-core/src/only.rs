//! Slice 9c: `--only "skull, jaw*"` builds and renders only the named parts, for close-up views.
//!
//! Names match parts and groups (a group brings all its parts); `*` and `?` are wildcards.
//! Skeletons and clips stay, so films still move the parts that are kept. The rest of the asset is
//! left out of the build, and so are its far form, LODs, colliders and expectations (they speak of
//! the whole asset). Without `--only` nothing changes.

use std::collections::HashSet;

use crate::scene::{Asset, SceneNode};

/// Match `name` against a pattern with `*` (any run) and `?` (any one character).
pub fn wildcard_match(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let n: Vec<char> = name.chars().collect();
    let (mut pi, mut ni) = (0usize, 0usize);
    let (mut star, mut mark) = (None::<usize>, 0usize);
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ni;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Split `"skull, jaw*"` into its patterns.
pub fn parse_only(spec: &str) -> Result<Vec<String>, String> {
    let pats: Vec<String> = spec.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    if pats.is_empty() {
        return Err(format!("only: got {spec:?}; expected part or group names, such as \"skull, jaw*\""));
    }
    Ok(pats)
}

fn filter_nodes(nodes: &[SceneNode], pats: &[String], used: &mut [bool], kept: &mut HashSet<String>, keep_all: bool) -> Vec<SceneNode> {
    let mut out = Vec::new();
    for node in nodes {
        match node {
            SceneNode::Part(p) => {
                let name = p.name.clone().unwrap_or_default();
                let mut hit = keep_all;
                for (i, pat) in pats.iter().enumerate() {
                    if wildcard_match(pat, &name) {
                        used[i] = true;
                        hit = true;
                    }
                }
                if hit {
                    kept.insert(name);
                    out.push(node.clone());
                }
            }
            SceneNode::Group(g) => {
                let mut whole = keep_all;
                for (i, pat) in pats.iter().enumerate() {
                    if wildcard_match(pat, &g.name) {
                        used[i] = true;
                        whole = true;
                    }
                }
                let children = filter_nodes(&g.children, pats, used, kept, whole);
                if children.iter().any(|c| !matches!(c, SceneNode::Skeleton(_))) {
                    let mut ng = g.clone();
                    ng.children = children;
                    out.push(SceneNode::Group(ng));
                } else {
                    out.extend(children.into_iter().filter(|c| matches!(c, SceneNode::Skeleton(_))));
                }
            }
            SceneNode::Skeleton(_) => out.push(node.clone()),
            SceneNode::Socket(_) | SceneNode::Collider(_) => {}
        }
    }
    out
}

fn collect_group_names(nodes: &[SceneNode], out: &mut Vec<String>) {
    for node in nodes {
        if let SceneNode::Group(g) = node {
            if !out.contains(&g.name) {
                out.push(g.name.clone());
            }
            collect_group_names(&g.children, out);
        }
    }
}

fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            let sub = prev[j] + usize::from(ca != cb);
            cur[j + 1] = sub.min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        prev = cur;
    }
    prev[b.len()]
}

fn longest_common_run(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut best = 0;
    let mut prev = vec![0usize; b.len() + 1];
    for ca in &a {
        let mut cur = vec![0usize; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            if ca == cb {
                cur[j + 1] = prev[j] + 1;
                best = best.max(cur[j + 1]);
            }
        }
        prev = cur;
    }
    best
}

/// The `k` names nearest `pattern` (wildcards dropped, case ignored): names holding the pattern
/// or held by it first, then by the longest run of letters shared, then by edit distance; ties
/// keep the asset's order.
pub fn nearest_names(pattern: &str, names: &[String], k: usize) -> Vec<String> {
    let key: String = pattern.chars().filter(|c| *c != '*' && *c != '?').collect::<String>().to_lowercase();
    let mut scored: Vec<(usize, usize, usize, usize, &String)> = names
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let low = n.to_lowercase();
            let holds = usize::from(!(!key.is_empty() && (low.contains(&key) || key.contains(&low))));
            let run = longest_common_run(&key, &low);
            (holds, usize::MAX - run, edit_distance(&key, &low), i, n)
        })
        .collect();
    scored.sort();
    scored.into_iter().take(k).map(|s| s.4.clone()).collect()
}

/// The asset with only the parts (and groups) named by `spec`.
pub fn asset_only(asset: &Asset, spec: &str) -> Result<Asset, String> {
    let pats = parse_only(spec)?;
    let mut used = vec![false; pats.len()];
    let mut kept = HashSet::new();
    let children = filter_nodes(&asset.children, &pats, &mut used, &mut kept, false);
    if let Some(i) = used.iter().position(|u| !u) {
        // Slice 35: name the parts and groups nearest the pattern, not the first forty parts.
        let mut names: Vec<String> = asset.parts.iter().filter_map(|p| p.name.clone()).collect();
        collect_group_names(&asset.children, &mut names);
        let total = asset.parts.len();
        let near = nearest_names(&pats[i], &names, 12);
        return Err(format!(
            "only: {:?} matches no part or group of asset {:?} ({total} parts); nearest names: {}",
            pats[i],
            asset.name,
            near.join(", ")
        ));
    }
    let mut out = asset.clone();
    out.children = children;
    out.parts.retain(|p| p.name.as_ref().is_some_and(|n| kept.contains(n)));
    if out.parts.is_empty() {
        let mut names: Vec<String> = asset.parts.iter().filter_map(|p| p.name.clone()).collect();
        collect_group_names(&asset.children, &mut names);
        return Err(format!(
            "only: {spec:?} keeps no part of asset {:?} (it names only empty groups); nearest names: {}",
            asset.name,
            nearest_names(&pats[0], &names, 12).join(", ")
        ));
    }
    out.triangles = out.parts.iter().map(|p| p.triangle_count_at(out.detail)).sum();
    out.manual_colliders.clear();
    out.collision_mode = crate::collision::CollisionMode::None;
    out.far_auto = false;
    out.far_budget = None;
    out.lod = None;
    out.expectations.clear();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::wildcard_match;

    #[test]
    fn wildcards_match_names() {
        assert!(wildcard_match("jaw*", "jaw_left"));
        assert!(wildcard_match("jaw*", "jaw"));
        assert!(!wildcard_match("jaw*", "the_jaw"));
        assert!(wildcard_match("*_l", "foot_l"));
        assert!(wildcard_match("rib_?", "rib_3"));
        assert!(!wildcard_match("rib_?", "rib_12"));
        assert!(wildcard_match("skull", "skull"));
        assert!(!wildcard_match("skull", "skulls"));
    }
}
