//! Slice 11b: clean cel shadows in the toon preview.
//!
//! The toon preview used the realistic renderer's 512-texel shadow map through a 3x3
//! nearest-texel PCF, whose result steps from texel to texel, and fed it straight into the cel
//! ramp. The ramp thresholds `N.L * shadow`, so the band edge fell at a different shadow level on
//! every surface, often in the filter's stepped tail: ragged, stair-stepped shadow edges under
//! roofs and shelves. Now the toon preview builds a finer map ([`TOON_SHADOW_MAP_SIZE`]), filters
//! it continuously ([`ShadowMap::sample_filtered`]) and bands the result at its half-way level
//! ([`toon_shadow_visibility`]), so every cast shadow has one clean edge where the occluder's
//! outline falls, whatever the surface's angle to the light.

use crate::math::Vec3;
use crate::pbr::ShadowMap;

/// Texels a side of the toon preview's key-light shadow map.
pub const TOON_SHADOW_MAP_SIZE: usize = 1024;
/// Box radius in texels of the toon shadow filter (a 5x5 box, bilinearly weighted).
pub const TOON_SHADOW_FILTER_RADIUS: usize = 2;

#[inline]
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Build the toon preview's shadow map.
pub fn toon_shadow_map(scene: &crate::scene::SceneMesh, frame: crate::render::SceneFrame, x_shifts: &[f64]) -> ShadowMap {
    ShadowMap::build_sized(scene, frame, x_shifts, TOON_SHADOW_MAP_SIZE)
}

/// Raw filtered key-light visibility at `wp` (0 shadowed, 1 lit), continuous across texels.
#[inline]
pub fn toon_shadow_raw(sm: &ShadowMap, wp: Vec3, n: [f32; 3]) -> f32 {
    sm.sample_filtered(wp, n, TOON_SHADOW_FILTER_RADIUS)
}

/// Banded key-light visibility for the cel ramp: the filtered visibility cut at its half-way
/// level with a narrow anti-aliasing ramp, so the shadow's edge is clean and in one place.
#[inline]
pub fn toon_shadow_visibility(sm: &ShadowMap, wp: Vec3, n: [f32; 3]) -> f32 {
    smoothstep(0.40, 0.60, toon_shadow_raw(sm, wp, n))
}
