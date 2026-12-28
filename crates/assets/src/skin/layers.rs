//! One thing worn over another. Each is cut close to the next, and on another body or round a hip the
//! under one came through the upper one in spots. Here it gives way where it does, at rest.
use super::*;
use glam::IVec3;
use std::ops::Range;

impl Skin {
    /// Lay the points `inner` under the cloth of `outer`: one that lies over it, or nearer than
    /// `room` beneath, by no more than `near`, goes in along the cloth's own way out, and its
    /// neighbours with it. Gives back how many points gave way.
    pub fn lay_under(&mut self, inner: &[usize], outer: &[Range<usize>], room: f32, near: f32) -> usize {
        let cell = near.max(room) * 1.5;
        let of = |p: Vec3| (p / cell).floor().as_ivec3();
        let place = |i: usize| Vec3::from_slice(&self.vertices[i][0]);
        let whole = |t: &&[u32]| t[0] != t[1] && t[1] != t[2] && t[0] != t[2];
        // The outer cloth as places on it with its way out, close enough together for one in each cell.
        let mut cloth: HashMap<IVec3, Vec<(Vec3, Vec3)>> = HashMap::new();
        for t in self.indices.chunks_exact(3).filter(whole).filter(|t| outer.iter().any(|o| o.contains(&(t[0] as usize)))) {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| place(i as usize));
            let Some(out) = (b - a).cross(c - a).try_normalize() else { continue };
            let turned = t.iter().map(|&i| Vec3::from_slice(&self.vertices[i as usize][4])).sum::<Vec3>().dot(out) < 0.;
            let out = if turned { -out } else { out };
            let steps = ((a.distance(b).max(b.distance(c)).max(c.distance(a)) / (near * 0.7)).ceil() as usize).clamp(1, 12);
            for i in 0..steps {
                for j in 0..steps - i {
                    let (u, v) = ((i as f32 + 1. / 3.) / steps as f32, (j as f32 + 1. / 3.) / steps as f32);
                    let p = a + (b - a) * u + (c - a) * v;
                    cloth.entry(of(p)).or_default().push((p, out));
                }
            }
        }
        let mut drawn = vec![false; self.vertices.len()];
        for t in self.indices.chunks_exact(3).filter(whole) {
            t.iter().for_each(|&i| drawn[i as usize] = true);
        }
        let around = |c: IVec3| (0..27).map(move |k| c + IVec3::new(k % 3 - 1, k / 3 % 3 - 1, k / 9 - 1));
        let mut gives: HashMap<IVec3, Vec<(Vec3, Vec3)>> = HashMap::new();
        let mut count = 0;
        for i in inner.iter().copied().filter(|&i| drawn[i]) {
            let (p, own) = (place(i), Vec3::from_slice(&self.vertices[i][4]));
            let nearest = around(of(p)).filter_map(|c| cloth.get(&c)).flatten().filter(|(_, out)| out.dot(own) > 0.3).map(|(q, out)| (p.distance_squared(*q), *q, *out)).min_by(|a, b| a.0.total_cmp(&b.0));
            let Some((far, q, out)) = nearest else { continue };
            let over = (p - q).dot(out);
            // Beside the cloth's edge it is not under it.
            if over > -room && over < near && far.sqrt() < over.abs() + near * 0.7 {
                gives.entry(of(p)).or_default().push((p, out * -(over + room)));
                count += 1;
            }
        }
        if count == 0 {
            return 0;
        }
        for i in inner.iter().copied().filter(|&i| drawn[i]) {
            let p = Vec3::from_slice(&self.vertices[i][0]);
            let most = around(of(p)).filter_map(|c| gives.get(&c)).flatten().map(|(q, by)| *by * (1. - p.distance(*q) / cell).max(0.)).max_by(|a, b| a.length_squared().total_cmp(&b.length_squared()));
            if let Some(by) = most {
                self.vertices[i][0][..3].copy_from_slice(&(p + by).to_array());
            }
        }
        count
    }
}
