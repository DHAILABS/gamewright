//! Bounded A* on a local grid with exact swept-disk obstacle tests.
//! The grid is anchored at the start. Endpoints and smoothed segments stay in world units.
pub mod avoidance;
pub mod passage;
pub mod links;
use crate::Rect;
use glam::{IVec2, Vec2};
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Invalid,
    Blocked,
    Budget,
    Unreachable,
}
pub struct Navigator<'a> {
    pub obstacles: &'a [Rect],
    pub radius: f32,
    pub spacing: f32,
    /// Maximum distance from the start, including detours.
    pub range: f32,
    pub max_expansions: usize,
}
impl Navigator<'_> {
    fn valid(&self) -> bool {
        self.radius > 0.
            && self.radius.is_finite()
            && self.range.is_finite()
            && self.spacing > 0.
            && self.spacing.is_finite()
            && self.range >= self.spacing
            && self.range / self.spacing <= 4096.
    }
    /// Sample terrain at intervals no longer than half a grid step.
    /// Obstacles are continuous even when thinner than the terrain samples.
    pub fn clear(&self, a: Vec2, b: Vec2, land: &impl Fn(Vec2) -> bool) -> bool {
        if !self.valid() || !a.is_finite() || !b.is_finite() || a.distance(b) > 2. * self.range {
            return false;
        }
        let delta = b - a;
        let pad = Vec2::splat(self.radius);
        let min = a.min(b) - pad;
        let max = a.max(b) + pad;
        for r in self.obstacles {
            let size = r.axis.abs() * r.half.x + r.axis.perp().abs() * r.half.y;
            if (r.center + size).cmplt(min).any() || (r.center - size).cmpgt(max).any() {
                continue;
            }
            if r.touches(a, self.radius)
                || r.touches(b, self.radius)
                || r.cast_disk(a, delta, self.radius).is_some()
            {
                return false;
            }
        }
        let n = ((delta.length() / self.spacing * 2.).ceil() as u32).max(1);
        (0..=n).all(|i| land(a + delta * (i as f32 / n as f32)))
    }
    pub fn route(
        &self,
        start: Vec2,
        end: Vec2,
        land: impl Fn(Vec2) -> bool,
    ) -> Result<Vec<Vec2>, Failure> {
        self.search(start, end, 0., land)
    }
    /// Route to the target when it is walkable. For an occupied marker,
    /// sample eight directions on each of up to sixteen concentric rings.
    /// All candidates share one search and one expansion budget.
    pub fn approach(
        &self,
        start: Vec2,
        end: Vec2,
        reach: f32,
        land: impl Fn(Vec2) -> bool,
    ) -> Result<Vec<Vec2>, Failure> {
        if !reach.is_finite() || reach <= 0. || reach > self.range {
            return Err(Failure::Invalid);
        }
        self.search(start, end, reach, land)
    }
    fn search(
        &self,
        start: Vec2,
        end: Vec2,
        reach: f32,
        land: impl Fn(Vec2) -> bool,
    ) -> Result<Vec<Vec2>, Failure> {
        if !self.valid()
            || !start.is_finite()
            || !end.is_finite()
            || start.distance(end) > self.range
        {
            return Err(Failure::Invalid);
        }
        if !self.clear(start, start, &land) {
            return Err(Failure::Blocked);
        }
        let mut candidates = Vec::new();
        let goals = if self.clear(end, end, &land) {
            std::slice::from_ref(&end)
        } else {
            if reach == 0. {
                return Err(Failure::Blocked);
            }
            let direction = (start - end).normalize_or_zero();
            let rings = (reach / self.spacing).ceil().clamp(1., 16.) as usize;
            for ring in 1..=rings {
                let radius = reach * (ring as f32 / rings as f32);
                for turn in [0., 1., -1., 2., -2., 3., -3., 4.] {
                    let unit =
                        Vec2::from_angle(turn * std::f32::consts::FRAC_PI_4).rotate(direction);
                    let goal = end + unit * radius;
                    if start.distance(goal) <= self.range && self.clear(goal, goal, &land) {
                        candidates.push(goal);
                    }
                }
            }
            if candidates.is_empty() {
                return Err(Failure::Blocked);
            }
            &candidates[..]
        };
        if start == goals[0] {
            return Ok(vec![start]);
        }
        if self.clear(start, goals[0], &land) {
            return Ok(vec![start, goals[0]]);
        }
        // Pay for a local broad phase only after the direct route fails.
        // Each grid expansion reuses one query for all eight candidates.
        let broad = if self.obstacles.len() > 32 {
            let mut index = crate::spatial::Spatial::<()>::default();
            for &footprint in self.obstacles {
                index.insert(
                    1,
                    crate::Body {
                        footprint,
                        heights: [0., 1.],
                        target: None,
                    },
                );
            }
            Some(index)
        } else {
            None
        };
        let mut nearby = Vec::new();
        let world = |p: IVec2| start + p.as_vec2() * self.spacing;
        let estimate = |p: IVec2| (world(p).distance(end) / self.spacing * 1000.).floor() as u32;
        let mut records = HashMap::from([(IVec2::ZERO, (0u32, IVec2::ZERO))]);
        let mut queue = BinaryHeap::from([Reverse((estimate(IVec2::ZERO), 0u32, [0i32; 2]))]);
        let mut best_score = f32::INFINITY;
        let mut best = None;
        let mut left = self.max_expansions;
        while let Some(Reverse((bound, cost, xy))) = queue.pop() {
            let pos = IVec2::from_array(xy);
            if cost != records[&pos].0 {
                continue;
            }
            if left == 0 || bound as f32 >= best_score {
                break;
            }
            left -= 1;
            let at = world(pos);
            let local = if let Some(index) = &broad {
                let pad = Vec2::splat(self.radius + self.spacing * 1.5);
                nearby.clear();
                nearby.extend(index.query(at - pad, at + pad, 1).map(|b| b.footprint));
                Navigator {
                    obstacles: &nearby,
                    ..*self
                }
            } else {
                Navigator { ..*self }
            };
            // Charge twice the remaining stand-off distance to favour
            // closer approaches over small shortcuts. The straight-line
            // estimate to the marker is a lower bound on this total cost.
            // Once the frontier cannot improve it, stop exploring.
            for &goal in goals {
                let segment = at.distance(goal);
                if segment > self.spacing * 1.5 {
                    continue;
                }
                let score =
                    cost as f32 + (segment + 2. * goal.distance(end)) / self.spacing * 1000.;
                if score < best_score && local.clear(at, goal, &land) {
                    best_score = score;
                    best = Some((pos, goal));
                }
            }
            if best.is_some() && goals.len() == 1 {
                break;
            }
            for y in -1..=1 {
                for x in -1..=1 {
                    if x == 0 && y == 0 {
                        continue;
                    }
                    let next = pos + IVec2::new(x, y);
                    let point = world(next);
                    if start.distance(point) > self.range {
                        continue;
                    }
                    let g = cost + if x == 0 || y == 0 { 1000 } else { 1415 };
                    if records.get(&next).is_some_and(|&(old, _)| old <= g) {
                        continue;
                    }
                    if local.clear(at, point, &land) {
                        records.insert(next, (g, pos));
                        queue.push(Reverse((g + estimate(next), g, next.to_array())));
                    }
                }
            }
        }
        let (mut pos, goal) = best.ok_or(if left == 0 {
            Failure::Budget
        } else {
            Failure::Unreachable
        })?;
        if goal == start {
            return Ok(vec![start]);
        }
        let mut points = vec![goal];
        if world(pos) != goal {
            points.push(world(pos));
        }
        while pos != IVec2::ZERO {
            pos = records[&pos].1;
            points.push(world(pos));
        }
        points.reverse();
        let mut path = vec![start];
        let mut anchor = start;
        for pair in points[1..].windows(2) {
            if !self.clear(anchor, pair[1], &land) {
                path.push(pair[0]);
                anchor = pair[0];
            }
        }
        path.push(goal);
        Ok(path)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use glam::vec2;
    fn nav(obstacles: &[Rect]) -> Navigator<'_> {
        Navigator {
            obstacles,
            radius: 0.24,
            spacing: 0.25,
            range: 6.,
            max_expansions: 3000,
        }
    }
    #[test]
    fn occupied_marker_uses_reachable_side_under_one_budget() {
        let mut n = nav(&[]);
        let start = vec2(-2., 0.);
        let end = Vec2::ZERO;
        let land = |p: Vec2| p.length() >= 0.2 && (p.x <= -0.61 || p.x >= -0.30);
        assert_eq!(n.route(start, end, land), Err(Failure::Blocked));
        assert_eq!(
            n.route(start, vec2(-0.25, 0.), land),
            Err(Failure::Unreachable)
        );
        n.max_expansions = 8;
        let path = n.approach(start, end, 1., land).unwrap();
        assert!(path.last().unwrap().distance(end) <= 1.);
        assert!(path.windows(2).all(|p| n.clear(p[0], p[1], &land)));
        n.max_expansions = 1;
        assert_eq!(n.approach(start, end, 1., land), Err(Failure::Budget));
        assert_eq!(
            n.approach(start, end, f32::INFINITY, land),
            Err(Failure::Invalid)
        );
    }
    #[test]
    fn rotating_door_replans_and_cannot_tunnel() {
        let a = vec2(-2., 0.);
        let b = vec2(2., 0.);
        let corridor = |p: Vec2| p.y.abs() < 0.95;
        let door = |angle: f32| {
            let axis = Vec2::from_angle(angle);
            Rect {
                center: vec2(0., -1.) + axis,
                axis,
                half: vec2(1., 0.002),
            }
        };
        let closed = [door(std::f32::consts::FRAC_PI_2)];
        let open = [door(0.)];
        assert_eq!(nav(&open).route(a, b, corridor), Ok(vec![a, b]));
        assert_eq!(
            nav(&closed).route(a, b, corridor),
            Err(Failure::Unreachable)
        );
        let tilted = [door(1.2)];
        let n = nav(&tilted);
        let route = n.route(a, b, |_| true).unwrap();
        assert!(route.len() > 2);
        assert!(route.windows(2).all(|p| n.clear(p[0], p[1], &|_| true)));
        assert_eq!(n.route(a, b, |_| true).unwrap(), route);
    }
    #[test]
    fn terrain_budget_and_blocked_destinations() {
        let mut n = nav(&[]);
        let a = Vec2::ZERO;
        let b = Vec2::X * 3.;
        let dry = |p: Vec2| (p.x - 1.5).abs() > 0.3 || p.y.abs() > 1.;
        assert!(n.route(a, b, dry).unwrap().len() > 2);
        assert_eq!(n.route(a, b, |_| false), Err(Failure::Blocked));
        n.max_expansions = 1;
        assert_eq!(n.route(a, b, dry), Err(Failure::Budget));
        assert_eq!(n.route(a, b * 10., dry), Err(Failure::Invalid));
    }
}

/// Follows a solved path at a bounded speed. Each segment is checked again
/// against the current world. A blocked step leaves the last safe point intact.
#[derive(Debug)]
pub struct Follower {
    points: Vec<Vec2>,
    next: usize,
    position: Vec2,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    Moving,
    Arrived,
    Replan,
}
impl Follower {
    pub fn new(points: Vec<Vec2>) -> Result<Self, Failure> {
        if points.is_empty() || points.iter().any(|p| !p.is_finite()) {
            return Err(Failure::Invalid);
        }
        Ok(Self {
            position: points[0],
            points,
            next: 1,
        })
    }
    pub fn position(&self) -> Vec2 {
        self.position
    }
    pub fn goal(&self) -> Vec2 {
        *self.points.last().unwrap()
    }
    pub fn advance(
        &mut self,
        mut distance: f32,
        mut clear: impl FnMut(Vec2, Vec2) -> bool,
    ) -> Progress {
        if !distance.is_finite() || distance < 0. {
            return Progress::Replan;
        }
        while let Some(&point) = self.points.get(self.next) {
            let length = self.position.distance(point);
            if length == 0. {
                self.next += 1;
                continue;
            }
            if distance <= 0. {
                return Progress::Moving;
            }
            let dest = if length <= distance {
                point
            } else {
                self.position.lerp(point, distance / length)
            };
            if !clear(self.position, dest) {
                return Progress::Replan;
            }
            self.position = dest;
            if length > distance {
                return Progress::Moving;
            }
            distance -= length;
            self.next += 1;
        }
        Progress::Arrived
    }
}
#[test]
fn follower_spends_motion_across_corners_and_rechecks_each_leg() {
    let mut mover = Follower::new(vec![Vec2::ZERO, Vec2::X, Vec2::X, Vec2::ONE]).unwrap();
    assert_eq!(mover.advance(1.3, |_, _| true), Progress::Moving);
    assert!(mover.position().distance(Vec2::new(1., 0.3)) < 1e-6);
    let previous = mover.position();
    assert_eq!(mover.advance(3., |_, _| false), Progress::Replan);
    assert_eq!(mover.position(), previous);
    assert_eq!(mover.advance(3., |_, _| true), Progress::Arrived);
    assert_eq!(mover.position(), Vec2::ONE);
}
