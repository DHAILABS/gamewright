//! Slice 23c: where a scattered copy may stand, and how it sits.
//!
//! - `AvoidSet`: each part given to `avoid=` is tested on its own, for the copy's base and the
//!   middle of its box lying inside it (an odd count of crossings goes wrong when the parts to
//!   avoid overlap each other, which let a tuft through at a boulder's centre), and for the copy
//!   coming near it. A copy taller than it is wide is tested as a capsule up its axis, not as a
//!   ball of half its height (a 15 m tree stayed 7.5 m from any keep-out strip).
//! - Covered ground: a terrain registers the parts that lie over its own ground (cliffs), so a
//!   scatter over the ground does not stand copies under them.
//! - `seat_more`: after sinking, a copy whose real lowest corners still stand off the surface
//!   is lowered until one touches (the sink from a few footprint samples left a tuft 1 mm off).
//! - `KindPicker`: with unequal `weights=`, kinds are tried by how far each lags behind its share
//!   of what is already placed, so the placed counts follow the weights even when large items
//!   are turned down more often.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use crate::math::{DetRng, Vec3};
use crate::scatter::TriGrid;
use crate::scene::{Part, SceneNode};

fn leaf_parts<'a>(node: &'a SceneNode, out: &mut Vec<&'a Part>) {
    match node {
        SceneNode::Part(p) => out.push(p),
        SceneNode::Group(g) => g.children.iter().for_each(|c| leaf_parts(c, out)),
        _ => {}
    }
}

fn part_tris(p: &Part) -> Vec<[Vec3; 3]> {
    let label = p.name.clone().unwrap_or_else(|| p.kind.prefix().to_string());
    p.build_mesh(label.clone(), label).triangles.into_iter().map(|t| t.v).collect()
}

/// The parts given to `avoid=`, one grid each.
pub struct AvoidSet {
    grids: Vec<TriGrid>,
}

impl AvoidSet {
    pub fn new(nodes: &[SceneNode]) -> Option<Self> {
        let mut parts = Vec::new();
        for n in nodes {
            leaf_parts(n, &mut parts);
        }
        let grids: Vec<TriGrid> = parts.into_iter().map(part_tris).filter(|t| !t.is_empty()).map(TriGrid::new).collect();
        if grids.is_empty() {
            None
        } else {
            Some(Self { grids })
        }
    }

    /// True when a point lies inside any part.
    pub fn inside(&self, p: Vec3) -> bool {
        self.grids.iter().any(|g| g.contains(p))
    }

    /// True when some part comes within `r` of `p`.
    pub fn near(&self, p: Vec3, r: f64) -> bool {
        self.grids.iter().any(|g| g.nearest_within(p, r).is_some())
    }

    /// True when a part lies straight above `p` (a copy there stands under it, hidden).
    pub fn over(&self, p: Vec3) -> bool {
        let up = Vec3::new(0.0, 1.0, 0.0);
        self.grids.iter().any(|g| g.ray(p, up, 1.0e4).is_some())
    }

    /// True when a copy standing at `base` along `up` (height `h`, half width `r`) lies inside a
    /// part, under one, or comes within `spacing` of one.
    pub fn blocks(&self, base: Vec3, up: Vec3, h: f64, r: f64, spacing: f64) -> bool {
        let mid = base.add(up.scale(h * 0.5));
        if self.inside(mid) || self.inside(base.add(up.scale((0.05 * h).min(0.02)))) {
            return true;
        }
        if self.over(base.add(up.scale(h))) {
            return true;
        }
        let sp = spacing.max(0.0);
        if h <= 2.0 * r {
            return self.near(mid, r.max(h * 0.5) + sp);
        }
        // A capsule of radius r up the copy's axis, balls at most r apart.
        let n = ((h - 2.0 * r) / r.max(1e-4)).ceil().max(1.0) as usize;
        (0..=n).any(|k| {
            let t = r + (h - 2.0 * r) * k as f64 / n as f64;
            self.near(base.add(up.scale(t)), r + sp)
        })
    }
}

// ---------------------------------------------------------------------------------------------
// Ground covered by another part of the same terrain
// ---------------------------------------------------------------------------------------------

fn cover_registry() -> &'static Mutex<HashMap<u64, std::sync::Arc<Vec<[Vec3; 3]>>>> {
    static REG: OnceLock<Mutex<HashMap<u64, std::sync::Arc<Vec<[Vec3; 3]>>>>> = OnceLock::new();
    REG.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Record the triangles lying over a terrain's ground, in the ground part's own frame.
pub fn register_cover(ground: &Part, over: &[&Part]) {
    let inv = ground.transform.inverse();
    let mut tris = Vec::new();
    for p in over {
        for t in part_tris(p) {
            tris.push(t.map(|v| inv.transform_point(v)));
        }
    }
    if tris.is_empty() || ground.game.source_id == 0 {
        return;
    }
    cover_registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(ground.game.source_id, std::sync::Arc::new(tris));
}

/// What covers the terrain ground in `surface` (none when it holds no terrain with covers).
pub struct Covered {
    grid: TriGrid,
}

impl Covered {
    pub fn of(surface: Option<&SceneNode>) -> Option<Self> {
        let surface = surface?;
        let mut parts = Vec::new();
        leaf_parts(surface, &mut parts);
        let reg = cover_registry().lock().unwrap_or_else(|e| e.into_inner());
        if reg.is_empty() {
            return None;
        }
        let mut tris = Vec::new();
        for p in parts {
            if let Some(cover) = reg.get(&p.game.source_id) {
                tris.extend(cover.iter().map(|t| t.map(|v| p.transform.transform_point(v))));
            }
        }
        if tris.is_empty() {
            None
        } else {
            Some(Self { grid: TriGrid::new(tris) })
        }
    }

    /// True when something of the terrain lies straight above `p`.
    pub fn over(&self, p: Vec3) -> bool {
        let up = Vec3::new(0.0, 1.0, 0.0);
        let reach = (self.grid.bounds.max.y - p.y).max(0.0) + 0.01;
        if reach <= 0.01 + 1e-9 && p.y > self.grid.bounds.max.y {
            return false;
        }
        self.grid.ray(p.add(up.scale(0.005)), up, reach).is_some()
    }
}

// ---------------------------------------------------------------------------------------------
// Seating and kinds
// ---------------------------------------------------------------------------------------------

/// How much further to sink a copy so its nearest low corner touches: `gap(q)` is the distance
/// from a placed corner down to the surface along the copy's up (`None`: nothing below).
pub fn seat_more(low: &[Vec3], place: impl Fn(Vec3) -> Vec3, gap: impl Fn(Vec3) -> Option<f64>) -> f64 {
    let mut least = f64::INFINITY;
    for &v in low {
        if let Some(g) = gap(place(v)) {
            least = least.min(g);
        }
    }
    if least.is_finite() && least > 2e-4 {
        least + 3e-4
    } else {
        0.0
    }
}

/// Up to this many corners of a copy's lowest band are used for seating.
pub const LOW_CORNERS: usize = 96;

/// The lowest corners of a copy (relative to its base point), at most `LOW_CORNERS`.
pub fn low_corners(tris: &[[Vec3; 3]], base: Vec3, height: f64) -> Vec<Vec3> {
    let band = base.y + 0.06 * height.max(1e-6);
    let mut pts: Vec<Vec3> = Vec::new();
    for t in tris {
        for &v in t {
            if v.y <= band && !pts.iter().any(|q| q.sub(v).length() < 1e-6) {
                pts.push(v);
            }
        }
    }
    pts.sort_by(|a, b| a.y.total_cmp(&b.y));
    pts.truncate(LOW_CORNERS);
    pts
}

/// Picks the kind of the next copy (see the module docs).
pub struct KindPicker {
    weights: Vec<f64>,
    sum: f64,
    unequal: bool,
    placed: Vec<usize>,
    stalls: Vec<usize>,
}

/// A kind turned down this many times in a row since it last fitted rests for a while.
const STALL: usize = 300;

impl KindPicker {
    pub fn new(weights: &[f64]) -> Self {
        let first = weights.first().copied().unwrap_or(1.0);
        Self {
            weights: weights.to_vec(),
            sum: weights.iter().sum(),
            unequal: weights.iter().any(|w| (w - first).abs() > 1e-12),
            placed: vec![0; weights.len()],
            stalls: vec![0; weights.len()],
        }
    }

    pub fn pick(&mut self, rng: &mut DetRng) -> usize {
        let mut u = rng.next_f64() * self.sum;
        let mut random = self.weights.len() - 1;
        for (i, w) in self.weights.iter().enumerate() {
            if u < *w {
                random = i;
                break;
            }
            u -= w;
        }
        if !self.unequal {
            return random;
        }
        let n: usize = self.placed.iter().sum();
        let mut best: Option<(usize, f64)> = None;
        for (k, w) in self.weights.iter().enumerate() {
            if *w <= 0.0 || self.stalls[k] >= STALL {
                continue;
            }
            let lag = w / self.sum * (n + 1) as f64 - self.placed[k] as f64;
            if best.map_or(true, |(_, b)| lag > b + 1e-12) {
                best = Some((k, lag));
            }
        }
        match best {
            Some((k, _)) => k,
            None => {
                // Every kind is resting: start again.
                self.stalls.iter_mut().for_each(|s| *s = 0);
                random
            }
        }
    }

    pub fn placed(&mut self, k: usize) {
        self.placed[k] += 1;
        for (j, s) in self.stalls.iter_mut().enumerate() {
            *s = if j == k { 0 } else { s.saturating_sub(STALL / 4) };
        }
    }

    pub fn turned_down(&mut self, k: usize) {
        self.stalls[k] += 1;
    }
}
