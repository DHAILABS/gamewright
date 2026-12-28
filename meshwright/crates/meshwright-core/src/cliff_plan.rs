//! Slice 23b: a cliff that looks grown, not built.
//!
//! Slice 26's cliff followed its line exactly, so in plan it was a smooth band with straight
//! sloping ends, and the ground shaped round it (a level apron in front, a body-high bench and a
//! dip slope behind) ran in straight strips parallel to the line; the splat layers, which follow
//! the slope, then lay in rectangles split by straight lines. Real cliffs have an irregular plan
//! (buttresses standing out, gullies cut back), talus fanning out below them, and vegetation on
//! the ledges and cracks above. Here:
//!
//! - `irregular_line`: the cliff's line wanders in plan, seeded: broad buttresses and bays
//!   (`PLAN_BROAD_M` wavelength) and narrower gullies, about a fifth of the cliff's height either
//!   way (`plan_amplitude`), fading to the drawn ends. The face, the ground shaping, the scree band
//!   and the fallen rocks all follow the wandering line, so the face still meets the ground.
//! - `bench_delay`, `dip_scale`, `apron_scale`: the ground behind and in front is shaped with
//!   distances and slopes that vary over the ground, so the breaks of slope (and with them the
//!   grass and rock layers) follow irregular lines.
//! - `fallen_rock_size`: rocks at the foot range from a tenth to about a third of the cliff's
//!   height, a few big ones and more middling ones, so they read at tile scale.

use crate::math::{value_noise_3d, DetRng, Vec3};
use crate::terrain::{smoothstep, Line2, ResolvedCliff};

/// Wavelength of the broad buttresses and bays, in metres.
pub const PLAN_BROAD_M: f64 = 2.2;
/// Wavelength of the gullies, in metres.
pub const PLAN_GULLY_M: f64 = 0.75;

/// How far the line wanders either way for a cliff of `height` m.
pub fn plan_amplitude(height: f64) -> f64 {
    (0.2 * height).clamp(0.12, 0.7)
}

/// Seeded plan offset at arc length `u` (positive: out towards the front), in metres.
pub fn plan_offset(u: f64, len: f64, height: f64, seed: i64) -> f64 {
    let p = Vec3::new(u, 0.0, 0.0);
    let broad = value_noise_3d(p, PLAN_BROAD_M, seed.wrapping_add(211));
    // Gullies cut back more sharply than buttresses stand out.
    let g = value_noise_3d(p, PLAN_GULLY_M, seed.wrapping_add(223));
    let gully = -(g.max(0.0)).powf(1.5) + 0.35 * g.min(0.0).abs().powf(2.0);
    let ends = smoothstep(0.0, 0.8, u) * smoothstep(0.0, 0.8, len - u);
    plan_amplitude(height) * (0.75 * broad + 0.55 * gully) * ends
}

/// The cliff's line moved out and in along its normal by `plan_offset` (`side` is the face's
/// side, as `ResolvedCliff::side`). Heights (`ys`) are kept, point for point.
pub fn irregular_line(line: &Line2, side: f64, height: f64, seed: i64) -> Result<Line2, String> {
    let len = line.length();
    let n = line.pts.len();
    let mut pts = Vec::with_capacity(n);
    for k in 0..n {
        let u = line.cum[k];
        let (_, (tx, tz), _) = line.at(u.min(len - 1e-9).max(1e-9));
        let nrm = (-tz * side, tx * side);
        let o = plan_offset(u, len, height, seed);
        let (x, z) = line.pts[k];
        pts.push(Vec3::new(x + nrm.0 * o, line.ys[k], z + nrm.1 * o));
    }
    Line2::new(&pts, 0.1, false)
}

/// The highest front-rim top within `window` m either side of `u`: the ground over a cliff's
/// body is shaped from it, so where the wandering line brings a neighbouring stretch of the body
/// under a point, the ground still covers that body's buried back.
pub fn top_nearby(c: &ResolvedCliff, u: f64, window: f64) -> f64 {
    let mut best = c.top_at(u).max(c.foot_at(u));
    for k in 1..=4 {
        let d = window * k as f64 / 4.0;
        for uu in [u - d, u + d] {
            let uu = uu.clamp(0.0, c.line.length());
            best = best.max(c.top_at(uu).max(c.foot_at(uu)));
        }
    }
    best
}

/// How much further back than the body the bench behind a cliff runs before the dip slope
/// starts, at `(x, z)`: 0 to 0.7 m, varying over the ground.
pub fn bench_delay(x: f64, z: f64, seed: i64) -> f64 {
    let p = Vec3::new(x, 0.0, z);
    let n = 0.7 * value_noise_3d(p, 1.6, seed.wrapping_add(307)) + 0.3 * value_noise_3d(p, 0.55, seed.wrapping_add(311));
    0.35 + 0.35 * n
}

/// Offset (metres) of the position the ground behind a cliff is shaped from, up to about 1.3 m
/// each way, so the bench's edges and the dip slope's foot wander.
pub fn ground_warp(x: f64, z: f64, seed: i64) -> (f64, f64) {
    let p = Vec3::new(x, 0.0, z);
    let a = 1.3;
    (
        a * value_noise_3d(p, 2.2, seed.wrapping_add(353)),
        a * value_noise_3d(p, 2.2, seed.wrapping_add(359)),
    )
}

/// Factor on the dip slope behind a cliff at arc length `u` (0.55 to 1.45).
pub fn dip_scale(u: f64, seed: i64) -> f64 {
    1.0 + 0.45 * value_noise_3d(Vec3::new(u, 0.0, 0.0), 1.9, seed.wrapping_add(317))
}

/// Factor on the width of the level apron in front of a cliff at `(x, z)` (0.6 to 1.4).
pub fn apron_scale(x: f64, z: f64, seed: i64) -> f64 {
    1.0 + 0.4 * value_noise_3d(Vec3::new(x, 0.0, z), 1.4, seed.wrapping_add(331))
}

/// Factor on how far the scree at a cliff's foot reaches out at `(x, z)`, nearest the line at
/// `u` on a line `len` long: talus fans out further below the gullies and varies over the ground
/// (0.65 to about 1.9).
pub fn talus_reach_scale(u: f64, len: f64, seed: i64, x: f64, z: f64) -> f64 {
    let p = Vec3::new(u, 0.0, 0.0);
    let g = value_noise_3d(p, PLAN_GULLY_M, seed.wrapping_add(223)).max(0.0);
    let ends = smoothstep(0.0, 0.8, u) * smoothstep(0.0, 0.8, len - u);
    let wobble = value_noise_3d(Vec3::new(x, 0.0, z), 0.9, seed.wrapping_add(347));
    (1.0 + 0.25 * wobble + 0.65 * g * ends).max(0.65)
}

/// Size (width) of a fallen rock at the foot of a cliff `height` m high: from about a tenth to
/// a third of the height, biased towards the smaller end, never under 0.18 m.
pub fn fallen_rock_size(rng: &mut DetRng, height: f64) -> f64 {
    let lo = (0.1 * height).max(0.18);
    let hi = (0.34 * height).max(lo + 0.1);
    let t = rng.next_f64().powf(1.7);
    lo + (hi - lo) * t
}
