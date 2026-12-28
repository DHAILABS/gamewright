//! Shared reverse breadth-first fields on a walkable grid. Rebuild on obstacle
//! changes. The collision resolver uses one snapshot for all steering decisions.
use glam::{IVec2, Vec2};
use std::collections::{BTreeMap, VecDeque};
pub struct Streets {
    w: i32,
    h: i32,
    origin: Vec2,
    cell: f32,
    closed: Vec<bool>,
    fields: BTreeMap<usize, Vec<u32>>,
}
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Walker {
    pub at: Vec2,
    pub target: Vec2,
    pub speed: f32,
    pub radius: f32,
}
impl Streets {
    pub fn new(origin: Vec2, size: [usize; 2], cell: f32) -> Option<Self> {
        let n = size[0].checked_mul(size[1])?;
        if n == 0 || n > 1_000_000 || !origin.is_finite() || !cell.is_finite() || cell < 0.001 {
            return None;
        }
        Some(Self {
            w: size[0] as i32,
            h: size[1] as i32,
            origin,
            cell,
            closed: vec![false; n],
            fields: BTreeMap::new(),
        })
    }
    fn index(&self, p: IVec2) -> Option<usize> {
        (p.x >= 0 && p.x < self.w && p.y >= 0 && p.y < self.h)
            .then(|| (p.x + p.y * self.w) as usize)
    }
    fn coord(&self, p: Vec2) -> IVec2 {
        ((p - self.origin) / self.cell).floor().as_ivec2()
    }
    fn neighbours(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        let p = IVec2::new(i as i32 % self.w, i as i32 / self.w);
        [IVec2::X, -IVec2::X, IVec2::Y, -IVec2::Y]
            .into_iter()
            .filter_map(move |d| self.index(p + d))
            .filter(|&i| !self.closed[i])
    }
    pub fn block(&mut self, min: Vec2, max: Vec2, blocked: bool) {
        if !min.is_finite() || !max.is_finite() {
            return;
        }
        let a = self.coord(min).max(IVec2::ZERO);
        let b = self.coord(max).min(IVec2::new(self.w - 1, self.h - 1));
        for y in a.y..=b.y {
            for x in a.x..=b.x {
                let i = (y * self.w + x) as usize;
                if self.closed[i] != blocked {
                    self.closed[i] = blocked;
                    self.fields.clear()
                }
            }
        }
    }
    pub fn direction(&mut self, p: Vec2, goal: Vec2) -> Option<Vec2> {
        if !p.is_finite() || !goal.is_finite() {
            return None;
        }
        let i = self.index(self.coord(p))?;
        let g = self.index(self.coord(goal))?;
        if self.closed[g] {
            return None;
        }
        if i == g {
            return Some((goal - p).normalize_or_zero());
        }
        if !self.fields.contains_key(&g) {
            let mut f = vec![u32::MAX; self.closed.len()];
            f[g] = 0;
            let mut queue = VecDeque::from([g]);
            while let Some(j) = queue.pop_front() {
                for k in self.neighbours(j) {
                    if f[k] == u32::MAX {
                        f[k] = f[j] + 1;
                        queue.push_back(k)
                    }
                }
            }
            if self.fields.len() >= 32 {
                self.fields.pop_first();
            }
            self.fields.insert(g, f);
        }
        let f = &self.fields[&g];
        let k = self
            .neighbours(i)
            .filter(|&j| f[j] < f[i])
            .min_by_key(|&j| f[j])?;
        let q = Vec2::new((k as i32 % self.w) as f32, (k as i32 / self.w) as f32);
        Some((self.origin + (q + Vec2::splat(0.5)) * self.cell - p).normalize_or_zero())
    }
    pub fn advance(&mut self, actors: &mut [Walker], dt: f32) {
        if !dt.is_finite() || dt <= 0. {
            return;
        }
        let old = actors.to_vec();
        for (i, a) in actors.iter_mut().enumerate() {
            let Some(wish) = self.direction(a.at, a.target) else {
                continue;
            };
            let mut velocity = wish;
            for (j, b) in old.iter().enumerate() {
                if i == j {
                    continue;
                }
                let d = a.at - b.at;
                let limit = (a.radius + b.radius) * 1.6;
                if d.length_squared() < limit * limit {
                    let normal = if d == Vec2::ZERO {
                        if i < j { Vec2::X } else { -Vec2::X }
                    } else {
                        d.normalize()
                    };
                    velocity += (normal * 1.85 + wish.perp() * 0.48) * (1. - d.length() / limit)
                }
            }
            let step = (a.speed * dt)
                .max(0.)
                .min(self.cell * 0.35)
                .min(a.at.distance(a.target));
            let p = a.at + velocity.clamp_length_max(1.) * step;
            if self.index(self.coord(p)).is_some_and(|i| !self.closed[i]) {
                a.at = p
            }
        }
    }
}
#[test]
fn doors_invalidate_shared_routes() {
    let mut s = Streets::new(Vec2::ZERO, [15, 7], 1.).unwrap();
    let a = Vec2::splat(1.5);
    let b = Vec2::new(13.5, 1.5);
    assert_eq!(s.direction(a, b), Some(Vec2::X));
    s.block(Vec2::new(6., 0.), Vec2::new(6., 6.), true);
    assert_eq!(s.direction(a, b), None);
    s.block(Vec2::new(6., 5.), Vec2::new(6., 5.), false);
    let mut actors = [Walker {
        at: a,
        target: b,
        radius: 0.2,
        speed: 2.,
    }];
    for _ in 0..500 {
        s.advance(&mut actors, 0.05)
    }
    assert!(actors[0].at.distance(b) < 0.05)
}
