//! Fewer triangles for a skinned figure: edges are collapsed in order of the
//! error they cause, so an outline outlives the rivets on it. Every remaining
//! corner sits on a vertex of the original, with that vertex's joints, so the
//! result bends with the same palette.
use glam::{DVec3, Vec3};
use std::{
    cmp::Ordering,
    collections::{BinaryHeap, HashMap, HashSet},
};

/// The corners of a reduced figure name the vertices of the original.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reduced {
    /// For each vertex: the one it takes its place and joints from, and the one
    /// it takes its colour, coordinates and normal from.
    pub vertices: Vec<[u32; 2]>,
    pub indices: Vec<u32>,
    /// Runs of `indices` with the section number given for their triangles.
    pub sections: Vec<(std::ops::Range<u32>, u32)>,
}

/// Squared distance to a set of planes, weighted by their areas.
#[derive(Clone, Copy, Default)]
struct Planes {
    /// xx, xy, xz, yy, yz, zz
    a: [f64; 6],
    b: DVec3,
    c: f64,
    weight: f64,
}
impl Planes {
    fn add(&mut self, n: DVec3, d: f64, w: f64) {
        for (s, v) in self.a.iter_mut().zip([n.x * n.x, n.x * n.y, n.x * n.z, n.y * n.y, n.y * n.z, n.z * n.z]) {
            *s += v * w;
        }
        self.b += n * (d * w);
        self.c += d * d * w;
        self.weight += w;
    }
    fn merge(&mut self, o: &Self) {
        for (s, v) in self.a.iter_mut().zip(o.a) {
            *s += v;
        }
        self.b += o.b;
        self.c += o.c;
        self.weight += o.weight;
    }
    fn error(&self, p: DVec3) -> f64 {
        let [xx, xy, xz, yy, yz, zz] = self.a;
        let m = p.x * p.x * xx + p.y * p.y * yy + p.z * p.z * zz
            + 2. * (p.x * p.y * xy + p.x * p.z * xz + p.y * p.z * yz);
        ((m + 2. * self.b.dot(p) + self.c) / self.weight.max(1e-18)).max(0.)
    }
}

struct Step {
    cost: f64,
    from: u32,
    to: u32,
    age: [u32; 2],
}
impl PartialEq for Step {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o).is_eq()
    }
}
impl Eq for Step {}
impl PartialOrd for Step {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Step {
    /// The cheapest is the greatest; ties keep the result the same every time.
    fn cmp(&self, o: &Self) -> Ordering {
        o.cost.total_cmp(&self.cost).then_with(|| (o.from, o.to).cmp(&(self.from, self.to)))
    }
}

#[derive(Clone, Copy)]
struct Triangle {
    place: [u32; 3],
    look: [u32; 3],
    section: u32,
}

/// What `Reducer` reads of a figure.
pub struct Figure<'a> {
    /// Bind positions.
    pub places: &'a [Vec3],
    /// Linear colour as it looks from afar, so that colour borders hold.
    pub colours: &'a [Vec3],
    pub indices: &'a [u32],
    /// A number for each triangle. Triangles of different sections never share a look.
    pub sections: &'a [u32],
}

/// Reduces one figure to fewer and fewer triangles.
pub struct Reducer {
    places: Vec<DVec3>,
    colours: Vec<Vec3>,
    /// For each place, an original vertex there.
    original: Vec<u32>,
    triangles: Vec<Option<Triangle>>,
    around: Vec<Vec<u32>>,
    planes: Vec<Planes>,
    age: Vec<u32>,
    heap: BinaryHeap<Step>,
    left: usize,
    /// The greatest squared distance a corner was moved from its surfaces.
    strayed: f64,
}

impl Reducer {
    pub fn new(figure: &Figure<'_>) -> Result<Self, String> {
        let Figure { places, colours, indices, sections } = *figure;
        if places.len() != colours.len() || !indices.len().is_multiple_of(3) || indices.len() / 3 != sections.len() {
            return Err("expected a colour per vertex and a section per triangle".into());
        }
        if indices.iter().any(|&i| i as usize >= places.len()) || !places.iter().chain(colours).all(|p| p.is_finite()) {
            return Err("expected finite vertices and indices among them".into());
        }
        let mut ids = HashMap::new();
        let mut original = vec![];
        let place: Vec<u32> = places.iter().enumerate().map(|(i, p)| {
            // Negative zero is the same place as zero.
            *ids.entry((*p + Vec3::ZERO).to_array().map(f32::to_bits)).or_insert_with(|| {
                original.push(i as u32);
                original.len() as u32 - 1
            })
        }).collect();
        let points: Vec<DVec3> = original.iter().map(|&i| places[i as usize].as_dvec3()).collect();
        // sRGB-like steps, since a border between two dark colours counts too.
        let shades = original.iter().map(|&i| colours[i as usize].max(Vec3::ZERO).powf(0.45)).collect();
        let mut this = Self {
            colours: shades,
            triangles: Vec::with_capacity(sections.len()),
            around: vec![vec![]; points.len()],
            planes: vec![Planes::default(); points.len()],
            age: vec![0; points.len()],
            heap: BinaryHeap::new(),
            left: 0,
            strayed: 0.,
            places: points,
            original,
        };
        let mut edges: HashMap<[u32; 2], (u32, DVec3)> = HashMap::new();
        for (t, &section) in indices.chunks_exact(3).zip(sections) {
            let look = [t[0], t[1], t[2]];
            let p = look.map(|i| place[i as usize]);
            let [a, b, c] = p.map(|i| this.places[i as usize]);
            let cross = (b - a).cross(c - a);
            let twice = cross.length();
            if p[0] == p[1] || p[1] == p[2] || p[2] == p[0] {
                continue;
            }
            let id = this.triangles.len() as u32;
            this.triangles.push(Some(Triangle { place: p, look, section }));
            for i in p {
                this.around[i as usize].push(id);
            }
            if twice > 0. {
                let n = cross / twice;
                for i in p {
                    this.planes[i as usize].add(n, -n.dot(a), twice / 6.);
                }
                for (a, b) in [(p[0], p[1]), (p[1], p[2]), (p[2], p[0])] {
                    let e = edges.entry([a.min(b), a.max(b)]).or_insert((0, n));
                    e.0 += 1;
                }
            }
        }
        this.left = this.triangles.len();
        // An open edge, such as a hem, is held by a plane standing on it.
        for ([a, b], (count, n)) in &edges {
            if *count == 1 {
                let (p, q) = (this.places[*a as usize], this.places[*b as usize]);
                let along = q - p;
                if let Some(side) = along.cross(*n).try_normalize() {
                    for i in [a, b] {
                        this.planes[*i as usize].add(side, -side.dot(p), along.length_squared() * 0.5);
                    }
                }
            }
        }
        let mut edges: Vec<[u32; 2]> = edges.into_keys().collect();
        edges.sort_unstable();
        for [a, b] in edges {
            this.offer(a, b);
        }
        Ok(this)
    }

    pub fn triangles(&self) -> usize {
        self.left
    }
    /// How far the surface has moved so far, in the unit of the places: the
    /// worst corner's distance from the surfaces it stands for, as the root of
    /// their mean square.
    pub fn strayed(&self) -> f32 {
        self.strayed.sqrt() as f32
    }

    /// Cost of moving everything at `from` to `to`, in square metres.
    fn cost(&self, from: u32, to: u32) -> f64 {
        let (u, v) = (from as usize, to as usize);
        let (a, b) = (self.places[u], self.places[v]);
        let long = a.distance_squared(b);
        let mut planes = self.planes[u];
        planes.merge(&self.planes[v]);
        let shade = f64::from(self.colours[u].distance_squared(self.colours[v]));
        let mut cost = planes.error(b) + long * (1e-3 + shade);
        for &t in &self.around[u] {
            let Some(t) = self.triangles[t as usize] else { continue };
            if t.place.contains(&to) {
                continue;
            }
            let old = t.place.map(|i| self.places[i as usize]);
            let new = t.place.map(|i| if i == from { b } else { self.places[i as usize] });
            let normal = |p: [DVec3; 3]| (p[1] - p[0]).cross(p[2] - p[0]);
            let (m, n) = (normal(old), normal(new));
            if m.dot(n) < 0.2 * m.length() * n.length() {
                // A fold. Small pieces still have to be able to vanish.
                cost += 4. * long;
                break;
            }
        }
        cost
    }
    fn offer(&mut self, a: u32, b: u32) {
        let (there, back) = (self.cost(a, b), self.cost(b, a));
        let (cost, from, to) = if back < there { (back, b, a) } else { (there, a, b) };
        self.heap.push(Step { cost, from, to, age: [self.age[from as usize], self.age[to as usize]] });
    }

    /// Collapse edges until at most `target` triangles are left.
    pub fn reduce(&mut self, target: usize) -> Reduced {
        while self.left > target {
            let Some(step) = self.heap.pop() else { break };
            let (u, v) = (step.from as usize, step.to as usize);
            if step.age != [self.age[u], self.age[v]] {
                continue;
            }
            // A neighbour may have moved since this was offered.
            let now = self.cost(step.from, step.to);
            if now > step.cost * 1.001 + 1e-15 {
                self.heap.push(Step { cost: now, ..step });
                continue;
            }
            self.collapse(step.from, step.to);
        }
        self.result()
    }

    fn collapse(&mut self, from: u32, to: u32) {
        let (u, v) = (from as usize, to as usize);
        let fan = std::mem::take(&mut self.around[u]);
        // Where a look ran along the edge, it takes the look at the far end.
        let mut looks = HashMap::new();
        for &id in &fan {
            if let Some(t) = self.triangles[id as usize]
                && let Some(b) = t.place.iter().position(|&p| p == to)
            {
                let a = t.place.iter().position(|&p| p == from).expect("a fan holds its centre");
                looks.insert((t.section, t.look[a]), t.look[b]);
                self.triangles[id as usize] = None;
                self.left -= 1;
            }
        }
        for id in fan {
            if let Some(t) = &mut self.triangles[id as usize] {
                let a = t.place.iter().position(|&p| p == from).expect("a fan holds its centre");
                t.place[a] = to;
                if let Some(&look) = looks.get(&(t.section, t.look[a])) {
                    t.look[a] = look;
                }
                self.around[v].push(id);
            }
        }
        let (merged, triangles) = (self.planes[u], &mut self.triangles);
        self.planes[v].merge(&merged);
        self.strayed = self.strayed.max(self.planes[v].error(self.places[v]));
        // Drop the second of two triangles on the same corners, front to front
        // or back to back: a piece that has gone flat goes altogether.
        let mut seen = HashSet::new();
        let mut near = vec![];
        let left = &mut self.left;
        self.around[v].retain(|&id| {
            let Some(t) = triangles[id as usize] else { return false };
            let mut key = t.place;
            key.sort_unstable();
            if !seen.insert(key) {
                triangles[id as usize] = None;
                *left -= 1;
                return false;
            }
            near.extend(t.place.into_iter().filter(|&p| p != to));
            true
        });
        self.age[u] += 1;
        self.age[v] += 1;
        near.sort_unstable();
        near.dedup();
        for n in near {
            self.offer(n, to);
        }
    }

    fn result(&self) -> Reduced {
        let mut order: Vec<&Triangle> = self.triangles.iter().flatten().collect();
        order.sort_by_key(|t| t.section);
        let mut out = Reduced::default();
        let mut ids = HashMap::new();
        for t in order {
            let at = out.indices.len() as u32;
            match out.sections.last_mut() {
                Some((run, section)) if *section == t.section => run.end = at + 3,
                _ => out.sections.push((at..at + 3, t.section)),
            }
            for (place, look) in t.place.into_iter().zip(t.look) {
                let vertex = [self.original[place as usize], look];
                let next = out.vertices.len() as u32;
                let id = *ids.entry(vertex).or_insert(next);
                if id == next {
                    out.vertices.push(vertex);
                }
                out.indices.push(id);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ball of `n` by `2n` faces, and its colours: red below, white above.
    fn ball(n: u32, centre: Vec3, radius: f32) -> (Vec<Vec3>, Vec<Vec3>, Vec<u32>) {
        let (mut places, mut colours, mut indices) = (vec![], vec![], vec![]);
        for i in 0..=n {
            for j in 0..2 * n {
                let (a, b) = (i as f32 / n as f32 * std::f32::consts::PI, j as f32 / n as f32 * std::f32::consts::PI);
                let ring = if i == 0 || i == n { 0. } else { a.sin() };
                places.push(centre + Vec3::new(ring * b.cos(), a.cos(), ring * b.sin()) * radius);
                colours.push(if i <= n / 2 { Vec3::ONE } else { Vec3::X });
                if i < n {
                    let at = |i: u32, j: u32| i * 2 * n + j % (2 * n);
                    indices.extend([at(i, j), at(i, j + 1), at(i + 1, j), at(i, j + 1), at(i + 1, j + 1), at(i + 1, j)]);
                }
            }
        }
        (places, colours, indices)
    }

    #[test]
    fn a_ball_keeps_its_shape_and_its_colours() {
        let (places, colours, indices) = ball(32, Vec3::ZERO, 1.);
        let sections = vec![0; indices.len() / 3];
        let mut r = Reducer::new(&Figure { places: &places, colours: &colours, indices: &indices, sections: &sections }).unwrap();
        let out = r.reduce(300);
        let n = out.indices.len() / 3;
        assert!((200..=300).contains(&n), "{n}");
        let mut volume = 0.;
        for t in out.indices.chunks_exact(3) {
            let p = [t[0], t[1], t[2]].map(|i| places[out.vertices[i as usize][0] as usize]);
            volume += p[0].dot(p[1].cross(p[2])) / 6.;
            // No triangle reaches from the middle of one half to the other's.
            let y = p.map(|p| p.y);
            assert!(y.iter().copied().fold(f32::MIN, f32::max) - y.iter().copied().fold(f32::MAX, f32::min) < 0.8);
        }
        assert!((volume.abs() / 4.189 - 1.).abs() < 0.1, "volume {volume}");
        assert!((0.001..0.1).contains(&r.strayed()), "{}", r.strayed());
        for [place, look] in &out.vertices {
            let (p, c) = (places[*place as usize], colours[*look as usize]);
            assert!(p.y.abs() < 0.25 || (c == Vec3::ONE) == (p.y > 0.), "{p} {c}");
        }
        // The next step goes on from there and is the same every time.
        let mut again = Reducer::new(&Figure { places: &places, colours: &colours, indices: &indices, sections: &sections }).unwrap();
        assert_eq!(again.reduce(300), out);
        assert!(r.reduce(60).indices.len() <= 180);
    }

    #[test]
    fn small_pieces_go_before_the_outline() {
        let (mut places, mut colours, mut indices) = ball(24, Vec3::ZERO, 1.);
        let body = indices.len() / 3;
        for k in 0..20 {
            let (p, c, i) = ball(6, Vec3::new((k as f32).cos(), 0., (k as f32).sin()) * 1.01, 0.01);
            let from = places.len() as u32;
            places.extend(p);
            colours.extend(c);
            indices.extend(i.iter().map(|i| i + from));
        }
        let sections: Vec<u32> = (0..indices.len() / 3).map(|t| (t >= body) as u32).collect();
        let mut r = Reducer::new(&Figure { places: &places, colours: &colours, indices: &indices, sections: &sections }).unwrap();
        let out = r.reduce(400);
        let rivets: u32 = out.sections.iter().filter(|(_, s)| *s == 1).map(|(run, _)| run.len() as u32 / 3).sum();
        assert!(rivets < 40, "{rivets} triangles spent on rivets");
        assert_eq!(out.sections.last().unwrap().0.end as usize, out.indices.len());
    }

    #[test]
    fn wrong_figures_are_refused() {
        let p = [Vec3::ZERO; 3];
        let make = |indices: &[u32], sections: &[u32]| Reducer::new(&Figure { places: &p, colours: &p, indices, sections }).is_err();
        assert!(make(&[0, 1, 3], &[0]));
        assert!(make(&[0, 1, 2], &[]));
        assert!(Reducer::new(&Figure { places: &[Vec3::NAN; 3], colours: &p, indices: &[0, 1, 2], sections: &[0] }).is_err());
        // Nothing but empty triangles is an empty result, not a crash.
        assert!(!make(&[0, 1, 2], &[0]));
    }
}
