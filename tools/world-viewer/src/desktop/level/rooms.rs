//! A portal graph of the air left between the plan's solid boxes. Partitioning
//! the air too gives us portals even in bends, shafts and unnamed passages.
//! The walking grid doesn't see a window or the space above a low wall.
use super::*;
use glam::Mat4;
use std::sync::Arc;

// Bound the cost of pathological partitions. Without a graph we draw as usual.
const MAX_NODES: usize = 262_144;
const MAX_LINKS: usize = 2_000_000;

#[derive(Clone, Copy)]
struct Bounds {
    lo: Vec3,
    hi: Vec3,
}

impl Bounds {
    fn around(lo: Vec3, hi: Vec3, pad: f32) -> Self {
        Self { lo: lo - pad, hi: hi + pad }
    }
    fn overlaps(self, other: Self) -> bool {
        self.lo.cmple(other.hi).all() && self.hi.cmpge(other.lo).all()
    }
    fn contains(self, other: Self) -> bool {
        self.lo.cmple(other.lo).all() && self.hi.cmpge(other.hi).all()
    }
}

enum Node {
    Wall,
    Air(usize),
    Split { axis: usize, plane: f32, children: Box<[Node; 2]> },
}

impl Node {
    fn build(space: Bounds, walls: &[Bounds], cells: &mut Vec<Cell>, budget: &mut usize, depth: usize) -> Option<Self> {
        if depth > 96 { return None; }
        *budget = budget.checked_sub(1)?;
        if walls.is_empty() {
            let id = cells.len();
            cells.push(Cell { space, doors: vec![], items: vec![], rooms: vec![] });
            return Some(Self::Air(id));
        }
        if walls.iter().any(|w| w.contains(space)) { return Some(Self::Wall); }
        // Split on real faces, near the median, so there is no rounding or
        // fixed voxel size which can close a narrow opening.
        let mut axes = [0usize, 1, 2];
        axes.sort_by(|&a, &b| (space.hi[b]-space.lo[b]).total_cmp(&(space.hi[a]-space.lo[a])));
        for axis in axes {
            let mut faces: Vec<_> = walls.iter().flat_map(|w| [w.lo[axis], w.hi[axis]])
                .filter(|&p| p > space.lo[axis] && p < space.hi[axis]).collect();
            if faces.is_empty() { continue; }
            let mid = faces.len() / 2;
            let plane = *faces.select_nth_unstable_by(mid, f32::total_cmp).1;
            let (mut left, mut right) = (space, space);
            left.hi[axis] = plane;
            right.lo[axis] = plane;
            let before: Vec<_> = walls.iter().copied().filter(|w| w.lo[axis] < plane).collect();
            let a = Self::build(left, &before, cells, budget, depth + 1)?;
            let after: Vec<_> = walls.iter().copied().filter(|w| w.hi[axis] > plane).collect();
            let b = Self::build(right, &after, cells, budget, depth + 1)?;
            return Some(Self::Split { axis, plane, children: Box::new([a, b]) });
        }
        None
    }

    fn visit(&self, query: Bounds, f: &mut impl FnMut(usize)) {
        match self {
            Self::Wall => {}
            Self::Air(i) => f(*i),
            Self::Split { axis, plane, children } => {
                if query.lo[*axis] <= *plane { children[0].visit(query, f); }
                if query.hi[*axis] >= *plane { children[1].visit(query, f); }
            }
        }
    }
}

struct Cell {
    space: Bounds,
    doors: Vec<Door>,
    items: Vec<usize>,
    rooms: Vec<usize>,
}

struct Door {
    to: usize,
    axis: usize,
    sign: f32,
    corners: [Vec3; 4],
}

#[derive(Clone, Copy, PartialEq)]
struct Window(Vec2, Vec2);

// Enclose every camera whose eye and projection rows stay this close.
// These are cache margins only. A larger margin admits more geometry.
const STEP: f32 = RADIUS;
const TURN: f32 = 0.06;
#[derive(Clone, Copy)]
struct CameraRegion {
    eye: Vec3,
    vp: Mat4,
    seed: Bounds,
    shift: f32,
    turn: f32,
}
impl CameraRegion {
    fn holds(self, eye: Vec3, vp: Mat4, seed: Bounds) -> bool {
        self.seed.contains(seed) && self.eye.distance(eye) <= self.shift
            && [0, 1, 3].into_iter().all(|i|
                self.vp.row(i).truncate().distance(vp.row(i).truncate()) <= self.turn)
    }
}

impl Window {
    // Include the jitter at the edges of the frame.
    const ALL: Self = Self(Vec2::splat(-1.02), Vec2::splat(1.02));

    fn through(self, door: &Door, region: CameraRegion) -> Option<Self> {
        let CameraRegion { eye, vp, shift, turn, .. } = region;
        if (eye[door.axis] - door.corners[0][door.axis]) * door.sign > shift + 0.001 { return None; }
        let mut lo = Vec2::INFINITY;
        let mut hi = Vec2::NEG_INFINITY;
        let mut behind = true;
        let mut crosses = false;
        for corner in door.corners {
            let p = vp * corner.extend(1.);
            // |delta(row dot (corner-eye))| <= |delta row| * distance
            // + |new row| * shift. The projection rows are shorter than 2.
            let error = turn * corner.distance(eye) + 2. * shift;
            behind &= p.w + error < -0.001;
            if p.w - error < 0.001 { crosses = true; continue; }
            let xy = p.truncate().truncate();
            let a = xy - error;
            let b = xy + error;
            lo = lo.min(a / (p.w - error)).min(a / (p.w + error));
            hi = hi.max(b / (p.w - error)).max(b / (p.w + error));
        }
        if behind { return None; }
        if crosses { return Some(self); }
        lo = self.0.max(lo - 0.002);
        hi = self.1.min(hi + 0.002);
        lo.cmple(hi).all().then_some(Self(lo, hi))
    }
}

pub(crate) struct Rooms {
    root: Node,
    space: Bounds,
    cells: Vec<Cell>,
    groups: Vec<Vec<usize>>,
    always: Vec<usize>,
    // One bit per model (including parts), then lamps, then effects.
    lamps: usize,
    effects: usize,
    end: usize,
}

impl Rooms {
    pub(super) fn partition(walls: &[Collider]) -> Option<Self> {
        if walls.is_empty() || walls.len() > MAX_NODES { return None; }
        let walls: Vec<_> = walls.iter().map(|w| Bounds { lo: w.min.into(), hi: w.max.into() }).collect();
        let lo = walls.iter().fold(Vec3::INFINITY, |p, w| p.min(w.lo));
        let hi = walls.iter().fold(Vec3::NEG_INFINITY, |p, w| p.max(w.hi));
        let space = Bounds::around(lo, hi, 32.);
        let mut cells = vec![];
        let mut budget = MAX_NODES;
        let root = Node::build(space, &walls, &mut cells, &mut budget, 0)?;
        let mut links = 0;
        for i in 0..cells.len() {
            let a = cells[i].space;
            let mut neighbours = vec![];
            root.visit(a, &mut |j| if j > i { neighbours.push(j) });
            for j in neighbours {
                let b = cells[j].space;
                let lo = a.lo.max(b.lo);
                let hi = a.hi.min(b.hi);
                let Some(axis) = (0..3).find(|&k| lo[k] == hi[k]) else { continue };
                let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                if lo[u] >= hi[u] || lo[v] >= hi[v] { continue; }
                let mut x = lo;
                x[u] = hi[u];
                let mut y = lo;
                y[v] = hi[v];
                let corners = [lo, x, hi, y];
                let sign = if a.hi[axis] == lo[axis] { 1. } else { -1. };
                cells[i].doors.push(Door { to: j, axis, sign, corners });
                cells[j].doors.push(Door { to: i, axis, sign: -sign, corners });
                links += 2;
                if links > MAX_LINKS { return None; }
            }
        }
        Some(Self { root, space, cells, groups: vec![], always: vec![], lamps: 0, effects: 0, end: 0 })
    }

    pub(super) fn populate(mut graph: Self, models: &Models, lights: &Lighting, fx: &PlacedEffects) -> Option<Arc<Self>> {
        graph.lamps = models.placed.len();
        graph.effects = graph.lamps + lights.lamps.len();
        graph.end = graph.effects + fx.instances.len();
        // Keep a reached room's contents together, including off-screen shadow
        // casters. The room boxes only add visibility. Actual swept bounds also
        // belong to every cell they touch, regardless of authored ownership.
        let mut links = 0;
        let mut rooms = vec![];
        for part in models.rooms.iter().filter(|p| p.room) {
            let area = Bounds {
                lo: vec3(part.min[0], part.low, part.min[1]),
                hi: vec3(part.max[0], part.high, part.max[1]),
            };
            let index = rooms.len();
            rooms.push(area);
            graph.groups.push(vec![]);
            graph.root.visit(area, &mut |i| {
                let c = &mut graph.cells[i];
                if c.space.lo.cmplt(area.hi).all() && c.space.hi.cmpgt(area.lo).all() {
                    c.rooms.push(index);
                    links += 1;
                }
            });
            if links > MAX_LINKS { return None; }
        }
        let mut add = |item: usize, bounds: Option<Bounds>| -> Option<()> {
            let mut found = false;
            if let Some(bounds) = bounds.filter(|b| graph.space.contains(*b)) {
                graph.root.visit(bounds, &mut |i| {
                    graph.cells[i].items.push(item);
                    found = true;
                    links += 1;
                });
                for (i, room) in rooms.iter().enumerate() {
                    if room.overlaps(bounds) {
                        graph.groups[i].push(item);
                        links += 1;
                    }
                }
            }
            if !found { graph.always.push(item); }
            (links <= MAX_LINKS).then_some(())
        };
        for (i, p) in models.placed.iter().enumerate() {
            if matches!(&models.kinds[p.kind].model, Shape::Skinned { .. }) {
                // A bind pose is not an envelope of its clip.
                add(i, None)?;
            } else {
                add(i, Some(Bounds::around(p.lo, p.hi, 0.05)))?;
            }
        }
        let mut rides = HashMap::new();
        let mut carried = vec![None; lights.lamps.len()];
        for rider in &models.riders {
            rides.insert(rider.marker, rider);
            for lamp in rider.lamp_indices() {
                if let Some(slot) = carried.get_mut(lamp) { *slot = Some(rider); }
            }
        }
        for (i, light) in lights.lamps.iter().enumerate() {
            let extra = carried[i].map_or(0., |r| r.travel(light.at));
            add(graph.lamps + i, Some(Bounds::around(light.at, light.at, 0.25 + extra)))?;
        }
        for (i, e) in fx.instances.iter().enumerate() {
            let extra = rides.get(&e.marker).map_or(0., |r| r.travel(e.from).max(r.travel(e.to)));
            add(graph.effects + i, Some(Bounds::around(e.from.min(e.to), e.from.max(e.to), e.scale.max(1.) + extra)))?;
        }
        Some(Arc::new(graph))
    }

    fn visible(&self, sight: Sight, seed: Bounds, walk: &mut Walk, out: &mut Vec<bool>) {
        let region = CameraRegion { eye: sight.eye, vp: sight.view_projection(Sight::REACH), seed, shift: 0., turn: 0. };
        let all = !self.walk(region, walk);
        out.clear();
        out.resize(self.end, all);
        for &i in &self.always { out[i] = true; }
        for &i in &walk.touched { for &j in &self.cells[i].items { out[j] = true; } }
        for &i in &walk.rooms { for &j in &self.groups[i] { out[j] = true; } }
    }

    fn in_air(&self, at: Vec3) -> bool {
        let eye = Bounds::around(at, at, 0.);
        let mut found = false;
        if self.space.contains(eye) { self.root.visit(eye, &mut |_| found = true); }
        found
    }

    fn walk(&self, region: CameraRegion, walk: &mut Walk) -> bool {
        let Walk { seen, touched, reached, rooms, stack } = walk;
        for i in touched.drain(..) { seen[i] = None; }
        for i in rooms.drain(..) { reached[i] = false; }
        seen.resize(self.cells.len(), None);
        reached.resize(self.groups.len(), false);
        stack.clear();
        if !region.vp.is_finite() || !self.in_air(region.eye) { return false; }
        self.root.visit(region.seed, &mut |i| stack.push((i, Window::ALL)));
        if stack.is_empty() { return false; }
        let mut budget = MAX_LINKS;
        while let Some((i, mut window)) = stack.pop() {
            if let Some(Window(lo, hi)) = seen[i] {
                // Another door can reveal a different view. Only skip a window
                // already contained in the one we propagated.
                window = Window(lo.min(window.0), hi.max(window.1));
                if window == Window(lo, hi) { continue; }
            } else {
                touched.push(i);
                for &room in &self.cells[i].rooms {
                    if !std::mem::replace(&mut reached[room], true) {
                        rooms.push(room);
                    }
                }
            }
            seen[i] = Some(window);
            let doors = &self.cells[i].doors;
            if doors.len() > budget { return false; }
            budget -= doors.len();
            for door in doors {
                if let Some(next) = window.through(door, region) {
                    stack.push((door.to, next));
                }
            }
        }
        true
    }
}

// Reuse the stack and reset only the cells touched on the preceding walk.
#[derive(Default)]
struct Walk {
    seen: Vec<Option<Window>>,
    touched: Vec<usize>,
    stack: Vec<(usize, Window)>,
    reached: Vec<bool>,
    rooms: Vec<usize>,
}

#[derive(Default)]
pub(super) struct View {
    walk: Walk,
    graph: Option<Arc<Rooms>>,
    current: Vec<bool>,
    spare: Walk,
    links: Vec<u32>,
    touched: Vec<usize>,
    dirty: crate::landscape::FastSet<usize>,
    owner: Vec<usize>,
    all: bool,
    pub(super) changes: usize,
    pub(super) batches: Option<Vec<usize>>,
    // Only shared batches with some placements asleep need an index list.
    partial: crate::landscape::FastMap<usize, Vec<usize>>,
    pub(super) movers: Option<Vec<usize>>,
    lamps: Option<Vec<usize>>,
    pub(super) riders: Option<Vec<usize>>,
    pub(super) prefix: Option<usize>,
    last: Option<(CameraRegion, bool)>,
    changed: bool,
}

impl View {
    pub(super) fn new(models: &Models) -> Self {
        Self { graph: models.portals.clone(), ..Default::default() }
    }

    pub(super) fn edited(&mut self) {
        self.changed |= self.last.is_some();
    }

    // A thing can belong to several cells and several rooms. Add incoming
    // references before retiring outgoing ones, so crossing a seam cannot
    // briefly remove a thing both sides show.
    fn change(&mut self, g: &Rooms, all: bool) {
        self.touched.clear();
        let initial = self.links.is_empty();
        if initial {
            self.current.resize(g.end, true);
            self.links.resize(g.end, 0);
        }
        if initial || self.all || all {
            self.links.fill(0);
            if !all {
                for &i in &g.always { self.links[i] += 1; }
                for &i in &self.spare.touched { for &j in &g.cells[i].items { self.links[j] += 1; } }
                for &i in &self.spare.rooms { for &j in &g.groups[i] { self.links[j] += 1; } }
            }
            self.touched.extend(0..g.end);
        } else {
            let mut add = |items: &[usize], entering: bool| {
                for &j in items {
                    if entering {
                        if self.links[j] == 0 { self.touched.push(j); }
                        self.links[j] += 1;
                    } else {
                        self.links[j] -= 1;
                        if self.links[j] == 0 { self.touched.push(j); }
                    }
                }
            };
            for (now, before, entering) in [(&self.spare, &self.walk, true), (&self.walk, &self.spare, false)] {
                for &i in &now.touched {
                    if before.seen[i].is_none() { add(&g.cells[i].items, entering); }
                }
                for &i in &now.rooms {
                    if !before.reached[i] { add(&g.groups[i], entering); }
                }
            }
        }
        self.touched.retain(|&i| {
            let on = all || self.links[i] > 0;
            std::mem::replace(&mut self.current[i], on) != on
        });
        self.all = all;
        self.changes = self.touched.len();
        std::mem::swap(&mut self.walk, &mut self.spare);
    }

    /// A live body can span both sides of a door. A body outside the graph
    /// or wholly in solid space has no reliable cell to reject it with.
    pub(super) fn sphere(&self, center: Vec3, radius: f32) -> bool {
        self.touches(Bounds::around(center, center, radius))
    }

    /// Whether any of the space from `lo` to `hi` lies in a part that can be seen now.
    pub(super) fn space(&self, lo: Vec3, hi: Vec3) -> bool {
        self.touches(Bounds::around(lo, hi, 0.1))
    }

    fn touches(&self, query: Bounds) -> bool {
        let Some(g) = &self.graph else { return true };
        if self.all || self.last.is_none() || !g.space.contains(query) { return true; }
        let (mut air, mut visible) = (false, false);
        g.root.visit(query, &mut |i| {
            air = true;
            visible |= self.walk.seen[i].is_some();
        });
        visible || !air
    }

    pub(super) fn model(&self, n: usize) -> bool {
        self.graph.as_ref().is_none_or(|g| n >= g.lamps || self.current.get(n).copied().unwrap_or(true))
    }

    pub(super) fn entries(&self, batch: usize, count: usize) -> impl Iterator<Item = usize> + Clone + '_ {
        let list = self.partial.get(&batch);
        (0..list.map_or(count, Vec::len)).map(move |i| list.map_or(i, |l| l[i]))
    }

    pub(super) fn lights(&self, count: usize) -> impl Iterator<Item = usize> + '_ {
        let list = self.lamps.as_deref();
        (0..list.map_or(count, |l| l.len())).map(move |i| list.map_or(i, |l| l[i]))
    }

    pub(super) fn rider(&self, rider: &Rider, fx: &PlacedEffects) -> bool {
        let Some(g) = &self.graph else { return true };
        if self.current.is_empty() { return true; }
        rider.lamp_indices().any(|i| self.current.get(g.lamps+i).copied().unwrap_or(true))
            || fx.for_marker(rider.marker).any(|i| self.current.get(g.effects+i).copied().unwrap_or(true))
    }
}

impl LevelStage {
    pub fn room_changes(&self) -> usize { self.rooms.changes }

    /// Prepare the same door walk before posing guests as before drawing them.
    pub fn see_rooms(&mut self, r: &Renderer, target: Option<&wgpu::Texture>, sight: Sight, focus: Vec3) {
        self.rooms.changes = 0;
        let Some(g) = self.rooms.graph.clone() else { return };
        if self.rooms.changed || self.lighting.lamps.len() != g.effects - g.lamps
            || self.effects.len() != g.end - g.effects {
            self.forget_rooms(r);
            return;
        }
        let land = &self.land;
        let near = if land.near_distance.is_finite() { land.near_distance.clamp(0.02, 2.) } else { Sight::NEAR };
        let mut radius = 2. * near;
        // Seed all air the near plane or a shader cut could expose, including
        // the far side of the wall behind the hero. All rays still start at
        // the real eye. A map never comes through the walk camera.
        let distance = sight.eye.distance(focus + Vec3::Y);
        if land.cutaway {
            radius = radius.max(2. * distance + land.cutaway_radius + 1.);
        }
        if land.window.is_some() || land.roof_cut.is_some() {
            let past = land.roof_cut.map_or(0., |c| c.clean().past_m);
            radius = radius.max(2. * (distance + past));
        }
        let seed = Bounds::around(sight.eye, sight.eye, radius);
        let enabled = self.cut.is_none() && land.culling;
        let scale = target.map_or(Vec2::ONE, |t| crate::renderer::design_scale(t.width(), t.height()));
        let vp = Mat4::from_scale(scale.extend(1.)) * sight.view_projection(Sight::REACH);
        if let Some((old, active)) = self.rooms.last && active == enabled
            && (!enabled || old.holds(sight.eye, vp, seed) && (self.rooms.all || g.in_air(sight.eye))) {
            return;
        }
        let region = CameraRegion { eye: sight.eye, vp, shift: STEP, turn: TURN,
            seed: Bounds::around(sight.eye, sight.eye, radius + 3. * STEP) };
        let all = !enabled || !g.walk(region, &mut self.rooms.spare);
        self.rooms.last = Some((region, enabled));
        self.rooms.change(&g, all);
        if self.rooms.touched.is_empty() { return; }

        let first = usize::from(self.level);
        let pack = self.posed.is_empty() && self.batches.len() == first + self.placements.len();
        let rooms = &mut self.rooms;
        rooms.dirty.clear();
        let mut light = false;
        let mut effect = false;
        for &n in &rooms.touched {
            if n >= g.effects { effect = true; }
            else if n >= g.lamps { light = true; }
            else if let Some(&(i, _)) = self.rigid_at.get(&n) { rooms.dirty.insert(i); }
        }
        if light {
            let lamps = rooms.lamps.get_or_insert_with(Vec::new);
            lamps.clear();
            lamps.extend((0..g.effects-g.lamps).filter(|&i| rooms.current[g.lamps+i]));
        }
        if effect { self.effects.select(&rooms.current[g.effects..], &mut self.land.vfx); }
        if light || effect {
            let mut riders = rooms.riders.take().unwrap_or_default();
            riders.clear();
            riders.extend(self.riders.iter().enumerate()
                .filter_map(|(i, r)| rooms.rider(r, &self.effects).then_some(i)));
            rooms.riders = Some(riders);
        }
        if rooms.dirty.is_empty() { return; }
        if self.machines.is_empty() && !self.movers.is_empty() {
            let mut movers = rooms.movers.take().unwrap_or_default();
            movers.clear();
            movers.extend(self.movers.iter().enumerate()
                .filter_map(|(i, m)| rooms.model(m.placed()).then_some(i)));
            rooms.movers = Some(movers);
        }
        let mut active = rooms.batches.take().unwrap_or_default();
        let dirty = std::mem::take(&mut rooms.dirty);
        let initial = rooms.owner.len() != self.batches.len();
        if initial {
            rooms.owner.resize(self.batches.len(), 0);
            active.clear();
            for (i, (batch, at)) in self.placements.iter().enumerate() {
                rooms.owner[*batch] = i;
                if at.iter().any(|&(n, _)| rooms.model(n)) { active.push(i); }
            }
        }
        let mut start = if initial { 0 } else { active.len() };
        for &i in &dirty {
            let at = &self.placements[i].1;
            let mut entries = self.rooms.partial.remove(&i).unwrap_or_default();
            entries.clear();
            if at.len() > 1 {
                entries.extend(at.iter().enumerate().filter_map(|(j, &(n, _))| self.rooms.model(n).then_some(j)));
            }
            let awake = if at.len() == 1 { self.rooms.model(at[0].0) } else { !entries.is_empty() };
            if awake && entries.len() < at.len() && at.len() > 1 { self.rooms.partial.insert(i, entries); }
            if !initial {
                match (active.binary_search(&i), awake) {
                    (Ok(j), false) => { active.remove(j); start = start.min(j); }
                    (Err(j), true) => { active.insert(j, i); start = start.min(j); }
                    _ => {}
                }
            }
            self.place_batch(r, i);
        }
        self.rooms.dirty = dirty;
        if pack {
            let owner = &mut self.rooms.owner;
            for (slot, &i) in (first + start..).zip(&active[start..]) {
                let from = self.placements[i].0;
                if from == slot { continue; }
                self.batches.swap(from, slot);
                self.placements[owner[slot]].0 = from;
                self.placements[i].0 = slot;
                owner.swap(from, slot);
            }
            self.rooms.prefix = Some(first + active.len());
        }
        self.rooms.batches = Some(active);
        // Skins are always in the graph. Their actual bounds are checked at pose time.
        if !self.model_water.kinds.is_empty() { self.sync_model_water(); }
    }

    // Editors can replace geometry or move marks arbitrarily. A stale graph
    // must never hide their new position.
    pub(super) fn forget_rooms(&mut self, r: &Renderer) {
        if self.rooms.graph.is_some() {
            self.rooms = View::default();
            self.effects.restore();
            self.place_models(r);
        }
    }
}

#[test]
fn a_second_opening_keeps_the_visible_room() {
    // The left and right windows lead into the same space. Only the right
    // gives a straight sightline through the second wall.
    let wall = |x0: f32, x1: f32, z: f32| Collider { min: [x0, -5., z], max: [x1, 5., z + 0.1] };
    let mut g = Rooms::partition(&[
        wall(-20., -2., 2.), wall(-1., 1., 2.), wall(2., 20., 2.),
        wall(-20., 2., 4.), wall(4., 20., 4.),
        wall(-20., 20., 7.), wall(-20., 20., -1.),
    ]).unwrap();
    g.end = 2;
    for (i, p) in [vec3(3.75, 0., 5.), vec3(6., 0., 8.)].into_iter().enumerate() {
        g.root.visit(Bounds::around(p, p, 0.01), &mut |cell| g.cells[cell].items.push(i));
    }
    let mut bits = vec![];
    let sight = Sight { eye: Vec3::ZERO, forward: Vec3::Z };
    g.visible(sight, Bounds::around(sight.eye, sight.eye, 0.1), &mut Walk::default(), &mut bits);
    assert_eq!(bits, [true, false]);
}

impl Place {
    /// CPU handoff counts for a closed scene at time zero. From every room mark,
    /// looking along each compass axis. Count drawable parts in the walk
    /// frustum before pixel/LOD and depth rejection, emitters in range, and
    /// plan lamps before and after the nearest-light limit. No player light
    /// in the totals, but reserve its slot if the player carries one.
    pub fn room_counts(&self, hidden: &[usize], lantern: bool, mut row: impl FnMut(&str, Sight, [usize; 8], [usize; 8])) -> Result<()> {
        let models = &self.models;
        let g = models.portals.as_ref().context("no room graph for this scene")?;
        if !models.rooms.iter().any(|r| r.room_marker.is_some()) { bail!("no room markers in this scene"); }
        let hidden: HashSet<_> = hidden.iter().filter_map(|&i| models.placed.get(i).map(|p| p.marker)).collect();
        let radii: Vec<f32> = models.kinds.iter().map(|k| {
            let radius = |shape: &Shape| match shape {
                Shape::Rigid(m) => Batch::radius(&m.mesh),
                Shape::Skinned { .. } => k.lo.abs().max(k.hi.abs()).length(),
            };
            models.lods.get(&k.id).into_iter().flatten().map(|(_, m)| radius(m))
                .fold(radius(&k.model), f32::max)
        }).collect();
        let mut at: Vec<_> = models.placed.iter().map(|p| p.at).collect();
        let mut owners = vec![None; at.len()];
        for m in &models.moves {
            owners[m.placed] = Some(m.owner.unwrap_or(m.placed));
            at[m.placed] = m.at(models.placed[m.owner.unwrap_or(m.placed)].at, 0.);
        }
        let mut effects = self.effects.clone();
        let mut vfx = crate::vfx::Vfx::default();
        for rider in &models.riders {
            let (_, turn, p) = rider.at(0.).to_scale_rotation_translation();
            effects.move_marker(rider.marker, p, turn, &mut vfx);
        }
        let mut visible = vec![];
        let mut walk = Walk::default();
        for part in &models.rooms {
            let Some(mark) = part.room_marker else { continue };
            let eye = Vec3::from(mark) + Vec3::Y * EYE;
            for forward in [Vec3::NEG_Z, Vec3::X, Vec3::Z, Vec3::NEG_X] {
                let sight = Sight { eye, forward };
                let planes = crate::scene::frustum(sight.view_projection(Sight::REACH))
                    .map(|p| p / p.truncate().length().max(f32::MIN_POSITIVE));
                g.visible(sight, Bounds::around(eye, eye, 2. * Sight::NEAR), &mut walk, &mut visible);
                let count = |all: bool| {
                    let mut things = HashSet::new();
                    let mut machines = HashSet::new();
                    let (mut meshes, mut parts, mut figures) = (0, 0, 0);
                    for (i, p) in models.placed.iter().enumerate() {
                        let r = radii[p.kind];
                        if !(all || visible[i]) || r <= 0. || hidden.contains(&p.marker)
                            || !crate::landscape::intersects_radius(&planes, at[i].translation.into(), r) { continue; }
                        meshes += 1;
                        things.insert(p.marker);
                        if let Some(owner) = owners[i] {
                            machines.insert(owner);
                            parts += usize::from(owner != i);
                        }
                        figures += usize::from(matches!(&models.kinds[p.kind].model, Shape::Skinned { .. }));
                    }
                    let emitters = effects.instances.iter().enumerate().filter(|&(i, e)| {
                        (all || visible[g.effects+i]) && e.in_view_range(eye)
                    }).count();
                    let lamps = self.lighting.lamps.iter().enumerate().filter(|&(i, l)|
                        (all || visible[g.lamps+i]) && l.color != Vec3::ZERO).count();
                    [meshes, emitters, lamps, lamps.min(LIGHTS_SHADED.saturating_sub(usize::from(lantern))),
                        things.len(), machines.len(), parts, figures]
                };
                row(&part.id, sight, count(true), count(false));
            }
        }
        Ok(())
    }
}
