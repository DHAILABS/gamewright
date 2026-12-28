//! Slice 32b: what metals and glossy surfaces reflect in the built-in studio.
//!
//! The studio light (`pbr::eval_studio_env`) is a smooth cyclorama with five softboxes. It lights
//! well, but as something to reflect it was a grey card: a large flat chrome face saw one even grey,
//! up-facing metal saw a big key softbox and bloomed to white from the back right, and the sharpest
//! reflection map was 128 x 64 texels blended a quarter of the way to roughness 0.22, so even chrome
//! was soft. A real studio has stands, flags, windows and ceiling lights, and a flat mirror shows
//! them.
//!
//! So the reflection map (only it: the diffuse light, the coat and glass panels are unchanged) is
//! built from [`eval_reflection_env`]: the same room with dark flags and bright panels round the
//! walls, a grid of dim ceiling panels, and the same softboxes, smaller, so their reflection on
//! rough metal stays below white, and the key light's direct highlight drawn at [`KEY_SPECULAR`]. It is prefiltered at the roughness values of [`SPECULAR_MIPS`],
//! from a 256 x 128 mirror map, and [`mip_position`] picks the two levels by roughness.

use crate::pbr::{eval_studio_room, KEY_LIGHT_DIR};

#[inline]
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn norm(a: [f32; 3]) -> [f32; 3] {
    let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt().max(1e-6);
    [a[0] / l, a[1] / l, a[2] / l]
}

#[inline]
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Share of the key light's direct specular that is drawn. The reflection map holds the key as a
/// softbox, so the full direct highlight counted the key twice: from the back right, up-facing metal
/// at roughness 0.28 to 0.5 sits at the key's mirror angle and went white. Its diffuse is unchanged.
pub const KEY_SPECULAR: f32 = 0.15;

/// Reflection mips: `(width, height, roughness, samples)`. The first is a mirror (no filtering).
pub const SPECULAR_MIPS: [(usize, usize, f32, u32); 8] = [
    (256, 128, 0.0, 1),
    (128, 64, 0.08, 24),
    (96, 48, 0.16, 32),
    (64, 32, 0.26, 48),
    (48, 24, 0.40, 64),
    (32, 16, 0.58, 64),
    (24, 12, 0.78, 64),
    (16, 8, 1.00, 64),
];

/// The two reflection mips to blend for a roughness, and the weight of the second.
pub fn mip_position(roughness: f32) -> (usize, usize, f32) {
    let r = roughness.clamp(0.0, 1.0);
    for i in 0..SPECULAR_MIPS.len() - 1 {
        let (r0, r1) = (SPECULAR_MIPS[i].2, SPECULAR_MIPS[i + 1].2);
        if r <= r1 {
            return (i, i + 1, ((r - r0) / (r1 - r0)).clamp(0.0, 1.0));
        }
    }
    let last = SPECULAR_MIPS.len() - 1;
    (last, last, 0.0)
}

/// Vertical wall features: azimuth (degrees, `atan2(z, x)`: front is 90, the asset's left 0), half
/// width (degrees), lowest and highest elevation (sine), and gain (below 1 a dark flag or stand,
/// above 1 a bright panel or window).
const WALL_FEATURES: [(f32, f32, f32, f32, f32); 9] = [
    (128.0, 9.0, -0.10, 0.62, 0.22),  // tall dark flag, front right
    (38.0, 6.0, -0.06, 0.48, 0.30),   // stand, front left
    (66.0, 10.0, 0.02, 0.40, 1.75),   // window, front left of centre
    (-28.0, 14.0, 0.04, 0.46, 2.10),  // tall window, back left
    (-118.0, 11.0, -0.12, 0.66, 0.24), // dark flag, back right
    (-160.0, 8.0, 0.02, 0.42, 1.80),  // panel, right of back
    (172.0, 5.0, -0.08, 0.50, 0.35),  // stand, right
    (-72.0, 4.0, -0.10, 0.36, 0.40),  // thin stand, behind
    (8.0, 7.0, 0.06, 0.34, 1.55),     // panel, left
];

fn wall_gain(d: [f32; 3]) -> f32 {
    let up = d[1];
    let phi = d[2].atan2(d[0]).to_degrees();
    let mut g = 1.0_f32;
    for (az, hw, lo, hi, gain) in WALL_FEATURES {
        let mut dphi = (phi - az).abs() % 360.0;
        if dphi > 180.0 {
            dphi = 360.0 - dphi;
        }
        let across = smoothstep(hw + 2.5, hw - 0.5, dphi);
        let along = smoothstep(lo - 0.03, lo + 0.01, up) * smoothstep(hi + 0.03, hi - 0.01, up);
        g *= 1.0 + (gain - 1.0) * across * along;
    }
    g
}

/// Dim rectangular ceiling panels (a 3 x 2 grid seen on the plane y = 1).
fn ceiling_add(d: [f32; 3]) -> f32 {
    if d[1] < 0.35 {
        return 0.0;
    }
    let (x, z) = (d[0] / d[1], d[2] / d[1]);
    let mut add = 0.0_f32;
    for cx in [-0.9_f32, 0.0, 0.9] {
        for cz in [-0.45_f32, 0.45] {
            let fx = smoothstep(0.33, 0.27, (x - cx).abs());
            let fz = smoothstep(0.24, 0.18, (z - cz).abs());
            add += fx * fz;
        }
    }
    0.85 * add * smoothstep(0.35, 0.5, d[1])
}

/// Softboxes as reflections see them: where the studio's are, smaller and a little dimmer, so a
/// mirror shows a crisp panel and rough metal a highlight that stays below white.
fn add_softboxes(d: [f32; 3], col: &mut [f32; 3]) {
    let key = smoothstep(0.935, 0.985, dot(d, norm(KEY_LIGHT_DIR)));
    let strip = smoothstep(0.93, 0.985, dot(d, norm([0.08, 0.20, 0.975])));
    let fill = smoothstep(0.86, 0.96, dot(d, norm([-0.78, 0.36, 0.51])));
    let rim = smoothstep(0.92, 0.98, dot(d, norm([-0.42, 0.54, -0.73])));
    let top = smoothstep(0.94, 0.99, d[1]);
    let add = [
        1.20 * key + 2.40 * strip + 0.95 * fill + 1.25 * rim + 0.90 * top,
        1.15 * key + 2.33 * strip + 1.02 * fill + 1.28 * rim + 0.90 * top,
        1.07 * key + 2.21 * strip + 1.14 * fill + 1.34 * rim + 0.94 * top,
    ];
    for c in 0..3 {
        col[c] += add[c];
    }
}

/// The studio as metals and glossy surfaces reflect it (see the module doc).
pub fn eval_reflection_env(dir: [f32; 3]) -> [f32; 3] {
    let d = norm(dir);
    let mut col = eval_studio_room(d);
    if d[1] < 0.0 {
        // The floor as the pictures show it (about 0.2 linear round the asset), brighter toward
        // the horizon, with broad soft patches, so a face that mirrors the floor shows a gradient
        // and not one dark tone.
        let up = d[1];
        let phi = d[2].atan2(d[0]);
        let near = smoothstep(-0.55, 0.0, up);
        let patches = 0.85 + 0.15 * (3.0 * phi + 1.1).cos() * (1.0 - near);
        let lum = (0.13 + 0.12 * near + 0.30 * near * near * near) * patches;
        let neg = smoothstep(0.76, 0.94, dot(d, norm([-0.74, -0.26, 0.62])));
        // A white bounce card low at the front, beside the negative fill: front faces seen from
        // the front left mirror the edge between the two, as chrome is shot in a studio.
        let phi_deg = phi.to_degrees();
        let card = smoothstep(14.0, 8.0, (phi_deg - 118.0).abs()) * smoothstep(-0.62, -0.5, up) * smoothstep(-0.06, -0.14, up);
        // A second, narrower card at the back left: what side faces mirror from the front left.
        let card2 = smoothstep(12.0, 7.0, (phi_deg + 60.0).abs()) * smoothstep(-0.6, -0.48, up) * smoothstep(-0.08, -0.16, up);
        let l = lum * (1.0 - 0.45 * neg) + 0.42 * card + 0.30 * card2;
        col = [l * 0.98, l, l * 1.03];
    }
    let g = wall_gain(d);
    let c = ceiling_add(d);
    for k in 0..3 {
        col[k] = col[k] * g + c;
    }
    add_softboxes(d, &mut col);
    col
}

/// Slice 32b: the white haze frosted glass adds over what it shows (was 0.28 + 0.48 (1 - clarity),
/// which turned a red liquid pink behind clarity 0.8): etched glass scatters mostly forward.
pub fn frosted_haze(clarity: f32) -> f32 {
    (0.06 + 0.22 * (1.0 - clarity)).clamp(0.06, 0.28)
}
