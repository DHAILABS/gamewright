//! Slice 23b: toon outlines that leave small parts their colour.
//!
//! The toon outline is one world-space width for the whole asset (1.4% of its radius), so on a
//! part only a few outline widths across (a pebble, a rivet, a mushroom cap) the dark hull ate
//! the colour and the part read as a black blob. A part that inherits the asset's outline now
//! gets a thinner one when it is small beside that width:
//!
//! - size `s` is the middle of the part's three bounding-box extents (a thin long frond or rod
//!   keeps its outline; a pebble or a knob does not);
//! - at `s >= FULL_AT` widths the outline is unchanged;
//! - below that it thins in proportion to `s`, never below `MIN_SHARE` of the width;
//! - below `DROP_BELOW` widths (a part hardly bigger than its own outline) it has none.
//!
//! A part's own `.outline(width)` or `.outline(None)` is never changed.

use std::collections::HashMap;

use crate::math::{Aabb, Vec3};
use crate::outline::OutlineOverride;
use crate::scene::PartMesh;

/// Parts at least this many outline widths across keep the full width.
pub const FULL_AT: f64 = 8.0;
/// Thinner outlines never go below this share of the width ...
pub const MIN_SHARE: f64 = 0.3;
/// ... and parts smaller than this many widths get no outline.
pub const DROP_BELOW: f64 = 1.0;

fn middle_extent(b: &Aabb) -> f64 {
    let (x, y, z) = b.size();
    let mut e = [x, y, z];
    e.sort_by(|a, b| a.total_cmp(b));
    e[1]
}

/// The middle of the three extents of a part's bounding box. For a merged scatter
/// (`merge=True`, one part of many pebbles) it is the median piece's, since each piece is drawn
/// at its own size on screen.
pub fn part_size(pm: &PartMesh) -> f64 {
    let merged = crate::scatter::lookup_copy(pm.source_id).map(|c| c.record.merged).unwrap_or(false);
    if merged {
        if let Some(s) = median_piece_size(pm) {
            return s;
        }
    }
    middle_extent(&pm.bounds)
}

/// Median middle extent of the part's connected pieces (triangles sharing a vertex position).
fn median_piece_size(pm: &PartMesh) -> Option<f64> {
    let key = |v: &Vec3| ((v.x * 1e5).round() as i64, (v.y * 1e5).round() as i64, (v.z * 1e5).round() as i64);
    let n = pm.triangles.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    let mut first: HashMap<(i64, i64, i64), usize> = HashMap::new();
    for (ti, t) in pm.triangles.iter().enumerate() {
        for v in &t.v {
            let other = *first.entry(key(v)).or_insert(ti);
            let (a, b) = (find(&mut parent, ti), find(&mut parent, other));
            if a != b {
                parent[a] = b;
            }
        }
    }
    let mut pieces: HashMap<usize, Vec<Vec3>> = HashMap::new();
    for (ti, t) in pm.triangles.iter().enumerate() {
        let r = find(&mut parent, ti);
        pieces.entry(r).or_default().extend_from_slice(&t.v);
    }
    let mut sizes: Vec<f64> = pieces.values().map(|pts| middle_extent(&Aabb::from_points(pts))).collect();
    if sizes.len() < 2 {
        return None;
    }
    sizes.sort_by(|a, b| a.total_cmp(b));
    Some(sizes[sizes.len() / 2])
}

/// The outline width for `pm` given the asset's default width, after the small-part rule.
pub fn outline_width(pm: &PartMesh, default_width: f64) -> Option<f64> {
    let w = pm.outline.resolve(default_width)?;
    if pm.outline != OutlineOverride::Inherit || pm.triangles.is_empty() {
        return Some(w);
    }
    let s = part_size(pm);
    if !s.is_finite() || s >= FULL_AT * w {
        return Some(w);
    }
    if s < DROP_BELOW * w {
        return None;
    }
    Some(w * (s / (FULL_AT * w)).max(MIN_SHARE))
}
