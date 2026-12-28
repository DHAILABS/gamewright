//! Slice 34 (finding 2.5): a blob of touching shapes can enclose an empty pocket. Contouring then gives
//! the pocket its own closed, inward-facing shell: `inside_out` on the whole part and `floating_pieces`.
//! Such a shell (a closed piece with negative signed volume) is the wall of a sealed hollow no one can see,
//! so it is dropped, which fills the hollow.

use std::collections::HashMap;

use crate::scene::Triangle;

/// The triangles with every sealed inner hollow's shell removed. Unchanged when there is one piece.
pub(crate) fn fill_hollows(tris: Vec<Triangle>) -> Vec<Triangle> {
    let n = tris.len();
    if n < 8 {
        return tris;
    }
    let key = |p: crate::math::Vec3| ((p.x * 1e7).round() as i64, (p.y * 1e7).round() as i64, (p.z * 1e7).round() as i64);
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    let mut first_at: HashMap<(i64, i64, i64), usize> = HashMap::with_capacity(n * 2);
    for (ti, t) in tris.iter().enumerate() {
        for v in t.v {
            let k = key(v);
            match first_at.get(&k) {
                Some(&o) => {
                    let (a, b) = (find(&mut parent, ti), find(&mut parent, o));
                    if a != b {
                        parent[a.max(b)] = a.min(b);
                    }
                }
                None => {
                    first_at.insert(k, ti);
                }
            }
        }
    }
    let mut volume: HashMap<usize, f64> = HashMap::new();
    let roots: Vec<usize> = (0..n).map(|i| find(&mut parent, i)).collect();
    for (ti, t) in tris.iter().enumerate() {
        let [a, b, c] = t.v;
        *volume.entry(roots[ti]).or_insert(0.0) += a.dot(b.cross(c)) / 6.0;
    }
    if volume.len() < 2 || !volume.values().any(|&v| v < 0.0) || !volume.values().any(|&v| v > 0.0) {
        return tris;
    }
    tris.into_iter()
        .enumerate()
        .filter(|(ti, _)| volume[&roots[*ti]] >= 0.0)
        .map(|(_, t)| t)
        .collect()
}
