//! Slice 23b: `toon_banding` judges a scatter's copies together.
//!
//! A small scattered copy (a mushroom cap two centimetres wide) covers a handful of pixels in
//! each view and often lands in one cel band, although the copies, turned every way over the
//! surface, read with all their bands. So the band pixels of every copy of the same item part in
//! a scatter ("fungi"'s "fungus_small_cap") are added up and judged once, and a warning names
//! the scatter and the item part in one line, listing every copy's part in `parts`.

use std::collections::BTreeMap;

use crate::checks::ReportIssue;
use crate::copy_groups::CopyOf;
use crate::scene::SceneMesh;
use crate::toon::ToonViewDiagnostics;

/// An item part is judged only when at least this many of its copies are seen.
pub const MIN_SEEN_COPIES: usize = 2;

/// The copy's item part: the mesh name without the copy's number, and without the scatter's
/// name in front ("fungi_fungus_small_cap_4" in scatter "fungi" gives "fungus_small_cap").
pub(crate) fn item_part(name: &str, scatter: &str) -> String {
    let base = match name.rsplit_once('_') {
        Some((head, tail)) if !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit()) => head,
        _ => name,
    };
    base.strip_prefix(scatter).and_then(|s| s.strip_prefix('_')).unwrap_or(base).to_string()
}

/// `toon_banding` for the meshes that are scattered copies; `glow[mi]` marks glowing parts.
pub fn copy_banding(scene: &SceneMesh, diag: &ToonViewDiagnostics, copies: &[Option<CopyOf>], glow: &[bool]) -> Vec<ReportIssue> {
    // (scatter index, item part) -> (scatter name, summed bands, parts)
    let mut groups: BTreeMap<(usize, String), (String, [usize; 3], Vec<String>)> = BTreeMap::new();
    for (mi, pm) in scene.meshes.iter().enumerate() {
        let Some(Some(c)) = copies.get(mi) else { continue };
        if !diag.visible.get(mi).copied().unwrap_or(false) || glow.get(mi).copied().unwrap_or(false) {
            continue;
        }
        let key = (c.scatter, item_part(&pm.name, &c.record.name));
        let e = groups.entry(key).or_insert_with(|| (c.record.name.clone(), [0; 3], Vec::new()));
        let counts = diag.band_pixels.get(mi).copied().unwrap_or([0; 3]);
        for b in 0..3 {
            e.1[b] += counts[b];
        }
        e.2.push(pm.name.clone());
    }
    let mut out = Vec::new();
    for ((_, item), (scatter, counts, parts)) in groups {
        let total: usize = counts.iter().sum();
        // A single copy peeking out from under its neighbours (a stem below its cap) is not how
        // the scatter reads; judge an item part once two or more of its copies are seen.
        if total == 0 || parts.len() < MIN_SEEN_COPIES {
            continue;
        }
        let min_band_px = (total / 200).max(2);
        if counts.iter().filter(|&&c| c >= min_band_px).count() <= 1 {
            let mut issue = ReportIssue::new(
                "toon_banding",
                format!(
                    "Scatter '{scatter}': every '{item}' copy landed in only one cel-shading band across all views and reads flat. Add curvature, bevels, or 3D relief to the item so it spans multiple bands."
                ),
            );
            issue.node = Some(scatter.clone());
            issue.part = parts.first().cloned();
            issue.parts = Some(parts);
            out.push(issue);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::item_part;

    #[test]
    fn item_part_drops_the_copy_number_and_the_scatter() {
        assert_eq!(item_part("fungi_fungus_small_cap_4", "fungi"), "fungus_small_cap");
        assert_eq!(item_part("stones_pebble_12", "stones"), "pebble");
        assert_eq!(item_part("odd", "stones"), "odd");
    }
}
