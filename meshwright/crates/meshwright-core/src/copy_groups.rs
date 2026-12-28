//! Slice 23b: scattered copies seen as copies, not as loose parts.
//!
//! - `hidden_parts` counts a scattered copy as seen when any of its parts is seen, and names a
//!   copy only when the whole copy is hidden (`fold_hidden_copies`).
//! - The `parts` tile lists one line per scatter ("fungi (26 copies)") and gives every copy of a
//!   scatter that line's colour (`legend`), so the asset's own parts stay readable.
//! - Lists of part names that a person or an assistant reads (`readable_part_names`) group the
//!   copies the same way. The report's part lists keep every copy.
//!
//! With no scatter in the process every function returns exactly what the old code did, so assets
//! without `mw.scatter` render and report byte for byte as before.

use std::collections::HashMap;
use std::sync::Arc;

use crate::scatter::{any_scatter, lookup_copy, ScatterRecord};
use crate::scene::{PartMesh, SceneMesh};

/// Which scatter and which copy a scene mesh belongs to.
#[derive(Debug, Clone)]
pub struct CopyOf {
    pub record: Arc<ScatterRecord>,
    /// Index of the scatter among the asset's scatters (order of first appearance).
    pub scatter: usize,
    /// Index of the copy within the scene, unique across scatters.
    pub copy: usize,
    /// The copy's name: its group's name for a group item, else the part's own name.
    pub label: String,
}

/// The copy each mesh belongs to (`None` for the asset's own parts). Empty when no scatter ran.
pub fn copies_in_scene(scene: &SceneMesh) -> Vec<Option<CopyOf>> {
    if !any_scatter() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(scene.meshes.len());
    let mut scatter_index: HashMap<usize, usize> = HashMap::new();
    let mut copy_index: HashMap<(usize, i64, i64, i64), usize> = HashMap::new();
    for pm in &scene.meshes {
        let Some(info) = lookup_copy(pm.source_id) else {
            out.push(None);
            continue;
        };
        let rk = Arc::as_ptr(&info.record) as usize;
        let next = scatter_index.len();
        let scatter = *scatter_index.entry(rk).or_insert(next);
        // Parts of one copy share its base point (the same key `scatter_checks` uses). A merged
        // scatter is one part holding every copy.
        let base = pm.part_transform.transform_point(info.local_base);
        let key = if info.record.merged {
            (rk, 0, 0, 0)
        } else {
            (rk, (base.x * 1e4).round() as i64, (base.y * 1e4).round() as i64, (base.z * 1e4).round() as i64)
        };
        let next_copy = copy_index.len();
        let copy = *copy_index.entry(key).or_insert(next_copy);
        out.push(Some(CopyOf { record: info.record.clone(), scatter, copy, label: copy_label(pm, &info.record) }));
    }
    out
}

fn copy_label(pm: &PartMesh, rec: &ScatterRecord) -> String {
    let segs: Vec<&str> = pm.path.split('/').collect();
    if segs.len() >= 3 {
        let parent = segs[segs.len() - 2];
        if parent != rec.name {
            return parent.to_string();
        }
    }
    pm.name.clone()
}

/// Copies one scatter placed, as shown in legends ("fungi (26 copies)").
fn scatter_line(rec: &ScatterRecord) -> String {
    let n = rec.placed;
    if n == 1 {
        format!("{} (1 copy)", rec.name)
    } else {
        format!("{} ({n} copies)", rec.name)
    }
}

/// Hidden parts after folding scattered copies: `(loose, copies)` where `loose` are the hidden
/// parts that are not copies (in scene order) and `copies` lists each copy hidden as a whole as
/// `(scatter name, copy name, its parts)`. Parts of a copy that is partly seen are left out.
pub fn fold_hidden_copies(
    scene: &SceneMesh,
    hidden: &[bool],
) -> (Vec<usize>, Vec<(String, String, Vec<usize>)>) {
    let copies = copies_in_scene(scene);
    if copies.is_empty() {
        return ((0..hidden.len()).filter(|&i| hidden[i]).collect(), Vec::new());
    }
    let mut seen_copy: HashMap<usize, bool> = HashMap::new();
    for (i, c) in copies.iter().enumerate() {
        if let Some(c) = c {
            let e = seen_copy.entry(c.copy).or_insert(false);
            *e |= !hidden.get(i).copied().unwrap_or(false);
        }
    }
    let mut loose = Vec::new();
    let mut whole: Vec<(String, String, Vec<usize>)> = Vec::new();
    let mut whole_at: HashMap<usize, usize> = HashMap::new();
    for (i, &h) in hidden.iter().enumerate() {
        if !h {
            continue;
        }
        match copies.get(i).and_then(|c| c.as_ref()) {
            None => loose.push(i),
            Some(c) => {
                if seen_copy.get(&c.copy).copied().unwrap_or(false) {
                    continue;
                }
                match whole_at.get(&c.copy) {
                    Some(&w) => whole[w].2.push(i),
                    None => {
                        whole_at.insert(c.copy, whole.len());
                        whole.push((c.record.name.clone(), c.label.clone(), vec![i]));
                    }
                }
            }
        }
    }
    (loose, whole)
}

/// One line of the `parts` legend.
#[derive(Debug, Clone, PartialEq)]
pub struct LegendLine {
    pub label: String,
    /// Colour slot (`render::part_distinct_srgb(slot)`).
    pub slot: usize,
    /// The first mesh drawn in this colour (for its transparent or cut-out swatch).
    pub mesh: usize,
}

impl LegendLine {
    /// The label cut to `max_chars`, keeping a scatter's count ("long_scatter_na. x26").
    pub fn fitted(&self, max_chars: usize) -> String {
        let n = self.label.chars().count();
        if n <= max_chars {
            return self.label.clone();
        }
        if let Some(open) = self.label.rfind(" (") {
            if self.label.ends_with(" copies)") || self.label.ends_with(" copy)") {
                let count: String = self.label[open + 2..].chars().take_while(|c| c.is_ascii_digit()).collect();
                let tail = format!(" x{count}");
                let room = max_chars.saturating_sub(tail.len()).max(3);
                let head = &self.label[..open];
                let cut: String = if head.chars().count() > room {
                    let mut s: String = head.chars().take(room.saturating_sub(1)).collect();
                    s.push('.');
                    s
                } else {
                    head.to_string()
                };
                return format!("{cut}{tail}");
            }
        }
        let mut s: String = self.label.chars().take(max_chars.saturating_sub(1)).collect();
        s.push('.');
        s
    }
}

/// Colour slot of every mesh and the legend's lines. Without scatter: one line per mesh with its
/// own index as the slot (the old legend). With scatter: the asset's own parts keep one line each
/// and every scatter gets one line, in order of first appearance, its copies sharing its colour.
pub fn legend(scene: &SceneMesh) -> (Vec<usize>, Vec<LegendLine>) {
    let copies = copies_in_scene(scene);
    if copies.iter().all(|c| c.is_none()) {
        let slots: Vec<usize> = (0..scene.meshes.len()).collect();
        let lines = scene
            .meshes
            .iter()
            .enumerate()
            .map(|(i, m)| LegendLine { label: m.name.clone(), slot: i, mesh: i })
            .collect();
        return (slots, lines);
    }
    let mut slots = Vec::with_capacity(scene.meshes.len());
    let mut lines: Vec<LegendLine> = Vec::new();
    let mut scatter_slot: HashMap<usize, usize> = HashMap::new();
    for (i, m) in scene.meshes.iter().enumerate() {
        match &copies[i] {
            None => {
                let slot = lines.len();
                lines.push(LegendLine { label: m.name.clone(), slot, mesh: i });
                slots.push(slot);
            }
            Some(c) => match scatter_slot.get(&c.scatter) {
                Some(&s) => slots.push(s),
                None => {
                    let slot = lines.len();
                    scatter_slot.insert(c.scatter, slot);
                    lines.push(LegendLine { label: scatter_line(&c.record), slot, mesh: i });
                    slots.push(slot);
                }
            },
        }
    }
    (slots, lines)
}

/// "a, b, c, d, e, f and 9 more" (names as given).
pub fn short_list(names: &[String]) -> String {
    const SHOWN: usize = 6;
    let shown: Vec<&str> = names.iter().take(SHOWN).map(|s| s.as_str()).collect();
    if names.len() > SHOWN {
        format!("{} and {} more", shown.join(", "), names.len() - SHOWN)
    } else {
        shown.join(", ")
    }
}

/// Colour slot per mesh for the `parts` view (identity without scatter).
pub fn colour_slots(scene: &SceneMesh) -> Vec<usize> {
    legend(scene).0
}

/// Part names as a person reads them: the asset's own parts, then one entry per scatter
/// ("fungi (26 copies)") in place of its copies. Without scatter: every mesh name, in order.
pub fn readable_part_names(scene: &SceneMesh) -> Vec<String> {
    legend(scene).1.into_iter().map(|l| l.label).collect()
}
