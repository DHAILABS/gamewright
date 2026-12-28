//! Slice 38, item 2: glass and liquids in the dial pipeline's renders.
//!
//! The dial pipeline (every turned look) drew transparent triangles as opaque surfaces, so clear
//! glass, whose base colour is a pale tint, read as white ceramic (the potion bottles and the
//! display case in `gritty` and `weathered_realistic`). Now its pass A sets transparent triangles
//! aside ([`GlassTri`]); after the opaque surfaces and outlines they are rasterised into per-pixel
//! fragments, sorted far to near ([`crate::oit::sort_far_to_near`]) and composited over what is
//! behind them with the same transmission, Fresnel and tint as the realistic renderer
//! ([`shade_transparent_linear`]), cross-faded toward a plain alpha blend of the baked colour as
//! the look's `light` dial goes to 1 (unlit looks). Scenes without transparent materials take
//! none of this, so their renders stay the same to the byte.

use crate::math::{linear_to_srgb, Vec3};
use crate::pbr::{aces_filmic_rgb, PbrCam, ShadowMap, StudioIbl, KEY_LIGHT_DIR};
use crate::scene::SceneMesh;
use crate::bake::PbrTextureSet;
use crate::transparent::{shade_transparent_linear, OpticalMaterialProps};

/// A transparent triangle set aside by the dial renderer's pass A.
pub struct GlassTri {
    pub mi: usize,
    pub ti: usize,
    pub world: [Vec3; 3],
    pub p: [(f64, f64, f64, f64); 3],
    pub inv_area: f64,
    pub is_backface: bool,
    pub lod: f32,
    pub bbox: [usize; 4],
    /// A piece of the triangle cut at an inside view's near plane (slice 38, item 4).
    pub piece: Option<crate::near_clip::Piece>,
}

#[inline]
fn srgb_to_linear(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Inverse of the Narkowicz ACES curve on `[0, 0.995]` (as the realistic renderer's).
#[inline]
fn inv_aces(y: f32) -> f32 {
    let y = y.clamp(0.0, 0.995);
    let a = 2.51 - 2.43 * y;
    let b = 0.03 - 0.59 * y;
    let c = -0.14 * y;
    let disc = (b * b - 4.0 * a * c).max(0.0);
    ((-b + disc.sqrt()) / (2.0 * a)).max(0.0)
}

#[inline]
fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 1e-12 {
        [v[0] / l, v[1] / l, v[2] / l]
    } else {
        [0.0, 1.0, 0.0]
    }
}

/// Is triangle `ti` of mesh `mi` glass, frosted glass or liquid?
pub fn tri_is_transparent(scene: &SceneMesh, mi: usize, ti: usize) -> bool {
    scene.meshes[mi]
        .triangle_material(ti)
        .is_some_and(|m| m.is_transparent())
}

/// Visit every covered pixel of `t` in front of `fb_z`: `(pixel index, depth, b0, b1, b2)`.
fn for_each_fragment(
    t: &GlassTri,
    rw: usize,
    fb_z: &[f64],
    cut_y: Option<f64>,
    mut f: impl FnMut(usize, f64, f64, f64, f64),
) {
    let [p0, p1, p2] = t.p;
    let [min_x, max_x, min_y, max_y] = t.bbox;
    for py in min_y..=max_y {
        let sy = py as f64 + 0.5;
        for px in min_x..=max_x {
            let sx = px as f64 + 0.5;
            let w0 = ((p1.0 - sx) * (p2.1 - sy) - (p2.0 - sx) * (p1.1 - sy)) * t.inv_area;
            let w1 = ((p2.0 - sx) * (p0.1 - sy) - (p0.0 - sx) * (p2.1 - sy)) * t.inv_area;
            let w2 = 1.0 - w0 - w1;
            if w0 < -1e-6 || w1 < -1e-6 || w2 < -1e-6 {
                continue;
            }
            let inv_w = w0 * p0.3 + w1 * p1.3 + w2 * p2.3;
            if inv_w <= 1e-12 {
                continue;
            }
            let b0 = (w0 * p0.3) / inv_w;
            let b1 = (w1 * p1.3) / inv_w;
            let b2 = (w2 * p2.3) / inv_w;
            let cz = b0 * p0.2 + b1 * p1.2 + b2 * p2.2;
            let idx = py * rw + px;
            if cz >= fb_z[idx] {
                continue;
            }
            if let Some(cy) = cut_y {
                if t.world[0].y * b0 + t.world[1].y * b1 + t.world[2].y * b2 > cy {
                    continue;
                }
            }
            f(idx, cz, b0, b1, b2);
        }
    }
}

/// The nearest transparent depth at each pixel (infinity where none), so outlines drawn after
/// the opaque pass stay hidden behind glass as they are behind any surface.
pub fn nearest_glass_depth(
    tris: &[GlassTri],
    rw: usize,
    rh: usize,
    fb_z: &[f64],
    cut_y: Option<f64>,
) -> Vec<f64> {
    let mut z = vec![f64::INFINITY; rw * rh];
    for t in tris {
        for_each_fragment(t, rw, fb_z, cut_y, |idx, cz, _, _, _| {
            if cz < z[idx] {
                z[idx] = cz;
            }
        });
    }
    z
}

/// Composite the transparent triangles over `fb_rgb` (sRGB, display-referred). Pixels that only
/// glass covers join the foreground (`fb_part` takes the glass part) so `look_measured` and part
/// visibility count them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn composite_glass(
    scene: &SceneMesh,
    pbr: &PbrTextureSet,
    light_dial: f32,
    tris: &[GlassTri],
    cam: &PbrCam,
    rw: usize,
    rh: usize,
    fb_rgb: &mut [f32],
    fb_z: &[f64],
    fb_part: &mut [i32],
    cut_y: Option<f64>,
    shadow_map: Option<&ShadowMap>,
    ibl: &StudioIbl,
) {
    if tris.is_empty() {
        return;
    }
    let n_px = rw * rh;
    let mut frags: Vec<crate::oit::Frag> = Vec::new();
    for (i, t) in tris.iter().enumerate() {
        for_each_fragment(t, rw, fb_z, cut_y, |idx, cz, b0, b1, _| {
            frags.push(crate::oit::Frag {
                idx: idx as u32,
                tri: i as u32,
                depth: cz,
                b0: b0 as f32,
                b1: b1 as f32,
            });
        });
    }
    let props: Vec<OpticalMaterialProps> = tris
        .iter()
        .map(|t| {
            let thick = pbr.part_thickness_m.get(t.mi).copied().unwrap_or(0.01);
            let m = scene.meshes[t.mi]
                .triangle_material(t.ti)
                .expect("glass triangles have a material");
            OpticalMaterialProps::from_material(m, thick)
        })
        .collect();
    let light_d = light_dial.clamp(0.0, 1.0);
    let key = normalize3(KEY_LIGHT_DIR);
    let layers = crate::oit::sort_far_to_near(&mut frags, n_px);
    for layer in &layers {
        for &fi in layer {
            let fr = frags[fi as usize];
            let t = &tris[fr.tri as usize];
            let pr = props[fr.tri as usize];
            let idx = fr.idx as usize;
            let pb0 = fr.b0 as f64;
            let pb1 = fr.b1 as f64;
            let pb2 = 1.0 - pb0 - pb1;
            let wp = Vec3::new(
                t.world[0].x * pb0 + t.world[1].x * pb1 + t.world[2].x * pb2,
                t.world[0].y * pb0 + t.world[1].y * pb1 + t.world[2].y * pb2,
                t.world[0].z * pb0 + t.world[1].z * pb1 + t.world[2].z * pb2,
            );
            let [b0, b1, b2] = match t.piece {
                None => [pb0, pb1, pb2],
                Some(pc) => crate::near_clip::compose(&pc, [pb0, pb1, pb2]),
            };
            let auv = pbr.layout.atlas_uvs[t.mi][t.ti];
            let u = auv[0][0] * b0 + auv[1][0] * b1 + auv[2][0] * b2;
            let v = auv[0][1] * b0 + auv[1][1] * b1 + auv[2][1] * b2;
            let bc = pbr.base_color_mips.sample_trilinear(u, v, t.lod);
            let orm = pbr.orm_mips.sample_trilinear(u, v, t.lod);
            let tri = &scene.meshes[t.mi].triangles[t.ti];
            let mut n = normalize3([
                (tri.v_normals[0].x * b0 + tri.v_normals[1].x * b1 + tri.v_normals[2].x * b2) as f32,
                (tri.v_normals[0].y * b0 + tri.v_normals[1].y * b1 + tri.v_normals[2].y * b2) as f32,
                (tri.v_normals[0].z * b0 + tri.v_normals[1].z * b1 + tri.v_normals[2].z * b2) as f32,
            ]);
            if t.is_backface {
                n = [-n[0], -n[1], -n[2]];
            }
            let view = if cam.is_ortho {
                [-cam.forward.x as f32, -cam.forward.y as f32, -cam.forward.z as f32]
            } else {
                let d = cam.eye.sub(wp).normalize();
                [d.x as f32, d.y as f32, d.z as f32]
            };
            let p3 = idx * 3;
            let bg_srgb = [fb_rgb[p3], fb_rgb[p3 + 1], fb_rgb[p3 + 2]];
            let bg_lin = [
                inv_aces(srgb_to_linear(bg_srgb[0])),
                inv_aces(srgb_to_linear(bg_srgb[1])),
                inv_aces(srgb_to_linear(bg_srgb[2])),
            ];
            let lit_side = n[0] * key[0] + n[1] * key[1] + n[2] * key[2] > 0.0;
            let sh = if lit_side {
                shadow_map.map_or(1.0, |sm| sm.sample_pcf(wp, n))
            } else {
                1.0
            };
            let lin = shade_transparent_linear(
                bc,
                orm[1],
                pr,
                n,
                view,
                bg_lin,
                [sh, sh, sh],
                t.is_backface,
                ibl,
            );
            let mapped = aces_filmic_rgb(lin);
            let alpha = pr.fallback_alpha.clamp(0.0, 1.0);
            let mut out = [0.0_f32; 3];
            for c in 0..3 {
                let lit = linear_to_srgb(mapped[c]);
                let unlit = bg_srgb[c] * (1.0 - alpha) + linear_to_srgb(bc[c]) * alpha;
                out[c] = lit + (unlit - lit) * light_d;
            }
            fb_rgb[p3] = out[0];
            fb_rgb[p3 + 1] = out[1];
            fb_rgb[p3 + 2] = out[2];
            if fb_part[idx] < 0 {
                fb_part[idx] = t.mi as i32;
            }
        }
    }
}
