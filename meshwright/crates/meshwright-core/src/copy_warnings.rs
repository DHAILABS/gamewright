//! Slice 23c: per-part warnings on scattered copies, one line per scatter and item part.
//!
//! Copies of one item share one mesh, so a finding on one copy (an outline gap on a flower's
//! stalk, a faceted spruce tier) is the same finding on all of them: 22 tufts and 12 flowers
//! gave about 35 warnings. `fold` keeps the first copy's message, says how many copies share it,
//! and lists every copy's part in `parts`, so `mw.allow(code, scatter)` still covers them.

use std::collections::BTreeMap;

use crate::checks::ReportIssue;
use crate::copy_groups::copies_in_scene;
use crate::scene::SceneMesh;
use crate::toon_copies::item_part;

/// Fold warnings of the given codes that name a scattered copy's part.
pub fn fold(scene: &SceneMesh, warnings: &mut Vec<ReportIssue>, codes: &[&str]) {
    if !warnings.iter().any(|w| codes.contains(&w.code.as_str())) {
        return;
    }
    let copies = copies_in_scene(scene);
    if copies.is_empty() {
        return;
    }
    let mut copy_of: BTreeMap<&str, (usize, String)> = BTreeMap::new();
    for (mi, pm) in scene.meshes.iter().enumerate() {
        if let Some(Some(c)) = copies.get(mi) {
            if !c.record.merged {
                copy_of.insert(pm.name.as_str(), (c.scatter, c.record.name.clone()));
            }
        }
    }
    // (code, scatter, item) -> index of the first warning in `out`, and the parts.
    let mut first: BTreeMap<(String, usize, String), (usize, Vec<String>)> = BTreeMap::new();
    let mut out: Vec<ReportIssue> = Vec::with_capacity(warnings.len());
    for w in warnings.drain(..) {
        let hit = codes
            .contains(&w.code.as_str())
            .then(|| w.part.as_deref().and_then(|p| copy_of.get(p).map(|c| (p.to_string(), c.clone()))))
            .flatten();
        let Some((part, (si, scatter))) = hit else {
            out.push(w);
            continue;
        };
        if w.parts.is_some() {
            // Already a grouped finding.
            out.push(w);
            continue;
        };
        let key = (w.code.clone(), si, item_part(&part, &scatter));
        match first.get_mut(&key) {
            Some((_, parts)) => parts.push(part),
            None => {
                first.insert(key, (out.len(), vec![part]));
                out.push(w);
            }
        }
    }
    // A finding on one copy alone keeps its own wording.
    for ((_, si, item), (at, parts)) in first {
        if parts.len() < 2 {
            continue;
        }
        let scatter = copy_of.get(parts[0].as_str()).map(|c| c.1.clone()).unwrap_or_default();
        let _ = si;
        let w = &mut out[at];
        w.message = format!("Scatter '{scatter}': {} copies of '{item}' share this finding: {}", parts.len(), w.message);
        w.node = Some(scatter);
        w.parts = Some(parts);
    }
    *warnings = out;
}
