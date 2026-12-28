//! Slice 32b: cloud and spot masks with each octave turned off the world axes. Value noise on one
//! axis-aligned grid, thresholded, draws contours in straight steps along a box's edges (the
//! espresso machine's worn panel edges were stair-stepped); turned octaves break the grid.

use crate::material::world_fbm_3d;
use crate::material::world_noise_3d;

/// Rotation by about 38 degrees about (1, 2, 3)/|(1, 2, 3)|, applied once more per octave.
const R: [[f64; 3]; 3] = [
    [0.803153, -0.463343, 0.374511],
    [0.523912, 0.848579, -0.07369],
    [-0.283659, 0.255395, 0.92429],
];

fn rot(p: [f64; 3]) -> [f64; 3] {
    [
        R[0][0] * p[0] + R[0][1] * p[1] + R[0][2] * p[2],
        R[1][0] * p[0] + R[1][1] * p[1] + R[1][2] * p[2],
        R[2][0] * p[0] + R[2][1] * p[1] + R[2][2] * p[2],
    ]
}

/// Fractal noise like `world_fbm_3d`, with every octave turned (tiling assets keep the plain grid,
/// whose x period is the tile's).
pub fn turned_fbm_3d(pos: [f64; 3], base_freq: f64, octaves: u32, tile_x: Option<f64>, seed: u64) -> f64 {
    if tile_x.is_some_and(|l| l > 1e-6) {
        return world_fbm_3d(pos, base_freq, octaves, tile_x, seed);
    }
    let mut sum = 0.0;
    let mut amp = 0.5;
    let mut norm = 0.0;
    let mut freq = base_freq;
    let mut p = rot(pos);
    for o in 0..octaves {
        sum += amp * world_noise_3d(p, freq, None, seed.wrapping_add((o as u64) * 97 + 13));
        norm += amp;
        amp *= 0.5;
        freq *= 2.0;
        p = rot(p);
    }
    if norm > 0.0 {
        sum / norm
    } else {
        0.5
    }
}
