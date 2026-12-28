//! Slice 11b: transparent things inside transparent things.
//!
//! The preview renderers used to sort transparent triangles back to front by their centroids,
//! so a liquid inside a glass vessel (or a flame inside a chimney, or glass behind glass) whose
//! large triangles interleave in depth showed speckles and jagged edges where the two met.
//! Now every transparent triangle is rasterised into per-pixel fragments; each pixel's fragments
//! are sorted far to near ([`sort_far_to_near`]) and composited in that order, as layers
//! aligned to the front (the last layer holds each pixel's nearest fragment), so the order is
//! right at every pixel from every view. The sort is deterministic: equal depths keep the order
//! of the triangles given.

/// One transparent fragment: pixel index, triangle index (into the caller's sorted triangle
/// list, which breaks depth ties), view depth and two perspective-correct barycentrics.
#[derive(Debug, Clone, Copy)]
pub struct Frag {
    pub idx: u32,
    pub tri: u32,
    pub depth: f64,
    pub b0: f32,
    pub b1: f32,
}

/// Sort `frags` by pixel, then far to near within each pixel (ties: lower `tri` first), and
/// return them grouped into layers to composite in order: `layers[last]` lists, in pixel order,
/// the indices into the sorted `frags` of every pixel's nearest fragment, `layers[last - 1]`
/// the second nearest, and so on (a pixel with fewer fragments starts in a later layer).
pub fn sort_far_to_near(frags: &mut Vec<Frag>, n_px: usize) -> Vec<Vec<u32>> {
    if frags.is_empty() {
        return Vec::new();
    }
    // Counting sort by pixel (stable, so triangle order is kept inside each pixel).
    let mut start = vec![0_u32; n_px + 1];
    for f in frags.iter() {
        start[f.idx as usize + 1] += 1;
    }
    for i in 0..n_px {
        start[i + 1] += start[i];
    }
    let mut fill = start.clone();
    let mut sorted = vec![
        Frag {
            idx: 0,
            tri: 0,
            depth: 0.0,
            b0: 0.0,
            b1: 0.0
        };
        frags.len()
    ];
    for f in frags.iter() {
        let slot = &mut fill[f.idx as usize];
        sorted[*slot as usize] = *f;
        *slot += 1;
    }
    let mut max_count = 0_usize;
    for p in 0..n_px {
        let (a, b) = (start[p] as usize, start[p + 1] as usize);
        let n = b - a;
        if n > 1 {
            sorted[a..b].sort_by(|x, y| y.depth.total_cmp(&x.depth).then_with(|| x.tri.cmp(&y.tri)));
        }
        max_count = max_count.max(n);
    }
    // Layers are aligned to the front: every pixel's nearest fragment is in the last layer, its
    // second nearest in the one before, and so on. Refraction reads neighbouring pixels, so the
    // outer wall of a vessel must composite after everything inside it at every pixel, or the
    // edge of a liquid seen through the glass comes out jagged.
    let mut layers: Vec<Vec<u32>> = vec![Vec::new(); max_count];
    for p in 0..n_px {
        let (a, b) = (start[p] as usize, start[p + 1] as usize);
        let first = max_count - (b - a);
        for (k, i) in (a..b).enumerate() {
            layers[first + k].push(i as u32);
        }
    }
    *frags = sorted;
    layers
}

/// For every mesh of `scene`, how many other transparent parts it sits inside (0 for opaque
/// parts and for transparent parts inside no other): the oil in a font is 1, a flame inside a
/// chimney is 1, a stopper ball inside a bottle inside a glass case is 2. A part counts as inside
/// another when its box's centre is in the other's box, at least 80% of its box is, and it is
/// smaller.
pub fn transparent_nesting(scene: &crate::scene::SceneMesh) -> Vec<u32> {
    use crate::math::Aabb;
    let n = scene.meshes.len();
    let trans: Vec<bool> = scene.meshes.iter().map(crate::transparent::part_is_transparent).collect();
    let pad = |b: &Aabb| -> [f64; 3] {
        [
            (b.max.x - b.min.x).max(1e-4),
            (b.max.y - b.min.y).max(1e-4),
            (b.max.z - b.min.z).max(1e-4),
        ]
    };
    let volume = |b: &Aabb| -> f64 {
        let s = pad(b);
        s[0] * s[1] * s[2]
    };
    let inside = |a: &Aabb, b: &Aabb| -> bool {
        let c = a.min.add(a.max).scale(0.5);
        if c.x < b.min.x || c.x > b.max.x || c.y < b.min.y || c.y > b.max.y || c.z < b.min.z || c.z > b.max.z {
            return false;
        }
        let va = volume(a);
        if va >= 0.9 * volume(b) {
            return false;
        }
        let ov = |lo_a: f64, hi_a: f64, lo_b: f64, hi_b: f64| (hi_a.min(hi_b) - lo_a.max(lo_b)).max(0.0);
        let sa = pad(a);
        let fx = (ov(a.min.x, a.max.x, b.min.x, b.max.x) / sa[0]).min(1.0);
        let fy = (ov(a.min.y, a.max.y, b.min.y, b.max.y) / sa[1]).min(1.0);
        let fz = (ov(a.min.z, a.max.z, b.min.z, b.max.z) / sa[2]).min(1.0);
        // Flat axes (a pane) count as fully overlapped when the centre is inside.
        let f = |s: f64, v: f64| if s <= 1e-4 { 1.0 } else { v };
        let sa_raw = [a.max.x - a.min.x, a.max.y - a.min.y, a.max.z - a.min.z];
        f(sa_raw[0], fx) * f(sa_raw[1], fy) * f(sa_raw[2], fz) >= 0.8
    };
    let mut nest = vec![0_u32; n];
    for i in 0..n {
        if !trans[i] {
            continue;
        }
        for j in 0..n {
            if j != i && trans[j] && inside(&scene.meshes[i].bounds, &scene.meshes[j].bounds) {
                nest[i] += 1;
            }
        }
    }
    nest
}

/// Write `extras.meshwright.sorting_offset` (metres, negative) on the glTF nodes of transparent
/// parts that sit inside other transparent parts, so an engine that sorts transparent objects
/// whole by distance draws them before the vessel around them from every view (Godot maps it
/// onto `GeometryInstance3D.sorting_offset` with `tools/godot/meshwright_transparency.gd`). The
/// offset is the asset's bounding radius per level of nesting; nothing is written when no
/// transparent part is inside another (those glbs are unchanged).
pub fn attach_transparent_sorting_offsets(
    scene: &crate::scene::SceneMesh,
    mesh_node_indices: &[Vec<usize>],
    nodes: &mut [serde_json::Value],
) {
    let nest = transparent_nesting(scene);
    if nest.iter().all(|&k| k == 0) {
        return;
    }
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for pm in &scene.meshes {
        lo = [lo[0].min(pm.bounds.min.x), lo[1].min(pm.bounds.min.y), lo[2].min(pm.bounds.min.z)];
        hi = [hi[0].max(pm.bounds.max.x), hi[1].max(pm.bounds.max.y), hi[2].max(pm.bounds.max.z)];
    }
    let d = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
    let radius = (0.5 * (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()).max(0.05);
    let step = (radius * 1000.0).ceil() / 1000.0;
    for (mi, &k) in nest.iter().enumerate() {
        if k == 0 {
            continue;
        }
        let offset = -(k as f64) * step;
        for &ni in mesh_node_indices.get(mi).map(|v| v.as_slice()).unwrap_or(&[]) {
            let Some(node) = nodes.get_mut(ni).and_then(|v| v.as_object_mut()) else {
                continue;
            };
            let extras = node.entry("extras".to_string()).or_insert_with(|| serde_json::json!({}));
            let Some(extras) = extras.as_object_mut() else {
                continue;
            };
            let mw = extras.entry("meshwright".to_string()).or_insert_with(|| serde_json::json!({}));
            if let Some(mw) = mw.as_object_mut() {
                mw.insert("sorting_offset".to_string(), serde_json::json!(offset));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(idx: u32, tri: u32, depth: f64) -> Frag {
        Frag { idx, tri, depth, b0: 0.0, b1: 0.0 }
    }

    #[test]
    fn fragments_sort_far_to_near_per_pixel() {
        let mut frags = vec![f(3, 0, 1.0), f(1, 0, 2.0), f(3, 1, 3.0), f(3, 2, 2.0), f(1, 1, 2.0)];
        let layers = sort_far_to_near(&mut frags, 5);
        assert_eq!(layers.len(), 3);
        // Pixel 1: equal depths keep triangle order; pixel 3: 3.0, 2.0, 1.0. Layers align to the
        // front: both pixels' nearest fragments are in the last layer.
        let at = |k: usize| -> Vec<(u32, u32)> {
            layers[k].iter().map(|&i| (frags[i as usize].idx, frags[i as usize].tri)).collect()
        };
        assert_eq!(at(0), vec![(3, 1)]);
        assert_eq!(at(1), vec![(1, 0), (3, 2)]);
        assert_eq!(at(2), vec![(1, 1), (3, 0)]);
    }
}
