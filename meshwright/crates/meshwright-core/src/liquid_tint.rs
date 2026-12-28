//! Slice 23b: a clear liquid's tint reads as the liquid's own colour, deeper where it is thicker.
//!
//! Since slice 11b a clear liquid (clarity above about 0.6) shows what is behind it, which is
//! right, but its Beer-Lambert tint was set by an attenuation distance that grows with clarity,
//! and every channel also lost a flat share to `clarity`. Clear amber oil in a lamp font then
//! read grey and smoky, with little amber. Now, for the clear part of the clarity range:
//!
//! - the tint is the colour seen through the liquid at its reference depth (its thickness face
//!   on, front and back together, `REFERENCE_PATH` thicknesses): white light through it comes out
//!   as the tint, so red passes an amber oil almost whole and blue is held back;
//! - the front face's path is longest face on, where a convex body of liquid is thickest, and
//!   shortest at its silhouette, so the colour deepens towards the middle;
//! - the flat grey loss is nearly gone (a clear liquid hardly scatters).
//!
//! Cloudy liquids (clarity below 0.45) keep the earlier transmission; between 0.45 and 0.75 the
//! two blend with the same smooth step slice 11b uses for the milky scatter.

/// Front and back face paths together at the reference depth, in thicknesses (1.0 + 0.55).
pub const REFERENCE_PATH: f32 = 1.0;

fn step_edge(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How clear a liquid is for this model: 0 at clarity 0.45 and below, 1 at 0.75 and above.
pub fn clear_weight(clarity: f32) -> f32 {
    step_edge(0.45, 0.75, clarity)
}

/// Transmission of one face of a clear liquid (per channel, before Fresnel).
pub fn clear_liquid_transmission(base_color: [f32; 3], clarity: f32, ndotv: f32, is_backface: bool) -> [f32; 3] {
    let path = if is_backface { 0.55 } else { 0.4 + 0.6 * ndotv.clamp(0.0, 1.0) };
    let exponent = path / REFERENCE_PATH;
    let loss = 0.93 + 0.07 * clarity.clamp(0.0, 1.0);
    let mut out = [0.0_f32; 3];
    for c in 0..3 {
        let ch = base_color[c].clamp(0.02, 0.995);
        out[c] = (ch.powf(exponent) * loss).clamp(0.02, 0.97);
    }
    out
}

/// A clear liquid's own faint colour: light from the room bent into the body by its curved surface
/// (a font acts as a lens), tinted as if it had crossed the body twice, so the liquid reads amber
/// even against a dark background. Small (a clear liquid in front of black stays dark) and only
/// on front faces. `irradiance` is the studio light arriving at the surface.
pub fn clear_liquid_body(base_color: [f32; 3], clarity: f32, irradiance: [f32; 3], is_backface: bool) -> [f32; 3] {
    let w = clear_weight(clarity);
    if w <= 0.0 || is_backface {
        return [0.0; 3];
    }
    let irr = (irradiance[0] * 0.2126 + irradiance[1] * 0.7152 + irradiance[2] * 0.0722).max(0.0);
    let mut out = [0.0_f32; 3];
    for c in 0..3 {
        let ch = base_color[c].clamp(0.02, 0.995);
        out[c] = BODY_GLOW * w * irr * ch * ch;
    }
    out
}

/// Strength of [`clear_liquid_body`].
pub const BODY_GLOW: f32 = 0.12;

/// The earlier transmission `old`, blended towards the clear model by how clear the liquid is.
pub fn liquid_transmission(old: [f32; 3], base_color: [f32; 3], clarity: f32, ndotv: f32, is_backface: bool) -> [f32; 3] {
    let w = clear_weight(clarity);
    if w <= 0.0 {
        return old;
    }
    let clear = clear_liquid_transmission(base_color, clarity, ndotv, is_backface);
    [
        old[0] + (clear[0] - old[0]) * w,
        old[1] + (clear[1] - old[1]) * w,
        old[2] + (clear[2] - old[2]) * w,
    ]
}
