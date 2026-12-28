//! Slice 11b: clear coats that fill the grain.
//!
//! Real lacquer and varnish fill a wood's open grain and leave a smooth glossy skin: the colour
//! and figure of the grain show through, the relief does not. `material.rs` flattens the base's
//! micro-normal under the film by [`LACQUER_GRAIN_FILL`] (lacquer) or [`VARNISH_GRAIN_FILL`]
//! (varnish, a thinner film); wear breaks through to the rough base on edges.
//!
//! The clearcoat lobe (`transparent::shade_pbr_linear_with_clearcoat`) reflects
//! [`coat_env`]: the same studio as `pbr::eval_studio_env` but as a gloss coat sees it, with a
//! dim room and small sharp-edged softbox panels, so a glossy coat shows crisp, clear highlights
//! from the studio light instead of a uniform pale veil (a large soft panel mirrored across a
//! whole flat tray reads as chalk, not gloss).

use crate::pbr::KEY_LIGHT_DIR;

/// Share of the base micro-normal's tilt removed under intact `lacquer` (1 = perfectly flat).
pub const LACQUER_GRAIN_FILL: f32 = 0.92;
/// Share of the base micro-normal's tilt removed under intact `varnish`.
pub const VARNISH_GRAIN_FILL: f32 = 0.60;
/// Share of the base layer's own studio reflection kept under an intact clear coat (the
/// coat-to-base interface reflects far less than air-to-base).
pub const UNDERCOAT_SPECULAR: f32 = 0.12;

#[inline]
fn norm(a: [f32; 3]) -> [f32; 3] {
    let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt().max(1e-6);
    [a[0] / l, a[1] / l, a[2] / l]
}

#[inline]
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn step_edge(lo: f32, hi: f32, x: f32) -> f32 {
    if hi <= lo {
        return if x >= hi { 1.0 } else { 0.0 };
    }
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A rectangular softbox centred on `centre`, `half_w` degrees wide either side (around the
/// vertical axis) and `half_h` degrees high either side, its edges softened by `soft_deg` (the
/// coat's roughness blur). Tall panels draw the long streak highlights of glass and lacquer.
#[inline]
fn panel(d: [f32; 3], centre: [f32; 3], half_w: f32, half_h: f32, soft_deg: f32) -> f32 {
    let c = norm(centre);
    if dot(d, c) <= 0.0 {
        return 0.0;
    }
    let el_d = d[1].clamp(-1.0, 1.0).asin().to_degrees();
    let el_c = c[1].clamp(-1.0, 1.0).asin().to_degrees();
    let mut daz = (d[0].atan2(d[2]) - c[0].atan2(c[2])).to_degrees();
    if daz > 180.0 {
        daz -= 360.0;
    } else if daz < -180.0 {
        daz += 360.0;
    }
    // Azimuth differences shrink towards the poles.
    let across = daz.abs() * el_d.to_radians().cos().abs();
    let sw = soft_deg.min(half_w * 0.9);
    let sh = soft_deg.min(half_h * 0.9);
    let mw = 1.0 - step_edge(half_w - sw, half_w + sw, across);
    let mh = 1.0 - step_edge(half_h - sh, half_h + sh, (el_d - el_c).abs());
    mw * mh
}

/// A round panel of angular radius `radius_deg` (the overhead light).
#[inline]
fn round_panel(d: [f32; 3], centre: [f32; 3], radius_deg: f32, soft_deg: f32) -> f32 {
    let ang = dot(d, norm(centre)).clamp(-1.0, 1.0).acos().to_degrees();
    let s = soft_deg.min(radius_deg * 0.9);
    1.0 - step_edge(radius_deg - s, radius_deg + s, ang)
}

/// Linear HDR radiance the clear coat reflects in direction `r` at coat roughness `rough`
/// (0.04 mirror-like to 0.5 satin).
pub fn coat_env(r: [f32; 3], rough: f32) -> [f32; 3] {
    let d = norm(r);
    let rough = rough.clamp(0.0, 0.5);
    // Roughness blurs panel edges: under a degree and a half at a fresh coat, 10 at satin.
    let soft = 0.6 + 18.0 * rough;
    let mut col = crate::pbr::eval_studio_room(d);
    // (direction, half width, half height in degrees, rgb strength): the studio of
    // `pbr::eval_studio_env` as tall key, fill and rim softboxes, a wide low front strip and a
    // round overhead light.
    let panels: [([f32; 3], f32, f32, [f32; 3]); 5] = [
        (KEY_LIGHT_DIR, 9.0, 20.0, [3.30, 3.15, 2.92]),
        ([0.08, 0.20, 0.975], 26.0, 7.0, [3.25, 3.16, 3.00]),
        ([-0.78, 0.36, 0.51], 7.0, 16.0, [1.15, 1.24, 1.38]),
        ([-0.42, 0.54, -0.73], 6.0, 16.0, [2.40, 2.45, 2.58]),
        ([0.0, 1.0, 0.0], 8.0, 0.0, [1.30, 1.30, 1.35]),
    ];
    for (dir, half_w, half_h, rgb) in panels {
        let m = if half_h > 0.0 {
            panel(d, dir, half_w, half_h, soft)
        } else {
            round_panel(d, dir, half_w, soft)
        };
        if m > 0.0 {
            // A blurred panel spreads the same light over a wider cone.
            let size = half_w.min(if half_h > 0.0 { half_h } else { half_w });
            let spread = (size / (size + soft * 0.5)).powi(2);
            let k = m * (0.35 + 0.65 * spread);
            col[0] += rgb[0] * k;
            col[1] += rgb[1] * k;
            col[2] += rgb[2] * k;
        }
    }
    col
}

/// How much of a `liquid`'s milky body scatter is kept at `clarity`: all of it below 0.45,
/// a little above 0.75 (a clear liquid shows what is behind it, tinted by depth).
#[inline]
pub fn liquid_cloudiness(clarity: f32) -> f32 {
    1.0 - 0.88 * step_edge(0.45, 0.75, clarity)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coat_env_is_dim_between_panels_and_bright_in_them() {
        // Straight at the rim panel: bright; 25 degrees away: the dim room.
        let rim = norm([-0.42, 0.54, -0.73]);
        let inside = coat_env(rim, 0.05);
        assert!(inside[1] > 2.0, "{inside:?}");
        let off = norm([-0.42 + 0.45, 0.54, -0.73]);
        let outside = coat_env(off, 0.05);
        assert!(outside[1] < 0.3, "{outside:?}");
    }
}
