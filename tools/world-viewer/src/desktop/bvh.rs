//! Axis-aligned BVH over a block-out level's drawn triangles, shared by
//! Design Mode's snapping casts and the headless tour's visibility checks.
use super::level::{Models, Shape, is_ceiling};
use glam::{Vec3, vec3};
use gw_assets::blockout::Level;

/// Hit on a drawn triangle of the level's mesh or a placed rigid model.
#[derive(Clone, Copy, Debug)]
pub struct MeshHit {
    pub t: f32,
    pub point: Vec3,
    pub normal: Vec3,
    /// `None` for block-out triangles; `Some(placed_index)` for a placed rigid model.
    pub owner: Option<usize>,
    /// Which triangle of its owner's mesh, or of the level's. `None` on terrain.
    pub triangle: Option<u32>,
    /// True when the ray struck the triangle's back face (`normal.dot(dir) > 0`).
    pub back: bool,
}

#[derive(Clone, Copy)]
struct Tri {
    a: Vec3,
    e1: Vec3,
    e2: Vec3,
    normal: Vec3,
    lo: Vec3,
    hi: Vec3,
    centroid: Vec3,
    ceiling: bool,
    owner: Option<u32>,
    source: u32,
}

struct BvhNode {
    lo: Vec3,
    hi: Vec3,
    /// For a leaf (`count > 0`), start index in `tris`.
    /// For an inner node (`count == 0`), index of the left child (`first + 1` is right).
    first: u32,
    count: u32,
}

/// Axis-aligned BVH over the level's drawn triangles.
pub struct MeshBvh {
    terrain: Option<std::sync::Arc<gw_assets::blockout::TerrainData>>,
    tris: Vec<Tri>,
    nodes: Vec<BvhNode>,
}

impl MeshBvh {
    const LEAF: usize = 8;

    pub fn build(level: &Level, palette: &[String]) -> Self {
        Self::build_inner(level, palette, None)
    }

    /// Build a BVH holding the block-out triangles (`owner: None`) and every
    /// placed rigid model's world-space triangles (`owner: Some(placed_index)`).
    /// Skinned models are left out.
    pub fn build_with_models(level: &Level, palette: &[String], models: &Models) -> Self {
        Self::build_inner(level, palette, Some(models))
    }

    fn build_inner(level: &Level, palette: &[String], models: Option<&Models>) -> Self {
        let ceiling_slot: Vec<bool> = palette.iter().map(|name| is_ceiling(name)).collect();
        let has_paint = level.paint.len() * 3 == level.mesh.len();
        let extra = models.map_or(0, |m| {
            m.placed
                .iter()
                .map(|p| match &m.kinds[p.kind].model {
                    Shape::Rigid(painted) => painted.mesh.len() / 3,
                    Shape::Skinned { .. } => 0,
                })
                .sum()
        });
        let mut tris = Vec::with_capacity(level.mesh.len() / 3 + extra);
        for (i, t) in level.mesh.as_chunks::<3>().0.iter().enumerate() {
            let a = vec3(t[0][0], t[0][1], t[0][2]);
            let b = vec3(t[1][0], t[1][1], t[1][2]);
            let c = vec3(t[2][0], t[2][1], t[2][2]);
            let e1 = b - a;
            let e2 = c - a;
            let Some(normal) = e1.cross(e2).try_normalize() else {
                continue;
            };
            let lo = a.min(b).min(c);
            let hi = a.max(b).max(c);
            let ceiling = has_paint
                && ceiling_slot
                    .get(level.paint[i] as usize)
                    .copied()
                    .unwrap_or(false);
            tris.push(Tri {
                a,
                e1,
                e2,
                normal,
                lo,
                hi,
                centroid: (a + b + c) * (1.0 / 3.0),
                ceiling,
                owner: None,
                source: i as u32,
            });
        }
        if let Some(models) = models {
            for (pi, placed) in models.placed.iter().enumerate() {
                let Shape::Rigid(painted) = &models.kinds[placed.kind].model else {
                    continue;
                };
                let owner = Some(pi as u32);
                for (i, t) in painted.mesh.as_chunks::<3>().0.iter().enumerate() {
                    let a = placed.at.transform_point3(vec3(t[0][0], t[0][1], t[0][2]));
                    let b = placed.at.transform_point3(vec3(t[1][0], t[1][1], t[1][2]));
                    let c = placed.at.transform_point3(vec3(t[2][0], t[2][1], t[2][2]));
                    let e1 = b - a;
                    let e2 = c - a;
                    let Some(normal) = e1.cross(e2).try_normalize() else {
                        continue;
                    };
                    let lo = a.min(b).min(c);
                    let hi = a.max(b).max(c);
                    tris.push(Tri {
                        a,
                        e1,
                        e2,
                        normal,
                        lo,
                        hi,
                        centroid: (a + b + c) * (1.0 / 3.0),
                        ceiling: false,
                        owner,
                        source: i as u32,
                    });
                }
            }
        }
        let mut nodes = Vec::with_capacity(tris.len() / 2 + 1);
        if !tris.is_empty() {
            let n = tris.len();
            nodes.push(BvhNode {
                lo: Vec3::ZERO,
                hi: Vec3::ZERO,
                first: 0,
                count: 0,
            });
            fill_node(&mut tris, &mut nodes, 0, 0, n);
        }
        Self { tris, nodes, terrain: level.terrain.clone() }
    }

    /// Walk the ray in metre intervals, including the 25 cm overhang
    /// of corner chamfers. Rebuild only the crossed cells, with no second
    /// copy of a kilometre of triangles in the editor.
    fn terrain_faces(&self, from: Vec3, dir: Vec3, max_t: f32,
                     mut test: impl FnMut(Vec3,Vec3,Vec3)->f32) {
        let Some(t) = &self.terrain else { return; };
        if super::level::terrain::inside(t,from) { return; }
        let g = &t.ground;
        let x = from.x - g.origin[0] as f32;
        let z = from.z - g.origin[1] as f32;
        let (mut start, mut end) = (0_f32,max_t);
        for (o,d,n) in [(x,dir.x,g.width),(z,dir.z,g.depth)] {
            if d==0. {
                if o<0. || o>n as f32 { return; }
            } else {
                let (a,b) = (-o/d,(n as f32-o)/d);
                start = start.max(a.min(b));
                end = end.min(a.max(b));
            }
        }
        let step = 1./dir.x.abs().max(dir.z.abs());
        while start<=end {
            let next = (start+step).min(end);
            let cells = |o: f32, d: f32, n: usize| {
                let a = o+d*start;
                let b = if d==0. {o} else {o+d*next};
                (a.min(b)-0.251).floor() as usize..((a.max(b)+1.251).floor() as usize).min(n)
            };
            for row in cells(z,dir.z,g.depth) {
                for col in cells(x,dir.x,g.width) {
                    super::level::terrain::faces(t,col,row,|[a,b,c,d],_| {
                        end = end.min(test(a,b,c)).min(test(a,c,d));
                    });
                }
            }
            if next>=end || next<=start { break; }
            start = next;
        }
    }

    pub fn terrain_hit(&self, from: Vec3, dir: Vec3, cut: Option<f32>, max_t: f32) -> Option<f32> {
        self.cast_inner(from,dir,cut,true,max_t,true,&|_|false,true,|_|true).map(|hit| hit.t)
    }

    /// Nearest front-facing triangle hit passing `filter`, below `cut`.
    pub fn cast(
        &self,
        from: Vec3,
        dir: Vec3,
        cut: Option<f32>,
        ceilings: bool,
        max_t: f32,
        filter: impl Fn(Vec3) -> bool,
    ) -> Option<MeshHit> {
        self.cast_inner(from, dir, cut, ceilings, max_t, false, &|_| false, false, filter)
    }

    /// Nearest triangle hit on either side (front or back), optionally skipping
    /// every triangle belonging to `skip_owner`.
    pub fn cast_two_sided(
        &self,
        from: Vec3,
        dir: Vec3,
        max_t: f32,
        skip_owner: Option<usize>,
    ) -> Option<MeshHit> {
        self.cast_past(from, dir, max_t, &|owner| skip_owner.is_some() && owner == skip_owner)
    }

    /// Nearest triangle hit on either side, past everything whose owner `skip` names.
    /// The level's own triangles have no owner.
    pub fn cast_past(&self, from: Vec3, dir: Vec3, max_t: f32, skip: &dyn Fn(Option<usize>) -> bool) -> Option<MeshHit> {
        self.cast_inner(from, dir, None, true, max_t, true, &|owner| skip(owner.map(|i| i as usize)), false, |_| true)
    }

    /// Nearest hit on block-out triangles only (`owner == None`), on either side.
    pub fn cast_blockout(&self, from: Vec3, dir: Vec3, max_t: f32) -> Option<MeshHit> {
        self.cast_inner(from, dir, None, true, max_t, true, &|owner| owner.is_some(), false, |_| true)
    }

    #[allow(clippy::too_many_arguments)]
    fn cast_inner(
        &self,
        from: Vec3,
        dir: Vec3,
        cut: Option<f32>,
        ceilings: bool,
        max_t: f32,
        two_sided: bool,
        skip: &dyn Fn(Option<u32>) -> bool,
        terrain_only: bool,
        filter: impl Fn(Vec3) -> bool,
    ) -> Option<MeshHit> {
        let mut best_t = max_t;
        let mut best: Option<MeshHit> = None;
        let test = |a: Vec3, e1: Vec3, e2: Vec3, normal: Vec3, owner: Option<u32>, triangle: Option<u32>,
                    best_t: &mut f32, best: &mut Option<MeshHit>| {
            let nd = normal.dot(dir);
            if (!two_sided && nd >= 0.0) || !filter(normal) {
                return;
            }
            let p = dir.cross(e2);
            let det = e1.dot(p);
            if det.abs() < 1e-9 {
                return;
            }
            let inv_det = 1.0 / det;
            let s = from - a;
            let u = s.dot(p) * inv_det;
            if !(0.0..=1.0).contains(&u) {
                return;
            }
            let q = s.cross(e1);
            let v = dir.dot(q) * inv_det;
            if v < 0.0 || u + v > 1.0 {
                return;
            }
            let t = e2.dot(q) * inv_det;
            if t < 0.0 || t >= *best_t {
                return;
            }
            let point = from + dir * t;
            if cut.is_some_and(|c| point.y >= c) {
                return;
            }
            *best_t = t;
            *best = Some(MeshHit {
                t,
                point,
                normal,
                owner: owner.map(|i| i as usize),
                triangle,
                back: nd > 0.0,
            });
        };
        if self.terrain.is_some() {
            self.terrain_faces(from, dir, max_t, |a,b,c| {
                let normal = (b-a).cross(c-a).normalize_or_zero();
                test(a,b-a,c-a,normal,None,None,&mut best_t,&mut best);
                best_t
            });
        }
        if terrain_only || self.nodes.is_empty() { return best; }
        let inv = dir.recip();
        let mut stack = [0u32; 64];
        let mut sp = 0usize;
        if aabb_hit(from, inv, self.nodes[0].lo, self.nodes[0].hi, best_t, cut).is_some() {
            stack[0] = 0;
            sp = 1;
        }
        while sp > 0 {
            sp -= 1;
            let node = &self.nodes[stack[sp] as usize];
            if node.count > 0 {
                let start = node.first as usize;
                let end = start + node.count as usize;
                for tri in &self.tris[start..end] {
                    if (!ceilings && tri.ceiling) || skip(tri.owner) {
                        continue;
                    }
                    test(tri.a, tri.e1, tri.e2, tri.normal, tri.owner, Some(tri.source), &mut best_t, &mut best);
                }
            } else {
                let left = node.first as usize;
                let right = left + 1;
                let tl = aabb_hit(
                    from,
                    inv,
                    self.nodes[left].lo,
                    self.nodes[left].hi,
                    best_t,
                    cut,
                );
                let tr = aabb_hit(
                    from,
                    inv,
                    self.nodes[right].lo,
                    self.nodes[right].hi,
                    best_t,
                    cut,
                );
                match (tl, tr) {
                    (Some(a), Some(b)) => {
                        if a <= b {
                            stack[sp] = right as u32;
                            stack[sp + 1] = left as u32;
                        } else {
                            stack[sp] = left as u32;
                            stack[sp + 1] = right as u32;
                        }
                        sp += 2;
                    }
                    (Some(_), None) => {
                        stack[sp] = left as u32;
                        sp += 1;
                    }
                    (None, Some(_)) => {
                        stack[sp] = right as u32;
                        sp += 1;
                    }
                    (None, None) => {}
                }
            }
        }
        best
    }
}

fn fill_node(tris: &mut [Tri], nodes: &mut Vec<BvhNode>, slot: usize, start: usize, end: usize) {
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    let (mut clo, mut chi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for t in &tris[start..end] {
        lo = lo.min(t.lo);
        hi = hi.max(t.hi);
        clo = clo.min(t.centroid);
        chi = chi.max(t.centroid);
    }
    let count = end - start;
    if count <= MeshBvh::LEAF {
        nodes[slot] = BvhNode {
            lo,
            hi,
            first: start as u32,
            count: count as u32,
        };
        return;
    }
    let ext = chi - clo;
    let axis = if ext.x >= ext.y && ext.x >= ext.z {
        0
    } else if ext.y >= ext.z {
        1
    } else {
        2
    };
    let mid = start + count / 2;
    tris[start..end].select_nth_unstable_by(mid - start, |a, b| {
        a.centroid[axis].total_cmp(&b.centroid[axis])
    });
    let left = nodes.len() as u32;
    nodes.push(BvhNode {
        lo: Vec3::ZERO,
        hi: Vec3::ZERO,
        first: 0,
        count: 0,
    });
    nodes.push(BvhNode {
        lo: Vec3::ZERO,
        hi: Vec3::ZERO,
        first: 0,
        count: 0,
    });
    nodes[slot] = BvhNode {
        lo,
        hi,
        first: left,
        count: 0,
    };
    fill_node(tris, nodes, left as usize, start, mid);
    fill_node(tris, nodes, left as usize + 1, mid, end);
}

fn aabb_hit(
    from: Vec3,
    inv: Vec3,
    lo: Vec3,
    hi: Vec3,
    max_t: f32,
    cut: Option<f32>,
) -> Option<f32> {
    if cut.is_some_and(|c| lo.y >= c) {
        return None;
    }
    let mut tmin = 0.0_f32;
    let mut tmax = max_t;
    for axis in 0..3 {
        let d_inv = inv[axis];
        if d_inv.is_finite() {
            let t0 = (lo[axis] - from[axis]) * d_inv;
            let t1 = (hi[axis] - from[axis]) * d_inv;
            tmin = tmin.max(t0.min(t1));
            tmax = tmax.min(t0.max(t1));
        } else if from[axis] < lo[axis] || from[axis] > hi[axis] {
            return None;
        }
    }
    (tmax >= tmin).then_some(tmin)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::level::{Kind, Placed};
    use glam::Affine3A;
    use gw_assets::rigid::Painted;
    use std::path::PathBuf;

    fn quad_mesh(z: f32) -> Vec<[f32; 6]> {
        // Front face looks toward +Z: (a, b, c) CCW from +Z.
        vec![
            [-1., 0., z, 1., 1., 1.],
            [1., 0., z, 1., 1., 1.],
            [1., 2., z, 1., 1., 1.],
            [-1., 0., z, 1., 1., 1.],
            [1., 2., z, 1., 1., 1.],
            [-1., 2., z, 1., 1., 1.],
        ]
    }

    fn test_level() -> Level {
        Level {
            terrain: None,
            markers: vec![],
            marker_sources: vec![],
            cells: 1,
            mesh: quad_mesh(0.0),
            uv: vec![[0., 0.]; 6],
            solids: vec![],
            paint: vec![0, 0],
            normals: vec![],
        }
    }

    fn rigid_kind(id: &str, mesh: Vec<[f32; 6]>) -> Kind {
        let painted = Painted {
            mesh,
            ..Painted::default()
        };
        Kind {
            id: id.into(),
            path: PathBuf::new(),
            model: Shape::Rigid(painted),
            surface: None,
            lo: vec3(-1., 0., 0.),
            hi: vec3(1., 2., 0.),
        }
    }

    #[test]
    fn models_two_sided_skip_owner_and_plain_build() {
        let level = test_level();
        let palette = vec!["stone".to_owned()];
        let models = Models {
            ranges: vec![],
            lods: Default::default(),
            cracks: Default::default(),
            own_light: Default::default(),
            hides: Default::default(),
            moves: vec![],
            riders: vec![],
            kinds: vec![
                rigid_kind("plate", quad_mesh(0.0)),
                Kind {
                    id: "critter".into(),
                    path: PathBuf::new(),
                    model: Shape::Skinned {
                        bytes: vec![],
                        clip: String::new(),
                        still: true,
                    },
                    surface: None,
                    lo: Vec3::ZERO,
                    hi: Vec3::ONE,
                },
            ],
            placed: vec![
                Placed {
                    kind: 0,
                    marker: 0,
                    at: Affine3A::from_translation(vec3(0., 0., 3.)),
                    yaw: 0.,
                    solid: true,
                    lo: vec3(-1., 0., 3.),
                    hi: vec3(1., 2., 3.),
                },
                Placed {
                    kind: 0,
                    marker: 1,
                    at: Affine3A::from_translation(vec3(0., 0., 1.5)),
                    yaw: 0.,
                    solid: true,
                    lo: vec3(-1., 0., 1.5),
                    hi: vec3(1., 2., 1.5),
                },
                Placed {
                    kind: 1,
                    marker: 2,
                    at: Affine3A::from_translation(vec3(0., 0., 4.)),
                    yaw: 0.,
                    solid: false,
                    lo: vec3(0., 0., 4.),
                    hi: vec3(1., 1., 5.),
                },
            ],
            ..Default::default()
        };

        // `build` without models hits the block-out at z=0, ignoring models.
        let plain = MeshBvh::build(&level, &palette);
        let h_plain = plain
            .cast(vec3(0., 1., 5.), Vec3::NEG_Z, None, true, 10., |_| true)
            .unwrap();
        assert!((h_plain.t - 5.0).abs() < 1e-4);
        assert_eq!(h_plain.owner, None);
        assert!(!h_plain.back);

        // Front-only cast from behind (z=-2 toward +Z) misses the back face.
        assert!(
            plain
                .cast(vec3(0., 1., -2.), Vec3::Z, None, true, 10., |_| true)
                .is_none()
        );

        let full = MeshBvh::build_with_models(&level, &palette, &models);
        // Model 0 at z=3 hides model 1 (z=1.5) and block-out (z=0) from z=5.
        let h0 = full
            .cast_two_sided(vec3(0., 1., 5.), Vec3::NEG_Z, 10., None)
            .unwrap();
        assert!((h0.t - 2.0).abs() < 1e-4);
        assert_eq!(h0.owner, Some(0));
        assert!(!h0.back);

        // Skipping owner 0 skips only model 0 and hits model 1 at z=1.5.
        let h1 = full
            .cast_two_sided(vec3(0., 1., 5.), Vec3::NEG_Z, 10., Some(0))
            .unwrap();
        assert!((h1.t - 3.5).abs() < 1e-4);
        assert_eq!(h1.owner, Some(1));

        // Skipping owner 1 still hits model 0 first.
        let h_keep0 = full
            .cast_two_sided(vec3(0., 1., 5.), Vec3::NEG_Z, 10., Some(1))
            .unwrap();
        assert_eq!(h_keep0.owner, Some(0));

        // Two-sided cast from behind hits the back face with `back == true`.
        let h_back = full
            .cast_two_sided(vec3(0., 1., -2.), Vec3::Z, 10., None)
            .unwrap();
        assert!((h_back.t - 2.0).abs() < 1e-4);
        assert_eq!(h_back.owner, None);
        assert!(h_back.back);

        // Block-out-only cast skips both models and matches `plain`.
        let h_block = full
            .cast_blockout(vec3(0., 1., 5.), Vec3::NEG_Z, 10.)
            .unwrap();
        assert!((h_block.t - h_plain.t).abs() < 1e-4);
        assert_eq!(h_block.owner, None);
    }
}
