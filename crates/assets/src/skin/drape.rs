//! Cloth that hangs from the hips: robes, coats, dresses, mail to the knee.
//!
//! Bound to the thighs alone a skirt is a board: on somebody who sits it stands out level. So it
//! hangs on a net of joints of its own, two halves of `COLUMNS` strings with `ROWS` knots each. As
//! long as the thighs hang, a knot goes with the hips and thighs just as the cloth there did
//! before. The farther a thigh is lifted, the more each string hangs by its own weight instead: it
//! falls straight down from the hips, and where a leg, a seat or the ground is in its way it
//! turns, only as far as it must, towards where that leg carries it.
//!
//! The rule sees the bones and nothing else, so every pose and every garment has the same one.
//! It keeps no memory of the frame before.
use super::*;
use glam::Mat3;

const COLUMNS: usize = 8;
const ROWS: usize = 6;
/// How far round each string hangs, degrees from the front. They stand closer where a thigh lifts them.
const ROUND: [f32; COLUMNS] = [0., 16., 34., 54., 78., 108., 144., 180.];
/// How far down each knot of a string is, of the whole length. They stand closer at the hips, where
/// the cloth turns over the thigh.
const DOWN: [f32; ROWS + 1] = [0., 0.07, 0.19, 0.35, 0.55, 0.77, 1.];
/// The thigh's turn from straight down at which the cloth begins to fall by itself, and at which
/// it does so altogether, as cosines: 30 and 42 degrees. Most walks stay under the first, and
/// riders and sitters are over the second.
const LIFTED: [f32; 2] = [0.866, 0.743];
/// The cloth keeps this far off a leg and the ground, for a body with its hips 0.9 m up.
const ROOM: f32 = 0.018;
/// Between two strings the cloth cuts across the round of the leg, most at the bent knee: so much
/// thicker is the leg taken at the hip, the knee and the shin.
const ROUNDER: [f32; 3] = [1.18, 1.32, 1.18];
/// How readily a knot that lies on a leg is drawn off it, against one that hangs.
const HELD: f32 = 0.08;
/// Neighbouring strings are drawn together when they are farther apart than this times at rest.
const SPREAD: f32 = 1.5;
/// Cloth below the middle of the thigh that lies this near to the middle between the legs, against
/// the strings round them, is a lining that goes across inside. No string carries it and nobody
/// sees it: when the knees part it would be torn out through the skirt. It is not drawn.
const INSIDE: f32 = 0.4;
/// Each time they are, what hangs free sinks again by this much of the way to its next knot.
const SINKS: f32 = 0.3;

/// What else the cloth can lie on, in the space of the pose.
#[derive(Clone, Copy, Debug)]
pub struct Around {
    /// The height of the ground.
    pub ground: f32,
    /// What the hips rest on reaches this far from them to the sides and to the front and back.
    pub seat: Option<[f32; 2]>,
    /// The cloth's weight: 1 in the air, 0 in water, where it trails behind the hips.
    pub weight: f32,
}
impl Default for Around {
    fn default() -> Self {
        Self { ground: 0., seat: None, weight: 1. }
    }
}

/// The net and what it needs to know of the legs under it.
#[derive(Clone, Debug)]
pub(super) struct Drape {
    /// Its first joint. They follow by half, string and knot from the top.
    first: usize,
    hips: usize,
    /// Hip, knee and ankle of the left and the right leg.
    legs: [[usize; 3]; 2],
    /// How thick a dressed leg is there.
    thick: [f32; 3],
    /// Where each string begins, from the hips' joint.
    top: [[Vec3; COLUMNS]; 2],
    /// How far each knot goes with the left and the right thigh and the shins while they hang.
    share: Vec<[f32; 4]>,
    /// Whether the two halves are one piece in front and behind.
    whole: [bool; 2],
    size: f32,
}
fn knot(half: usize, column: usize, row: usize) -> usize {
    (half * COLUMNS + column) * ROWS + row - 1
}
fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
/// The turning part of a matrix that may stretch.
fn turn(m: &Mat4) -> Mat3 {
    let m = Mat3::from_mat4(*m);
    let x = m.x_axis.normalize_or(Vec3::X);
    let y = (m.y_axis - x * m.y_axis.dot(x)).normalize_or(Vec3::Y);
    Mat3::from_cols(x, y, x.cross(y))
}

impl Skin {
    /// Hang the cloth below the hips on a net of its own. `cloth` are the points of what hangs
    /// there; those above the hips stay as they are. `limbs` names hip, knee and ankle, left and
    /// then right. Clothes that end above the middle of the thigh stay as they are; then the
    /// answer is false.
    pub fn drape(&mut self, hips: &str, limbs: [[&str; 3]; 2], cloth: &[u32]) -> Result<bool, String> {
        if self.drape.is_some() {
            return Err("this figure's cloth hangs already".into());
        }
        let find = |name: &str| self.joints.iter().position(|j| j.name == name).ok_or_else(|| format!("no joint {name}"));
        let hips = find(hips)?;
        let mut limb = [[0; 3]; 2];
        for (to, names) in limb.iter_mut().zip(limbs) {
            for (to, name) in to.iter_mut().zip(names) {
                *to = find(name)?;
            }
        }
        let at = |j: usize| self.joints[j].pivot;
        let share = |v: &[[f32; 4]; 5], j: usize| (0..4).filter(|&k| v[2][k] == j as f32).map(|k| v[3][k]).sum::<f32>();
        let thighs = [limb[0][0], limb[1][0]];
        let hip = (at(thighs[0]) + at(thighs[1])) / 2.;
        let size = hip.y / 0.9;
        let top = hip.y + 0.02 * size;
        let free: Vec<u32> = cloth
            .iter()
            .copied()
            .filter(|&i| self.vertices[i as usize][0][1] < top)
            .collect();
        let place = |i: u32| Vec3::from_slice(&self.vertices[i as usize][0]);
        let hem = free.iter().map(|&i| place(i).y).fold(f32::MAX, f32::min);
        let knee = at(limb[0][1]).y;
        if free.len() < 50 || hem > (hip.y + knee) / 2. {
            return Ok(false);
        }
        // How wide and how deep the cloth is at the height of each knot.
        let long = top - hem;
        let mut wide = [(0_f32, f32::MAX, f32::MIN); ROWS + 1];
        for p in free.iter().map(|&i| place(i)) {
            let row = (top - p.y) / long;
            for (_, w) in wide.iter_mut().enumerate().filter(|(k, _)| (row - DOWN[*k]).abs() < 0.1) {
                *w = (w.0.max((p.x - hip.x).abs()), w.1.min(p.z), w.2.max(p.z));
            }
        }
        for k in 1..=ROWS {
            if wide[k].0 == 0. {
                wide[k] = wide[k - 1];
            }
        }
        for k in (0..ROWS).rev() {
            if wide[k].0 == 0. {
                wide[k] = wide[k + 1];
            }
        }
        // Where a point is: half, how far round in degrees, how far down, and how far out against
        // the oval of its height.
        let round = |p: Vec3| {
            let y = ((top - p.y) / long).clamp(0., 1.);
            let row = (0..ROWS).rfind(|&r| DOWN[r] <= y).unwrap_or(0);
            let down = (y - DOWN[row]) / (DOWN[row + 1] - DOWN[row]);
            let (a, b) = (wide[row], wide[row + 1]);
            let mix = |a: f32, b: f32| a + (b - a) * down;
            let (x, back, front) = (mix(a.0, b.0), mix(a.1, b.1), mix(a.2, b.2));
            let (u, v) = ((p.x - hip.x).abs() / x.max(1e-3), (p.z - (front + back) / 2.) / ((front - back) / 2.).max(1e-3));
            (usize::from(p.x < hip.x), u.atan2(v).to_degrees(), row, down, u.hypot(v))
        };
        let every = free.len().div_ceil(2500);
        // The knots lie on the cloth itself, which hangs within that oval: else the cloth would
        // still go through a leg that its knots go round.
        let mut out = vec![(0.05_f32, 0.05_f32); 2 * COLUMNS * (ROWS + 1)];
        for p in free.iter().step_by(every).map(|&i| place(i)) {
            let (half, angle, _, _, far) = round(p);
            for column in 0..COLUMNS {
                for row in 0..=ROWS {
                    let (a, b) = (((top - p.y) / long - DOWN[row]) / 0.06, (angle - ROUND[column]) / 12.);
                    let near = (-a * a - b * b).exp();
                    let o = &mut out[(half * COLUMNS + column) * (ROWS + 1) + row];
                    *o = (o.0 + near * far, o.1 + near);
                }
            }
        }
        let node = |half: usize, column: usize, row: usize| {
            let (x, back, front) = wide[row];
            let (sin, cos) = ROUND[column].to_radians().sin_cos();
            let side = if half == 0 { 1. } else { -1. };
            let (far, all) = out[(half * COLUMNS + column) * (ROWS + 1) + row];
            let far = far / all;
            Vec3::new(hip.x + side * sin * x * far, top - long * DOWN[row], (front + back) / 2. + cos * far * (front - back) / 2.)
        };
        // Which thigh the cloth goes with at each knot, from the cloth's own points around it.
        let few: Vec<(Vec3, [f32; 4])> = free.iter().step_by(every).map(|&i| {
            let v = &self.vertices[i as usize];
            let shin = |l: [usize; 3]| (0..4).filter(|&k| self.below(v[2][k] as usize, l[1])).map(|k| v[3][k]).sum::<f32>();
            (Vec3::from_slice(&v[0]), [share(v, thighs[0]), share(v, thighs[1]), shin(limb[0]), shin(limb[1])])
        }).collect();
        let mut knots = vec![Vec3::ZERO; 2 * COLUMNS * ROWS];
        let mut shares = vec![[0.; 4]; knots.len()];
        for half in 0..2 {
            for column in 0..COLUMNS {
                for row in 1..=ROWS {
                    let p = node(half, column, row);
                    let (mut sum, mut all) = ([0_f32; 4], 1e-9_f32);
                    for (q, w) in few.iter().filter(|(q, _)| (q.x - hip.x) * (1. - 2. * half as f32) > -0.01) {
                        let near = (p.distance_squared(*q) / (size * size) + 0.0009).powi(-3);
                        sum.iter_mut().zip(w).for_each(|(s, w)| *s += w * near);
                        all += near;
                    }
                    knots[knot(half, column, row)] = p;
                    shares[knot(half, column, row)] = sum.map(|s| s / all);
                }
            }
        }
        // Whether a face of it goes across from one half to the other.
        let (mut hangs, mut drawn) = (vec![false; self.vertices.len()], vec![false; self.vertices.len()]);
        for t in self.indices.chunks_exact(3).filter(|t| t[0] != t[1] && t[1] != t[2] && t[0] != t[2]) {
            t.iter().for_each(|&i| drawn[i as usize] = true);
        }
        free.iter().for_each(|&i| hangs[i as usize] = true);
        let mut whole = [false; 2];
        for t in self.indices.chunks_exact(3).filter(|t| t.iter().all(|&i| hangs[i as usize])) {
            let p = [t[0], t[1], t[2]].map(place);
            let x = p.map(|p| p.x - hip.x);
            let across = x.into_iter().fold(f32::MAX, f32::min) < -0.004 && x.into_iter().fold(f32::MIN, f32::max) > 0.004;
            if across && p[0].y < hem + 0.5 * (top - hem) {
                whole[usize::from(p[0].z < hip.z)] = true;
            }
        }
        // The dressed legs' thickness: 95 of 100 of their points at the hip, the knee and the ankle are within it.
        let mut far = [vec![], vec![], vec![]];
        for i in (0..self.vertices.len() as u32).filter(|&i| drawn[i as usize] && !hangs[i as usize]) {
            let (v, p) = (&self.vertices[i as usize], place(i));
            for l in &limb {
                for (k, bone) in [(0, l[0]), (1, l[1])] {
                    if share(v, bone) > 0.5 {
                        let (a, b) = (at(l[k]), at(l[k + 1]));
                        let t = (p - a).dot(b - a) / (b - a).length_squared();
                        let d = p.distance(a + (b - a) * t);
                        match (k, t) {
                            (0, 0.0..0.35) => far[0].push(d),
                            (0, 0.75..1.) | (1, 0.0..0.2) => far[1].push(d),
                            (1, 0.3..0.8) => far[2].push(d),
                            _ => {}
                        }
                    }
                }
            }
        }
        let mut thick = [0.095, 0.075, 0.07].map(|r| r * size);
        for (r, mut d) in thick.iter_mut().zip(far) {
            if d.len() > 20 {
                d.sort_by(f32::total_cmp);
                // Broad and short legs are up to twice as thick for their length as slim ones.
                *r = d[d.len() * 95 / 100].min(2.3 * *r);
            }
        }
        // Each point goes with the four knots round it.
        let (first, from) = (self.joints.len(), at(hips));
        let mut inside = vec![false; self.vertices.len()];
        for &i in &free {
            let v = &mut self.vertices[i as usize];
            let p = Vec3::from_slice(&v[0]);
            let (half, angle, row, down, far) = round(p);
            inside[i as usize] = far < INSIDE && p.y < (hip.y + knee) / 2.;
            let column = (0..COLUMNS - 1).rfind(|&c| ROUND[c] <= angle).unwrap_or(0);
            let side = ((angle - ROUND[column]) / (ROUND[column + 1] - ROUND[column])).clamp(0., 1.);
            let joint = |c: usize, r: usize| if r == 0 { hips as f32 } else { (first + knot(half, c, r)) as f32 };
            v[2] = [joint(column, row), joint(column + 1, row), joint(column, row + 1), joint(column + 1, row + 1)];
            v[3] = [(1. - side) * (1. - down), side * (1. - down), (1. - side) * down, side * down];
        }
        for t in self.indices.chunks_exact_mut(3).filter(|t| t.iter().all(|&i| hangs[i as usize]) && t.iter().any(|&i| inside[i as usize])) {
            t.fill(t[0]);
        }
        let tops = [0, 1].map(|half| std::array::from_fn(|column| node(half, column, 0) - from));
        for (i, p) in knots.into_iter().enumerate() {
            self.joints.push(Joint { name: format!("drape_{i:02}{}", if i < COLUMNS * ROWS { "_l" } else { "_r" }), pivot: p, bind: Mat4::from_translation(p), parent: Some(hips) });
        }
        self.drape = Some(std::sync::Arc::new(Drape { first, hips, legs: limb, thick, top: tops, share: shares, whole, size }));
        Ok(true)
    }

    fn below(&self, mut joint: usize, above: usize) -> bool {
        while joint != above {
            let Some(p) = self.joints[joint].parent else { return false };
            joint = p;
        }
        true
    }
    /// Let the cloth hang in this pose. Call it last, when the legs are where they will be drawn.
    /// Without `around` the cloth goes with the hips and thighs as if they always hung, which costs
    /// next to nothing. Does nothing for a figure without such cloth.
    pub fn hang(&self, pose: &mut [Mat4], around: Option<&Around>) {
        if let Some(drape) = &self.drape {
            drape.hang(self, pose, around);
        }
    }
}

/// A leg as it stands in the pose: hip, knee and ankle and the thickness there.
struct Stood {
    at: [Vec3; 3],
    thick: [f32; 3],
}
impl Stood {
    /// The nearest place in the leg, and how thick it is there.
    fn near(&self, p: Vec3) -> (Vec3, f32) {
        let on = |k: usize| {
            let (a, b) = (self.at[k], self.at[k + 1]);
            let t = ((p - a).dot(b - a) / (b - a).length_squared().max(1e-9)).clamp(0., 1.);
            (a + (b - a) * t, self.thick[k] + (self.thick[k + 1] - self.thick[k]) * t)
        };
        let (a, b) = (on(0), on(1));
        if p.distance(a.0) - a.1 <= p.distance(b.0) - b.1 { a } else { b }
    }
    fn inside(&self, p: Vec3) -> bool {
        let (q, r) = self.near(p);
        p.distance_squared(q) < r * r
    }
    /// Out of the leg, towards `side` where the cloth began in it.
    fn out(&self, p: Vec3, side: Option<Vec3>) -> Vec3 {
        let (q, r) = self.near(p);
        let d = p - q;
        if d.length_squared() >= r * r {
            return p;
        }
        match side {
            Some(n) => {
                // As far along `side` as it takes to be a thickness away.
                let b = d.dot(n);
                p + n * (-b + (b * b + r * r - d.length_squared()).max(0.).sqrt())
            }
            None => q + d.normalize_or(Vec3::Y) * r,
        }
    }
}

impl Drape {
    fn hang(&self, skin: &Skin, pose: &mut [Mat4], around: Option<&Around>) {
        let hips = pose[self.hips];
        let rest = |j: usize| skin.joints[j].pivot;
        let legs = [0, 1].map(|s| {
            let [hip, knee, ankle] = self.legs[s];
            Stood {
                at: [pose[hip].transform_point3(rest(hip)), pose[knee].transform_point3(rest(knee)), pose[ankle].transform_point3(rest(ankle))],
                thick: std::array::from_fn(|k| self.thick[k] * ROUNDER[k] + ROOM * self.size),
            }
        });
        let way = [0, 1].map(|s| (legs[s].at[1] - legs[s].at[0]).normalize_or(Vec3::NEG_Y));
        let thigh = [0, 1].map(|s| pose[self.legs[s][0]]);
        let lifted = way.map(|w| smooth(-LIFTED[0], -LIFTED[1], w.y)).into_iter().fold(0., f32::max);
        // As the cloth goes while the thighs hang.
        let shin = [0, 1].map(|s| pose[self.legs[s][1]]);
        for (i, &[l, r, a, b]) in self.share.iter().enumerate() {
            pose[self.first + i] = hips * (1. - l - r - a - b) + thigh[0] * l + thigh[1] * r + shin[0] * a + shin[1] * b;
        }
        let Some(around) = around.filter(|_| lifted > 0.) else { return };
        let trunk = turn(&hips);
        let up = Quat::from_rotation_arc((trunk * Vec3::Y).normalize_or(Vec3::Y), Vec3::Y);
        let limbs = thigh.map(|m| turn(&m));
        // How a leg that hung straight comes to where it is, without any twist of its own.
        let swung = way.map(|w| Mat3::from_quat(Quat::from_rotation_arc(Vec3::NEG_Y, w) * up) * trunk);
        let ground = around.ground + ROOM * self.size;
        let pelvis = hips.transform_point3(rest(self.hips));
        let seat = around.seat.map(|half| (half, pelvis.y - 0.09 * self.size));
        // What lies under a place.
        let floor = |p: Vec3| match seat {
            Some(([x, z], y)) if (p.x - pelvis.x).abs() < x && (p.z - pelvis.z).abs() < z => y.max(ground),
            _ => ground,
        };
        let mut at = [[[Vec3::ZERO; ROWS + 1]; COLUMNS]; 2];
        let mut was = at;
        let mut loose = [[[1_f32; ROWS + 1]; COLUMNS]; 2];
        for half in 0..2 {
            let mirror = 1. - 2. * half as f32;
            for column in 0..COLUMNS {
                let (sin, cos) = ROUND[column].to_radians().sin_cos();
                let out = Vec3::new(mirror * sin, 0., cos);
                let string = &mut was[half][column];
                string[0] = rest(self.hips) + self.top[half][column];
                for row in 1..=ROWS {
                    string[row] = rest(self.first + knot(half, column, row));
                }
                let string = *string;
                let mut p = hips.transform_point3(string[0]);
                at[half][column][0] = p;
                for row in 1..=ROWS {
                    let [l, r, a, b] = self.share[knot(half, column, row)];
                    let (l, r) = (l + a, r + b);
                    // Near the hips the cloth goes with the leg of its own side.
                    let l = if l + r > 0.05 { l / (l + r) } else { 1. - half as f32 };
                    let along = way[0].lerp(way[1], 1. - l).normalize_or(Vec3::NEG_Y);
                    // The side of the leg on which the cloth lies.
                    let side = ((swung[0] * out) * l + (swung[1] * out) * (1. - l)).normalize_or(Vec3::Y);
                    if row == 1 {
                        for leg in &legs {
                            p = leg.out(p, Some(side));
                        }
                    }
                    let d = string[row] - string[row - 1];
                    let long = d.length();
                    let with = trunk * (d / long.max(1e-6));
                    let falls = with.lerp(up * with, around.weight).normalize_or(Vec3::NEG_Y);
                    // On the ground it goes on outwards and the way the leg goes.
                    let flat = (up * (trunk * out) + along).with_y(0.).normalize_or(Vec3::Z);
                    let next = |turn: f32| {
                        let to = p + falls.lerp(along, turn).normalize_or(along) * long;
                        let y = floor(to);
                        if to.y >= y {
                            return to;
                        }
                        let drop = (p.y - y).clamp(0., long);
                        (p + flat * (long * long - drop * drop).max(0.).sqrt()).with_y(y)
                    };
                    let met = |to: Vec3| legs.iter().any(|leg| leg.inside(to) || leg.inside(p.lerp(to, 0.5)));
                    let mut to = next(0.);
                    if met(to) {
                        loose[half][column][row] = HELD;
                        // The least turn that brings it past the leg.
                        let (mut low, mut high) = (0., 1.);
                        for _ in 0..5 {
                            let middle = (low + high) / 2.;
                            if met(next(middle)) { low = middle } else { high = middle }
                        }
                        to = next(high);
                        for leg in &legs {
                            to = leg.out(to, None);
                        }
                    }
                    p = to;
                    at[half][column][row] = p;
                }
            }
        }
        // Cloth is one piece: strings that fell far apart draw each other nearer.
        for _ in 0..4 {
            for row in 1..=ROWS {
                for half in 0..2 {
                    for c in (0..COLUMNS).filter(|&c| loose[half][c][row] == 1.) {
                        at[half][c][row].y -= SINKS * around.weight * was[half][c][row].distance(was[half][c][row - 1]);
                    }
                    for c in 0..COLUMNS - 1 {
                        let (a, b) = (at[half][c][row], at[half][c + 1][row]);
                        let most = SPREAD * was[half][c][row].distance(was[half][c + 1][row]);
                        let far = a.distance(b);
                        if far > most {
                            // What lies on a leg stays there and draws up what fell beside it.
                            let (l, m) = (loose[half][c][row], loose[half][c + 1][row]);
                            let by = (b - a) * ((far - most) / far / (l + m));
                            at[half][c][row] += by * l;
                            at[half][c + 1][row] -= by * m;
                        }
                    }
                }
                for (whole, c) in self.whole.into_iter().zip([0, COLUMNS - 1]) {
                    if whole {
                        let middle = (at[0][c][row] + at[1][c][row]) / 2.;
                        at[0][c][row] = middle;
                        at[1][c][row] = middle;
                    }
                }
                for half in 0..2 {
                    for c in 0..COLUMNS {
                        let long = was[half][c][row].distance(was[half][c][row - 1]);
                        let above = at[half][c][row - 1];
                        let d = at[half][c][row] - above;
                        let mut p = above + d.clamp_length(0.6 * long, 1.05 * long);
                        for leg in &legs {
                            p = leg.out(p, None);
                        }
                        p.y = p.y.max(floor(p));
                        at[half][c][row] = p;
                    }
                }
            }
        }
        // Each knot turns with the cloth round it.
        let frame = |net: &[[[Vec3; ROWS + 1]; COLUMNS]; 2], half: usize, c: usize, row: usize| {
            let down = net[half][c][(row + 1).min(ROWS)] - net[half][c][row - 1];
            let round = net[half][(c + 1).min(COLUMNS - 1)][row] - net[half][c.saturating_sub(1)][row];
            let off = down.cross(round);
            (down, round, off)
        };
        for half in 0..2 {
            for c in 0..COLUMNS {
                for row in 1..=ROWS {
                    let (a, b, n) = frame(&was, half, c, row);
                    let (a1, b1, n1) = frame(&at, half, c, row);
                    let i = self.first + knot(half, c, row);
                    // A fold lies flat on itself: there the cloth keeps the thigh's turn.
                    let by = if n1.length() > 0.05 * n.length() {
                        Mat3::from_cols(a1, b1, n1.normalize()) * Mat3::from_cols(a, b, n.normalize_or(Vec3::Z)).inverse()
                    } else {
                        limbs[half]
                    };
                    let p = at[half][c][row];
                    let own = Mat4::from_translation(p) * Mat4::from_mat3(by) * Mat4::from_translation(-was[half][c][row]);
                    if own.is_finite() {
                        pose[i] = pose[i] * (1. - lifted) + own * lifted;
                    }
                }
            }
        }
    }
}
