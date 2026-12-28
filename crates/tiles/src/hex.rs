//! Flat-top axial grid. Q advances down-right and R down in screen space.
//! Projection works relative to an anchor to keep distant cells pickable.
use glam::{Vec2, vec2};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

#[derive(Debug, Clone, Copy, Eq, PartialEq, Hash, Ord, PartialOrd, Default)]
pub struct Hex {
    pub q: i32,
    pub r: i32,
}
impl Hex {
    pub const fn new(q: i32, r: i32) -> Self {
        Self { q, r }
    }
    pub fn distance(self, to: Self) -> u64 {
        let q = i64::from(self.q) - i64::from(to.q);
        let r = i64::from(self.r) - i64::from(to.r);
        q.unsigned_abs()
            .max(r.unsigned_abs())
            .max((q + r).unsigned_abs())
    }
    pub fn neighbours(self) -> impl Iterator<Item = Self> {
        [(1, 0), (0, 1), (-1, 1), (-1, 0), (0, -1), (1, -1)]
            .into_iter()
            .filter_map(move |(q, r)| {
                Some(Self::new(self.q.checked_add(q)?, self.r.checked_add(r)?))
            })
    }
}
const ROOT: f32 = 1.732_050_8;

#[derive(Clone, Copy, Debug)]
pub struct Grid {
    anchor: Hex,
    origin: Vec2,
    edge: f32,
}
impl Grid {
    pub fn new(anchor: Hex, origin: Vec2, edge: f32) -> Option<Self> {
        (origin.is_finite() && edge.is_finite() && edge > 0.).then_some(Self {
            anchor,
            origin,
            edge,
        })
    }
    pub fn edge(self) -> f32 {
        self.edge
    }
    pub fn center(self, cell: Hex) -> Vec2 {
        let q = (i64::from(cell.q) - i64::from(self.anchor.q)) as f32;
        let r = (i64::from(cell.r) - i64::from(self.anchor.r)) as f32;
        self.origin + vec2(1.5 * q, ROOT * (r + 0.5 * q)) * self.edge
    }
    pub fn vertices(self, cell: Hex) -> [Vec2; 6] {
        let c = self.center(cell);
        let h = ROOT * 0.5;
        [
            vec2(1., 0.),
            vec2(0.5, h),
            vec2(-0.5, h),
            vec2(-1., 0.),
            vec2(-0.5, -h),
            vec2(0.5, -h),
        ]
        .map(|v| c + v * self.edge)
    }
    pub fn pick(self, pixel: Vec2) -> Option<Hex> {
        let d = (pixel - self.origin) / self.edge;
        if !d.is_finite() {
            return None;
        }
        let q = f64::from(d.x) / 1.5;
        let r = f64::from(d.y) / f64::from(ROOT) - q * 0.5;
        let s = -q - r;
        let (mut a, mut b, c) = (q.round(), r.round(), s.round());
        let (dq, dr, ds) = ((q - a).abs(), (r - b).abs(), (s - c).abs());
        if dq > dr && dq > ds {
            a = -b - c
        } else if dr > ds {
            b = -a - c
        }
        let abs = |offset: f64, base: i32| {
            i32::try_from((offset as i64).checked_add(i64::from(base))?).ok()
        };
        Some(Hex::new(abs(a, self.anchor.q)?, abs(b, self.anchor.r)?))
    }
}

/// Least-cost traversal. The caller supplies directed edge costs, including
/// impassable edges (None). Fail closed if a search exceeds its cell limit.
#[derive(Debug)]
pub struct Reach(BTreeMap<Hex, (u32, Option<Hex>)>);
impl Reach {
    pub fn search(
        start: Hex,
        budget: u32,
        limit: usize,
        mut step: impl FnMut(Hex, Hex) -> Option<u32>,
    ) -> Option<Self> {
        if limit == 0 {
            return None;
        }
        let mut cells = BTreeMap::from([(start, (0, None))]);
        let mut queue = BinaryHeap::from([Reverse((0u32, start))]);
        while let Some(Reverse((spent, from))) = queue.pop() {
            if cells[&from].0 != spent {
                continue;
            }
            for to in from.neighbours() {
                let Some(cost) = step(from, to).and_then(|n| spent.checked_add(n)) else {
                    continue;
                };
                if cost > budget || cells.get(&to).is_some_and(|c| c.0 <= cost) {
                    continue;
                }
                cells.insert(to, (cost, Some(from)));
                if cells.len() > limit {
                    return None;
                }
                queue.push(Reverse((cost, to)));
            }
        }
        Some(Self(cells))
    }
    pub fn cells(&self) -> impl Iterator<Item = (Hex, u32)> + '_ {
        self.0.iter().map(|(&h, &(cost, _))| (h, cost))
    }
    pub fn cost(&self, to: Hex) -> Option<u32> {
        self.0.get(&to).map(|x| x.0)
    }
    /// Steps to enter, excluding the origin.
    pub fn path(&self, mut to: Hex) -> Option<Vec<Hex>> {
        let mut path = Vec::new();
        while let Some(prev) = self.0.get(&to)?.1 {
            path.push(to);
            to = prev;
        }
        path.reverse();
        Some(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn flat_top_roundtrips_at_large_offsets() {
        let anchor = Hex::new(-900_000_000, 500_000_000);
        let grid = Grid::new(anchor, vec2(321., 210.), 17.).unwrap();
        for c in anchor.neighbours().chain([anchor]) {
            assert_eq!(grid.pick(grid.center(c)), Some(c));
            for v in grid.vertices(c) {
                assert_eq!(grid.pick(grid.center(c).lerp(v, 0.99)), Some(c));
            }
        }
        assert_eq!(grid.pick(Vec2::NAN), None);
        assert_eq!(grid.pick(Vec2::splat(f32::MAX)), None);
        assert_eq!(
            Hex::new(i32::MIN, i32::MIN).distance(Hex::new(i32::MAX, i32::MAX)),
            8589934590
        );
        assert_eq!(Hex::new(i32::MAX, i32::MAX).neighbours().count(), 2);
    }
    #[test]
    fn weighted_detour_and_search_limits() {
        let start = Hex::default();
        let detour = Reach::search(start, 3, 37, |_, to| match (to.q, to.r) {
            (1, 0) => Some(3),
            (1, -1) => None,
            _ => Some(1),
        })
        .unwrap();
        let end = Hex::new(2, 0);
        assert_eq!(detour.cost(end), Some(3));
        assert_eq!(
            detour.path(end),
            Some(vec![Hex::new(0, 1), Hex::new(1, 1), end])
        );
        assert_eq!(detour.path(start), Some(vec![]));
        assert_eq!(detour.path(Hex::new(1, -1)), None);
        assert!(Reach::search(start, 1, 6, |_, _| Some(1)).is_none());
        assert!(Reach::search(start, 1, 7, |_, _| Some(0)).is_none());
        assert_eq!(
            Reach::search(start, u32::MAX, 7, |_, _| Some(u32::MAX))
                .unwrap()
                .cells()
                .count(),
            7
        );
        let circle = Reach::search(start, 15, 721, |_, _| Some(1)).unwrap();
        assert_eq!(circle.cells().count(), 721);
        for (h, cost) in circle.cells() {
            assert_eq!(start.distance(h), u64::from(cost));
        }
    }
}
