//! Stage 4e (slice 61): the breast above `bust = 0.5`, as an analytic surface draped on the
//! flat-chested torso.
//!
//! The chest wall is the same body built with `bust = 0`, read as a radius field `r(phi, y)`
//! about a vertical axis well behind the body. The breast is everything inside the cage's
//! second edge loop round the nipple cluster: each vertex there carries a parameter
//! `(rho, theta)` spread from the cage by the Catmull-Clark rules, and sits on a family of cubic
//! meridians running from the apex (the nipple, dropped and tilted with size) to the loop. The
//! loop is the line where the breast meets the torso. Under a heavy breast it slides down the
//! wall, and the torso skin below it is compressed along the wall to make room, so the fold is a
//! mesh edge loop at every level of detail and nothing hides behind the breast.
//!
//! The profile is a full breast's: an upper pole that leaves the chest gently and runs straight
//! to slightly convex down to the nipple, a round lower pole back and up into the fold, on a
//! base from the sternum's edge to the front of the armpit. It stands along its own axis
//! (forward, a little outward), so from the front it keeps within the chest's outline.

use std::collections::HashMap;
use std::f64::consts::PI;

use crate::math::Vec3;
use crate::person_rules::{BustShape, LeverValues, RegionDial};

const BACK: f64 = 0.16;
const RHO0: f64 = 0.12;
const RHO1: f64 = 0.55;
const CLUSTER: [[usize; 6]; 2] = [[15, 16, 17, 18, 19, 20], [816, 817, 818, 819, 820, 821]];
const NIP: [(usize, usize); 2] = [(17, 19), (818, 820)];
const SGN: [f64; 2] = [1.0, -1.0];

// Size knots at bust = 0.5, 1, 2, 3 (metres on the 1.63 m default woman, shares or degrees).
const K_P: [f64; 4] = [0.014, 0.075, 0.105, 0.128]; // projection above the wall
const K_BOTTOM: [f64; 4] = [0.30, 0.50, 0.76, 1.00]; // lowest point, share of nipple-to-waist
const K_NIP_UP: [f64; 4] = [0.030, 0.056, 0.080, 0.098]; // apex above the lowest point
const K_UN: [f64; 4] = [0.000, 0.000, 0.000, 0.000]; // apex shift outward
const K_TILT: [f64; 4] = [0.0, 3.0, 9.0, 11.0]; // the nipple points down
const K_YAW: [f64; 4] = [8.0, 6.0, 6.0, 6.0]; // and outward
const K_S_IN: [f64; 4] = [1.00, 1.20, 1.30, 1.34]; // the loop grows to the midline,
const K_S_OUT: [f64; 4] = [1.00, 1.08, 1.22, 1.30]; // outward below the armpit,
const K_S_UP: [f64; 4] = [1.00, 1.25, 1.30, 1.30]; // and up the chest (a large breast's root is no higher than a medium one's)
const K_TH_DN: [f64; 4] = [95.0, 102.0, 116.0, 124.0]; // the arc from the apex round to the loop turns this far: down,
const K_TH_OUT: [f64; 4] = [80.0, 92.0, 98.0, 100.0]; // outward,
const K_TH_IN: [f64; 4] = [80.0, 82.0, 88.0, 90.0]; // and to the midline
const K_TIN: [f64; 4] = [1.0, 0.5, 0.3, 0.2]; // share of the inner side that leaves along the wall
const K_SQ_IN: [f64; 4] = [2.0, 2.4, 3.2, 3.6]; // squareness of the base's upper inner corner (2 = round),
const K_SQ_OUT: [f64; 4] = [2.0, 2.1, 2.4, 2.6]; // and of the upper outer one, towards the armpit
const SQ_IN_SPREAD: f64 = 0.4; // share of the inner corner's squaring that spreads to the midline
const K_BROAD: [f64; 4] = [0.0, 0.5, 0.9, 1.0]; // how far the upper pole is a broad ramp and not a tent
const BROAD_IN: [f64; 2] = [0.030, 0.8]; // its inner side comes down to the chest over this width (per unit of stature), this round (0.5 a quarter circle, 1 soft)
const BROAD_OUT: [f64; 2] = [0.035, 0.8]; // its outer side, wider and softer
const BROAD_FWD: f64 = 0.35; // it stands this share of the chest's own forward lean (sternum side against nipple) further forward
const BROAD_FADE: f64 = 0.35; // it takes over from the nipple's level up, within this share of the upper pole's height

const K_AXIS: [f64; 4] = [3.0, 3.0, 5.0, 6.0]; // the breast's axis: degrees outward of straight ahead
const IN_UP: f64 = 0.8; // share of the midline growth the upper inner loop takes
const A_UP: f64 = 0.36; // the turn into the nipple from above, share of the run along the wall,
const A_LAT: f64 = 0.60; // and from the sides
const C_UP: f64 = 0.34; // length of the take-off from the chest, share of the chord
const F_UP: f64 = 0.75; // the take-off leans to the nipple by this share of the chord's lean,
const F_LAT: f64 = 0.60; // and this much to the sides
const UP0: f64 = 0.0; // the upper slope's own shape comes in above the nipple line,
const UP1: f64 = 0.90; // over this range (sines of the direction); below it the flanks are arcs
const UPFALL: f64 = 0.45; // the flanks' arcs meet the chest this much shallower towards the top
const HANG0: f64 = 0.60;
const HANG1: f64 = 1.10;
const LO0: f64 = 0.50;
const LO1: f64 = 1.00;
const BOX: f64 = 3.0;
const GAP: f64 = 0.007; // half the least width of the cleavage
const GAP_SOFT: f64 = 0.006;
const C_LO: f64 = 0.5;
const REF_LO: f64 = 0.30; // inside this share of the way to the loop the body is upright
const REF_UP: f64 = 0.75; // above the nipple the wall takes over by this share
const REF_MIN: f64 = 0.25;
const SOFT_TILT: f64 = 0.05; // a soft breast points down this much more,
const FIRM_TILT: f64 = 0.45; // a firm one this much less
const SOFT_DROP: f64 = 0.34; // softness 1 lowers the lowest point by this share of its drop,
const FIRM_LIFT: f64 = 0.32; // firmness 1 lifts it by this share,
const FIRM_UP: f64 = 0.30; // carries the take-off higher
const FIRM_ARC: f64 = 0.08; // and tucks less under
const STOP: f64 = 0.185;
const TOP: f64 = 0.165;
const LAT: f64 = 0.125;

// Stage 4f: what the shape dials do at their ends (dial 0 or 1; 0.5 changes nothing).
const D_PROJ: f64 = 0.36; // projection: the height over the wall grows by e^this,
const D_BASE: f64 = 0.15; // and the base narrows by e^this
const D_F_UP_LOW: f64 = 0.25; // (and this much less at the dial's low end)
const D_CONE: [f64; 2] = [0.8, 0.5]; // share of the upper slope running straight from the nipple: upper fullness 0, projection 1
const D_KAP_PROJ: f64 = 0.3; // a far-projecting breast's arcs are this much straighter
const D_F_UP: f64 = 0.55; // upper fullness: the take-off leans this much more to the nipple,
const D_A_UP: f64 = 0.45; // the turn into the nipple is this much rounder,
const D_UPFALL: f64 = 0.50; // the flanks keep this much more of their arc towards the top,
const D_S_UP: f64 = 0.10; // and the base reaches this much further up the chest
const D_NIP_UP: f64 = 0.40; // lower fullness: this much more below the nipple,
const D_TH_DN: f64 = 6.0; // tucked this many degrees further under,
const D_KAP_LO: f64 = 0.25; // on a rounder arc
const D_HEIGHT: f64 = 0.022; // height: metres up the chest
const D_SPACING: f64 = 0.014; // spacing: metres along the chest, each side
const D_AXIS: [f64; 2] = [4.0, 10.0]; // outward: degrees the axis turns in at 0, out at 1,
const D_YAW: [f64; 2] = [6.0, 24.0]; // and the nipple with it
const D_UN: f64 = 0.006; // and metres the apex moves outward
const D_LOW_TILT: f64 = 3.0; // a low-set breast points this many degrees further down
const EDGE: f64 = 0.006; // a reshaped base keeps this far from the chart's limits
// Stage 4f, third round.
const FADE_TOP: f64 = 0.045; // the breast takes up its slope over this run at the top (per unit of stature),
const FADE_OUT: f64 = 0.040; // and at the outer side above the nipple's level,
const FADE_RUN: [f64; 2] = [0.30, 0.33]; // never over more than this share of the way to the nipple: from the top, from the side
const FADE_LVL: [f64; 2] = [0.0, 0.35]; // the outer side fades from this share of the upper pole's height above the nipple, fully this much higher
const FADE_IN: f64 = 0.030; // above the cleavage the inner side fades too, over this run,
const FADE_IN_LVL: [f64; 2] = [0.40, 0.35]; // from this share of the upper pole's height, fully this much higher
const K_TH_LOW: [f64; 4] = [0.0, 0.0, 15.0, 28.0]; // degrees the outer side hangs further over its base below the nipple's level,
const TH_LOW_ST: f64 = 0.4; // in full from this far below it (sine of the direction)
const K_SPREAD: [f64; 4] = [0.0, 0.3, 0.8, 1.0]; // how far softness and firmness show from the front, by size
const SOFT_YAW: f64 = 18.0; // a soft breast's nipple points this many degrees further outward,
const SOFT_AXIS: f64 = 11.0; // its body leans this many degrees outward,
const SOFT_DOWN: f64 = 4.0; // it points this many degrees further down,
const SOFT_TH_OUT: f64 = 12.0; // its outer side hangs this many degrees further over its base,
const SOFT_TH_LOW: f64 = 20.0; // and this many more below the nipple's level,
const SOFT_S_OUT: f64 = 0.9; // and its base spreads this much more outward
const FIRM_YAW: f64 = 8.0; // a firm one's nipple turns this many degrees to the front,
const FIRM_AXIS: f64 = 5.0; // its body too,
const FIRM_TH_OUT: f64 = 10.0; // its outer side stands this many degrees more upright,
const FIRM_TH_LOW: f64 = 0.8; // and loses this share of its overhang below the nipple's level

#[inline]
fn smoothstep(t: f64) -> f64 {
    let c = t.clamp(0.0, 1.0);
    c * c * (3.0 - 2.0 * c)
}

/// Piecewise-linear through the knots at bust 0.5, 1, 2, 3, continued with the last slope.
fn knots(bust: f64, ys: &[f64; 4]) -> f64 {
    const XS: [f64; 4] = [0.5, 1.0, 2.0, 3.0];
    if bust <= XS[0] {
        return ys[0];
    }
    for i in 0..3 {
        if bust <= XS[i + 1] {
            let t = (bust - XS[i]) / (XS[i + 1] - XS[i]);
            return ys[i] + (ys[i + 1] - ys[i]) * t;
        }
    }
    ys[3] + (ys[3] - ys[2]) * (bust - XS[3])
}

/// The chest's polar frame: a vertical axis following the pelvis-to-neck line, set well behind
/// the body so that the radial direction at the nipple is close to the wall's own normal.
#[derive(Debug, Clone, Copy)]
pub struct Frame {
    pub pel: Vec3,
    pub neck: Vec3,
    pub k: f64,
}

impl Frame {
    fn axis_z(&self, y: f64) -> f64 {
        let span = (self.neck.y - self.pel.y).max(1e-6);
        let fy = ((y - self.pel.y) / span).clamp(0.0, 1.0);
        self.pel.z + (self.neck.z - self.pel.z) * fy - BACK * self.k
    }

    fn polar(&self, p: Vec3) -> (f64, f64) {
        let dz = p.z - self.axis_z(p.y);
        (p.x.atan2(dz), p.x.hypot(dz))
    }

    fn from_polar(&self, phi: f64, y: f64, r: f64) -> Vec3 {
        Vec3::new(r * phi.sin(), y, self.axis_z(y) + r * phi.cos())
    }

    fn front_half(&self, p: Vec3) -> bool {
        p.z > self.axis_z(p.y) + (BACK - 0.02) * self.k
    }
}

const F_P0: f64 = -1.5;
const F_CPHI: f64 = 0.02;
const F_NPHI: usize = 151;
const F_CY: f64 = 0.004;

/// Smooth radius field `r(phi, y)` of the flat-chested torso's front and sides.
pub struct WallField {
    z: Vec<f64>,
    ny: usize,
    y0: f64,
}

impl WallField {
    /// Rasterise the wall's own faces (those in `face_ids`, front half only), fill what they
    /// leave open along each row, and blur lightly.
    pub fn build(pts: &[Vec3], faces: &[Vec<usize>], face_ids: &[u32], frame: &Frame) -> Self {
        let y0 = frame.pel.y - 0.10 * frame.k;
        let y1 = frame.neck.y + 0.02 * frame.k;
        let ny = (((y1 - y0) / F_CY).ceil() as usize + 1).max(8);
        let mut z = vec![f64::NAN; ny * F_NPHI];
        let mut put = |a: (f64, f64, f64), b: (f64, f64, f64), c: (f64, f64, f64)| {
            let det = (b.0 - a.0) * (c.1 - a.1) - (c.0 - a.0) * (b.1 - a.1);
            if det.abs() < 1e-12 {
                return;
            }
            let x_lo = a.0.min(b.0).min(c.0).ceil().max(0.0) as usize;
            let x_hi = a.0.max(b.0).max(c.0).floor().min((F_NPHI - 1) as f64);
            let y_lo = a.1.min(b.1).min(c.1).ceil().max(0.0) as usize;
            let y_hi = a.1.max(b.1).max(c.1).floor().min((ny - 1) as f64);
            if x_hi < 0.0 || y_hi < 0.0 {
                return;
            }
            for iy in y_lo..=(y_hi as usize) {
                for ix in x_lo..=(x_hi as usize) {
                    let (px, py) = (ix as f64, iy as f64);
                    let w1 = ((px - a.0) * (c.1 - a.1) - (c.0 - a.0) * (py - a.1)) / det;
                    let w2 = ((b.0 - a.0) * (py - a.1) - (px - a.0) * (b.1 - a.1)) / det;
                    let w0 = 1.0 - w1 - w2;
                    if w0 < -1e-9 || w1 < -1e-9 || w2 < -1e-9 {
                        continue;
                    }
                    let v = w0 * a.2 + w1 * b.2 + w2 * c.2;
                    let cell = &mut z[iy * F_NPHI + ix];
                    if cell.is_nan() || v > *cell {
                        *cell = v;
                    }
                }
            }
        };
        for &fi in face_ids {
            let f = &faces[fi as usize];
            if f.len() < 3 || f.len() > 4 {
                continue;
            }
            let mut g = [(0.0, 0.0, 0.0); 4];
            let mut ok = true;
            for (j, &v) in f.iter().enumerate() {
                let p = pts[v];
                if !frame.front_half(p) || p.y < y0 - 0.01 || p.y > y1 + 0.01 {
                    ok = false;
                    break;
                }
                let (phi, r) = frame.polar(p);
                g[j] = ((phi - F_P0) / F_CPHI, (p.y - y0) / F_CY, r);
            }
            if !ok {
                continue;
            }
            put(g[0], g[1], g[2]);
            if f.len() == 4 {
                put(g[0], g[2], g[3]);
            }
        }
        // Fill each row: straight across holes, the last known radius beyond the ends.
        let mut row_ok = vec![false; ny];
        for iy in 0..ny {
            let row = &mut z[iy * F_NPHI..(iy + 1) * F_NPHI];
            let first = row.iter().position(|v| !v.is_nan());
            let Some(first) = first else { continue };
            let last = row.iter().rposition(|v| !v.is_nan()).unwrap_or(first);
            row_ok[iy] = true;
            let (vf, vl) = (row[first], row[last]);
            for v in row[..first].iter_mut() {
                *v = vf;
            }
            for v in row[last + 1..].iter_mut() {
                *v = vl;
            }
            let mut ix = first;
            while ix < last {
                if row[ix + 1].is_nan() {
                    let mut j = ix + 1;
                    while row[j].is_nan() {
                        j += 1;
                    }
                    let (va, vb) = (row[ix], row[j]);
                    for q in ix + 1..j {
                        let t = (q - ix) as f64 / (j - ix) as f64;
                        row[q] = va + (vb - va) * t;
                    }
                    ix = j;
                } else {
                    ix += 1;
                }
            }
        }
        if let Some(first_ok) = row_ok.iter().position(|&b| b) {
            let mut last_good = first_ok;
            for iy in 0..ny {
                if row_ok[iy] {
                    last_good = iy;
                } else {
                    let src = if iy < first_ok { first_ok } else { last_good };
                    for ix in 0..F_NPHI {
                        z[iy * F_NPHI + ix] = z[src * F_NPHI + ix];
                    }
                }
            }
        } else {
            for v in z.iter_mut() {
                *v = 0.2 * frame.k;
            }
        }
        // Separable blur: sigma 2.0 rows (8 mm), 1.2 columns.
        let kernel = |sigma: f64| -> Vec<f64> {
            let r = (3.0 * sigma).ceil() as i64;
            let mut kv: Vec<f64> = (-r..=r).map(|i| (-(i * i) as f64 / (2.0 * sigma * sigma)).exp()).collect();
            let s: f64 = kv.iter().sum();
            for v in kv.iter_mut() {
                *v /= s;
            }
            kv
        };
        let kx = kernel(1.2);
        let ky = kernel(2.0);
        let mut tmp = vec![0.0; z.len()];
        let rx = (kx.len() / 2) as i64;
        for iy in 0..ny {
            for ix in 0..F_NPHI {
                let mut s = 0.0;
                for (j, w) in kx.iter().enumerate() {
                    let q = (ix as i64 + j as i64 - rx).clamp(0, F_NPHI as i64 - 1) as usize;
                    s += w * z[iy * F_NPHI + q];
                }
                tmp[iy * F_NPHI + ix] = s;
            }
        }
        let ry = (ky.len() / 2) as i64;
        for iy in 0..ny {
            for ix in 0..F_NPHI {
                let mut s = 0.0;
                for (j, w) in ky.iter().enumerate() {
                    let q = (iy as i64 + j as i64 - ry).clamp(0, ny as i64 - 1) as usize;
                    s += w * tmp[q * F_NPHI + ix];
                }
                z[iy * F_NPHI + ix] = s;
            }
        }
        Self { z, ny, y0 }
    }

    fn at(&self, phi: f64, y: f64) -> f64 {
        let fx = ((phi - F_P0) / F_CPHI).clamp(0.0, F_NPHI as f64 - 1.001);
        let fy = ((y - self.y0) / F_CY).clamp(0.0, self.ny as f64 - 1.001);
        let (ix, iy) = (fx as usize, fy as usize);
        let (tx, ty) = (fx - ix as f64, fy - iy as f64);
        let g = |x: usize, yy: usize| self.z[yy * F_NPHI + x];
        g(ix, iy) * (1.0 - tx) * (1.0 - ty)
            + g(ix + 1, iy) * tx * (1.0 - ty)
            + g(ix, iy + 1) * (1.0 - tx) * ty
            + g(ix + 1, iy + 1) * tx * ty
    }
}

struct InVert {
    idx: u32,
    rho: f64,
    th: f64,
    a: f64,
    b: f64,
    m: f64,
}

struct ZoneVert {
    idx: u32,
    a: f64,
    b: f64,
    cth: f64,
    w: f64,
    m: f64,
}

struct LoopVert {
    th: f64,
    cth: f64,
    a: f64,
    b: f64,
}

struct CanonSide {
    inside: Vec<InVert>,
    zone: Vec<ZoneVert>,
    /// The loop, sorted by its parameter angle.
    lp: Vec<LoopVert>,
    /// Indices into `lp`, sorted by chart angle.
    by_cth: Vec<usize>,
    u_mid: f64,
}

/// What the default woman's flat chest fixes once per topology and level of detail: the
/// parameters of the vertices inside each loop, the loops, the skin that may slide round them,
/// and which faces make the wall.
pub struct BustCanon {
    sides: [CanonSide; 2],
    stature: f64,
    pub field_faces: Vec<u32>,
    waist_pts: Vec<u32>,
    /// Cage points strictly inside the loops (nipple cluster and first ring), both sides.
    pub inner_cage: Vec<usize>,
}

pub struct LevelEdges<'a> {
    pub nv_in: usize,
    pub edges: &'a [(usize, usize)],
}

fn face_rings(faces: &[Vec<usize>], seed: &[usize], n: usize, n_pts: usize) -> Vec<Vec<usize>> {
    let mut ring = vec![usize::MAX; n_pts];
    for &v in seed {
        ring[v] = 0;
    }
    let mut out = Vec::with_capacity(n);
    for kk in 1..=n {
        let mut new: Vec<usize> = Vec::new();
        for f in faces {
            if f.iter().any(|&v| ring[v] < kk) {
                for &v in f {
                    if ring[v] == usize::MAX && !new.contains(&v) {
                        new.push(v);
                    }
                }
            }
        }
        for &v in &new {
            ring[v] = kk;
        }
        new.sort_unstable();
        out.push(new);
    }
    out
}

/// Periodic linear interpolation over rows sorted by angle.
fn periodic<const N: usize>(rows: &[(f64, [f64; N])], th: f64) -> [f64; N] {
    let n = rows.len();
    let mut hi = rows.partition_point(|r| r.0 < th);
    let (lo_row, hi_row, t);
    if hi == 0 || hi == n {
        let a = rows[n - 1];
        let b = rows[0];
        let span = b.0 + 2.0 * PI - a.0;
        let d = if hi == 0 { th + 2.0 * PI - a.0 } else { th - a.0 };
        lo_row = a;
        hi_row = b;
        t = if span > 1e-12 { d / span } else { 0.0 };
        hi = 0;
    } else {
        lo_row = rows[hi - 1];
        hi_row = rows[hi];
        let span = hi_row.0 - lo_row.0;
        t = if span > 1e-12 { (th - lo_row.0) / span } else { 0.0 };
    }
    let _ = hi;
    let mut out = [0.0; N];
    for i in 0..N {
        out[i] = lo_row.1[i] + (hi_row.1[i] - lo_row.1[i]) * t;
    }
    out
}

/// Build the canonical data from the default woman's flat-chested cage (`wall_cage`, with its
/// pelvis and neck joints). `torso_cage` marks the cage points of the torso region; `subdiv`
/// takes cage points to this level of detail; `steps` lists each level's edges in the order the
/// subdivision numbers their new points.
pub fn build_canon(
    cage_faces: &[Vec<usize>],
    torso_cage: &[bool],
    steps: &[LevelEdges],
    final_faces: &[Vec<usize>],
    subdiv: &dyn Fn(&[Vec3]) -> Vec<Vec3>,
    wall_cage: &[Vec3],
    pel: Vec3,
    neck: Vec3,
) -> BustCanon {
    let n_cage = wall_cage.len();
    let frame = Frame { pel, neck, k: 1.0 };
    let wall = subdiv(wall_cage);
    let nv = wall.len();
    let (mut lo_y, mut hi_y) = (f64::INFINITY, f64::NEG_INFINITY);
    for p in &wall {
        lo_y = lo_y.min(p.y);
        hi_y = hi_y.max(p.y);
    }
    let stature = (hi_y - lo_y).max(0.5);

    // The trunk's skin: the torso region and the chest-side points the cage files under the arm.
    let mut mask_cage: Vec<Vec3> = (0..n_cage)
        .map(|i| Vec3::new(if torso_cage.get(i).copied().unwrap_or(false) { 1.0 } else { 0.0 }, 0.0, 0.0))
        .collect();
    let mut rings_all: Vec<Vec<Vec<usize>>> = Vec::with_capacity(2);
    for s in 0..2 {
        let rings = face_rings(cage_faces, &CLUSTER[s], 4, n_cage);
        for ring in &rings {
            for &v in ring {
                mask_cage[v].x = 1.0;
            }
        }
        for &v in &CLUSTER[s] {
            mask_cage[v].x = 1.0;
        }
        rings_all.push(rings);
    }
    let mask: Vec<f64> = subdiv(&mask_cage).iter().map(|p| p.x).collect();

    // Vertex neighbours at this level, for the flood fill.
    let mut nbr: Vec<Vec<u32>> = vec![Vec::new(); nv];
    for f in final_faces {
        let m = f.len();
        for j in 0..m {
            let (u, v) = (f[j], f[(j + 1) % m]);
            nbr[u].push(v as u32);
            nbr[v].push(u as u32);
        }
    }

    let mut inner_cage: Vec<usize> = Vec::new();
    let mut sides: Vec<CanonSide> = Vec::with_capacity(2);
    for s in 0..2 {
        let sgn = SGN[s];
        let cl = &CLUSTER[s];
        let r1 = &rings_all[s][0];
        let r2 = &rings_all[s][1];
        inner_cage.extend_from_slice(cl);
        inner_cage.extend_from_slice(r1);
        let chart = |pts: &[Vec3], o: Vec3| -> Vec<(f64, f64)> {
            let (o_phi, o_r) = frame.polar(o);
            pts.iter()
                .map(|&p| {
                    let (phi, _) = frame.polar(p);
                    ((phi - o_phi) * sgn * o_r, p.y - o.y)
                })
                .collect()
        };
        let o_c = wall_cage[NIP[s].0].add(wall_cage[NIP[s].1]).scale(0.5);
        let ab_c = chart(wall_cage, o_c);
        let ang = |v: usize| ab_c[v].1.atan2(ab_c[v].0);
        let rad = |v: usize| ab_c[v].0.hypot(ab_c[v].1);
        let mut b_rows: Vec<(f64, [f64; 1])> = r2.iter().map(|&v| (ang(v), [rad(v)])).collect();
        b_rows.sort_by(|x, y| x.0.total_cmp(&y.0));

        let mut p_cage = vec![Vec3::ZERO; n_cage];
        for v in 0..n_cage {
            let near = frame.front_half(wall_cage[v]) && ab_c[v].0.abs() < 0.25 && ab_c[v].1.abs() < 0.30;
            let a = ang(v);
            let rho = if near { (rad(v) / periodic(&b_rows, a)[0]).max(1.02) } else { 3.0 };
            p_cage[v] = Vec3::new(rho * a.cos(), rho * a.sin(), 0.0);
        }
        for &v in r2 {
            p_cage[v] = Vec3::new(ang(v).cos(), ang(v).sin(), 0.0);
        }
        for &v in r1 {
            p_cage[v] = Vec3::new(RHO1 * ang(v).cos(), RHO1 * ang(v).sin(), 0.0);
        }
        for &v in cl {
            // Each cluster point takes the direction of the ring-1 point it shares most faces with.
            let mut best = (0usize, r1[0]);
            for &u in r1 {
                let cnt = cage_faces.iter().filter(|f| f.contains(&v) && f.contains(&u)).count();
                if cnt > best.0 {
                    best = (cnt, u);
                }
            }
            let a = ang(best.1);
            p_cage[v] = Vec3::new(RHO0 * a.cos(), RHO0 * a.sin(), 0.0);
        }

        // Follow the loop through the levels: its points stay, each of its edges gains one.
        let mut loop_pts: Vec<usize> = r2.clone();
        let mut ledges: Vec<(usize, usize)> = Vec::new();
        for f in cage_faces {
            let m = f.len();
            for j in 0..m {
                let (u, v) = (f[j], f[(j + 1) % m]);
                if r2.contains(&u) && r2.contains(&v) {
                    let e = (u.min(v), u.max(v));
                    if !ledges.contains(&e) {
                        ledges.push(e);
                    }
                }
            }
        }
        for st in steps {
            let ids: HashMap<(usize, usize), usize> = st.edges.iter().enumerate().map(|(i, &e)| (e, i)).collect();
            let mut next = Vec::with_capacity(ledges.len() * 2);
            for &(u, v) in &ledges {
                if let Some(&eid) = ids.get(&(u, v)) {
                    let e = st.nv_in + eid;
                    loop_pts.push(e);
                    next.push((u.min(e), u.max(e)));
                    next.push((v.min(e), v.max(e)));
                }
            }
            ledges = next;
        }
        let p_s = subdiv(&p_cage);
        let o_s = wall[NIP[s].0].add(wall[NIP[s].1]).scale(0.5);
        let ab = chart(&wall, o_s);
        let (o_phi, o_r) = frame.polar(o_s);

        let mut is_loop = vec![false; nv];
        for &v in &loop_pts {
            is_loop[v] = true;
        }
        let th_of = |v: usize| p_s[v].y.atan2(p_s[v].x);
        let mut bp_rows: Vec<(f64, [f64; 1])> = loop_pts.iter().map(|&v| (th_of(v), [p_s[v].x.hypot(p_s[v].y)])).collect();
        bp_rows.sort_by(|x, y| x.0.total_cmp(&y.0));

        // Inside: reached from the cluster without crossing the loop.
        let mut inside = is_loop.clone();
        let mut stack: Vec<usize> = cl.to_vec();
        for &v in cl {
            inside[v] = true;
        }
        while let Some(v) = stack.pop() {
            for &u in &nbr[v] {
                let u = u as usize;
                if !inside[u] {
                    inside[u] = true;
                    stack.push(u);
                }
            }
        }
        let mut in_v: Vec<InVert> = Vec::new();
        let mut zone: Vec<ZoneVert> = Vec::new();
        let u_mid = o_phi * sgn * o_r;
        for v in 0..nv {
            let m = smoothstep(mask[v]);
            if inside[v] {
                let th = th_of(v);
                let rho = if is_loop[v] {
                    1.0
                } else {
                    (p_s[v].x.hypot(p_s[v].y) / periodic(&bp_rows, th)[0].max(1e-9)).min(1.0)
                };
                in_v.push(InVert { idx: v as u32, rho, th, a: ab[v].0, b: ab[v].1, m });
            } else if mask[v] > 1e-3
                && frame.front_half(wall[v])
                && wall[v].x * sgn > -1e-6
                && ab[v].1 > -0.33
                && ab[v].1 < TOP
                && ab[v].0 < LAT
                && ab[v].0 > -u_mid - 0.02
            {
                let w = if wall[v].x.abs() < 1e-6 { 0.5 } else { 1.0 };
                zone.push(ZoneVert { idx: v as u32, a: ab[v].0, b: ab[v].1, cth: ab[v].1.atan2(ab[v].0), w, m });
            }
        }
        let mut lp: Vec<LoopVert> = loop_pts
            .iter()
            .map(|&v| LoopVert { th: th_of(v), cth: ab[v].1.atan2(ab[v].0), a: ab[v].0, b: ab[v].1 })
            .collect();
        lp.sort_by(|x, y| x.th.total_cmp(&y.th));
        let mut by_cth: Vec<usize> = (0..lp.len()).collect();
        by_cth.sort_by(|&x, &y| lp[x].cth.total_cmp(&lp[y].cth));
        sides.push(CanonSide { inside: in_v, zone, lp, by_cth, u_mid });
    }

    let mut field_faces = Vec::new();
    for (fi, f) in final_faces.iter().enumerate() {
        if f.iter().all(|&v| mask[v] > 0.5) {
            field_faces.push(fi as u32);
        }
    }
    let waist_pts: Vec<u32> = (0..nv)
        .filter(|&v| mask[v] > 0.5 && wall[v].y > pel.y - 0.02 && wall[v].y < neck.y)
        .map(|v| v as u32)
        .collect();
    let right = sides.pop().expect("two sides");
    let left = sides.pop().expect("two sides");
    inner_cage.sort_unstable();
    BustCanon { sides: [left, right], stature, field_faces, waist_pts, inner_cage }
}

impl BustCanon {
    pub fn stature(&self) -> f64 {
        self.stature
    }

    /// The surface points inside one side's loop (0 the asset's left), each with how far from
    /// the apex it lies: 0 at the apex, 1 on the loop.
    pub fn inside(&self, side: usize) -> impl Iterator<Item = (usize, f64)> + '_ {
        self.sides[side].inside.iter().map(|iv| (iv.idx as usize, iv.rho))
    }

    /// Where one breast stands on the surface `sv`: the middle of its base and its apex.
    pub fn sway_axis(&self, side: usize, sv: &[Vec3]) -> Option<(Vec3, Vec3)> {
        let (mut lo, mut hi) = (f64::INFINITY, 0.0_f64);
        for (i, rho) in self.inside(side) {
            if i < sv.len() {
                lo = lo.min(rho);
                hi = hi.max(rho);
            }
        }
        if !(hi > lo) {
            return None;
        }
        let (mut base, mut nb, mut tip, mut nt) = (Vec3::ZERO, 0.0, Vec3::ZERO, 0.0);
        for (i, rho) in self.inside(side) {
            if i >= sv.len() {
                continue;
            }
            if rho >= hi - 0.15 {
                base = base.add(sv[i]);
                nb += 1.0;
            }
            if rho <= lo + 0.08 {
                tip = tip.add(sv[i]);
                nt += 1.0;
            }
        }
        (nb > 0.0 && nt > 0.0).then(|| (base.scale(1.0 / nb), tip.scale(1.0 / nt)))
    }
}

/// What a body asks of the drape.
#[derive(Debug, Clone, Copy)]
pub struct BustSpec {
    /// Size on the dial's scale: 0.5 is where the drape starts, 1 large, 3 to the waistline.
    pub bust: f64,
    pub firmness: f64,
    pub age: f64,
    pub ramp: f64,
    /// `regions["breast_l"]`, `regions["breast_r"]`.
    pub dials: [Option<RegionDial>; 2],
    /// The shape dials, left and right.
    pub shape: [BustShape; 2],
}

impl BustSpec {
    /// `None` when the body has no drape: men, the reference parity path, and women at or
    /// below `bust = 0.5` unless heavy.
    pub fn for_levers(female: bool, auto_age: bool, lv: &LeverValues) -> Option<Self> {
        if !female || !auto_age {
            return None;
        }
        let bust = lv.bust;
        let present = smoothstep(bust / 0.45);
        let u_bust = (bust - 0.5).max(0.0);
        let u_heavy = ((lv.weight - 0.60) / 0.90).clamp(0.0, 1.0) * 0.42 * present;
        let u = if u_bust > 0.0 && u_heavy > 0.0 { u_bust + 0.45 * u_heavy } else { u_bust.max(u_heavy) };
        if u <= 1e-5 {
            return None;
        }
        Some(Self {
            bust: 0.5 + u,
            firmness: lv.firmness.clamp(0.0, 1.3),
            age: lv.age,
            ramp: smoothstep(u / 0.25),
            dials: [None, None],
            shape: lv.bust_shape,
        })
    }
}

struct Shape {
    p: f64,
    bottom: f64,
    nip_up: f64,
    un: f64,
    tilt: f64,
    yaw: f64,
    s_in: f64,
    s_out: f64,
    s_up: f64,
    soft: f64,
    th_dn: f64,
    th_out: f64,
    th_in: f64,
    tin: f64,
    sq_in: f64,
    sq_out: f64,
    // Stage 4f, from the shape dials (the values after the comments are the default shape's).
    /// Any dial off its default: the base is then kept inside the chart's limits.
    shaped: bool,
    axis: f64,     // the breast's axis, radians outward of straight ahead
    base: f64,     // 1: the base's size about its centre
    shift: [f64; 2], // 0, 0: the whole breast moved along the wall (outward, up), per unit of stature
    lower: f64,    // 0: what a fuller lower half adds below the nipple, per unit of stature
    f_up: f64,     // F_UP
    a_up: f64,     // A_UP
    upfall: f64,   // UPFALL
    kap_lo: f64,   // 1: roundness of the lower arcs
    kap_all: f64,  // 1: roundness of every arc (a far-projecting breast has straighter sides)
    cone: f64,     // 0: share of the upper slope that runs straight from the nipple
    broad: f64,    // K_BROAD
    down: f64,     // 0: degrees a soft breast points further down
    th_low: f64,   // radians the outer side hangs further over its base below the nipple's level
}


impl Shape {
    fn new(spec: &BustSpec, side: usize) -> Self {
        let sh = spec.shape[side];
        let t = |v: f64| (2.0 * (v - 0.5)).clamp(-1.4, 1.4);
        let (tp, tu, tl, th, ts, to) = (t(sh.projection), t(sh.upper), t(sh.lower), t(sh.height), t(sh.spacing), t(sh.outward));
        // The mismatched side is this much of the pair's size.
        let b = if sh.size == 1.0 { spec.bust } else { (spec.bust * sh.size).max(0.5) };
        let age_sag = smoothstep((spec.age - 26.0) / 48.0);
        let soft = ((0.5 - spec.firmness) * 2.0 + 0.9 * age_sag).max(-1.3);
        let out = |d: &[f64; 2]| if to >= 0.0 { d[1] * to } else { d[0] * to };
        let nip_up = knots(b, &K_NIP_UP);
        let present = smoothstep((b - 0.5) / 0.5);
        // Softness and firmness seen from the front: a soft breast spreads, leans and points
        // outward and down; a firm one stands upright and points forward.
        let spread = knots(b, &K_SPREAD);
        let (sag, firm) = (soft.clamp(0.0, 1.3) * spread, (-soft).clamp(0.0, 1.0) * spread);
        Self {
            p: knots(b, &K_P) * (D_PROJ * tp).exp(),
            bottom: knots(b, &K_BOTTOM),
            nip_up: nip_up * (1.0 + D_NIP_UP * tl),
            un: knots(b, &K_UN) + D_UN * to * present,
            tilt: (knots(b, &K_TILT) - D_LOW_TILT * th * present).max(0.0),
            yaw: knots(b, &K_YAW) + out(&D_YAW) + sh.turn_deg + SOFT_YAW * sag - FIRM_YAW * firm,
            s_in: knots(b, &K_S_IN),
            s_out: 1.0 + (knots(b, &K_S_OUT) - 1.0) * (1.0 + SOFT_S_OUT * sag),
            s_up: if tu == 0.0 { knots(b, &K_S_UP) } else { 1.0 + (knots(b, &K_S_UP) - 1.0) * (1.0 + D_S_UP * tu) },
            soft,
            th_dn: (knots(b, &K_TH_DN) + D_TH_DN * tl).to_radians(),
            th_out: (knots(b, &K_TH_OUT) + SOFT_TH_OUT * sag - FIRM_TH_OUT * firm).to_radians(),
            th_in: knots(b, &K_TH_IN).to_radians(),
            tin: knots(b, &K_TIN).clamp(0.0, 1.0),
            sq_in: knots(b, &K_SQ_IN).max(2.0),
            sq_out: knots(b, &K_SQ_OUT).max(2.0),
            shaped: !sh.is_default(),
            axis: (knots(b, &K_AXIS) + out(&D_AXIS) + 0.6 * sh.turn_deg + SOFT_AXIS * sag - FIRM_AXIS * firm).to_radians(),
            down: SOFT_DOWN * sag,
            // (A shallow breast has less to hang over its base.)
            th_low: ((knots(b, &K_TH_LOW) + SOFT_TH_LOW * sag) * (1.0 - FIRM_TH_LOW * firm) * (1.0 + 0.6 * tp.min(0.0))).max(0.0).to_radians(),
            base: (-D_BASE * tp).exp(),
            shift: [D_SPACING * ts * present, (D_HEIGHT * th + sh.lift_m) * present],
            lower: nip_up * D_NIP_UP * tl,
            // A less full upper half is a straighter slope, not a scooped one: the take-off
            // loses a little of its lean, and the turn into the nipple gives way to a straight
            // run from it (`cone`), as it does on a breast that projects far.
            f_up: F_UP * (1.0 + if tu >= 0.0 { D_F_UP } else { D_F_UP_LOW } * tu),
            a_up: A_UP * (1.0 + D_A_UP * tu.max(0.0)),
            cone: (D_CONE[0] * (-tu).max(0.0) + D_CONE[1] * tp.max(0.0)).min(0.9),
            kap_all: 1.0 - D_KAP_PROJ * tp.max(0.0),
            upfall: UPFALL * (1.0 - D_UPFALL * tu),
            kap_lo: 1.0 + D_KAP_LO * tl,
            // A cone is a tent on purpose.
            broad: knots(b, &K_BROAD) * (1.0 - (D_CONE[0] * (-tu).max(0.0) + D_CONE[1] * tp.max(0.0)).min(0.9)),
        }
    }

    fn drop_profile(&self, th: f64) -> f64 {
        let s = (-th.sin()).max(0.0);
        1.0 - (1.0 - s * s).powf(BOX)
    }
}

/// One breast's surface in chart coordinates relative to the nipple's wall point:
/// `u` outward along the wall, `v` up, `w` above the wall.
struct Side<'a> {
    sp: &'a Shape,
    apex: [f64; 3],
    e1: [f64; 3],
    e2: [f64; 3],
    slide: f64,
    c_up: f64,
    th_k: f64,
    s_up: f64,
    /// The lowest point's depth below the nipple's wall point.
    low_to: f64,
    /// The whole breast moved along the wall (outward, up), metres.
    shift: [f64; 2],
    /// The chart's limits for a reshaped base: to the midline, outward, up.
    lim: [f64; 3],
    /// The upper slope straight above the nipple, as (height up the wall, height over it) from
    /// the apex to the top of the base: the ramp the rest of the upper pole keeps to.
    ramp: Vec<[f64; 3]>,
    /// The base's edges by height: (height up the wall, towards the midline, outward).
    edge: Vec<[f64; 3]>,
    b_in: [f64; 2],
    b_out: [f64; 2],
    /// The runs over which the breast fades into the chest: at the top, at the outer side, and
    /// at the inner side above the cleavage.
    fade: [f64; 3],
    /// The top of the base by place along the wall: (outward, height up the wall).
    crown: Vec<[f64; 2]>,
}

/// `x`, held under `lim` on a soft shoulder `w` wide.
fn soft_cap(x: f64, lim: f64, w: f64) -> f64 {
    if x <= lim - w {
        x
    } else {
        lim - w * (-(x - (lim - w)) / w).exp()
    }
}

impl<'a> Side<'a> {
    /// `o_x` is the nipple wall point's distance from the midline, `o_phi` its angle in the
    /// polar frame (own side positive) and `o_r` its radius. `drop_to` is how far below the
    /// nipple's wall point the default shape's lowest point lies; `lim` holds the chart's
    /// limits to the midline, outward and up.
    #[allow(clippy::too_many_arguments)]
    fn new(sp: &'a Shape, k: f64, drop_to: f64, bb_down: f64, o_x: f64, o_phi: f64, o_r: f64, lim: [f64; 3]) -> Self {
        let soft = sp.soft;
        let firm = (-soft).max(0.0);
        let sag = soft.max(0.0);
        let pj = sp.p * k * (1.0 - 0.12 * soft.clamp(0.0, 1.0));
        let shift = [sp.shift[0] * k, sp.shift[1] * k];
        // A fuller lower half adds below the nipple: the nipple keeps its height and the lowest
        // point moves.
        let drop_to = (drop_to + sp.lower * k).max(0.0);
        let s = (drop_to - sp.nip_up * k * (1.0 + 0.10 * sag + 0.12 * firm)).max(0.0);
        let tilt = ((sp.tilt * (1.0 + if soft > 0.0 { SOFT_TILT } else { FIRM_TILT } * soft)).max(0.0) + sp.down).to_radians();
        // The breast stands along its own axis (forward, a little outward; see `drape`), so the
        // apex's foot is under the nipple. The chart's `u` still runs along the wall, which
        // has turned `phi_a` from the front there: the apex's plane is set against that turn.
        let phi_a = ((o_x + sp.un * k + shift[0]) / o_r).clamp(-0.95, 0.95).asin();
        let u_apex = (phi_a - o_phi) * o_r;
        let yaw = sp.yaw.to_radians() - phi_a;
        let nrm = [yaw.sin() * tilt.cos(), -tilt.sin(), tilt.cos() * yaw.cos()];
        let mut e1 = [1.0 - nrm[0] * nrm[0], -nrm[0] * nrm[1], -nrm[0] * nrm[2]];
        let l1 = (e1[0] * e1[0] + e1[1] * e1[1] + e1[2] * e1[2]).sqrt().max(1e-9);
        for c in e1.iter_mut() {
            *c /= l1;
        }
        let e2 = [
            nrm[1] * e1[2] - nrm[2] * e1[1],
            nrm[2] * e1[0] - nrm[0] * e1[2],
            nrm[0] * e1[1] - nrm[1] * e1[0],
        ];
        let mut side = Self {
            sp,
            apex: [u_apex, -s + shift[1], pj],
            e1,
            e2,
            slide: (drop_to + bb_down).max(0.0),
            c_up: C_UP + 0.06 * sag,
            th_k: 1.0 - FIRM_ARC * firm.min(1.0),
            s_up: 1.0 + (sp.s_up - 1.0) * (1.0 + FIRM_UP * firm.min(1.0)),
            low_to: drop_to - shift[1],
            shift,
            lim,
            ramp: Vec::new(),
            edge: Vec::new(),
            b_in: [BROAD_IN[0] * k, BROAD_IN[1]],
            b_out: [BROAD_OUT[0] * k, BROAD_OUT[1]],
            fade: [FADE_TOP * k, FADE_OUT * k, FADE_IN * k],
            crown: Vec::new(),
        };
        // Solve the slide so the lowest point of the lowest meridian lies `low_to` below the
        // nipple's wall point.
        for _ in 0..5 {
            let mut low = f64::INFINITY;
            for i in 0..=40 {
                let p = side.meridian(i as f64 / 40.0, -0.5 * PI, 0.0, bb_down);
                low = low.min(p[1]);
            }
            side.slide = (side.slide - (-low - side.low_to)).max(0.0);
        }
        side
    }

    /// Where the loop lies for this size: grown to the midline, outward below the armpit and a
    /// little up, and slid down under the breast.
    fn loop_target(&self, th: f64, ba: f64, bb: f64) -> (f64, f64) {
        let (st, ct) = (th.sin(), th.cos());
        let sp = self.sp;
        // 1 below the nipple line, 0 above it: growth to the sides belongs to the lower half,
        // so the armpit stays put and the cleavage opens upward.
        let low = 1.0 - smoothstep((st + LO0) / LO1);
        let su = 1.0
            + (sp.s_in - 1.0) * smoothstep(-ct / 0.5) * (IN_UP + (1.0 - IN_UP) * low)
            + (sp.s_out - 1.0) * smoothstep(ct / 0.5) * low;
        let kb = if st >= 0.0 {
            bb * (1.0 + (self.s_up - 1.0) * smoothstep(st / 0.5))
        } else {
            bb - self.slide * sp.drop_profile(th)
        };
        // Above the nipple line the base is squarer the larger the breast: its inner edge runs
        // straight up from the cleavage and turns across the upper chest, so the upper pole is
        // as broad as the base and the breast does not hang from a narrow top.
        // (Straight above the nipple the loop is left as it was: the side profile is its own.)
        let sq = if st > 0.0 {
            let n = if ct < 0.0 { sp.sq_in } else { sp.sq_out };
            1.0 + ((ct.abs().powf(n) + st.powf(n)).powf(-1.0 / n) - 1.0) * smoothstep((ct.abs() - 0.20) / 0.30)
        } else {
            1.0
        };
        // The corner rises more than it spreads: towards the midline it takes a share only, so
        // the cleavage opens upward and the two bases do not meet over the sternum.
        let sa = if ct < 0.0 { SQ_IN_SPREAD } else { 1.0 };
        let (ka, kb) = (ba * su * (1.0 + (sq - 1.0) * sa), kb * sq);
        if !sp.shaped {
            return (ka, kb);
        }
        // The shape dials: the base's size about its centre (the fold's depth is solved for,
        // so the size does not scale it), then the whole breast moved along the wall, kept
        // inside the chart.
        let ka = ka * sp.base + self.shift[0];
        let kb = if st >= 0.0 { kb * sp.base } else { bb * sp.base - self.slide * sp.drop_profile(th) } + self.shift[1];
        let w = 0.008;
        (-soft_cap(-soft_cap(ka, self.lim[1], w), self.lim[0], w), soft_cap(kb, self.lim[2], w))
    }

    /// Read the upper slope straight above the nipple and the base's edges by height, for the
    /// broad upper pole. `base` gives the loop's own radii in a direction. Call once the slide
    /// is solved.
    fn set_broad(&mut self, base: &dyn Fn(f64) -> [f64; 2]) {
        let up = base(0.5 * PI);
        // (The ramp is still empty here, so this is the slope's own shape.)
        let ramp: Vec<[f64; 3]> = (0..=64)
            .map(|i| {
                let p = self.meridian(i as f64 / 64.0, 0.5 * PI, up[0], up[1]);
                [p[1], p[2], p[0]]
            })
            .collect();
        // The loop from straight down, round each side, to straight up.
        let n = 128;
        let round = |sgn: f64| -> Vec<(f64, f64)> {
            (0..=n)
                .map(|i| {
                    let th = -0.5 * PI + sgn * PI * i as f64 / n as f64;
                    let [ba, bb] = base(th);
                    self.loop_target(th, ba, bb)
                })
                .collect()
        };
        let (outer, inner) = (round(1.0), round(-1.0));
        let (v0, v1) = (ramp[0][0], ramp[ramp.len() - 1][0]);
        let at = |side: &[(f64, f64)], v: f64, out: bool| -> f64 {
            let mut best = if out { f64::NEG_INFINITY } else { f64::INFINITY };
            for w in side.windows(2) {
                let (a, b) = (w[0], w[1]);
                if (a.1 - v) * (b.1 - v) <= 0.0 && (a.1 - b.1).abs() > 1e-12 {
                    let u = a.0 + (b.0 - a.0) * (v - a.1) / (b.1 - a.1);
                    best = if out { best.max(u) } else { best.min(u) };
                }
            }
            if best.is_finite() { best } else { side[side.len() - 1].0 }
        };
        self.edge = (0..=96)
            .map(|j| {
                let v = v0 + (v1 - v0) * j as f64 / 96.0;
                [v, at(&inner, v, false), at(&outer, v, true)]
            })
            .collect();
        // The top of the base: the loop between 30 degrees above level on each side.
        self.crown = (0..=64)
            .map(|i| {
                let th = PI / 6.0 + (PI * 2.0 / 3.0) * (1.0 - i as f64 / 64.0);
                let [ba, bb] = base(th);
                let (u, v) = self.loop_target(th, ba, bb);
                [u, v]
            })
            .collect();
        if self.sp.broad > 0.0 {
            self.ramp = ramp;
        }
    }

    /// The top of the base over the place `u` along the wall (held level past its two ends).
    fn crown_at(&self, u: f64) -> f64 {
        let c = &self.crown;
        if u <= c[0][0] {
            return c[0][1];
        }
        for w in c.windows(2) {
            if u <= w[1][0] {
                let t = (u - w[0][0]) / (w[1][0] - w[0][0]).max(1e-12);
                return w[0][1] + (w[1][1] - w[0][1]) * t;
            }
        }
        c[c.len() - 1][1]
    }

    /// How far the outer side fades at height `v` (0 at the nipple's level and below, where the
    /// breast hangs over its base; 1 on the upper pole).
    fn fade_level(&self, v: f64) -> f64 {
        let h = (self.edge[self.edge.len() - 1][0] - self.apex[1]).max(1e-9);
        smoothstep((v - self.apex[1] - FADE_LVL[0] * h) / (FADE_LVL[1] * h))
    }

    /// The ramp at height `v` up the wall: its height over the wall, and where it lies along it.
    fn ramp_at(&self, v: f64) -> (f64, f64) {
        let r = &self.ramp;
        if v <= r[0][0] {
            return (r[0][1], r[0][2]);
        }
        for w in r.windows(2) {
            if v <= w[1][0] {
                let t = (v - w[0][0]) / (w[1][0] - w[0][0]).max(1e-12);
                return (w[0][1] + (w[1][1] - w[0][1]) * t, w[0][2] + (w[1][2] - w[0][2]) * t);
            }
        }
        (r[r.len() - 1][1], r[r.len() - 1][2])
    }

    /// The base's edges at height `v`: towards the midline, outward.
    fn edge_at(&self, v: f64) -> (f64, f64) {
        let e = &self.edge;
        let last = e.len() - 1;
        let f = ((v - e[0][0]) / (e[last][0] - e[0][0]).max(1e-12)).clamp(0.0, 1.0) * last as f64;
        let i = (f.floor() as usize).min(last - 1);
        let t = f - i as f64;
        (e[i][1] + (e[i + 1][1] - e[i][1]) * t, e[i][2] + (e[i + 1][2] - e[i][2]) * t)
    }

    fn meridian(&self, rho: f64, th: f64, ba: f64, bb: f64) -> [f64; 3] {
        let sp = self.sp;
        let (ka, kb) = self.loop_target(th, ba, bb);
        let kp = [ka, kb, 0.0];
        let chord = [kp[0] - self.apex[0], kp[1] - self.apex[1], kp[2] - self.apex[2]];
        let d = (chord[0] * chord[0] + chord[1] * chord[1] + chord[2] * chord[2]).sqrt();
        let ml = (chord[0] * chord[0] + chord[1] * chord[1]).sqrt().max(1e-9);
        // Outward along the wall, from under the apex to the loop.
        let mo = [chord[0] / ml, chord[1] / ml];
        let (st, ct) = (th.sin(), th.cos());
        // The whole upper half leaves the chest like the upper slope (armpit and sternum
        // included); the rest is shared between down, outward and inward.
        let up0 = smoothstep((st + UP0) / UP1);
        let dn0 = (-st).max(0.0).powi(2);
        let dn = (1.0 - up0) * dn0;
        // The inner side leaves the sternum along the wall too (`tin` of it), so the cleavage
        // is a soft valley and not an edge.
        let (out, inn) = if ct >= 0.0 {
            ((1.0 - up0) * (1.0 - dn0), 0.0)
        } else {
            (0.0, (1.0 - up0) * (1.0 - dn0) * (1.0 - sp.tin))
        };
        let up = 1.0 - dn - out - inn;
        let rest = 1.0 - up;
        // Upper half: the slope leaves the chest leaning towards the nipple, by a share of
        // the chord's own lean, so it runs straight with a slightly hollow start whatever the
        // projection; to the sides the take-off stays close to the wall.
        let (f_lat, f_up) = (F_LAT, sp.f_up);
        let lean = f_lat + (f_up * (self.apex[2] / ml).min(2.0) - f_lat) * smoothstep(st);
        let tl = (1.0 + lean * lean).sqrt();
        let tau_up = [-mo[0] / tl, -mo[1] / tl, lean / tl];
        // Lower half and sides: one round arc from the apex to the loop. It leaves along the
        // apex's own tangent plane (tilted down with size) and arrives having turned `th_arc`
        // from the wall's outward direction: past 90 degrees it overhangs its base, the way a
        // full breast does. The handles lie on the two tangents, towards where they meet, so
        // the arc stays round whatever the tilt.
        // Above the nipple line the flanks meet the chest at a shallower angle the higher they
        // run, so the upper pole is a broad dome and not a loaf or a ridge.
        let fall = 1.0 - sp.upfall * smoothstep(st / 0.9);
        // (Below the nipple's level a large breast's outer side hangs over its base, and the
        // breast shows beyond the chest's outline from the front.)
        let th_out = sp.th_out + sp.th_low * smoothstep(-st / TH_LOW_ST);
        let th_arc = fall * self.th_k * if rest > 1e-6 { (dn * sp.th_dn + out * th_out + inn * sp.th_in) / rest } else { sp.th_dn };
        let (sin_t, cos_t) = th_arc.sin_cos();
        let mut t0 = [0.0; 3];
        for i in 0..3 {
            t0[i] = mo[0] * self.e1[i] + mo[1] * self.e2[i];
        }
        let t1 = [cos_t * mo[0], cos_t * mo[1], -sin_t];
        let c01 = t0[0] * t1[0] + t0[1] * t1[1] + t0[2] * t1[2];
        let d0 = t0[0] * chord[0] + t0[1] * chord[1] + t0[2] * chord[2];
        let d1 = t1[0] * chord[0] + t1[1] * chord[1] + t1[2] * chord[2];
        let den = (1.0 - c01 * c01).max(0.05);
        let la = ((d0 - c01 * d1) / den).clamp(0.2 * d, 2.5 * d);
        let lb = ((d1 - c01 * d0) / den).clamp(0.2 * d, 2.5 * d);
        let turn = c01.clamp(-1.0, 1.0).acos().max(0.2);
        let kap = 4.0 / 3.0 * (0.25 * turn).tan() / (0.5 * turn).tan().max(0.1) * (1.0 + (sp.kap_lo - 1.0) * dn0) * sp.kap_all;
        // The slope arrives at the nipple from straight above (the tilt is left out), so the
        // nipple, not a brow over it, is the furthest-forward point. The turn is sized by the
        // run along the wall, not by the chord: a lifted breast keeps a straight slope and
        // does not round into a ball.
        let mut p1 = [0.0; 3];
        let mut p2 = [0.0; 3];
        for i in 0..3 {
            let e_up = A_LAT * mo[0] * self.e1[i] + if i == 1 { sp.a_up * mo[1] } else { 0.0 };
            p1[i] = self.apex[i] + up * ml * e_up * (1.0 - sp.cone) + up * sp.cone * chord[i] / 3.0 + rest * kap * la * t0[i];
            p2[i] = kp[i] + up * self.c_up * d * tau_up[i] - rest * kap * lb * t1[i];
        }
        let t = rho.clamp(0.0, 1.0);
        let s = 1.0 - t;
        let (b0, b1, b2, b3) = (s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t);
        [
            b0 * self.apex[0] + b1 * p1[0] + b2 * p2[0] + b3 * kp[0],
            b0 * self.apex[1] + b1 * p1[1] + b2 * p2[1] + b3 * kp[1],
            b0 * self.apex[2] + b1 * p1[2] + b2 * p2[2] + b3 * kp[2],
        ]
    }

    /// The breast fades into the chest at the top and at the outer side above the nipple's
    /// level: its height over the chest starts with no slope at the base's edge and takes up
    /// its own slope over a few centimetres, so the edge is no line on the chest. The fold under
    /// the breast, the cleavage and the outer side below the nipple, where the breast hangs
    /// over its base, keep their edge. For a point at `u` along the wall and `v` up it: the
    /// share of the height that is left.
    fn fade_at(&self, u: f64, v: f64) -> f64 {
        if self.crown.is_empty() {
            return 1.0;
        }
        // No slope at the edge, half the height where the run ends, all of it three runs in.
        let q = |d: f64, l: f64| {
            if l <= 1e-6 {
                return if d > 0.0 { 1.0 } else { 0.0 };
            }
            let x = (d / l).max(0.0);
            if x <= 1.0 {
                0.5 * x
            } else if x < 3.0 {
                let t = 0.5 * (x - 1.0);
                0.5 + t - 0.5 * t * t
            } else {
                1.0
            }
        };
        let h = (self.edge[self.edge.len() - 1][0] - self.apex[1]).max(1e-9);
        let l_top = self.fade[0].min(FADE_RUN[0] * h);
        let (u_in, u_out) = self.edge_at(v);
        let l_out = self.fade[1].min(FADE_RUN[1] * (u_out - self.apex[0]).max(0.0)) * self.fade_level(v);
        // (The cleavage keeps its fold; above it the inner edge is no line up the chest.)
        let above = smoothstep((v - self.apex[1] - FADE_IN_LVL[0] * h) / (FADE_IN_LVL[1] * h));
        let l_in = self.fade[2].min(FADE_RUN[1] * (self.apex[0] - u_in).max(0.0)) * above;
        q(self.crown_at(u) - v, l_top) * q(u_out - u, l_out) * q(u - u_in, l_in)
    }

    /// A large breast's upper pole is a broad ramp, not a tent. Above the nipple's level the
    /// surface stands, right across the base, as far forward as the slope straight above the
    /// nipple does at that level, and comes down to the chest at the base's two edges: steeply
    /// at the cleavage, more softly towards the armpit. Level sections are flat across the
    /// front, and the slope straight above the nipple is as it was.
    /// For a point `pos` of a meridian (`rho` along it): how far this holds there, the share
    /// of the ramp's height the edge leaves, the ramp's height over the wall at that level and
    /// where the ramp lies along the wall.
    fn broad(&self, pos: &[f64; 3], rho: f64) -> Option<(f64, f64, f64, f64, f64)> {
        if self.ramp.is_empty() || pos[1] <= self.apex[1] {
            return None;
        }
        let top = self.ramp[self.ramp.len() - 1][0];
        let g = self.sp.broad
            * smoothstep((pos[1] - self.apex[1]) / (BROAD_FADE * (top - self.apex[1])).max(1e-9))
            * (1.0 - smoothstep((rho - 0.9) / 0.1));
        if g <= 0.0 {
            return None;
        }
        let (u_in, u_out) = self.edge_at(pos[1]);
        let (w_mid, u_mid) = self.ramp_at(pos[1]);
        let cap = |x: f64, n: f64| if x <= 0.0 { 0.0 } else if x >= 1.0 { 1.0 } else { (1.0 - (1.0 - x) * (1.0 - x)).powf(n) };
        // (Each side comes down within its own stretch of the base, so the slope straight
        // above the nipple is never lowered.)
        let (d, reach, b) = if pos[0] >= u_mid { (u_out - pos[0], u_out - u_mid, self.b_out) } else { (pos[0] - u_in, u_mid - u_in, self.b_in) };
        // (Where the base closes at its top there is no side to come down on.)
        let e = if reach < 1e-4 {
            1.0
        } else {
            let x = d / b[0].min(0.8 * reach);
            let c = cap(x, b[1]);
            // (On the upper pole the outer side comes down with no slope at its foot.)
            if pos[0] >= u_mid { c + (smoothstep(x) - c) * self.fade_level(pos[1]) } else { c }
        };
        Some((g, e, w_mid, u_mid, 0.5 * (u_in + u_mid)))
    }
}

/// The waistline: where the flat-chested torso is narrowest between 24% and 42% of the way from
/// the pelvis to the neck.
pub fn waist_y(wall: &[Vec3], canon: &BustCanon, frame: &Frame) -> f64 {
    let span = frame.neck.y - frame.pel.y;
    let mut lo = [f64::INFINITY; 19];
    let mut hi = [f64::NEG_INFINITY; 19];
    let mut cnt = [0usize; 19];
    let band = 0.015 * frame.k;
    for &v in &canon.waist_pts {
        let p = wall[v as usize];
        if p.x.abs() >= 0.22 * frame.k {
            continue;
        }
        let f = (p.y - frame.pel.y) / span.max(1e-6);
        if !(0.18..=0.48).contains(&f) {
            continue;
        }
        for i in 0..19 {
            let yy = frame.pel.y + (0.24 + 0.01 * i as f64) * span;
            if (p.y - yy).abs() < band {
                lo[i] = lo[i].min(p.x);
                hi[i] = hi[i].max(p.x);
                cnt[i] += 1;
            }
        }
    }
    let mut best = f64::INFINITY;
    let mut by = frame.pel.y + 0.33 * span;
    for i in 0..19 {
        if cnt[i] > 10 && hi[i] - lo[i] < best {
            best = hi[i] - lo[i];
            by = frame.pel.y + (0.24 + 0.01 * i as f64) * span;
        }
    }
    by
}

/// Drape both breasts. `sv` is the surface built with the bust lever at 0.5 (it is changed in
/// place), `wall` the same body built with `bust = 0`, both at the canon's level of detail.
/// `inner_moves`, when given, holds per surface point what cage moves on points inside the
/// loops add (they are kept out of the wall).
pub fn drape(
    sv: &mut [Vec3],
    wall: &[Vec3],
    field: &WallField,
    frame: &Frame,
    canon: &BustCanon,
    spec: &BustSpec,
    inner_moves: Option<&[Vec3]>,
) {
    let n = sv.len().min(wall.len());
    let k = frame.k;
    let wy = waist_y(wall, canon, frame);
    let mut acc = vec![Vec3::ZERO; n];
    let mut wsum = vec![0.0_f64; n];
    let mut msk = vec![0.0_f64; n];
    for s in 0..2 {
        let sgn = SGN[s];
        let cs = &canon.sides[s];
        if NIP[s].1 >= n || cs.lp.len() < 3 {
            continue;
        }
        let sp = Shape::new(spec, s);
        let o = wall[NIP[s].0].add(wall[NIP[s].1]).scale(0.5);
        let (o_phi, o_r) = frame.polar(o);
        let rows_th: Vec<(f64, [f64; 2])> = cs.lp.iter().map(|l| (l.th, [l.a * k, l.b * k])).collect();
        let bb_down = periodic(&rows_th, -0.5 * PI)[1];
        let soft = sp.soft;
        let reach = (o.y - wy).clamp(0.10 * k, 0.22 * k);
        let drop_to = sp.bottom * reach * (1.0 + if soft > 0.0 { SOFT_DROP } else { FIRM_LIFT } * soft);
        let lim = [cs.u_mid * k - EDGE * k, (LAT - EDGE) * k, (TOP - EDGE) * k];
        let mut side = Side::new(&sp, k, drop_to, bb_down, o.x * sgn, o_phi * sgn, o_r, lim);
        // Put the lowest of this level's own points at `drop_to` (a coarse mesh samples the
        // lower pole between its rings).
        for _ in 0..4 {
            let mut low = f64::INFINITY;
            for iv in &cs.inside {
                let [ba, bb] = periodic(&rows_th, iv.th);
                low = low.min(side.meridian(iv.rho, iv.th, ba, bb)[1]);
            }
            let err = -low - side.low_to;
            if err.abs() < 2e-4 {
                break;
            }
            side.slide = (side.slide - err).max(0.0);
        }
        side.set_broad(&|th| periodic(&rows_th, th));
        let r0 = field.at(o_phi + sgn * side.apex[0] / o_r, o.y + side.apex[1]);
        let dial = spec.dials[s];
        let (sw, sl, sd, mv) = match dial {
            Some(d) => (d.size * d.width * d.girth, d.size * d.length, d.size * d.depth * d.girth, d.move_xyz),
            None => (1.0, 1.0, 1.0, Vec3::ZERO),
        };

        // Inside the loop: the analytic surface.
        for iv in &cs.inside {
            let i = iv.idx as usize;
            if i >= n {
                continue;
            }
            let [ba, bb] = periodic(&rows_th, iv.th);
            let sh = side.meridian(iv.rho, iv.th, ba, bb);
            let c = smoothstep((iv.rho - C_LO) / (1.0 - C_LO));
            let g = 1.0 - smoothstep((iv.rho - 0.55) / 0.45);
            let (ph_i, r_i) = frame.polar(wall[i]);
            let a_own = (ph_i - o_phi) * sgn * o_r;
            let b_own = wall[i].y - o.y;
            let u = sh[0] * (1.0 + (sw - 1.0) * g) + sgn * mv.x * g + c * (a_own - iv.a * k);
            let v = sh[1] * (1.0 + (sl - 1.0) * g) + mv.y * g + c * (b_own - iv.b * k);
            let ph_f = o_phi + sgn * u / o_r;
            let y_f = o.y + v;
            // The breast stands on the flat-chested wall itself: the body's own small breast
            // is not carried under it (the skin round the loop gives it up towards the loop,
            // below), so its bumps do not show through the slope.
            // Its body is measured from an upright cylinder through the wall under the nipple,
            // not from the wall itself, so the ribs above and the belly falling away below do
            // not bend the profile; towards the loop the wall takes over, and the surface
            // never comes closer to the wall than a share of its own height.
            let r_wall = field.at(ph_f, y_f);
            // Round the apex this holds in every direction: where the apex has dropped below
            // the ribs the wall leans forward going up, and an upper slope standing on it bulged
            // forward over the nipple as a brow. Higher up the slope keeps to the wall: the
            // chest carries it.
            let hang = 1.0 - smoothstep((iv.th.sin() + HANG0) / HANG1);
            let near = 1.0 - smoothstep((iv.rho - REF_LO) / (REF_UP - REF_LO));
            // (Either of the two, joined smoothly: the greater of them left a crease from the
            // nipple towards the armpit where one took over from the other.)
            let either = 1.0 - (1.0 - hang) * (1.0 - near);
            let c3 = 1.0 - (1.0 - smoothstep((iv.rho - REF_LO) / (1.0 - REF_LO))) * either;
            let fine = c * (r_i - field.at(ph_i, wall[i].y));
            // It rises along its own axis (forward, a little outward), not along the polar
            // frame's ray, which leans outward more the further round the chest a point lies:
            // seen from the front the breast keeps the outline of its base.
            let base = frame.from_polar(ph_f, y_f, r0 + (r_wall - r0) * c3 + fine);
            let ax = sp.axis;
            // The broad upper pole is flat in depth, not in height over the chest: the chest
            // itself falls away towards the armpit and stands forward at the sternum, and the
            // front of the breast does not follow it.
            let mut w_own = sh[2];
            if let Some((gb, e, w_mid, u_mid, u_ref)) = side.broad(&sh, iv.rho) {
                let at = |u_to: f64| {
                    let ph = ph_f + sgn * (u_to - sh[0]) * (1.0 + (sw - 1.0) * g) / o_r;
                    let p = frame.from_polar(ph, y_f, r0 + (field.at(ph, y_f) - r0) * c3 + fine);
                    p.x * sgn * ax.sin() + p.z * ax.cos()
                };
                let (d_own, d_mid, d_ref) = (base.x * sgn * ax.sin() + base.z * ax.cos(), at(u_mid), at(u_ref));
                // (Seen from the side the old upper pole's outline was drawn inward of the
                // nipple, where the chest stands forward: a share of that keeps it in place.)
                let fwd = BROAD_FWD * (d_ref - d_mid).max(0.0);
                w_own += gb * ((w_mid + fwd + d_mid - d_own).max(0.0) * e - w_own);
            }
            w_own *= side.fade_at(sh[0], sh[1]);
            let w = w_own * (1.0 + (sd - 1.0) * g) + mv.z * g;
            let mut a = Vec3::new(base.x + w * sgn * ax.sin(), y_f, base.z + w * ax.cos());
            let (ph_a, r_a) = frame.polar(a);
            let r_min = field.at(ph_a, y_f) + REF_MIN * w.max(0.0) + fine;
            if r_a < r_min {
                // (Taken up over 3 mm, so the floor does not start on a crease.)
                let x = r_min - r_a;
                a = frame.from_polar(ph_a, y_f, r_a + x * smoothstep(x / (0.003 * k)));
            }
            // Never cross the midline: a soft floor, so the inner walls of large breasts round
            // into the cleavage instead of meeting on a flat plane.
            let dist = sgn * a.x;
            let (gap, sm) = (GAP * k, GAP_SOFT * k);
            let x = (dist - gap) / sm;
            let floored = gap + sm * if x > 30.0 { x } else { x.exp().ln_1p() };
            let fl = 1.0 - smoothstep((iv.rho - 0.7) / 0.3);
            a.x = sgn * (dist + (floored - dist) * fl).max(0.001);
            if let Some(mvs) = inner_moves {
                a = a.add(mvs[i].scale(1.0 - c));
            }
            acc[i] = acc[i].add(a);
            wsum[i] += 1.0;
            msk[i] = iv.m;
        }

        // Outside the loop: the skin slides along the wall with the loop.
        let rows_c: Vec<(f64, [f64; 4])> = cs
            .by_cth
            .iter()
            .map(|&j| {
                let l = &cs.lp[j];
                let (ka, kb) = side.loop_target(l.th, l.a * k, l.b * k);
                (l.cth, [ka - l.a * k, kb - l.b * k, l.a * k, l.b * k])
            })
            .collect();
        let v_stop = (-STOP * k).min(bb_down - side.slide / 0.6);
        let (v_top, u_lat, u_mid) = (TOP * k, LAT * k, cs.u_mid * k);
        for zv in &cs.zone {
            let i = zv.idx as usize;
            if i >= n {
                continue;
            }
            let (ac, bc) = (zv.a * k, zv.b * k);
            if bc <= v_stop || bc >= v_top || ac >= u_lat {
                continue;
            }
            let [da, db, o_ba, o_bb] = periodic(&rows_c, zv.cth);
            let fv = if zv.cth.sin() < 0.0 {
                ((bc - v_stop) / (o_bb - v_stop).max(1e-6)).clamp(0.0, 1.0)
            } else {
                ((v_top - bc) / (v_top - o_bb).max(1e-6)).clamp(0.0, 1.0)
            };
            let fu = if ac < 0.0 {
                ((ac + u_mid) / (o_ba + u_mid).max(1e-6)).clamp(0.0, 1.0)
            } else {
                ((u_lat - ac) / (u_lat - o_ba).max(1e-6)).clamp(0.0, 1.0)
            };
            let du = da * fu * fv;
            let dv = db * fv * if ac > 0.0 { fu } else { 1.0 };
            if fu * fv < 1e-9 && du.abs() < 1e-9 && dv.abs() < 1e-9 {
                continue;
            }
            let (ph_i, r_i) = frame.polar(wall[i]);
            let ph_f = ph_i + sgn * du / o_r;
            let y_f = wall[i].y + dv;
            let r_f = field.at(ph_f, y_f) + (r_i - field.at(ph_i, wall[i].y));
            // What the small breast adds here fades out towards the loop.
            let keep = 1.0 - smoothstep(fu * fv);
            let a = frame.from_polar(ph_f, y_f, r_f).add(sv[i].sub(wall[i]).scale(keep));
            acc[i] = acc[i].add(a.scale(zv.w));
            wsum[i] += zv.w;
            msk[i] = zv.m;
        }
    }
    for i in 0..n {
        if wsum[i] <= 0.0 {
            continue;
        }
        let mut a = acc[i];
        if wsum[i] < 0.99 {
            // A midline point seen by one side only keeps the other half where it was.
            a = a.add(sv[i].scale(1.0 - wsum[i]));
        } else if wsum[i] > 1.01 {
            a = a.scale(1.0 / wsum[i]);
        }
        sv[i] = sv[i].add(a.sub(sv[i]).scale(spec.ramp * msk[i]));
    }
}
