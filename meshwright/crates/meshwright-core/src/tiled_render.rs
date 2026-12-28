//! Software rasteriser for `materials="tiled"` assets (painted and realistic, with overlay).

use std::time::Instant;

use crate::checks::FarMetrics;
use crate::glow::apply_bloom_hdr;
use crate::math::{linear_to_srgb, Vec3};
use crate::pbr::{
    aces_filmic_rgb, blit_image, draw_badge_label, draw_label_rgb, draw_rect_border,
    shade_pbr_pixel_hdr, GroundContactGrid, PbrCam, PbrCameraKind, ShadowMap, StudioIbl,
};
use crate::render::{
    render_far_column_tiles, render_parts_tile, BesideConfig, RenderMode, RenderedImage,
    SceneFrame, SheetRenderOutput, SoftwareRenderer, TileKind,
};
use crate::scene::SceneMesh;
use crate::tiled::TiledTextureSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TiledRenderChannel {
    Shaded,
    OverlayOnly,
    BaseTileOnly,
}

#[inline]
fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len > 1e-6 {
        [v[0] / len, v[1] / len, v[2] / len]
    } else {
        [0.0, 1.0, 0.0]
    }
}

#[inline]
fn smoothstep_f32(e0: f32, e1: f32, x: f32) -> f32 {
    if (e1 - e0).abs() < 1e-6 {
        return if x >= e1 { 1.0 } else { 0.0 };
    }
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn compute_lod(du_dx: f64, dv_dx: f64, du_dy: f64, dv_dy: f64, tex_w: f64, tex_h: f64) -> f32 {
    let lx = (du_dx * tex_w).hypot(dv_dx * tex_h);
    let ly = (du_dy * tex_w).hypot(dv_dy * tex_h);
    let rho = lx.max(ly);
    if rho > 1.0 && rho.is_finite() {
        (rho.log2() as f32).clamp(0.0, 12.0)
    } else {
        0.0
    }
}

/// Render one view of a `TiledTextureSet` at `width x height` with `supersample` (1 or 2).
#[allow(clippy::too_many_arguments)]
pub fn render_tiled_view(
    scene: &SceneMesh,
    tiled: &TiledTextureSet,
    frame: SceneFrame,
    cam_kind: PbrCameraKind,
    width: u32,
    height: u32,
    supersample: u32,
    channel: TiledRenderChannel,
    cut_y: Option<f64>,
    x_shifts: &[f64],
    visible_out: Option<&mut [bool]>,
) -> RenderedImage {
    let ibl = StudioIbl::global();
    let use_shadows = channel == TiledRenderChannel::Shaded && (!tiled.is_painted || tiled.lit);
    let shadow_map = if use_shadows {
        Some(ShadowMap::build(scene, frame, x_shifts))
    } else {
        None
    };

    let ss = supersample.clamp(1, 2) as usize;
    let rw = (width as usize) * ss;
    let rh = (height as usize) * ss;
    let aspect = (width as f64) / (height as f64);
    let cam = PbrCam::from_kind(frame, cam_kind, aspect);
    let is_ortho_side = matches!(cam_kind, PbrCameraKind::OrthoFront | PbrCameraKind::OrthoLeft);
    let own_floor = crate::focus_view::own_ground_floor(scene);
    let floor_y = own_floor.unwrap_or(0.0);
    let has_sunk = scene.bounds.min.y < -0.005 && own_floor.is_none();
    let ground_contact = if !is_ortho_side && shadow_map.is_some() {
        Some(GroundContactGrid::build(scene, x_shifts, frame.radius))
    } else {
        None
    };

    // Framebuffer stores sRGB [0, 1] directly — identical to `pbr.rs::render_atlas_view_internal`
    // so atlas and tiled renders share pixel-identical backdrop, ground plane, and tone mapping.
    let mut fb_rgb = vec![0.0_f32; rw * rh * 3];
    let use_glow_bloom = channel == TiledRenderChannel::Shaded && scene.has_glow();
    let mut fb_glow = if use_glow_bloom {
        vec![[0.0_f32; 3]; rw * rh]
    } else {
        Vec::new()
    };
    let mut fb_z = vec![f64::INFINITY; rw * rh];
    let mut fb_part = vec![-1_i32; rw * rh];

    // 1. Background & y=0 ground plane (matching `pbr.rs::render_atlas_view_internal` exactly).
    for py in 0..rh {
        let v_frac = (py as f32) / (rh as f32);
        let bg_l = 0.56 - 0.14 * v_frac;
        let bg_col = [bg_l * 0.99, bg_l, bg_l * 1.02];
        for px in 0..rw {
            let idx = py * rw + px;
            let mut col = bg_col;
            let mut depth_out = f64::INFINITY;
            if !is_ortho_side {
                let (ro, rd) =
                    cam.pixel_ray(px as f64 + 0.5, py as f64 + 0.5, rw as f64, rh as f64);
                if rd.y < -1e-6 {
                    let t = (floor_y - ro.y) / rd.y;
                    if t > 0.0 {
                        let gp = ro.add(rd.scale(t));
                        let dist = gp
                            .sub(Vec3::new(frame.target.x, floor_y, frame.target.z))
                            .length();
                        let fade = (1.0
                            - smoothstep_f32(
                                (frame.radius * 1.4) as f32,
                                (frame.radius * 3.6) as f32,
                                dist as f32,
                            ))
                        .clamp(0.0, 1.0);
                        if fade > 1e-3 {
                            if has_sunk {
                                let cz_g = gp.sub(cam.eye).dot(cam.forward);
                                if cz_g > cam.near {
                                    depth_out = cz_g + 0.0005;
                                }
                            }
                            let mut floor_col = if has_sunk {
                                let gn = crate::material::world_fbm_3d(
                                    [gp.x, 0.0, gp.z],
                                    10.0,
                                    2,
                                    None,
                                    0x6700_0D11,
                                ) as f32;
                                let g_var = 0.96 + 0.08 * (gn - 0.5);
                                [0.485 * g_var, 0.480 * g_var, 0.468 * g_var]
                            } else {
                                [0.50_f32, 0.505, 0.515]
                            };
                            if let Some(ref sm) = shadow_map {
                                let occ = ground_contact
                                    .as_ref()
                                    .map_or(0.0, |gc| gc.sample(gp.x, gp.z));
                                let contact_strength = if has_sunk { 0.26_f32 } else { 0.34_f32 };
                                let contact_floor = if has_sunk { 0.68_f32 } else { 0.38_f32 };
                                let contact = (1.0 - contact_strength * occ).clamp(contact_floor, 1.0);
                                let mul_floor = if has_sunk { 0.38_f32 } else { 0.24_f32 };
                                let sh = sm.sample_pcf(gp, [0.0, 1.0, 0.0]);
                                let shadow_mul = 0.54 + 0.46 * sh;
                                let mul = (shadow_mul * contact).clamp(mul_floor, 1.0);
                                floor_col[0] *= mul;
                                floor_col[1] *= mul;
                                floor_col[2] *= mul;
                            }
                            for c in 0..3 {
                                col[c] = bg_col[c] + (floor_col[c] - bg_col[c]) * fade;
                            }
                        }
                    }
                }
            }
            let p3 = idx * 3;
            fb_rgb[p3] = col[0];
            fb_rgb[p3 + 1] = col[1];
            fb_rgb[p3 + 2] = col[2];
            fb_z[idx] = depth_out;
        }
    }

    let do_clip_near = !cam.is_ortho && crate::focus_view::clips_near();
    let clip_near_z = cam.near.max(0.02);

    // 2. Rasterize all scene triangles across all x_shifts (for tiled kit previews).
    let rw_f = rw as f64;
    let rh_f = rh as f64;
    let p_ld = scene.painted.light_dir.normalize();
    let painted_l = normalize3([p_ld.x as f32, p_ld.y as f32, p_ld.z as f32]);

    let clip_tri_near = |v: [Vec3; 3],
                         n: [Vec3; 3],
                         uv0: [[f64; 2]; 3],
                         uv1: [[f64; 2]; 3],
                         tan: [[f32; 4]; 3],
                         vc: [[f32; 3]; 3]|
     -> Vec<(
        [Vec3; 3],
        [Vec3; 3],
        [[f64; 2]; 3],
        [[f64; 2]; 3],
        [[f32; 4]; 3],
        [[f32; 3]; 3],
    )> {
        let d = [
            v[0].sub(cam.eye).dot(cam.forward) - clip_near_z,
            v[1].sub(cam.eye).dot(cam.forward) - clip_near_z,
            v[2].sub(cam.eye).dot(cam.forward) - clip_near_z,
        ];
        if d[0] >= 0.0 && d[1] >= 0.0 && d[2] >= 0.0 {
            return vec![(v, n, uv0, uv1, tan, vc)];
        }
        if d[0] < 0.0 && d[1] < 0.0 && d[2] < 0.0 {
            return Vec::new();
        }
        #[derive(Clone, Copy)]
        struct ClipV {
            v: Vec3,
            n: Vec3,
            uv0: [f64; 2],
            uv1: [f64; 2],
            tan: [f32; 4],
            vc: [f32; 3],
            d: f64,
        }
        let lerp_cv = |a: ClipV, b: ClipV| -> ClipV {
            let t = (a.d / (a.d - b.d)).clamp(0.0, 1.0);
            let tf = t as f32;
            ClipV {
                v: a.v.add(b.v.sub(a.v).scale(t)),
                n: a.n.add(b.n.sub(a.n).scale(t)).normalize(),
                uv0: [
                    a.uv0[0] + (b.uv0[0] - a.uv0[0]) * t,
                    a.uv0[1] + (b.uv0[1] - a.uv0[1]) * t,
                ],
                uv1: [
                    a.uv1[0] + (b.uv1[0] - a.uv1[0]) * t,
                    a.uv1[1] + (b.uv1[1] - a.uv1[1]) * t,
                ],
                tan: [
                    a.tan[0] + (b.tan[0] - a.tan[0]) * tf,
                    a.tan[1] + (b.tan[1] - a.tan[1]) * tf,
                    a.tan[2] + (b.tan[2] - a.tan[2]) * tf,
                    a.tan[3],
                ],
                vc: [
                    a.vc[0] + (b.vc[0] - a.vc[0]) * tf,
                    a.vc[1] + (b.vc[1] - a.vc[1]) * tf,
                    a.vc[2] + (b.vc[2] - a.vc[2]) * tf,
                ],
                d: 0.0,
            }
        };
        let inp = [0, 1, 2].map(|i| ClipV {
            v: v[i],
            n: n[i],
            uv0: uv0[i],
            uv1: uv1[i],
            tan: tan[i],
            vc: vc[i],
            d: d[i],
        });
        let mut poly: Vec<ClipV> = Vec::with_capacity(4);
        for i in 0..3 {
            let a = inp[i];
            let b = inp[(i + 1) % 3];
            let a_in = a.d >= 0.0;
            let b_in = b.d >= 0.0;
            if a_in {
                poly.push(a);
                if !b_in {
                    poly.push(lerp_cv(a, b));
                }
            } else if b_in {
                poly.push(lerp_cv(a, b));
            }
        }
        let mut out = Vec::new();
        for i in 1..poly.len().saturating_sub(1) {
            let p0 = poly[0];
            let p1 = poly[i];
            let p2 = poly[i + 1];
            out.push((
                [p0.v, p1.v, p2.v],
                [p0.n, p1.n, p2.n],
                [p0.uv0, p1.uv0, p2.uv0],
                [p0.uv1, p1.uv1, p2.uv1],
                [p0.tan, p1.tan, p2.tan],
                [p0.vc, p1.vc, p2.vc],
            ));
        }
        out
    };

    for &dx_shift in x_shifts {
        let shift_v = Vec3::new(dx_shift, 0.0, 0.0);
        for (mi, pm) in scene.meshes.iter().enumerate() {
            let tri_tids = &tiled.tri_tile_idx[mi];
            let tri_uv0s = &tiled.tile_uvs[mi];
            let tri_tans = &tiled.tangents[mi];
            let tri_vcs = &tiled.vertex_colors[mi];
            let ov_uv1s = tiled.overlay.as_ref().map(|o| o.layout.atlas_uvs[mi].as_slice());

            for (ti, tri) in pm.triangles.iter().enumerate() {
                if let Some(cy) = cut_y {
                    if tri.v[0].y > cy && tri.v[1].y > cy && tri.v[2].y > cy {
                        continue;
                    }
                }

                let raw_v = [
                    tri.v[0].add(shift_v),
                    tri.v[1].add(shift_v),
                    tri.v[2].add(shift_v),
                ];
                let raw_n = if pm.is_smooth {
                    tri.v_normals
                } else {
                    [tri.normal, tri.normal, tri.normal]
                };
                let raw_uv0 = tri_uv0s[ti];
                let raw_uv1 = ov_uv1s.map_or([[0.0, 0.0]; 3], |u| u[ti]);
                let raw_tans = tri_tans[ti];
                let raw_vc = tri_vcs[ti];

                let sub_tris = if do_clip_near {
                    clip_tri_near(raw_v, raw_n, raw_uv0, raw_uv1, raw_tans, raw_vc)
                } else {
                    vec![(raw_v, raw_n, raw_uv0, raw_uv1, raw_tans, raw_vc)]
                };

                for ([v0, v1, v2], [n0, n1, n2], uv0, uv1, tans, vc) in sub_tris {

                let Some(p0) = cam.project(v0, rw_f, rh_f) else {
                    continue;
                };
                let Some(p1) = cam.project(v1, rw_f, rh_f) else {
                    continue;
                };
                let Some(p2) = cam.project(v2, rw_f, rh_f) else {
                    continue;
                };

                let area = (p1.0 - p0.0) * (p2.1 - p0.1) - (p2.0 - p0.0) * (p1.1 - p0.1);
                if area.abs() < 1e-6 {
                    continue;
                }
                let tile = &tiled.tiles[tri_tids[ti]];
                // Back-face cull opaque single-sided triangles (screen Y grows downward: front faces have area < 0).
                if area > 0.0 && !tile.is_cutout && !tile.is_transparent {
                    continue;
                }

                let min_x = p0.0.min(p1.0).min(p2.0).floor().max(0.0) as usize;
                let max_x = p0.0.max(p1.0).max(p2.0).ceil().min(rw_f - 1.0) as usize;
                let min_y = p0.1.min(p1.1).min(p2.1).floor().max(0.0) as usize;
                let max_y = p0.1.max(p1.1).max(p2.1).ceil().min(rh_f - 1.0) as usize;
                if min_x > max_x || min_y > max_y {
                    continue;
                }

                let inv_area = 1.0 / area;

                // Perspective-correct weights (1/cz) for perspective cameras, 1.0 for ortho.
                let inv_w0 = if cam.is_ortho { 1.0 } else { p0.3 };
                let inv_w1 = if cam.is_ortho { 1.0 } else { p1.3 };
                let inv_w2 = if cam.is_ortho { 1.0 } else { p2.3 };

                // Approximate screen-space UV derivatives at triangle centroid for trilinear mip LOD.
                let e01_x = p1.0 - p0.0;
                let e01_y = p1.1 - p0.1;
                let e02_x = p2.0 - p0.0;
                let e02_y = p2.1 - p0.1;
                let db1_dx = -e02_y * inv_area;
                let db2_dx = e01_y * inv_area;
                let db1_dy = e02_x * inv_area;
                let db2_dy = -e01_x * inv_area;
                let du0_dx = db1_dx * (uv0[1][0] - uv0[0][0]) + db2_dx * (uv0[2][0] - uv0[0][0]);
                let dv0_dx = db1_dx * (uv0[1][1] - uv0[0][1]) + db2_dx * (uv0[2][1] - uv0[0][1]);
                let du0_dy = db1_dy * (uv0[1][0] - uv0[0][0]) + db2_dy * (uv0[2][0] - uv0[0][0]);
                let dv0_dy = db1_dy * (uv0[1][1] - uv0[0][1]) + db2_dy * (uv0[2][1] - uv0[0][1]);
                let lod0 = compute_lod(
                    du0_dx,
                    dv0_dx,
                    du0_dy,
                    dv0_dy,
                    tile.px_w as f64,
                    tile.px_h as f64,
                );
                let lod1 = if let Some(ref ov) = tiled.overlay {
                    let du1_dx =
                        db1_dx * (uv1[1][0] - uv1[0][0]) + db2_dx * (uv1[2][0] - uv1[0][0]);
                    let dv1_dx =
                        db1_dx * (uv1[1][1] - uv1[0][1]) + db2_dx * (uv1[2][1] - uv1[0][1]);
                    let du1_dy =
                        db1_dy * (uv1[1][0] - uv1[0][0]) + db2_dy * (uv1[2][0] - uv1[0][0]);
                    let dv1_dy =
                        db1_dy * (uv1[1][1] - uv1[0][1]) + db2_dy * (uv1[2][1] - uv1[0][1]);
                    compute_lod(
                        du1_dx,
                        dv1_dx,
                        du1_dy,
                        dv1_dy,
                        ov.size as f64,
                        ov.size as f64,
                    )
                } else {
                    0.0
                };

                let flip_n = if area > 0.0 { -1.0_f32 } else { 1.0_f32 };

                for py in min_y..=max_y {
                    let cy_px = py as f64 + 0.5;
                    let row_off = py * rw;
                    for px in min_x..=max_x {
                        let cx_px = px as f64 + 0.5;
                        let w0_s = ((p1.0 - cx_px) * (p2.1 - cy_px)
                            - (p2.0 - cx_px) * (p1.1 - cy_px))
                            * inv_area;
                        let w1_s = ((p2.0 - cx_px) * (p0.1 - cy_px)
                            - (p0.0 - cx_px) * (p2.1 - cy_px))
                            * inv_area;
                        let w2_s = 1.0 - w0_s - w1_s;
                        if w0_s < -1e-5 || w1_s < -1e-5 || w2_s < -1e-5 {
                            continue;
                        }

                        let pw0 = w0_s * inv_w0;
                        let pw1 = w1_s * inv_w1;
                        let pw2 = w2_s * inv_w2;
                        let pw_sum = pw0 + pw1 + pw2;
                        if pw_sum <= 1e-12 {
                            continue;
                        }
                        let inv_pw = 1.0 / pw_sum;
                        let b0 = pw0 * inv_pw;
                        let b1 = pw1 * inv_pw;
                        let b2 = pw2 * inv_pw;

                        let z = b0 * p0.2 + b1 * p1.2 + b2 * p2.2;
                        let idx = row_off + px;
                        if z >= fb_z[idx] {
                            continue;
                        }

                        let wp = Vec3::new(
                            v0.x * b0 + v1.x * b1 + v2.x * b2,
                            v0.y * b0 + v1.y * b1 + v2.y * b2,
                            v0.z * b0 + v1.z * b1 + v2.z * b2,
                        );
                        if let Some(cy) = cut_y {
                            if wp.y > cy {
                                continue;
                            }
                        }

                        let u0 = uv0[0][0] * b0 + uv0[1][0] * b1 + uv0[2][0] * b2;
                        let v0_c = uv0[0][1] * b0 + uv0[1][1] * b1 + uv0[2][1] * b2;

                        if let Some(ref amips) = tile.alpha_mips {
                            if amips.sample_trilinear_repeat(u0, v0_c, lod0) < 0.5 {
                                continue;
                            }
                        }

                        let u1 = uv1[0][0] * b0 + uv1[1][0] * b1 + uv1[2][0] * b2;
                        let v1_c = uv1[0][1] * b0 + uv1[1][1] * b1 + uv1[2][1] * b2;

                        fb_z[idx] = z;
                        if dx_shift == 0.0 {
                            fb_part[idx] = mi as i32;
                        }

                        let mut base_lin = tile.base_color_mips.sample_trilinear_repeat(u0, v0_c, lod0);
                        let vc_lin = [
                            (vc[0][0] * b0 as f32 + vc[1][0] * b1 as f32 + vc[2][0] * b2 as f32)
                                .clamp(0.0, 1.0),
                            (vc[0][1] * b0 as f32 + vc[1][1] * b1 as f32 + vc[2][1] * b2 as f32)
                                .clamp(0.0, 1.0),
                            (vc[0][2] * b0 as f32 + vc[1][2] * b1 as f32 + vc[2][2] * b2 as f32)
                                .clamp(0.0, 1.0),
                        ];
                        let mut ov_mul = [1.0_f32, 1.0, 1.0];
                        let mut ov_ao = 1.0_f32;
                        let mut ov_includes_occ = false;
                        if let Some(ref ov) = tiled.overlay {
                            let ov_s = ov.overlay_mips.sample_trilinear(u1, v1_c, lod1);
                            ov_mul = [ov_s[0] * 2.0, ov_s[1] * 2.0, ov_s[2] * 2.0];
                            ov_ao = ov.occlusion_mips.sample_trilinear(u1, v1_c, lod1)[0]
                                .clamp(0.05, 1.0);
                            ov_includes_occ = ov.includes_occlusion;
                        }

                        let final_rgb = match channel {
                            TiledRenderChannel::OverlayOnly => {
                                // Show the overlay alone directly on neutral mid-grey (0.5 linear * 2 * ov = ov).
                                [
                                    (ov_mul[0] * 0.5).clamp(0.0, 1.0),
                                    (ov_mul[1] * 0.5).clamp(0.0, 1.0),
                                    (ov_mul[2] * 0.5).clamp(0.0, 1.0),
                                ]
                            }
                            TiledRenderChannel::BaseTileOnly => base_lin,
                            TiledRenderChannel::Shaded => {
                                base_lin = [
                                    (base_lin[0] * vc_lin[0] * ov_mul[0]).clamp(0.0, 1.0),
                                    (base_lin[1] * vc_lin[1] * ov_mul[1]).clamp(0.0, 1.0),
                                    (base_lin[2] * vc_lin[2] * ov_mul[2]).clamp(0.0, 1.0),
                                ];

                                // Interpolate geometric normal + MikkTSpace tangent -> world normal from normal tile.
                                let ng = normalize3([
                                    (n0.x * b0 + n1.x * b1 + n2.x * b2) as f32 * flip_n,
                                    (n0.y * b0 + n1.y * b1 + n2.y * b2) as f32 * flip_n,
                                    (n0.z * b0 + n1.z * b1 + n2.z * b2) as f32 * flip_n,
                                ]);
                                let t_raw = [
                                    tans[0][0] * b0 as f32
                                        + tans[1][0] * b1 as f32
                                        + tans[2][0] * b2 as f32,
                                    tans[0][1] * b0 as f32
                                        + tans[1][1] * b1 as f32
                                        + tans[2][1] * b2 as f32,
                                    tans[0][2] * b0 as f32
                                        + tans[1][2] * b1 as f32
                                        + tans[2][2] * b2 as f32,
                                ];
                                let t_dot_n = dot3(t_raw, ng);
                                let tg = normalize3([
                                    t_raw[0] - ng[0] * t_dot_n,
                                    t_raw[1] - ng[1] * t_dot_n,
                                    t_raw[2] - ng[2] * t_dot_n,
                                ]);
                                let sign = tans[0][3];
                                let bg = [
                                    (ng[1] * tg[2] - ng[2] * tg[1]) * sign,
                                    (ng[2] * tg[0] - ng[0] * tg[2]) * sign,
                                    (ng[0] * tg[1] - ng[1] * tg[0]) * sign,
                                ];
                                let tn = tile.normal_mips.sample_trilinear_repeat(u0, v0_c, lod0);
                                let nw = normalize3([
                                    tg[0] * tn[0] + bg[0] * tn[1] + ng[0] * tn[2],
                                    tg[1] * tn[0] + bg[1] * tn[1] + ng[1] * tn[2],
                                    tg[2] * tn[0] + bg[2] * tn[1] + ng[2] * tn[2],
                                ]);

                                let view_v = if cam.is_ortho {
                                    normalize3([
                                        -cam.forward.x as f32,
                                        -cam.forward.y as f32,
                                        -cam.forward.z as f32,
                                    ])
                                } else {
                                    let d = cam.eye.sub(wp);
                                    normalize3([d.x as f32, d.y as f32, d.z as f32])
                                };

                                let col_lin = if let Some(ref g) = tile.glow {
                                    let em = g.emissive_linear();
                                    let s = g.strength as f32;
                                    let hdr = [
                                        base_lin[0] + em[0] * s,
                                        base_lin[1] + em[1] * s,
                                        base_lin[2] + em[2] * s,
                                    ];
                                    if use_glow_bloom {
                                        fb_glow[idx] = hdr;
                                    }
                                    aces_filmic_rgb(hdr)
                                } else if tiled.is_painted && !tiled.lit {
                                    // Unlit painted: subtle micro-normal modulation aligned with painted light_dir.
                                    let n_relief = (0.95 + 0.12 * dot3(nw, painted_l)).clamp(0.86, 1.08);
                                    let lin = [
                                        (base_lin[0] * n_relief).clamp(0.0, 1.0),
                                        (base_lin[1] * n_relief).clamp(0.0, 1.0),
                                        (base_lin[2] * n_relief).clamp(0.0, 1.0),
                                    ];
                                    if use_glow_bloom {
                                        fb_glow[idx] = lin;
                                    }
                                    lin
                                } else if tiled.is_painted && tiled.lit {
                                    // Lit matte painted: identical studio light & roughness=1.0 as `pbr.rs::MatteLit`.
                                    let sh = shadow_map
                                        .as_ref()
                                        .map_or(1.0, |sm| sm.sample_pcf(wp, ng));
                                    let ao_in = if ov_includes_occ { 1.0 } else { ov_ao };
                                    let hdr = shade_pbr_pixel_hdr(
                                        base_lin, 1.0, 0.0, ao_in, nw, view_v, sh, ibl,
                                    );
                                    if use_glow_bloom {
                                        fb_glow[idx] = hdr;
                                    }
                                    aces_filmic_rgb(hdr)
                                } else {
                                    // Realistic PBR: full Cook-Torrance GGX + Studio IBL + shadow + overlay AO.
                                    let orm = tile
                                        .orm_mips
                                        .as_ref()
                                        .map_or([1.0, 0.72, 0.0], |m| {
                                            m.sample_trilinear_repeat(u0, v0_c, lod0)
                                        });
                                    let ao = if ov_includes_occ {
                                        orm[0].clamp(0.05, 1.0)
                                    } else {
                                        (orm[0] * ov_ao).clamp(0.05, 1.0)
                                    };
                                    let rough = orm[1].clamp(0.04, 1.0);
                                    let metal = orm[2].clamp(0.0, 1.0);
                                    let sh = shadow_map
                                        .as_ref()
                                        .map_or(1.0, |sm| sm.sample_pcf(wp, ng));
                                    let hdr = shade_pbr_pixel_hdr(
                                        base_lin, rough, metal, ao, nw, view_v, sh, ibl,
                                    );
                                    if use_glow_bloom {
                                        fb_glow[idx] = hdr;
                                    }
                                    aces_filmic_rgb(hdr)
                                };
                                col_lin
                            }
                        };

                        let p3 = idx * 3;
                        fb_rgb[p3] = linear_to_srgb(final_rgb[0].clamp(0.0, 1.0));
                        fb_rgb[p3 + 1] = linear_to_srgb(final_rgb[1].clamp(0.0, 1.0));
                        fb_rgb[p3 + 2] = linear_to_srgb(final_rgb[2].clamp(0.0, 1.0));
                    }
                }
                }
            }
        }
    }

    if let Some(vis) = visible_out {
        for &pid in &fb_part {
            if pid >= 0 && (pid as usize) < vis.len() {
                vis[pid as usize] = true;
            }
        }
    }

    // 3. Downsample (if supersampled) from sRGB `fb_rgb` -> RGB8 (identical to `pbr.rs`).
    let w = width as usize;
    let h = height as usize;
    let mut rgb = vec![0_u8; w * h * 3];
    let inv_ss2 = 1.0 / ((ss * ss) as f32);
    if use_glow_bloom {
        let mut hdr = vec![[0.0_f32; 3]; w * h];
        for y in 0..h {
            for x in 0..w {
                let mut acc = [0.0_f32; 3];
                for sy in 0..ss {
                    let row = (y * ss + sy) * rw;
                    for sx in 0..ss {
                        let idx = row + x * ss + sx;
                        let c = if fb_part[idx] >= 0 {
                            fb_glow[idx]
                        } else {
                            let p3 = idx * 3;
                            let r = fb_rgb[p3].clamp(0.0, 1.0);
                            let g = fb_rgb[p3 + 1].clamp(0.0, 1.0);
                            let b = fb_rgb[p3 + 2].clamp(0.0, 1.0);
                            [r * r, g * g, b * b]
                        };
                        acc[0] += c[0];
                        acc[1] += c[1];
                        acc[2] += c[2];
                    }
                }
                hdr[y * w + x] = [acc[0] * inv_ss2, acc[1] * inv_ss2, acc[2] * inv_ss2];
            }
        }
        let mut bloom_only = hdr.clone();
        let had_bloom = apply_bloom_hdr(&mut bloom_only, w, h, 0.85);
        for y in 0..h {
            for x in 0..w {
                let mut acc = [0.0_f32; 3];
                for sy in 0..ss {
                    let row = (y * ss + sy) * rw;
                    for sx in 0..ss {
                        let p3 = (row + x * ss + sx) * 3;
                        acc[0] += fb_rgb[p3];
                        acc[1] += fb_rgb[p3 + 1];
                        acc[2] += fb_rgb[p3 + 2];
                    }
                }
                let mut srgb = [acc[0] * inv_ss2, acc[1] * inv_ss2, acc[2] * inv_ss2];
                if had_bloom {
                    let i = y * w + x;
                    let dr = (bloom_only[i][0] - hdr[i][0]).max(0.0);
                    let dg = (bloom_only[i][1] - hdr[i][1]).max(0.0);
                    let db = (bloom_only[i][2] - hdr[i][2]).max(0.0);
                    if dr > 0.0 || dg > 0.0 || db > 0.0 {
                        let lin_base = [
                            srgb[0].powf(2.2) + dr,
                            srgb[1].powf(2.2) + dg,
                            srgb[2].powf(2.2) + db,
                        ];
                        srgb = [
                            linear_to_srgb((lin_base[0] / (1.0 + dr * 0.35)).clamp(0.0, 1.0)),
                            linear_to_srgb((lin_base[1] / (1.0 + dg * 0.35)).clamp(0.0, 1.0)),
                            linear_to_srgb((lin_base[2] / (1.0 + db * 0.35)).clamp(0.0, 1.0)),
                        ];
                    }
                }
                let o = (y * w + x) * 3;
                rgb[o] = (srgb[0] * 255.0).round().clamp(0.0, 255.0) as u8;
                rgb[o + 1] = (srgb[1] * 255.0).round().clamp(0.0, 255.0) as u8;
                rgb[o + 2] = (srgb[2] * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    } else {
        for y in 0..h {
            for x in 0..w {
                let mut acc = [0.0_f32; 3];
                for sy in 0..ss {
                    let row = (y * ss + sy) * rw;
                    for sx in 0..ss {
                        let i = (row + x * ss + sx) * 3;
                        acc[0] += fb_rgb[i];
                        acc[1] += fb_rgb[i + 1];
                        acc[2] += fb_rgb[i + 2];
                    }
                }
                let o = (y * w + x) * 3;
                rgb[o] = (acc[0] * inv_ss2 * 255.0).round().clamp(0.0, 255.0) as u8;
                rgb[o + 1] = (acc[1] * inv_ss2 * 255.0).round().clamp(0.0, 255.0) as u8;
                rgb[o + 2] = (acc[2] * inv_ss2 * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }

    RenderedImage { width, height, rgb }
}

/// Render a diagnostic `maps` tile showing each repeating tile set + the model overlay.
pub fn render_tiled_maps_tile(tiled: &TiledTextureSet, width: u32, height: u32) -> RenderedImage {
    let w = width as usize;
    let h = height as usize;
    let mut rgb = vec![28_u8; w * h * 3];
    for px in rgb.chunks_exact_mut(3) {
        px.copy_from_slice(&[30, 32, 38]);
    }

    let n_items = tiled.tiles.len() + usize::from(tiled.overlay.is_some());
    if n_items == 0 {
        return RenderedImage { width, height, rgb };
    }
    let cols = (n_items as f64).sqrt().ceil() as usize;
    let rows = (n_items + cols - 1) / cols;
    let pad = 8_usize;
    let header_h = 26_usize;
    let cell_w = ((w.saturating_sub(pad * (cols + 1))) / cols.max(1)).max(32);
    let cell_h = ((h.saturating_sub(header_h + pad * (rows + 1))) / rows.max(1)).max(32);

    let title = format!(
        "TILED ({} sets, {:.0} px/m{})",
        tiled.tiles.len(),
        tiled.mean_texel_density_ppm(),
        if let Some(ref ov) = tiled.overlay {
            format!(", ov {}px", ov.size)
        } else {
            String::new()
        }
    );
    draw_label_rgb(&mut rgb, w, h, 8, 8, &title, [235, 238, 244]);

    let blit_nearest = |dst: &mut [u8], ox: usize, oy: usize, cw: usize, ch: usize, src: &[u8], sw: usize, sh: usize, repeat2: bool| {
        for y in 0..ch {
            let sy = if repeat2 {
                ((y * 2 * sh) / ch.max(1)) % sh
            } else {
                (y * sh) / ch.max(1)
            };
            for x in 0..cw {
                let sx = if repeat2 {
                    ((x * 2 * sw) / cw.max(1)) % sw
                } else {
                    (x * sw) / cw.max(1)
                };
                let si = (sy * sw + sx) * 3;
                let di = ((oy + y) * w + (ox + x)) * 3;
                if di + 2 < dst.len() && si + 2 < src.len() {
                    dst[di..di + 3].copy_from_slice(&src[si..si + 3]);
                }
            }
        }
    };

    for (idx, tile) in tiled.tiles.iter().enumerate() {
        let r = idx / cols;
        let c = idx % cols;
        let ox = pad + c * (cell_w + pad);
        let oy = header_h + pad + r * (cell_h + pad);
        let half_w = (cell_w / 2).max(8);
        blit_nearest(
            &mut rgb,
            ox,
            oy,
            half_w,
            cell_h,
            &tile.base_color_rgb,
            tile.px_w as usize,
            tile.px_h as usize,
            true,
        );
        blit_nearest(
            &mut rgb,
            ox + half_w,
            oy,
            cell_w - half_w,
            cell_h,
            &tile.normal_rgb,
            tile.px_w as usize,
            tile.px_h as usize,
            true,
        );
        draw_rect_border(&mut rgb, w, h, ox, oy, cell_w, cell_h, [90, 96, 108]);
        let short_name: String = tile.name.chars().take(12).collect();
        let badge = format!("{} {:.0}", short_name, tile.px_per_m);
        draw_badge_label(&mut rgb, w, h, ox + 3, oy + 3, &badge);
    }

    if let Some(ref ov) = tiled.overlay {
        let idx = tiled.tiles.len();
        let r = idx / cols;
        let c = idx % cols;
        let ox = pad + c * (cell_w + pad);
        let oy = header_h + pad + r * (cell_h + pad);
        blit_nearest(
            &mut rgb,
            ox,
            oy,
            cell_w,
            cell_h,
            &ov.overlay_rgb,
            ov.size as usize,
            ov.size as usize,
            false,
        );
        draw_rect_border(&mut rgb, w, h, ox, oy, cell_w, cell_h, [180, 150, 90]);
        let badge = format!("ov {} ({:.0}/m)", ov.size, ov.px_per_m);
        draw_badge_label(&mut rgb, w, h, ox + 3, oy + 3, &badge);
    }

    RenderedImage { width, height, rgb }
}

/// Render all requested views/sheets for a `TiledTextureSet`.
#[allow(clippy::too_many_arguments)]
pub fn render_tiled_mode(
    scene: &SceneMesh,
    moved_scene: Option<&SceneMesh>,
    far_scene: Option<&SceneMesh>,
    far_metrics: Option<FarMetrics>,
    tiled: &TiledTextureSet,
    mode: RenderMode,
    beside: Option<&BesideConfig>,
) -> Result<SheetRenderOutput, String> {
    if mode == RenderMode::None {
        return Ok(SheetRenderOutput {
            view: None,
            sheet: None,
            visible_parts: None,
            tile_timings_ms: Vec::new(),
        });
    }

    let frame = SceneFrame::from_scenes(scene, moved_scene, 30.0, 1.12);
    let x_shifts_single: [f64; 1] = [0.0];

    let render_tile = |kind: TileKind, w: u32, h: u32, vis: Option<&mut [bool]>| -> RenderedImage {
        match kind {
            TileKind::FrontLeft => render_tiled_view(
                scene,
                tiled,
                frame,
                PbrCameraKind::Perspective { azimuth_deg: 35.0, elevation_deg: 30.0 },
                w,
                h,
                2,
                TiledRenderChannel::Shaded,
                None,
                &x_shifts_single,
                vis,
            ),
            TileKind::BackRight => render_tiled_view(
                scene,
                tiled,
                frame,
                PbrCameraKind::Perspective { azimuth_deg: 215.0, elevation_deg: 30.0 },
                w,
                h,
                2,
                TiledRenderChannel::Shaded,
                None,
                &x_shifts_single,
                vis,
            ),
            TileKind::Front => render_tiled_view(
                scene,
                tiled,
                frame,
                PbrCameraKind::OrthoFront,
                w,
                h,
                2,
                TiledRenderChannel::Shaded,
                None,
                &x_shifts_single,
                vis,
            ),
            TileKind::Left => render_tiled_view(
                scene,
                tiled,
                frame,
                PbrCameraKind::OrthoLeft,
                w,
                h,
                2,
                TiledRenderChannel::Shaded,
                None,
                &x_shifts_single,
                vis,
            ),
            TileKind::Top => render_tiled_view(
                scene,
                tiled,
                frame,
                PbrCameraKind::OrthoTop,
                w,
                h,
                2,
                TiledRenderChannel::Shaded,
                None,
                &x_shifts_single,
                vis,
            ),
            TileKind::Parts => render_parts_tile(scene, frame, w, h, 2).0,
            TileKind::Maps | TileKind::Atlas => render_tiled_maps_tile(tiled, w, h),
            TileKind::Tiled => {
                let shifts = match scene.tile {
                    Some(t) => vec![-t, 0.0, t],
                    None => vec![0.0],
                };
                render_tiled_view(
                    scene,
                    tiled,
                    frame,
                    PbrCameraKind::Perspective { azimuth_deg: 20.0, elevation_deg: 16.0 },
                    w,
                    h,
                    2,
                    TiledRenderChannel::Shaded,
                    None,
                    &shifts,
                    vis,
                )
            }
            _ => {
                let sw = SoftwareRenderer;
                sw.render_mode_with_far_atlas_and_beside(
                    scene,
                    moved_scene,
                    far_scene,
                    far_metrics,
                    None,
                    RenderMode::Tile(kind),
                    None,
                )
                .ok()
                .and_then(|o| o.view)
                .unwrap_or_else(|| {
                    render_tiled_view(
                        scene,
                        tiled,
                        frame,
                        PbrCameraKind::Perspective { azimuth_deg: 35.0, elevation_deg: 30.0 },
                        w,
                        h,
                        2,
                        TiledRenderChannel::Shaded,
                        None,
                        &x_shifts_single,
                        vis,
                    )
                })
            }
        }
    };

    match mode {
        RenderMode::Tile(kind) => {
            let t0 = Instant::now();
            let mut img = render_tile(kind, 1024, 1024, None);
            if let Some(b) = beside {
                img = b.prepend_beside(&img);
            }
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            Ok(SheetRenderOutput {
                view: Some(img),
                sheet: None,
                visible_parts: None,
                tile_timings_ms: vec![(format!("{kind:?}"), ms)],
            })
        }
        RenderMode::Focus(part_name) => {
            let t0 = Instant::now();
            let fv = crate::focus_view::resolve_focus_view(scene, &part_name)?;
            let raw = fv.with(|| {
                render_tiled_view(
                    scene,
                    tiled,
                    fv.frame,
                    PbrCameraKind::Perspective { azimuth_deg: 35.0, elevation_deg: 30.0 },
                    1024,
                    1024,
                    2,
                    TiledRenderChannel::Shaded,
                    None,
                    &x_shifts_single,
                    None,
                )
            });
            let img = fv.finish(raw, beside);
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            Ok(SheetRenderOutput {
                view: Some(img),
                sheet: None,
                visible_parts: None,
                tile_timings_ms: vec![(format!("focus: {part_name}"), ms)],
            })
        }
        RenderMode::Sheet => {
            const TILE: u32 = 512;
            let mut vis = vec![false; scene.meshes.len()];
            let mut timings = Vec::new();

            let t0 = Instant::now();
            let fl = render_tile(TileKind::FrontLeft, TILE, TILE, Some(&mut vis));
            timings.push(("front_left".to_string(), t0.elapsed().as_secs_f64() * 1000.0));

            let t1 = Instant::now();
            let fr = render_tile(TileKind::Front, TILE, TILE, Some(&mut vis));
            timings.push(("front".to_string(), t1.elapsed().as_secs_f64() * 1000.0));

            let t2 = Instant::now();
            let lf = render_tile(TileKind::Left, TILE, TILE, Some(&mut vis));
            timings.push(("left".to_string(), t2.elapsed().as_secs_f64() * 1000.0));

            let t3 = Instant::now();
            let tp = render_tile(TileKind::Top, TILE, TILE, Some(&mut vis));
            timings.push(("top".to_string(), t3.elapsed().as_secs_f64() * 1000.0));

            let t4 = Instant::now();
            let br = render_tile(TileKind::BackRight, TILE, TILE, Some(&mut vis));
            timings.push(("back_right".to_string(), t4.elapsed().as_secs_f64() * 1000.0));

            let t5 = Instant::now();
            let pts = render_tile(TileKind::Parts, TILE, TILE, None);
            timings.push(("parts".to_string(), t5.elapsed().as_secs_f64() * 1000.0));

            let t6 = Instant::now();
            let maps = render_tiled_maps_tile(tiled, TILE, TILE);
            timings.push(("maps".to_string(), t6.elapsed().as_secs_f64() * 1000.0));

            let ov_tile = if tiled.overlay.is_some() {
                render_tiled_view(
                    scene,
                    tiled,
                    frame,
                    PbrCameraKind::Perspective { azimuth_deg: 35.0, elevation_deg: 30.0 },
                    TILE,
                    TILE,
                    2,
                    TiledRenderChannel::OverlayOnly,
                    None,
                    &x_shifts_single,
                    None,
                )
            } else {
                render_tile(TileKind::Tiled, TILE, TILE, None)
            };

            let cols = 4_u32;
            let sw = TILE * cols;
            let sh = TILE * 2;
            let mut sheet_rgb = vec![240_u8; (sw as usize) * (sh as usize) * 3];
            let tiles_grid = [
                (&fl, 0, 0),
                (&fr, 1, 0),
                (&lf, 2, 0),
                (&maps, 3, 0),
                (&tp, 0, 1),
                (&br, 1, 1),
                (&pts, 2, 1),
                (&ov_tile, 3, 1),
            ];
            for (img, gx, gy) in tiles_grid {
                blit_image(
                    &mut sheet_rgb,
                    sw as usize,
                    sh as usize,
                    (gx * TILE) as usize,
                    (gy * TILE) as usize,
                    img,
                );
            }
            let mut sheet = RenderedImage {
                width: sw,
                height: sh,
                rgb: sheet_rgb,
            };
            if let (Some(fs), Some(fm)) = (far_scene, far_metrics) {
                let (far_top, far_bot) = render_far_column_tiles(scene, fs, None, fm, TILE);
                let mut col_rgb =
                    Vec::with_capacity((TILE as usize) * ((TILE * 2) as usize) * 3);
                col_rgb.extend_from_slice(&far_top.rgb);
                col_rgb.extend_from_slice(&far_bot.rgb);
                let far_col = RenderedImage {
                    width: TILE,
                    height: TILE * 2,
                    rgb: col_rgb,
                };
                sheet = crate::render::compose_side_by_side(&sheet, &far_col);
            }
            if let Some(b) = beside {
                sheet = b.prepend_beside(&sheet);
            }

            Ok(SheetRenderOutput {
                view: Some(fl),
                sheet: Some(sheet),
                visible_parts: Some(vis),
                tile_timings_ms: timings,
            })
        }
        _ => {
            let t0 = Instant::now();
            let mut img = render_tiled_view(
                scene,
                tiled,
                frame,
                PbrCameraKind::Perspective { azimuth_deg: 35.0, elevation_deg: 30.0 },
                768,
                768,
                2,
                TiledRenderChannel::Shaded,
                None,
                &x_shifts_single,
                None,
            );
            if let Some(b) = beside {
                img = b.prepend_beside(&img);
            }
            Ok(SheetRenderOutput {
                view: Some(img),
                sheet: None,
                visible_parts: None,
                tile_timings_ms: vec![("view".to_string(), t0.elapsed().as_secs_f64() * 1000.0)],
            })
        }
    }
}
