//! Navigation mesh baked from triangles, for routes longer than a local grid
//! search can afford and for worlds with more than one level.
//!
//! The bake voxelises the geometry, keeps the floors an agent of the given
//! size can stand on, pulls them back from every edge by the agent radius and
//! merges what is left into rectangles joined by portals. A query runs A*
//! over the rectangles and pulls the route tight through the portals.
//!
//! ```
//! use glam::Vec3;
//! use gw_scene::navmesh::{Navmesh, Settings, Soup};
//! let mut soup = Soup::default();
//! soup.floor(Vec3::new(-10., 0., -10.), Vec3::new(10., 0., 10.));
//! soup.block(Vec3::new(-1., 0., -6.), Vec3::new(1., 3., 6.));
//! let mesh = Navmesh::bake(&soup, &Settings::default()).unwrap();
//! let path = mesh.path(Vec3::new(-8., 0., 0.), Vec3::new(8., 0., 0.), &[]).unwrap();
//! assert!(path.length > 16. && path.points.len() >= 3);
//! ```
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::{cmp::Ordering, collections::BinaryHeap};

const NONE: u32 = u32::MAX;
/// +X, +Z, -X, -Z. The opposite of direction `d` is `d ^ 2`.
const STEP: [(i32, i32); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];

/// Who the mesh is for. A different body needs a different bake.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Agent {
    pub radius: f32,
    pub height: f32,
    /// Highest ledge the agent walks up or down without a ramp.
    pub step: f32,
    /// Steepest ground that still counts as floor.
    pub slope_deg: f32,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// Horizontal voxel size. Gaps narrower than the agent plus two cells may close.
    pub cell: f32,
    /// Vertical voxel size.
    pub rise: f32,
    pub agent: Agent,
}
impl Default for Agent {
    /// An adult on foot.
    fn default() -> Self {
        Self {
            radius: 0.35,
            height: 1.8,
            step: 0.35,
            slope_deg: 40.,
        }
    }
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            cell: 0.25,
            rise: 0.1,
            agent: Agent::default(),
        }
    }
}
/// A box of floor that can be switched off in a query, such as a doorway.
/// Its floor never merges with its surroundings. Id 0 is ordinary ground.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Area {
    pub id: u8,
    pub min: Vec3,
    pub max: Vec3,
}
/// Everything the bake reads. Both faces of a triangle count.
#[derive(Clone, Debug, Default)]
pub struct Soup {
    pub triangles: Vec<[Vec3; 3]>,
    pub areas: Vec<Area>,
    /// Upright boxes known to be filled, as a footprint and a height range.
    /// Triangles alone cannot tell a pillar from a room, so without this a
    /// tall box keeps a pocket of floor inside it. `block` and `wall` add theirs.
    pub solids: Vec<(crate::Rect, [f32; 2])>,
    /// When not empty, only floor that connects to one of these points is
    /// kept. Use it for meshes whose insides or roofs should not be walkable.
    pub seeds: Vec<Vec3>,
}
impl Soup {
    /// A flat rectangle between two opposite corners at the height of `min`.
    pub fn floor(&mut self, min: Vec3, max: Vec3) {
        let (a, b, c, d) = (
            min,
            Vec3::new(max.x, min.y, min.z),
            Vec3::new(max.x, min.y, max.z),
            Vec3::new(min.x, min.y, max.z),
        );
        self.triangles.extend([[a, b, c], [a, c, d]]);
    }
    /// A sloped rectangle. `low` and `high` are opposite corners. The surface
    /// rises along X when `along_x`, otherwise along Z.
    pub fn ramp(&mut self, low: Vec3, high: Vec3, along_x: bool) {
        let y = |x: f32, z: f32| {
            let t = if along_x {
                (x - low.x) / (high.x - low.x)
            } else {
                (z - low.z) / (high.z - low.z)
            };
            low.y + (high.y - low.y) * t
        };
        let corner = |x: f32, z: f32| Vec3::new(x, y(x, z), z);
        let (a, b, c, d) = (
            corner(low.x, low.z),
            corner(high.x, low.z),
            corner(high.x, high.z),
            corner(low.x, high.z),
        );
        self.triangles.extend([[a, b, c], [a, c, d]]);
    }
    /// A solid axis-aligned box. Its top is floor when something can reach it.
    pub fn block(&mut self, min: Vec3, max: Vec3) {
        let p = |i: usize| {
            Vec3::new(
                if i & 1 == 0 { min.x } else { max.x },
                if i & 2 == 0 { min.y } else { max.y },
                if i & 4 == 0 { min.z } else { max.z },
            )
        };
        for [a, b, c, d] in [
            [0, 1, 3, 2],
            [4, 6, 7, 5],
            [0, 4, 5, 1],
            [2, 3, 7, 6],
            [0, 2, 6, 4],
            [1, 5, 7, 3],
        ] {
            self.triangles.extend([[p(a), p(b), p(c)], [p(a), p(c), p(d)]]);
        }
        let footprint = crate::Rect {
            center: Vec2::new(min.x + max.x, min.z + max.z) * 0.5,
            axis: Vec2::X,
            half: Vec2::new(max.x - min.x, max.z - min.z) * 0.5,
        };
        self.solids.push((footprint, [min.y, max.y]));
    }
    /// An upright box turned about Y, such as a wall or a door leaf.
    pub fn wall(&mut self, rect: crate::Rect, y: [f32; 2]) {
        let side = Vec2::new(-rect.axis.y, rect.axis.x);
        let corner = |sx: f32, sz: f32, y: f32| {
            let p = rect.center + rect.axis * rect.half.x * sx + side * rect.half.y * sz;
            Vec3::new(p.x, y, p.y)
        };
        let ring = [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)];
        for i in 0..4 {
            let (a, b) = (ring[i], ring[(i + 1) % 4]);
            let quad = [
                corner(a.0, a.1, y[0]),
                corner(b.0, b.1, y[0]),
                corner(b.0, b.1, y[1]),
                corner(a.0, a.1, y[1]),
            ];
            self.triangles.extend([[quad[0], quad[1], quad[2]], [quad[0], quad[2], quad[3]]]);
        }
        for level in y {
            let q = ring.map(|(sx, sz)| corner(sx, sz, level));
            self.triangles.extend([[q[0], q[1], q[2]], [q[0], q[2], q[3]]]);
        }
        self.solids.push((rect, y));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BakeError {
    /// No triangles, or a coordinate that is not a finite number.
    NoGeometry,
    /// A size is zero, negative or not finite.
    BadSettings,
    /// The world is too large for this cell size. Raise `cell` or bake in pieces.
    TooLarge,
    /// A seed point has no floor under it.
    SeedOffFloor,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// No floor near the start.
    StartOffMesh,
    /// No floor near the goal.
    GoalOffMesh,
    /// Both ends are on the mesh but nothing open connects them.
    Unreachable,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Cell {
    /// Floor and ceiling in vertical voxels above the mesh origin.
    y: u16,
    ceiling: u16,
    area: u8,
    polygon: u32,
    link: [u32; 4],
}
/// A rectangle of connected floor. Heights can vary inside it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Polygon {
    pub min: Vec2,
    pub max: Vec2,
    pub area: u8,
    /// Lowest and highest floor inside.
    pub y: [f32; 2],
    portals: [u32; 2],
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Portal {
    from: u32,
    to: u32,
    /// First of this portal's crossing points in the search.
    node: u32,
    nodes: u32,
    a: Vec2,
    b: Vec2,
}
/// Corner points from start to goal. Walk them in straight lines and read
/// the ground height between them with [`Navmesh::height`].
#[derive(Clone, Debug, PartialEq)]
pub struct Path {
    pub points: Vec<Vec3>,
    /// Horizontal length in metres.
    pub length: f32,
    /// Rectangles crossed.
    pub polygons: usize,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Navmesh {
    pub settings: Settings,
    origin: Vec3,
    size: [u32; 2],
    /// `columns[i]..columns[i + 1]` indexes the cells of grid column `i`, lowest first.
    columns: Vec<u32>,
    cells: Vec<Cell>,
    polygons: Vec<Polygon>,
    portals: Vec<Portal>,
    nodes: u32,
    /// Which connected piece of floor each rectangle belongs to.
    islands: Vec<u32>,
}

#[derive(Clone, Copy)]
struct Span {
    column: u32,
    low: u16,
    high: u16,
    walk: bool,
}
/// Keep the part of a convex polygon with `low <= p[axis] <= high`.
fn clip(points: &[Vec3], axis: usize, low: f32, high: f32, out: &mut Vec<Vec3>, scratch: &mut Vec<Vec3>) {
    let half = |input: &[Vec3], bound: f32, keep_above: bool, out: &mut Vec<Vec3>| {
        out.clear();
        for i in 0..input.len() {
            let (a, b) = (input[i], input[(i + 1) % input.len()]);
            let (da, db) = (a[axis] - bound, b[axis] - bound);
            let (ia, ib) = if keep_above { (da >= 0., db >= 0.) } else { (da <= 0., db <= 0.) };
            if ia {
                out.push(a)
            }
            if ia != ib {
                out.push(a + (b - a) * (da / (da - db)))
            }
        }
    };
    half(points, low, true, scratch);
    half(scratch, high, false, out);
}

impl Navmesh {
    pub fn bake(soup: &Soup, settings: &Settings) -> Result<Self, BakeError> {
        let (cell, rise, agent) = (settings.cell, settings.rise, settings.agent);
        let sizes = [cell, rise, agent.radius, agent.height, agent.step, agent.slope_deg];
        if sizes.iter().any(|v| !v.is_finite()) || cell <= 0. || rise <= 0. || agent.height <= 0.
            || agent.radius < 0. || agent.step < 0. || !(0. ..90.).contains(&agent.slope_deg)
        {
            return Err(BakeError::BadSettings);
        }
        let mut points = soup.triangles.iter().flatten();
        let first = *points.next().ok_or(BakeError::NoGeometry)?;
        let (mut low, mut high) = (first, first);
        for p in soup.triangles.iter().flatten() {
            if !p.is_finite() {
                return Err(BakeError::NoGeometry);
            }
            (low, high) = (low.min(*p), high.max(*p));
        }
        let origin = Vec3::new(low.x - cell, low.y, low.z - cell);
        let width = ((high.x - origin.x) / cell).ceil() as u64 + 2;
        let depth = ((high.z - origin.z) / cell).ceil() as u64 + 2;
        let levels = ((high.y - low.y) / rise).ceil() as u64 + 2;
        if width * depth > 1 << 26 || levels >= u16::MAX as u64 {
            return Err(BakeError::TooLarge);
        }
        let (width, depth) = (width as u32, depth as u32);
        let voxel = |y: f32| ((y - origin.y) / rise).clamp(0., 65_000.);

        // 1. Every triangle leaves a vertical span in each column it touches.
        let flat = agent.slope_deg.to_radians().cos();
        let mut spans = vec![];
        let (mut row, mut piece, mut scratch) = (vec![], vec![], vec![]);
        for t in &soup.triangles {
            let normal = (t[1] - t[0]).cross(t[2] - t[0]);
            let Some(normal) = normal.try_normalize() else {
                continue;
            };
            let walk = normal.y.abs() >= flat;
            let (tmin, tmax) = (t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2]));
            let z0 = ((tmin.z - origin.z) / cell).floor().max(0.) as u32;
            let z1 = (((tmax.z - origin.z) / cell).floor() as u32).min(depth - 1);
            for z in z0..=z1 {
                let near = origin.z + z as f32 * cell;
                clip(t, 2, near, near + cell, &mut row, &mut scratch);
                if row.len() < 3 {
                    continue;
                }
                let (rmin, rmax) = row.iter().fold((f32::MAX, f32::MIN), |m, p| (m.0.min(p.x), m.1.max(p.x)));
                let x0 = ((rmin - origin.x) / cell).floor().max(0.) as u32;
                let x1 = (((rmax - origin.x) / cell).floor() as u32).min(width - 1);
                for x in x0..=x1 {
                    let left = origin.x + x as f32 * cell;
                    clip(&row, 0, left, left + cell, &mut piece, &mut scratch);
                    if piece.len() < 3 {
                        continue;
                    }
                    // Geometry that only touches the side of a cell is not in it.
                    let (pmin, pmax) = piece.iter().fold((Vec3::MAX, Vec3::MIN), |m, p| (m.0.min(*p), m.1.max(*p)));
                    let thin = cell * 1e-3;
                    if pmax.x - left < thin || left + cell - pmin.x < thin || pmax.z - near < thin || near + cell - pmin.z < thin {
                        continue;
                    }
                    let (ymin, ymax) = (pmin.y, pmax.y);
                    // A flat floor is a span of no thickness at its own height.
                    let low = voxel(ymin).floor() as u16;
                    spans.push(Span {
                        column: z * width + x,
                        low,
                        high: (voxel(ymax).round() as u16).max(low),
                        walk,
                    });
                }
            }
        }
        // The inside of a solid is not air. Its sides already cover the
        // columns they pass through. This fills the columns between them.
        for (rect, y) in &soup.solids {
            let reach = rect.half.length();
            let x0 = ((rect.center.x - reach - origin.x) / cell).floor().max(0.) as u32;
            let x1 = (((rect.center.x + reach - origin.x) / cell).ceil() as u32).min(width);
            let z0 = ((rect.center.y - reach - origin.z) / cell).floor().max(0.) as u32;
            let z1 = (((rect.center.y + reach - origin.z) / cell).ceil() as u32).min(depth);
            let side = Vec2::new(-rect.axis.y, rect.axis.x);
            let low = voxel(y[0]).floor() as u16;
            let high = (voxel(y[1]).round() as u16).max(low);
            for z in z0..z1 {
                for x in x0..x1 {
                    let centre = Vec2::new(origin.x + (x as f32 + 0.5) * cell, origin.z + (z as f32 + 0.5) * cell);
                    let local = centre - rect.center;
                    if local.dot(rect.axis).abs() <= rect.half.x && local.dot(side).abs() <= rect.half.y {
                        spans.push(Span {
                            column: z * width + x,
                            low,
                            high,
                            walk: false,
                        });
                    }
                }
            }
        }
        spans.sort_by_key(|s| (s.column, s.low, s.high));

        // 2. Merge what overlaps. A floor needs headroom up to the next span.
        let climb = (agent.step / rise).floor() as u16;
        let headroom = (agent.height / rise).ceil() as u16;
        let mut columns = vec![0u32; (width * depth) as usize + 1];
        let mut cells: Vec<Cell> = vec![];
        let mut solid: Vec<Span> = vec![];
        let mut i = 0;
        while i < spans.len() {
            let column = spans[i].column;
            solid.clear();
            while i < spans.len() && spans[i].column == column {
                let next = spans[i];
                i += 1;
                match solid.last_mut() {
                    Some(last) if next.low <= last.high => {
                        // Tops within a step share the better surface. Otherwise the higher one decides.
                        if next.high.abs_diff(last.high) <= climb {
                            last.walk |= next.walk
                        } else if next.high > last.high {
                            last.walk = next.walk
                        }
                        last.high = last.high.max(next.high)
                    }
                    _ => solid.push(next),
                }
            }
            for (k, span) in solid.iter().enumerate() {
                let ceiling = solid.get(k + 1).map_or(u16::MAX, |above| above.low);
                if span.walk && ceiling - span.high >= headroom {
                    let centre = Vec3::new(
                        origin.x + ((column % width) as f32 + 0.5) * cell,
                        origin.y + span.high as f32 * rise,
                        origin.z + ((column / width) as f32 + 0.5) * cell,
                    );
                    let area = soup
                        .areas
                        .iter()
                        .find(|a| centre.cmpge(a.min).all() && centre.cmple(a.max).all())
                        .map_or(0, |a| a.id);
                    cells.push(Cell {
                        y: span.high,
                        ceiling,
                        area,
                        polygon: NONE,
                        link: [NONE; 4],
                    });
                }
            }
            columns[column as usize + 1] = cells.len() as u32;
        }
        for c in 1..columns.len() {
            columns[c] = columns[c].max(columns[c - 1]);
        }

        // 3. Link each floor to the neighbour it can step onto.
        let column_of = |x: i32, z: i32| {
            (x >= 0 && z >= 0 && x < width as i32 && z < depth as i32).then(|| (z as u32 * width + x as u32) as usize)
        };
        for z in 0..depth as i32 {
            for x in 0..width as i32 {
                let here = column_of(x, z).unwrap();
                for at in columns[here]..columns[here + 1] {
                    let from = cells[at as usize];
                    for (d, (dx, dz)) in STEP.iter().enumerate() {
                        let Some(there) = column_of(x + dx, z + dz) else {
                            continue;
                        };
                        cells[at as usize].link[d] = (columns[there]..columns[there + 1])
                            .filter(|n| {
                                let to = cells[*n as usize];
                                to.y.abs_diff(from.y) <= climb
                                    && to.ceiling.min(from.ceiling).saturating_sub(to.y.max(from.y)) >= headroom
                            })
                            .min_by_key(|n| cells[*n as usize].y.abs_diff(from.y))
                            .unwrap_or(NONE);
                    }
                }
            }
        }
        for at in 0..cells.len() {
            for d in 0..4 {
                let to = cells[at].link[d];
                if to != NONE && cells[to as usize].link[d ^ 2] != at as u32 {
                    cells[at].link[d] = NONE
                }
            }
        }

        // 4. Pull the floor back from every edge by the agent radius. Each
        // cell learns the offset, in cells, to the nearest place with no floor
        // to step onto, in two sweeps. Two cells that far apart have a gap of
        // one cell less between them on each axis, and that gap must fit the radius.
        const FAR: (i32, i32) = (1 << 20, 1 << 20);
        let gap = |o: (i32, i32)| {
            let (x, z) = ((o.0.abs() - 1).max(0) as f32, (o.1.abs() - 1).max(0) as f32);
            x * x + z * z
        };
        // The cell one step along `first` then `second`, if both orders agree.
        let diagonal = |cells: &[Cell], at: usize, first: usize, second: usize| {
            let (a, b) = (cells[at].link[first], cells[at].link[second]);
            if a == NONE || b == NONE {
                return NONE;
            }
            let corner = cells[a as usize].link[second];
            if corner == cells[b as usize].link[first] { corner } else { NONE }
        };
        let mut nearest = vec![FAR; cells.len()];
        for at in 0..cells.len() {
            let mut best = FAR;
            for (d, step) in STEP.iter().enumerate() {
                let turn = (d + 1) % 4;
                let straight = (cells[at].link[d] == NONE).then_some(*step);
                let corner = (diagonal(&cells, at, d, turn) == NONE).then_some((step.0 + STEP[turn].0, step.1 + STEP[turn].1));
                for missing in [straight, corner].into_iter().flatten() {
                    if best == FAR || missing.0.abs() + missing.1.abs() < best.0.abs() + best.1.abs() {
                        best = missing
                    }
                }
            }
            nearest[at] = best;
        }
        let sweep = |nearest: &mut Vec<(i32, i32)>, at: usize, toward: [usize; 2]| {
            let [a, b] = toward;
            let around = [
                (cells[at].link[a], STEP[a]),
                (cells[at].link[b], STEP[b]),
                (diagonal(&cells, at, a, b), (STEP[a].0 + STEP[b].0, STEP[a].1 + STEP[b].1)),
                (diagonal(&cells, at, a ^ 2, b), (STEP[b].0 - STEP[a].0, STEP[b].1 - STEP[a].1)),
            ];
            for (neighbour, step) in around {
                if neighbour != NONE && nearest[neighbour as usize] != FAR {
                    let seen = nearest[neighbour as usize];
                    let through = (seen.0 + step.0, seen.1 + step.1);
                    if nearest[at] == FAR || gap(through) < gap(nearest[at]) {
                        nearest[at] = through
                    }
                }
            }
        };
        for at in 0..cells.len() {
            sweep(&mut nearest, at, [2, 3]);
        }
        for at in (0..cells.len()).rev() {
            sweep(&mut nearest, at, [0, 1]);
        }
        let needed = (agent.radius / cell).powi(2) - 1e-4;
        let mut alive: Vec<bool> = nearest.iter().map(|o| *o == FAR || gap(*o) >= needed).collect();
        for at in 0..cells.len() {
            for d in 0..4 {
                let to = cells[at].link[d];
                if to != NONE && !(alive[at] && alive[to as usize]) {
                    cells[at].link[d] = NONE
                }
            }
        }
        // With seeds, keep only the floor an agent could walk to from one of them.
        if !soup.seeds.is_empty() {
            let mut reached = vec![false; cells.len()];
            let mut stack = vec![];
            for seed in &soup.seeds {
                let x = ((seed.x - origin.x) / cell).floor();
                let z = ((seed.z - origin.z) / cell).floor();
                let inside = x >= 0. && z >= 0. && x < width as f32 && z < depth as f32;
                let column = if inside { z as usize * width as usize + x as usize } else { 0 };
                let floor = |c: &u32| origin.y + cells[*c as usize].y as f32 * rise;
                let start = (columns[column]..columns[column + 1])
                    .filter(|c| inside && alive[*c as usize])
                    .filter(|c| floor(c) <= seed.y + agent.step + rise && floor(c) >= seed.y - agent.height)
                    .min_by(|a, b| (floor(a) - seed.y).abs().total_cmp(&(floor(b) - seed.y).abs()))
                    .ok_or(BakeError::SeedOffFloor)?;
                if !std::mem::replace(&mut reached[start as usize], true) {
                    stack.push(start)
                }
            }
            while let Some(at) = stack.pop() {
                for next in cells[at as usize].link {
                    if next != NONE && !std::mem::replace(&mut reached[next as usize], true) {
                        stack.push(next)
                    }
                }
            }
            alive = reached;
        }

        // 5. Grow rectangles greedily: along X, then whole rows along Z.
        let mut polygons: Vec<Polygon> = vec![];
        let mut members: Vec<Vec<u32>> = vec![];
        let mut line: Vec<u32> = vec![];
        for z in 0..depth {
            for x in 0..width {
                let here = (z * width + x) as usize;
                for start in columns[here]..columns[here + 1] {
                    if !alive[start as usize] || cells[start as usize].polygon != NONE {
                        continue;
                    }
                    let (id, area) = (polygons.len() as u32, cells[start as usize].area);
                    let free = |cells: &[Cell], n: u32| {
                        n != NONE && cells[n as usize].polygon == NONE && cells[n as usize].area == area
                    };
                    line.clear();
                    line.push(start);
                    while let Some(next) = Some(cells[*line.last().unwrap() as usize].link[0]).filter(|n| free(&cells, *n)) {
                        line.push(next)
                    }
                    let mut owned = line.clone();
                    let mut rows = 1;
                    loop {
                        let below: Vec<u32> = line.iter().map(|c| cells[*c as usize].link[1]).collect();
                        if !below.iter().all(|n| free(&cells, *n))
                            || !below.windows(2).all(|w| cells[w[0] as usize].link[0] == w[1])
                        {
                            break;
                        }
                        owned.extend(&below);
                        line = below;
                        rows += 1;
                    }
                    let mut y = [u16::MAX, 0];
                    for c in &owned {
                        cells[*c as usize].polygon = id;
                        y = [y[0].min(cells[*c as usize].y), y[1].max(cells[*c as usize].y)];
                    }
                    let corner = |x: u32, z: u32| Vec2::new(origin.x + x as f32 * cell, origin.z + z as f32 * cell);
                    polygons.push(Polygon {
                        min: corner(x, z),
                        max: corner(x + (owned.len() / rows) as u32, z + rows as u32),
                        area,
                        y: y.map(|v| origin.y + v as f32 * rise),
                        portals: [0; 2],
                    });
                    members.push(owned);
                }
            }
        }

        // 6. A portal is a run of shared edge between two rectangles.
        let mut portals: Vec<Portal> = vec![];
        let mut nodes = 0;
        for (id, owned) in members.iter().enumerate() {
            let p = polygons[id];
            let columns_wide = ((p.max.x - p.min.x) / cell).round() as usize;
            let rows = owned.len() / columns_wide;
            let first = portals.len() as u32;
            for d in 0..4 {
                let count = if d % 2 == 0 { rows } else { columns_wide };
                let cell_at = |k: usize| match d {
                    0 => owned[k * columns_wide + columns_wide - 1],
                    1 => owned[(rows - 1) * columns_wide + k],
                    2 => owned[k * columns_wide],
                    _ => owned[k],
                };
                let point = |k: usize| match d {
                    0 => Vec2::new(p.max.x, p.min.y + k as f32 * cell),
                    1 => Vec2::new(p.min.x + k as f32 * cell, p.max.y),
                    2 => Vec2::new(p.min.x, p.min.y + k as f32 * cell),
                    _ => Vec2::new(p.min.x + k as f32 * cell, p.min.y),
                };
                let neighbour = |k: usize| {
                    let n = cells[cell_at(k) as usize].link[d];
                    if n == NONE { NONE } else { cells[n as usize].polygon }
                };
                let mut k = 0;
                while k < count {
                    let to = neighbour(k);
                    let begin = k;
                    while k < count && neighbour(k) == to {
                        k += 1
                    }
                    if to != NONE {
                        // A route may cross at either end or every two metres between.
                        let (a, b) = (point(begin), point(k));
                        let crossings = ((a.distance(b) / 2.).ceil() as u32 + 1).max(2);
                        portals.push(Portal {
                            from: id as u32,
                            to,
                            node: nodes,
                            nodes: crossings,
                            a,
                            b,
                        });
                        nodes += crossings;
                    }
                }
            }
            polygons[id].portals = [first, portals.len() as u32];
        }
        // 7. Number the connected pieces, so a route between two of them fails at once.
        let mut islands = vec![NONE; polygons.len()];
        let mut stack = vec![];
        for seed in 0..polygons.len() {
            if islands[seed] != NONE {
                continue;
            }
            islands[seed] = seed as u32;
            stack.push(seed);
            while let Some(at) = stack.pop() {
                let [begin, end] = polygons[at].portals;
                for portal in &portals[begin as usize..end as usize] {
                    if islands[portal.to as usize] == NONE {
                        islands[portal.to as usize] = seed as u32;
                        stack.push(portal.to as usize);
                    }
                }
            }
        }
        Ok(Self {
            settings: *settings,
            origin,
            size: [width, depth],
            columns,
            cells,
            polygons,
            portals,
            nodes,
            islands,
        })
    }

    pub fn polygons(&self) -> &[Polygon] {
        &self.polygons
    }
    /// How many separate pieces of floor there are. More than one means some
    /// floor cannot be reached from the rest, such as a roof or a sealed room.
    pub fn pieces(&self) -> usize {
        self.islands.iter().enumerate().filter(|(i, island)| **island == *i as u32).count()
    }
    /// Grid cells of floor that survived the bake. Each is `cell` metres square.
    pub fn floor_cells(&self) -> usize {
        self.cells.iter().filter(|c| c.polygon != NONE).count()
    }
    fn column(&self, p: Vec2) -> Option<usize> {
        let x = ((p.x - self.origin.x) / self.settings.cell).floor();
        let z = ((p.y - self.origin.z) / self.settings.cell).floor();
        (x >= 0. && z >= 0. && x < self.size[0] as f32 && z < self.size[1] as f32)
            .then(|| z as usize * self.size[0] as usize + x as usize)
    }
    fn level(&self, y: u16) -> f32 {
        self.origin.y + y as f32 * self.settings.rise
    }
    /// The floor in one grid column nearest in height to `y`, no more than
    /// `up` above it or `down` below it.
    fn floor_in(&self, column: usize, y: f32, up: f32, down: f32) -> Option<(u32, f32)> {
        (self.columns[column]..self.columns[column + 1])
            .map(|c| &self.cells[c as usize])
            .filter(|c| c.polygon != NONE)
            .map(|c| (c.polygon, self.level(c.y)))
            .filter(|(_, floor)| *floor <= y + up && *floor >= y - down)
            .min_by(|a, b| (y - a.1).abs().total_cmp(&(y - b.1).abs()))
    }
    /// Like `floor_in` for a point. The mesh includes its own edges: a point
    /// on the boundary between floor and no floor is on the floor.
    fn floor_at(&self, p: Vec2, y: f32, up: f32, down: f32) -> Option<(u32, f32)> {
        let nudge = self.settings.cell * 0.02;
        [(0., 0.), (-1., -1.), (1., -1.), (-1., 1.), (1., 1.)].iter().find_map(|(dx, dz)| {
            let column = self.column(p + Vec2::new(*dx, *dz) * nudge)?;
            self.floor_in(column, y, up, down)
        })
    }
    /// The floor for feet at this point: its rectangle and height. The feet
    /// may be one step below the floor or up to a body height above it.
    fn stand(&self, p: Vec3) -> Option<(u32, f32)> {
        let agent = self.settings.agent;
        self.floor_at(Vec2::new(p.x, p.z), p.y, agent.step + self.settings.rise, agent.height)
    }
    /// Follow a straight line over the floor in quarter-cell strides. Gives
    /// the floor height at each stride and returns the height at the end,
    /// or None where the floor stops or drops by more than a step.
    fn trace(&self, a: Vec3, b: Vec2, mut visit: impl FnMut(Vec3)) -> Option<f32> {
        let from = Vec2::new(a.x, a.z);
        let (_, mut y) = self.stand(a)?;
        let reach = self.settings.agent.step + self.settings.rise;
        let strides = (from.distance(b) / (self.settings.cell * 0.25)).ceil().max(1.) as usize;
        for i in 1..=strides {
            let p = from.lerp(b, i as f32 / strides as f32);
            y = self.floor_at(p, y, reach, reach)?.1;
            visit(Vec3::new(p.x, y, p.y));
        }
        Some(y)
    }
    /// Ground height where feet at this point would stand.
    pub fn height(&self, p: Vec3) -> Option<f32> {
        self.stand(p).map(|(_, y)| y)
    }
    /// The rectangle under feet at this point.
    pub fn locate(&self, p: Vec3) -> Option<usize> {
        self.stand(p).map(|(polygon, _)| polygon as usize)
    }
    /// True when the baked agent can walk the straight line from `a` to `b`
    /// and arrives on the level of `b`. Exact to a quarter of a cell.
    pub fn clear(&self, a: Vec3, b: Vec3) -> bool {
        let Some((_, level)) = self.stand(b) else {
            return false;
        };
        self.trace(a, Vec2::new(b.x, b.z), |_| {}).is_some_and(|y| (y - level).abs() < self.settings.rise * 0.5)
    }
    /// Points along a path no more than `spacing` metres apart, each on the
    /// ground. Use it to move a character over ramps and stairs.
    pub fn sample(&self, path: &Path, spacing: f32) -> Vec<Vec3> {
        let mut out = vec![path.points[0]];
        for pair in path.points.windows(2) {
            let mut last = pair[0];
            let end = Vec2::new(pair[1].x, pair[1].z);
            self.trace(last, end, |p| {
                if Vec2::new(p.x - last.x, p.z - last.z).length() >= spacing {
                    out.push(p);
                    last = p;
                }
            });
            if *out.last().unwrap() != pair[1] {
                out.push(pair[1])
            }
        }
        out
    }
    /// The closest standing point within `reach` metres, for a click or a
    /// spawn that lands a little off the mesh.
    pub fn nearest(&self, p: Vec3, reach: f32) -> Option<Vec3> {
        if let Some((_, y)) = self.stand(p) {
            return Some(Vec3::new(p.x, y, p.z));
        }
        let cell = self.settings.cell;
        let rings = (reach / cell).ceil() as i32;
        let mut best: Option<(f32, Vec3)> = None;
        for dz in -rings..=rings {
            for dx in -rings..=rings {
                let centre = Vec2::new(
                    ((p.x - self.origin.x) / cell).floor() + dx as f32 + 0.5,
                    ((p.z - self.origin.z) / cell).floor() + dz as f32 + 0.5,
                ) * cell
                    + Vec2::new(self.origin.x, self.origin.z);
                let Some((_, y)) = self.stand(Vec3::new(centre.x, p.y, centre.y)) else {
                    continue;
                };
                let at = Vec3::new(centre.x, y, centre.y);
                let d = at.distance(p);
                if d <= reach && best.is_none_or(|b| d < b.0) {
                    best = Some((d, at));
                }
            }
        }
        best.map(|b| b.1)
    }

    /// Whether open rectangles connect two rectangles, without measuring anything.
    /// A shut door can cut a route, and the full search is a slow way to learn that.
    fn joined(&self, from: usize, to: usize, closed: &[u8]) -> bool {
        if closed.is_empty() || from == to {
            return true;
        }
        let mut seen = vec![false; self.polygons.len()];
        let mut stack = vec![from];
        seen[from] = true;
        while let Some(at) = stack.pop() {
            let [begin, end] = self.polygons[at].portals;
            for portal in &self.portals[begin as usize..end as usize] {
                let next = portal.to as usize;
                if next == to {
                    return true;
                }
                if !seen[next] && !closed.contains(&self.polygons[next].area) {
                    seen[next] = true;
                    stack.push(next);
                }
            }
        }
        false
    }
    /// Shortest open route for the baked agent. Ends may be up to two body
    /// widths off the mesh. Rectangles whose area id is in `closed` are shut.
    pub fn path(&self, from: Vec3, to: Vec3, closed: &[u8]) -> Result<Path, Failure> {
        let reach = self.settings.agent.radius * 2. + self.settings.cell * 2.;
        let start = self.nearest(from, reach).ok_or(Failure::StartOffMesh)?;
        let goal = self.nearest(to, reach).ok_or(Failure::GoalOffMesh)?;
        let (first, last) = (self.locate(start).unwrap(), self.locate(goal).unwrap());
        let open = |polygon: usize| !closed.contains(&self.polygons[polygon].area);
        if !open(first) {
            return Err(Failure::StartOffMesh);
        }
        if !open(last) {
            return Err(Failure::GoalOffMesh);
        }
        let (start2, goal2) = (Vec2::new(start.x, start.z), Vec2::new(goal.x, goal.z));

        #[derive(PartialEq)]
        struct Open(f32, u32);
        impl Eq for Open {}
        impl Ord for Open {
            fn cmp(&self, other: &Self) -> Ordering {
                other.0.total_cmp(&self.0).then(other.1.cmp(&self.1))
            }
        }
        impl PartialOrd for Open {
            fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
                Some(self.cmp(other))
            }
        }
        if self.islands[first] != self.islands[last] || !self.joined(first, last, closed) {
            return Err(Failure::Unreachable);
        }
        // A* over fixed crossing points on the portals. Inside a rectangle
        // any two of them join by a straight line, so the search measures
        // real distances. The goal is the node after the last crossing point.
        let goal_node = self.nodes as usize;
        let mut cost = vec![f32::INFINITY; goal_node + 1];
        let mut came = vec![(NONE, NONE); goal_node + 1];
        let mut done = vec![false; goal_node + 1];
        let mut queue = BinaryHeap::new();
        let crossing = |portal: &Portal, k: u32| portal.a.lerp(portal.b, k as f32 / (portal.nodes - 1) as f32);
        // Relax every way out of a rectangle for a walker standing at `from`.
        let leave = |queue: &mut BinaryHeap<Open>, cost: &mut [f32], came: &mut [(u32, u32)],
                     polygon: usize, from: Vec2, so_far: f32, by: (u32, u32), back: u32| {
            if polygon == last {
                let total = so_far + from.distance(goal2);
                if total < cost[goal_node] {
                    (cost[goal_node], came[goal_node]) = (total, by);
                    queue.push(Open(total, goal_node as u32));
                }
            }
            let [begin, end] = self.polygons[polygon].portals;
            for index in begin..end {
                let portal = &self.portals[index as usize];
                if portal.to == back || !open(portal.to as usize) {
                    continue;
                }
                // Both ends, where routes bend, and the crossing points nearest
                // to the straight lines to the goal and to the portal itself.
                // Trying every point makes a long rectangle cost its square.
                let (edge, aim, top) = (portal.b - portal.a, goal2 - from, (portal.nodes - 1) as f32);
                let near = ((from - portal.a).dot(edge) / edge.length_squared()).clamp(0., 1.);
                let side = edge.perp_dot(aim);
                let toward = if side.abs() > 1e-6 {
                    ((portal.a - from).perp_dot(aim) / -side).clamp(0., 1.)
                } else {
                    near
                };
                let picks = [0., top, (near * top).round(), (toward * top).floor(), (toward * top).ceil()].map(|k| k as u32);
                for (i, k) in picks.into_iter().enumerate() {
                    if picks[..i].contains(&k) {
                        continue;
                    }
                    let (node, through) = ((portal.node + k) as usize, crossing(portal, k));
                    let total = so_far + from.distance(through);
                    if total < cost[node] {
                        (cost[node], came[node]) = (total, by);
                        queue.push(Open(total + through.distance(goal2), node as u32));
                    }
                }
            }
        };
        // Which portal a node belongs to.
        let owner = |node: u32| self.portals.partition_point(|p| p.node <= node) - 1;
        leave(&mut queue, &mut cost, &mut came, first, start2, 0., (NONE, NONE), NONE);
        let mut found = false;
        while let Some(Open(_, at)) = queue.pop() {
            let at = at as usize;
            if at == goal_node {
                found = true;
                break;
            }
            if std::mem::replace(&mut done[at], true) {
                continue;
            }
            let index = owner(at as u32);
            let portal = &self.portals[index];
            let from = crossing(portal, at as u32 - portal.node);
            let so_far = cost[at];
            leave(&mut queue, &mut cost, &mut came, portal.to as usize, from, so_far, (at as u32, index as u32), portal.from);
        }
        if !found {
            return Err(Failure::Unreachable);
        }
        let mut crossed = vec![];
        let mut at = came[goal_node];
        while at.0 != NONE {
            crossed.push(at.1);
            at = came[at.0 as usize];
        }
        crossed.reverse();
        let mut gates: Vec<[Vec2; 2]> = vec![[start2; 2]];
        for index in &crossed {
            let portal = self.portals[*index as usize];
            // Left and right as seen when walking through.
            let middle = (portal.a + portal.b) * 0.5;
            let target = self.polygons[portal.to as usize];
            let ahead = ((target.min + target.max) * 0.5 - middle).normalize_or_zero();
            if ahead.perp_dot(portal.a - middle) > 0. {
                gates.push([portal.a, portal.b])
            } else {
                gates.push([portal.b, portal.a])
            }
        }
        gates.push([goal2; 2]);
        // The search crosses each portal at one guessed point, so the corridor
        // can be a little off. Drop every corner the mesh shows is not needed.
        let mut points = vec![start];
        for corner in &funnel(&gates)[1..] {
            let from = *points.last().unwrap();
            let y = self.trace(from, *corner, |_| {}).unwrap_or(from.y);
            points.push(Vec3::new(corner.x, y, corner.y));
        }
        *points.last_mut().unwrap() = goal;
        let mut i = 0;
        while i + 2 < points.len() {
            if self.clear(points[i], points[i + 2]) {
                points.remove(i + 1);
                i = i.saturating_sub(1);
            } else {
                i += 1
            }
        }
        let flat = |p: &Vec3| Vec2::new(p.x, p.z);
        Ok(Path {
            length: points.windows(2).map(|w| flat(&w[0]).distance(flat(&w[1]))).sum(),
            points,
            polygons: crossed.len() + 1,
        })
    }
}

/// Shortest polyline through a corridor of gates given as [left, right].
fn funnel(gates: &[[Vec2; 2]]) -> Vec<Vec2> {
    let turn = |a: Vec2, b: Vec2, c: Vec2| (b - a).perp_dot(c - a);
    let mut out = vec![gates[0][0]];
    let (mut apex, mut left, mut right) = (gates[0][0], gates[0][0], gates[0][1]);
    let (mut left_at, mut right_at) = (0, 0);
    let mut i = 1;
    while i < gates.len() {
        let [l, r] = gates[i];
        if turn(apex, right, r) >= 0. {
            if apex == right || turn(apex, left, r) < 0. {
                (right, right_at) = (r, i);
            } else {
                out.push(left);
                apex = left;
                (left, right, right_at) = (apex, apex, left_at);
                i = left_at + 1;
                continue;
            }
        }
        if turn(apex, left, l) <= 0. {
            if apex == left || turn(apex, right, l) > 0. {
                (left, left_at) = (l, i);
            } else {
                out.push(right);
                apex = right;
                (left, right, left_at) = (apex, apex, right_at);
                i = right_at + 1;
                continue;
            }
        }
        i += 1;
    }
    let goal = gates[gates.len() - 1][0];
    if *out.last().unwrap() != goal {
        out.push(goal)
    }
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn v(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3::new(x, y, z)
    }
    fn bake(soup: &Soup) -> Navmesh {
        Navmesh::bake(soup, &Settings::default()).unwrap()
    }
    /// Every stretch of the route must be standable for the baked agent.
    fn walkable(mesh: &Navmesh, path: &Path) {
        for pair in path.points.windows(2) {
            assert!(mesh.clear(pair[0], pair[1]), "left the mesh between {} and {}", pair[0], pair[1]);
        }
        let walked: f32 = path.points.windows(2).map(|w| Vec2::new(w[0].x, w[0].z).distance(Vec2::new(w[1].x, w[1].z))).sum();
        assert!((walked - path.length).abs() < 1e-3, "{walked} against {}", path.length);
        // Sampled points hug the ground and never jump more than a step.
        let ground = mesh.sample(path, 0.25);
        assert_eq!((ground[0], *ground.last().unwrap()), (path.points[0], *path.points.last().unwrap()));
        for w in ground.windows(2) {
            assert!((w[0].y - w[1].y).abs() <= 0.46 && w[0].distance(w[1]) < 0.75, "{} then {}", w[0], w[1]);
        }
    }
    /// A hall split by a wall with one doorway of the given width at z = 0.
    fn hall(door: f32) -> Soup {
        let mut soup = Soup::default();
        soup.floor(v(-10., 0., -10.), v(10., 0., 10.));
        soup.block(v(-0.1, 0., -10.), v(0.1, 3., -door / 2.));
        soup.block(v(-0.1, 0., door / 2.), v(0.1, 3., 10.));
        soup
    }
    #[test]
    fn open_ground_is_a_straight_line() {
        let mut soup = Soup::default();
        soup.floor(v(-20., 0., -20.), v(20., 0., 20.));
        let mesh = bake(&soup);
        assert_eq!(mesh.polygons().len(), 1);
        let path = mesh.path(v(-15., 0., -7.), v(12., 0., 9.), &[]).unwrap();
        assert_eq!(path.points.len(), 2);
        assert!((path.length - v(-15., 0., -7.).distance(v(12., 0., 9.))).abs() < 1e-3);
        // The floor stops one body radius short of the unprotected rim.
        assert!(mesh.locate(v(19.9, 0., 0.)).is_none() && mesh.locate(v(19., 0., 0.)).is_some());
    }
    #[test]
    fn a_doorway_fits_only_a_body_that_is_narrow_enough() {
        let mesh = bake(&hall(1.6));
        let (a, b) = (v(-6., 0., 5.), v(6., 0., -4.));
        let path = mesh.path(a, b, &[]).unwrap();
        walkable(&mesh, &path);
        // Through the door near z = 0, not around the wall.
        let crossing = path.points.iter().find(|p| p.x.abs() < 0.6).expect("a corner at the door");
        assert!(crossing.z.abs() < 0.8, "{crossing}");
        let direct = a.distance(b);
        assert!(path.length < direct * 1.15 && path.length >= direct - 1e-3);

        let wide = Settings {
            agent: Agent { radius: 0.9, ..Settings::default().agent },
            ..Default::default()
        };
        let mesh = Navmesh::bake(&hall(1.6), &wide).unwrap();
        assert_eq!(mesh.path(a, b, &[]), Err(Failure::Unreachable));
    }
    #[test]
    fn a_wall_thinner_than_a_cell_still_blocks() {
        let mut soup = Soup::default();
        soup.floor(v(-8., 0., -8.), v(8., 0., 8.));
        // 4 cm thick, turned so it never lines up with the grid.
        let rect = crate::Rect { center: Vec2::ZERO, axis: Vec2::from_angle(0.5), half: Vec2::new(5., 0.02) };
        soup.wall(rect, [0., 2.5]);
        let mesh = bake(&soup);
        let (a, b) = (v(-1.5, 0., 3.), v(1.5, 0., -3.));
        assert!(!mesh.clear(a, b));
        let path = mesh.path(a, b, &[]).unwrap();
        walkable(&mesh, &path);
        assert!(path.length > a.distance(b) + 2., "went around: {}", path.length);
    }
    #[test]
    fn levels_ramps_steps_and_headroom() {
        let mut soup = Soup::default();
        soup.floor(v(-12., 0., -12.), v(12., 0., 12.));
        // A deck 3 m up, reached by a ramp along X at 24 degrees.
        soup.block(v(2., 2.8, -3.), v(10., 3., 3.));
        soup.ramp(v(-4.75, 0., -1.), v(2., 3., 1.), true);
        let mesh = bake(&soup);
        let under = mesh.locate(v(6., 0., 0.)).expect("floor under the deck");
        let over = mesh.locate(v(6., 3., 0.)).expect("floor on the deck");
        assert_ne!(under, over);
        assert_eq!(mesh.height(v(6., 0.4, 0.)), Some(0.));
        assert!((mesh.height(v(6., 3.2, 0.)).unwrap() - 3.).abs() < 0.11);
        let up = mesh.path(v(6., 0., 0.), v(6., 3., 0.), &[]).unwrap();
        walkable(&mesh, &up);
        assert!(up.points.iter().any(|p| p.x < -3.), "climbed from the foot of the ramp");
        assert!((up.points.last().unwrap().y - 3.).abs() < 0.11);
        let climb: Vec<f32> = mesh.sample(&up, 0.5).iter().map(|p| p.y).collect();
        for level in [0.5, 1., 1.5, 2., 2.5] {
            assert!(climb.iter().any(|y| (y - level).abs() < 0.2), "no sample near {level} m");
        }
        assert!(!mesh.clear(v(6., 0., 0.), v(6., 3., 0.)), "the deck is not the floor under it");

        // Stairs with 20 cm risers are a route. A 60 cm ledge is a wall.
        let mut soup = Soup::default();
        soup.floor(v(-6., 0., -3.), v(0., 0., 3.));
        for i in 0..6 {
            let x = i as f32 * 0.5;
            soup.block(v(x, 0., -3.), v(x + 0.5, 0.2 * (i + 1) as f32, 3.));
        }
        soup.block(v(3., 0., -3.), v(8., 1.2, 3.));
        soup.block(v(8., 0., -3.), v(12., 1.8, 3.));
        let mesh = bake(&soup);
        let top = mesh.path(v(-4., 0., 0.), v(6., 1.2, 0.), &[]).unwrap();
        walkable(&mesh, &top);
        assert!((top.points.last().unwrap().y - 1.2).abs() < 0.11);
        assert_eq!(mesh.path(v(-4., 0., 0.), v(10., 1.8, 0.), &[]), Err(Failure::Unreachable));

        // A 55 degree bank is not floor. A beam 1.2 m up leaves no headroom.
        let mut soup = Soup::default();
        soup.floor(v(-6., 0., -3.), v(6., 0., 3.));
        soup.ramp(v(6., 0., -3.), v(9., 4.3, 3.), true);
        soup.block(v(-1., 1.2, -3.), v(1., 1.5, 3.));
        let mesh = bake(&soup);
        assert!(mesh.locate(v(7.5, 2.15, 0.)).is_none(), "too steep");
        assert!(mesh.locate(v(0., 0., 0.)).is_none(), "under the beam");
        assert_eq!(mesh.path(v(-4., 0., 0.), v(4., 0., 0.), &[]), Err(Failure::Unreachable));
    }
    #[test]
    fn a_closed_door_reroutes_and_reopening_restores_the_route() {
        let mut soup = hall(1.6);
        // A second, distant doorway cut through the wall.
        soup.triangles.clear();
        soup.floor(v(-10., 0., -10.), v(10., 0., 10.));
        soup.block(v(-0.1, 0., -10.), v(0.1, 3., -8.));
        soup.block(v(-0.1, 0., -6.4), v(0.1, 3., -0.8));
        soup.block(v(-0.1, 0., 0.8), v(0.1, 3., 10.));
        soup.areas.push(Area { id: 7, min: v(-0.6, -0.5, -0.8), max: v(0.6, 2., 0.8) });
        let mesh = bake(&soup);
        let (a, b) = (v(-5., 0., 2.), v(5., 0., 2.));
        let open = mesh.path(a, b, &[]).unwrap();
        let shut = mesh.path(a, b, &[7]).unwrap();
        walkable(&mesh, &open);
        walkable(&mesh, &shut);
        assert!(open.length < 11. && shut.length > 20., "{} then {}", open.length, shut.length);
        assert!(shut.points.iter().any(|p| p.z < -6.), "used the far doorway");
        assert_eq!(mesh.path(a, b, &[]).unwrap(), open);
        assert_eq!(mesh.path(a, v(0., 0., 0.), &[7]), Err(Failure::GoalOffMesh));
        // With both doorways shut there is no way through.
        let mut both = soup.clone();
        both.areas.push(Area { id: 8, min: v(-0.6, -0.5, -8.), max: v(0.6, 2., -6.4) });
        assert_eq!(bake(&both).path(a, b, &[7, 8]), Err(Failure::Unreachable));
    }
    #[test]
    fn long_routes_stay_tight_and_repeat_exactly() {
        // 120 m square with 140 pillars.
        let soup = field(60., 140, 7);
        let settings = Settings { cell: 0.3, ..Default::default() };
        let mesh = Navmesh::bake(&soup, &settings).unwrap();
        let again = Navmesh::bake(&soup, &settings).unwrap();
        assert_eq!(mesh.polygons(), again.polygons());
        let (a, b) = (v(-57., 0., -57.), v(57., 0., 57.));
        let path = mesh.path(a, b, &[]).unwrap();
        walkable(&mesh, &path);
        assert_eq!(again.path(a, b, &[]).unwrap(), path);
        let direct = a.distance(b);
        assert!(path.length < direct * 1.06, "{} for {direct} m as the crow flies", path.length);
        assert!(mesh.polygons().len() < mesh.floor_cells() / 20, "{} rectangles", mesh.polygons().len());
        // Every pair of corners that can see each other was already joined.
        for w in path.points.windows(3) {
            assert!(!mesh.clear(w[0], w[2]), "corner {} was not needed", w[1]);
        }
    }
    /// Footprints of pillars scattered over a square of the given half size.
    fn pillars(half: f32, count: usize, seed: u32) -> Vec<[Vec2; 2]> {
        let mut seed = seed;
        let mut random = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as f32 / (1 << 24) as f32
        };
        (0..count)
            .map(|_| {
                let at = Vec2::new((random() * 2. - 1.) * (half - 5.), (random() * 2. - 1.) * (half - 5.));
                [at, at + Vec2::new(0.5 + random() * 3., 0.5 + random() * 3.)]
            })
            .collect()
    }
    /// A square floor with those pillars standing on it.
    fn field(half: f32, count: usize, seed: u32) -> Soup {
        let mut soup = Soup::default();
        soup.floor(v(-half, 0., -half), v(half, 0., half));
        for [min, max] in pillars(half, count, seed) {
            soup.block(v(min.x, 0., min.y), v(max.x, 2.5, max.y));
        }
        soup
    }
    #[test]
    fn floor_keeps_a_body_radius_from_every_edge_and_no_more_than_it_must() {
        for (radius, cell) in [(0.35, 0.25), (0.25, 0.25), (0.6, 0.2), (0.35, 0.1)] {
            let (half, seed) = (14., 5);
            let settings = Settings {
                cell,
                agent: Agent { radius, ..Default::default() },
                ..Default::default()
            };
            let mesh = Navmesh::bake(&field(half, 30, seed), &settings).unwrap();
            let blocks = pillars(half, 30, seed);
            // True distance from a grid square to the nearest pillar or to the rim of the floor.
            let clearance = |min: Vec2| {
                let max = min + Vec2::splat(cell);
                let rim = (min + Vec2::splat(half)).min(Vec2::splat(half) - max).min_element();
                blocks
                    .iter()
                    .map(|[low, high]| (*low - max).max(min - *high).max(Vec2::ZERO).length())
                    .fold(rim, f32::min)
            };
            // A straight wall needs this many whole cells. One more covers a pillar that fills part of a cell.
            let always = ((radius / cell).ceil() + 1.5) * cell;
            let (mut kept, mut tightest) = (0, f32::MAX);
            for z in 0..mesh.size[1] {
                for x in 0..mesh.size[0] {
                    let min = Vec2::new(mesh.origin.x + x as f32 * cell, mesh.origin.z + z as f32 * cell);
                    let column = (z * mesh.size[0] + x) as usize;
                    let floor = (mesh.columns[column]..mesh.columns[column + 1])
                        .any(|c| mesh.cells[c as usize].y == 0 && mesh.cells[c as usize].polygon != NONE);
                    let room = clearance(min);
                    if floor {
                        kept += 1;
                        tightest = tightest.min(room);
                        assert!(room >= radius - 1e-3, "radius {radius}: floor {room} m from an edge at {min}");
                    } else {
                        assert!(room < always, "radius {radius}: no floor at {min}, {room} m from any edge");
                    }
                }
            }
            assert!(kept > 1000 && tightest < radius + cell, "radius {radius}: {kept} cells, tightest {tightest}");
        }
    }
    /// Shortest way over the baked cells themselves, moving to the eight
    /// neighbours. Slow and jagged, but it cannot be wrong about what connects.
    fn grid_distance(mesh: &Navmesh, from: u32, to: u32) -> Option<f32> {
        let mut best = vec![f32::INFINITY; mesh.cells.len()];
        let mut queue = BinaryHeap::new();
        best[from as usize] = 0.;
        queue.push((std::cmp::Reverse(0u32), from));
        while let Some((std::cmp::Reverse(cost), at)) = queue.pop() {
            let cost = cost as f32 / 1000.;
            if at == to {
                return Some(cost * mesh.settings.cell);
            }
            if cost > best[at as usize] + 1e-3 {
                continue;
            }
            let link = mesh.cells[at as usize].link;
            let mut step = |next: u32, length: f32| {
                if next != NONE && cost + length < best[next as usize] - 1e-4 {
                    best[next as usize] = cost + length;
                    queue.push((std::cmp::Reverse(((cost + length) * 1000.).round() as u32), next));
                }
            };
            for d in 0..4 {
                step(link[d], 1.);
                // A diagonal needs both ways round the corner to be floor.
                let (side, turn) = (link[d], link[(d + 1) % 4]);
                if side != NONE && turn != NONE {
                    let corner = mesh.cells[side as usize].link[(d + 1) % 4];
                    if corner != NONE && corner == mesh.cells[turn as usize].link[d] {
                        step(corner, std::f32::consts::SQRT_2);
                    }
                }
            }
        }
        None
    }
    #[test]
    fn agrees_with_a_brute_force_search_of_the_cells() {
        let settings = Settings { cell: 0.3, ..Default::default() };
        let mesh = Navmesh::bake(&field(30., 90, 99), &settings).unwrap();
        // Ground cells only: pillar tops are floor too, but nothing leads up there.
        let ground: Vec<u32> = (0..mesh.cells.len() as u32)
            .filter(|c| mesh.cells[*c as usize].polygon != NONE && mesh.cells[*c as usize].y == 0)
            .collect();
        let centre = |cell: u32| {
            let column = mesh.columns.partition_point(|first| *first <= cell) - 1;
            let (x, z) = (column as u32 % mesh.size[0], column as u32 / mesh.size[0]);
            v(mesh.origin.x + (x as f32 + 0.5) * 0.3, 0., mesh.origin.z + (z as f32 + 0.5) * 0.3)
        };
        let (mut worst, mut joined, mut apart) = (0f32, 0, 0);
        for i in 0..60 {
            let from = ground[(i * 7919 + 13) % ground.len()];
            let to = ground[(i * 104729 + 977) % ground.len()];
            let (a, b) = (centre(from), centre(to));
            match (grid_distance(&mesh, from, to), mesh.path(a, b, &[])) {
                (Some(grid), Ok(path)) => {
                    walkable(&mesh, &path);
                    assert!(path.length >= a.distance(b) - 1e-3);
                    worst = worst.max(path.length / grid.max(0.3));
                    joined += 1;
                }
                (None, Err(Failure::Unreachable)) => apart += 1,
                (grid, path) => panic!("{a} to {b}: cells say {grid:?}, mesh says {path:?}"),
            }
        }
        // An any-angle route is shorter than the same route on eight directions.
        assert!(joined >= 40 && worst <= 1.0, "{joined} joined, {apart} apart, worst ratio {worst}");
    }
    /// Sizes and times for the docs. Run in release on an idle machine.
    #[test]
    #[ignore = "timing run. Use --release -- --ignored --nocapture"]
    fn cost_of_bake_and_query() {
        for (half, pillars, cell) in [(60., 140, 0.3), (250., 2400, 0.25)] {
            let soup = field(half, pillars, 7);
            let settings = Settings { cell, ..Default::default() };
            let start = std::time::Instant::now();
            let mesh = Navmesh::bake(&soup, &settings).unwrap();
            let bake = start.elapsed().as_secs_f64() * 1000.;
            let reach = half - 3.;
            let mut times = vec![];
            let (mut total, mut direct, mut corners, mut routes) = (0., 0., 0, 0);
            for i in 0..200 {
                let turn = i as f32 * 2.399;
                let a = mesh.nearest(v(turn.cos() * reach, 0., turn.sin() * reach), 6.).unwrap();
                let b = mesh.nearest(v(-(turn * 1.7).cos() * reach, 0., (turn * 0.6).sin() * reach), 6.).unwrap();
                let start = std::time::Instant::now();
                let path = mesh.path(a, b, &[]);
                times.push(start.elapsed().as_secs_f64() * 1000.);
                // A pocket walled in by pillars has no way out. Time it, do not measure it.
                let Ok(path) = path else {
                    continue;
                };
                routes += 1;
                total += path.length;
                direct += a.distance(b);
                corners += path.points.len();
            }
            times.sort_by(f64::total_cmp);
            eprintln!(
                "{} m square, {pillars} pillars, {cell} m cells: {} triangles, bake {bake:.0} ms, {} floor cells in {} \
                 rectangles with {} portals. {routes} of 200 routes exist, averaging {:.0} m and {} corners, {:.1}% \
                 longer than a straight line. All 200 queries: median {:.2} ms, slowest {:.2} ms",
                half * 2.,
                soup.triangles.len(),
                mesh.floor_cells(),
                mesh.polygons().len(),
                mesh.portals.len(),
                total / routes as f32,
                corners / routes,
                (total / direct - 1.) * 100.,
                times[100],
                times[199],
            );
        }
        // Route quality against the brute-force search, over three layouts.
        let (mut worst, mut sum, mut count) = (0f32, 0., 0);
        for seed in [3, 41, 99] {
            let settings = Settings { cell: 0.3, ..Default::default() };
            let mesh = Navmesh::bake(&field(30., 90, seed), &settings).unwrap();
            let ground: Vec<u32> = (0..mesh.cells.len() as u32)
                .filter(|c| mesh.cells[*c as usize].polygon != NONE && mesh.cells[*c as usize].y == 0)
                .collect();
            let centre = |cell: u32| {
                let column = mesh.columns.partition_point(|first| *first <= cell) - 1;
                let (x, z) = (column as u32 % mesh.size[0], column as u32 / mesh.size[0]);
                v(mesh.origin.x + (x as f32 + 0.5) * 0.3, 0., mesh.origin.z + (z as f32 + 0.5) * 0.3)
            };
            for i in 0..150 {
                let from = ground[(i * 7919 + 13) % ground.len()];
                let to = ground[(i * 104729 + 977) % ground.len()];
                let grid = grid_distance(&mesh, from, to);
                let path = mesh.path(centre(from), centre(to), &[]);
                assert_eq!(grid.is_some(), path.is_ok());
                if let (Some(grid), Ok(path)) = (grid, path) {
                    worst = worst.max(path.length / grid.max(0.3));
                    sum += path.length / grid.max(0.3);
                    count += 1;
                }
            }
        }
        eprintln!("{count} routes against the eight-direction cell search: mean length ratio {:.3}, worst {worst:.3}", sum / count as f32);
    }
    #[test]
    fn bad_input_is_refused_and_far_points_are_off_the_mesh() {
        assert_eq!(Navmesh::bake(&Soup::default(), &Settings::default()).err(), Some(BakeError::NoGeometry));
        let mut soup = Soup::default();
        soup.floor(v(0., 0., 0.), v(4., 0., 4.));
        let zero = Settings { cell: 0., ..Default::default() };
        assert_eq!(Navmesh::bake(&soup, &zero).err(), Some(BakeError::BadSettings));
        let mut huge = Soup::default();
        huge.floor(v(0., 0., 0.), v(9000., 0., 9000.));
        assert_eq!(Navmesh::bake(&huge, &Settings::default()).err(), Some(BakeError::TooLarge));
        let mesh = bake(&soup);
        assert_eq!(mesh.path(v(30., 0., 2.), v(2., 0., 2.), &[]), Err(Failure::StartOffMesh));
        assert_eq!(mesh.path(v(2., 0., 2.), v(2., 9., 2.), &[]), Err(Failure::GoalOffMesh));
        // A click just outside the walkable rim snaps onto it.
        let snapped = mesh.nearest(v(-0.2, 0., 2.), 1.).unwrap();
        assert!(snapped.x > 0.3 && mesh.locate(snapped).is_some());
    }
}
