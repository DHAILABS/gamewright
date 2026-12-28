//! Where a garment ends on a limb: the cuff on a wrist, a boot's rim on a shin, a trouser leg on an
//! ankle. Clothes are cut for one body and carried to others, whose hands and shins are thicker or
//! thinner than their sleeves and boots became. Here the open end is laid to what goes into it, all
//! round and softly up the limb, by the shapes themselves.
use super::*;
use glam::Vec2;
use std::ops::Range;

const TURNS: usize = 24;

/// One end of a garment on a limb.
#[derive(Clone, Debug)]
pub struct Cuff<'a> {
    /// A place on the limb beyond the end, and one on the garment's own side of it: the garment is
    /// open towards the first. One that ends elsewhere is left alone.
    pub beyond: Vec3,
    pub within: Vec3,
    /// The joints of the limb.
    pub joints: &'a [usize],
    /// What stays free between the garment and what goes into it.
    pub room: f32,
    /// How far up the limb the garment gives way, and how far out it can lie at all.
    pub long: f32,
    pub wide: f32,
}
/// A limb's axis with a turn round it.
struct Axis {
    from: Vec3,
    up: Vec3,
    across: Vec3,
    ahead: Vec3,
}
impl Axis {
    fn new(from: Vec3, to: Vec3) -> Option<Self> {
        let up = (to - from).try_normalize()?;
        let across = up.any_orthonormal_vector();
        Some(Self { from, up, across, ahead: up.cross(across) })
    }
    /// How far up a point lies, how far out and which way, in turns.
    fn place(&self, p: Vec3) -> (f32, f32, f32) {
        let d = p - self.from;
        let (x, z) = (d.dot(self.across), d.dot(self.ahead));
        (d.dot(self.up), x.hypot(z), (x.atan2(z) / std::f32::consts::TAU).rem_euclid(1.) * TURNS as f32)
    }
}
fn soft(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
/// Gaps in a round filled from their neighbours, and all of it evened out.
fn even(of: &[Option<f32>; TURNS]) -> Option<[f32; TURNS]> {
    if of.iter().flatten().count() * 2 < TURNS {
        return None;
    }
    let full: [f32; TURNS] = std::array::from_fn(|i| {
        let near = (0..=TURNS / 2).find_map(|k| {
            let both: Vec<f32> = [of[(i + k) % TURNS], of[(i + TURNS - k) % TURNS]].into_iter().flatten().collect();
            (!both.is_empty()).then(|| both.iter().sum::<f32>() / both.len() as f32)
        });
        near.unwrap_or(0.)
    });
    Some(std::array::from_fn(|i| (full[(i + TURNS - 1) % TURNS] + 2. * full[i] + full[(i + 1) % TURNS]) / 4.))
}
fn at(of: &[f32; TURNS], turn: f32) -> f32 {
    let x = (turn - 0.5).rem_euclid(TURNS as f32);
    let i = x as usize % TURNS;
    of[i] + (of[(i + 1) % TURNS] - of[i]) * x.fract()
}

impl Skin {
    /// Lay the end of a garment (its points are `worn`) to what goes into it (`inner`), at rest. Gives
    /// back how far the end stood off on the mean, or none where the garment doesn't end there.
    pub fn close_on(&mut self, worn: &[Range<usize>], inner: &[Range<usize>], cuff: &Cuff) -> Option<f32> {
        let mut drawn = vec![false; self.vertices.len()];
        for t in self.indices.chunks_exact(3).filter(|t| t[0] != t[1] && t[1] != t[2] && t[0] != t[2]) {
            t.iter().for_each(|&i| drawn[i as usize] = true);
        }
        let on = |v: &[[f32; 4]; 5]| v[2].iter().zip(&v[3]).filter(|(j, _)| cuff.joints.contains(&(**j as usize))).map(|(_, w)| w).sum::<f32>();
        let points = |of: &[Range<usize>]| -> Vec<(usize, Vec3)> {
            of.iter().cloned().flatten().filter(|&i| drawn[i]).map(|i| (i, Vec3::from_slice(&self.vertices[i][0]))).filter(|(i, _)| on(&self.vertices[*i]) > 0.5).collect()
        };
        let (own, into) = (points(worn), points(inner));
        // The axis goes through the middle of what goes in, not through the joint.
        let mut axis = Axis::new(cuff.beyond, cuff.within)?;
        let long = cuff.beyond.distance(cuff.within);
        let mut end = [None; TURNS];
        for round in 0..2 {
            end.fill(None);
            for (_, p) in &own {
                let (s, r, turn) = axis.place(*p);
                if r < cuff.wide {
                    let e: &mut Option<f32> = &mut end[turn as usize % TURNS];
                    *e = Some(e.map_or(s, |e: f32| e.min(s)));
                }
            }
            let all = even(&end)?;
            let limb = all.iter().sum::<f32>() / TURNS as f32;
            // A glove that goes on over the fingers doesn't end here.
            if !(0. ..long).contains(&limb) {
                return None;
            }
            if round == 0 {
                let near: Vec<Vec3> = into.iter().map(|(_, p)| *p).filter(|p| { let (s, r, _) = axis.place(*p); r < cuff.wide && (s - limb).abs() < cuff.long * 0.25 }).collect();
                if near.len() < 6 {
                    return None;
                }
                let (lo, hi) = near.iter().fold((Vec2::MAX, Vec2::MIN), |(lo, hi), p| {
                    let d = *p - axis.from;
                    let q = Vec2::new(d.dot(axis.across), d.dot(axis.ahead));
                    (lo.min(q), hi.max(q))
                });
                let middle = (lo + hi) / 2.;
                axis.from += axis.across * middle.x + axis.ahead * middle.y;
            }
        }
        let end = even(&end)?;
        let (mut wall, mut skin) = ([None; TURNS], [None; TURNS]);
        for (_, p) in &own {
            let (s, r, turn) = axis.place(*p);
            // The cloth's inner side a little up from the edge; what closes it to a lid lies farther in.
            if r < cuff.wide && s < at(&end, turn) + 0.12 * cuff.long {
                let w: &mut Option<f32> = &mut wall[turn as usize % TURNS];
                *w = Some(w.map_or(r, |w: f32| w.max(r)));
            }
        }
        // From the outermost inward as long as there is cloth: the lid's middle is no wall.
        let out = even(&wall)?;
        let mut wall = [None; TURNS];
        for (_, p) in &own {
            let (s, r, turn) = axis.place(*p);
            if r > 0.88 * at(&out, turn) && r < cuff.wide && s < at(&end, turn) + 0.12 * cuff.long {
                let w: &mut Option<f32> = &mut wall[turn as usize % TURNS];
                *w = Some(w.map_or(r, |w: f32| w.min(r)));
            }
        }
        for (_, p) in &into {
            let (s, r, turn) = axis.place(*p);
            if r < cuff.wide && (s - at(&end, turn)).abs() < 0.2 * cuff.long {
                let w: &mut Option<f32> = &mut skin[turn as usize % TURNS];
                *w = Some(w.map_or(r, |w: f32| w.max(r)));
            }
        }
        let (wall, skin) = (even(&wall)?, even(&skin)?);
        let off: [f32; TURNS] = std::array::from_fn(|i| wall[i] - skin[i] - cuff.room);
        for (i, p) in own {
            let (s, r, turn) = axis.place(p);
            let give = 1. - soft(0.15 * cuff.long, cuff.long, s - at(&end, turn));
            if give <= 0. || r > cuff.wide * 1.3 || r < 1e-5 {
                continue;
            }
            let (off, wall) = (at(&off, turn) * give, at(&wall, turn));
            // Inside the wall all is drawn together, the cloth itself keeps its thickness.
            let by = if r < wall { off * r / wall } else { off };
            let axle = axis.from + axis.up * s;
            let to = p - (p - axle) / r * by;
            self.vertices[i][0][..3].copy_from_slice(&to.to_array());
        }
        Some(wall.iter().zip(&skin).map(|(w, s)| w - s).sum::<f32>() / TURNS as f32)
    }
    /// Lay a ring round the trunk or a limb (a belt; its points are `worn`) on what it goes round
    /// (`inner`), at rest: no nearer and no farther than `cuff.room`, with all that hangs on it, and
    /// it bends with it: it hangs on the same bones, what hangs far down on its own. The ring is where it goes nearly all the way round between `beyond` and `within`. Gives back how
    /// far it stood off on the mean, or none where there is no such ring.
    pub fn gird(&mut self, worn: &Range<usize>, inner: &[Range<usize>], cuff: &Cuff) -> Option<f32> {
        const ROWS: usize = 64;
        let mut drawn = vec![false; self.vertices.len()];
        for t in self.indices.chunks_exact(3).filter(|t| t[0] != t[1] && t[1] != t[2] && t[0] != t[2]) {
            t.iter().for_each(|&i| drawn[i as usize] = true);
        }
        let on = |v: &[[f32; 4]; 5]| v[2].iter().zip(&v[3]).filter(|(j, _)| cuff.joints.contains(&(**j as usize))).map(|(_, w)| w).sum::<f32>();
        let axis = Axis::new(cuff.beyond, cuff.within)?;
        let long = cuff.beyond.distance(cuff.within);
        let row = |s: f32| (0. ..long).contains(&s).then(|| ((s / long * ROWS as f32) as usize).min(ROWS - 1));
        let place = |skin: &Self, i: usize| axis.place(Vec3::from_slice(&skin.vertices[i][0]));
        let mut round = [[false; TURNS]; ROWS];
        for i in worn.clone().filter(|&i| drawn[i]) {
            let (s, r, turn) = place(self, i);
            if let Some(row) = row(s).filter(|_| r < cuff.wide) {
                round[row][turn as usize % TURNS] = true;
            }
        }
        // A belt slants and has few points: a row and the ones beside it.
        let ring: [bool; ROWS] = std::array::from_fn(|k| {
            (0..TURNS).filter(|&t| (k.saturating_sub(2)..(k + 3).min(ROWS)).any(|k| round[k][t])).count() * 10 >= TURNS * 9
        });
        // The belt's inner side, but for a tongue or a ring's back that lies farther in; the cloth's outer
        // side, but for a single fold.
        let (mut wall, mut skin): ([Vec<f32>; TURNS], [Vec<f32>; TURNS]) = Default::default();
        for i in worn.clone().filter(|&i| drawn[i]) {
            let (s, r, turn) = place(self, i);
            if row(s).is_some_and(|k| ring[k]) && r < cuff.wide {
                wall[turn as usize % TURNS].push(r);
            }
        }
        // At each turn only as high as the belt itself lies there: a skirt goes out just below it.
        let mut high = [(f32::MAX, f32::MIN); TURNS];
        for i in worn.clone().filter(|&i| drawn[i]) {
            let (s, r, turn) = place(self, i);
            if row(s).is_some_and(|k| ring[k]) && r < cuff.wide {
                let h = &mut high[turn as usize % TURNS];
                *h = (h.0.min(s), h.1.max(s));
            }
        }
        let mut hold = vec![[0_f32; TURNS]; self.parents().len()];
        for i in inner.iter().cloned().flatten().filter(|&i| drawn[i] && on(&self.vertices[i]) > 0.5) {
            let (s, r, turn) = place(self, i);
            let turn = turn as usize % TURNS;
            if r < cuff.wide && s >= high[turn].0 && s <= high[turn].1 {
                skin[turn].push(r);
                for k in 0..4 {
                    if let Some(of) = hold.get_mut(self.vertices[i][2][k] as usize) {
                        of[turn] += self.vertices[i][3][k];
                    }
                }
            }
        }
        // The cloth's own bones at each turn, evened out as its surface is.
        let sum: [f32; TURNS] = std::array::from_fn(|t| hold.iter().map(|h| h[t]).sum());
        let hold: Vec<(f32, [f32; TURNS])> = hold
            .iter()
            .enumerate()
            .filter(|(_, h)| h.iter().any(|w| *w > 0.))
            .filter_map(|(j, h)| Some((j as f32, even(&std::array::from_fn(|t| (sum[t] > 0.).then(|| h[t] / sum[t])))?)))
            .collect();
        let low = high.iter().map(|h| h.0).fold(f32::MAX, f32::min);
        let share = |of: &mut Vec<f32>, part: f32| {
            of.sort_by(f32::total_cmp);
            of.get((of.len() as f32 * part) as usize).copied()
        };
        let (wall, skin) = (wall.each_mut().map(|w| share(w, 0.25)), skin.each_mut().map(|s| share(s, 0.95)));
        let (wall, skin) = (even(&wall)?, even(&skin)?);
        let off: [f32; TURNS] = std::array::from_fn(|i| (wall[i] - skin[i] - cuff.room).max(-20. * cuff.room));
        for i in worn.clone() {
            let (s, r, turn) = place(self, i);
            if r < 1e-5 || r > 2. * cuff.wide {
                continue;
            }
            let own = soft(0.05 * long, 0.35 * long, low - s);
            let mut bones: Vec<(f32, f32)> = hold.iter().map(|(j, h)| (*j, at(h, turn) * (1. - own))).collect();
            for k in 0..4 {
                let (j, w) = (self.vertices[i][2][k], self.vertices[i][3][k] * own);
                match bones.iter_mut().find(|b| b.0 == j) {
                    Some(b) => b.1 += w,
                    None => bones.push((j, w)),
                }
            }
            bones.sort_by(|a, b| b.1.total_cmp(&a.1));
            bones.resize(4, (0., 0.));
            let all: f32 = bones.iter().map(|b| b.1).sum();
            if all > 0. {
                self.vertices[i][2] = std::array::from_fn(|k| bones[k].0);
                self.vertices[i][3] = std::array::from_fn(|k| bones[k].1 / all);
            }
            let p = Vec3::from_slice(&self.vertices[i][0]);
            let d = p - axis.from;
            let out = (d - axis.up * d.dot(axis.up)) / r;
            self.vertices[i][0][..3].copy_from_slice(&(p - out * at(&off, turn)).to_array());
        }
        Some(wall.iter().zip(&skin).map(|(w, s)| w - s).sum::<f32>() / TURNS as f32)
    }
}
