use std::f64::consts::PI;

use font8x8::{UnicodeFonts, BASIC_FONTS};

use crate::math::{srgb_u8_to_linear, Aabb, Vec3};

/// Dominant cardinal axis of a face normal: 0 = X (left/right), 1 = Y (top/bottom), 2 = Z (front/back).
#[inline]
pub fn dominant_axis(normal: Vec3) -> usize {
    let ax = normal.x.abs();
    let ay = normal.y.abs();
    let az = normal.z.abs();
    if az >= ax && az >= ay {
        2
    } else if ax >= ay {
        0
    } else {
        1
    }
}

/// Asset-frame box projection by face normal at world scale (1.0 UV unit = 1.0 metre).
///
/// Orientation matches glTF 2.0 (`+u` right, `+v` down) so upright patterns and checker labels
/// read right-side up on every face without mirroring, and neighbouring faces/pieces meet
/// continuously in the same texture space:
/// - Front (+Z): `u =  x, v = -y`
/// - Back  (-Z): `u = -x, v = -y`
/// - Left  (+X): `u = -z, v = -y`
/// - Right (-X): `u =  z, v = -y`
/// - Top   (+Y): `u =  x, v =  z`
/// - Bottom(-Y): `u =  x, v = -z`
#[inline]
pub fn box_project_point(p: Vec3, normal: Vec3) -> [f64; 2] {
    match dominant_axis(normal) {
        2 => {
            if normal.z >= 0.0 {
                [p.x, -p.y]
            } else {
                [-p.x, -p.y]
            }
        }
        0 => {
            if normal.x >= 0.0 {
                [-p.z, -p.y]
            } else {
                [p.z, -p.y]
            }
        }
        _ => {
            if normal.y >= 0.0 {
                [p.x, p.z]
            } else {
                [p.x, -p.z]
            }
        }
    }
}

/// Box-project all three vertices of a triangle from the asset frame using its face normal.
#[inline]
pub fn box_project_tri(v: [Vec3; 3], normal: Vec3) -> [[f64; 2]; 3] {
    [
        box_project_point(v[0], normal),
        box_project_point(v[1], normal),
        box_project_point(v[2], normal),
    ]
}

/// Return the longest axis (`0 = X`, `1 = Y`, `2 = Z`) of an AABB.
#[inline]
pub fn longest_aabb_axis(bounds: Aabb) -> usize {
    let (sx, sy, sz) = bounds.size();
    if sx >= sy && sx >= sz {
        0
    } else if sy >= sz {
        1
    } else {
        2
    }
}

/// Orient box-projected UVs for `wood` texture so grain (along `+u`) follows `longest_axis`,
/// and flag faces perpendicular to `longest_axis` as end-grain faces (`is_end_face = true`).
#[inline]
pub fn wood_project_tri(v: [Vec3; 3], normal: Vec3, longest_axis: usize) -> ([[f64; 2]; 3], bool) {
    let face_axis = dominant_axis(normal);
    if face_axis == longest_axis {
        return (box_project_tri(v, normal), true);
    }
    let raw = box_project_tri(v, normal);
    // Swap u/v only when standard box projection puts `longest_axis` along v instead of u:
    // - longest_axis == 0 (X): Z and Y faces already have u = +/-x.
    // - longest_axis == 1 (Y): Z and X faces have v = -y -> swap so u runs along Y.
    // - longest_axis == 2 (Z): X faces already have u = +/-z; Y faces have v = +/-z -> swap so u runs along Z.
    let swap = match longest_axis {
        1 => face_axis == 0 || face_axis == 2,
        2 => face_axis == 1,
        _ => false,
    };
    if swap {
        (
            [
                [raw[0][1], raw[0][0]],
                [raw[1][1], raw[1][0]],
                [raw[2][1], raw[2][0]],
            ],
            false,
        )
    } else {
        (raw, false)
    }
}

/// Cumulative surface arc length along a lathe profile `(radius, height)` in metres.
pub fn lathe_profile_arc_lengths(profile: &[(f64, f64)]) -> Vec<f64> {
    let mut arc = Vec::with_capacity(profile.len());
    let mut acc = 0.0_f64;
    for (i, &(r, h)) in profile.iter().enumerate() {
        if i > 0 {
            let (pr, ph) = profile[i - 1];
            acc += (r - pr).hypot(h - ph);
        }
        arc.push(acc);
    }
    arc
}

/// Representative circumference in metres for cylindrical UV unwrap of a lathe/cylinder/rod.
/// Uses the average positive radius of the profile so 1 UV unit = 1 metre around the body.
pub fn lathe_uv_circumference(profile: &[(f64, f64)]) -> f64 {
    let mut sum = 0.0_f64;
    let mut count = 0_usize;
    for &(r, _) in profile {
        if r > 1e-9 {
            sum += r;
            count += 1;
        }
    }
    let r_ref = if count > 0 {
        sum / (count as f64)
    } else {
        0.5 / PI
    };
    (2.0 * PI * r_ref).max(1e-6)
}

/// Cylindrical unwrap `u` interval `[u0, u1]` (in metres) for side `s` of a `sides`-sided lathe,
/// placing the unwrap seam at the back (`-Z`, `s_seam = sides / 2`).
#[inline]
pub fn lathe_side_u_span(s: usize, sides: usize, circumference: f64) -> (f64, f64) {
    let s_seam = sides / 2;
    let s_rel = (s + sides - s_seam) % sides;
    let step = circumference / (sides as f64);
    let u0 = (s_rel as f64) * step;
    let u1 = ((s_rel + 1) as f64) * step;
    (u0, u1)
}

/// Local flat-cap UV projection at world scale (1 UV unit = 1 metre) for lathe/cylinder/rod caps.
#[inline]
pub fn lathe_cap_uv(local_x: f64, local_z: f64, is_top: bool) -> [f64; 2] {
    if is_top {
        [local_x, local_z]
    } else {
        [local_x, -local_z]
    }
}

/// Procedural UV checker for `--render "uv ..."` views:
/// 0.25 m alternating cells, crisp 1.0 m grid borders, and metre coordinates drawn every 1.0 m.
pub fn sample_uv_checker(u_m: f64, v_m: f64) -> [f32; 3] {
    if !u_m.is_finite() || !v_m.is_finite() {
        return [0.8, 0.2, 0.8];
    }

    let metre_u = u_m.floor() as i32;
    let metre_v = v_m.floor() as i32;
    let frac_u = u_m - (metre_u as f64); // [0, 1)
    let frac_v = v_m - (metre_v as f64); // [0, 1)

    let cell_u = (frac_u * 4.0).floor() as i32;
    let cell_v = (frac_v * 4.0).floor() as i32;
    let is_light = ((cell_u + cell_v) & 1) == 0;

    // Distinct subtle tint per integer metre square so tile seams & offsets jump out immediately.
    let tile_hash = ((metre_u.wrapping_mul(73856093)) ^ (metre_v.wrapping_mul(19349663)))
        .unsigned_abs()
        % 6;
    let (light_srgb, dark_srgb): ([u8; 3], [u8; 3]) = match tile_hash {
        0 => ([238, 240, 242], [110, 146, 178]),
        1 => ([242, 238, 232], [174, 130, 98]),
        2 => ([234, 242, 236], [108, 162, 128]),
        3 => ([242, 236, 242], [156, 118, 168]),
        4 => ([244, 240, 226], [176, 152, 86]),
        _ => ([232, 240, 244], [96, 154, 166]),
    };

    let mut srgb = if is_light { light_srgb } else { dark_srgb };

    // Fine 0.25 m sub-cell divider
    let sub_u = (frac_u * 4.0).fract();
    let sub_v = (frac_v * 4.0).fract();
    if sub_u < 0.025 || sub_u > 0.975 || sub_v < 0.025 || sub_v > 0.975 {
        srgb = [
            ((srgb[0] as u16 * 3 + 70) / 4) as u8,
            ((srgb[1] as u16 * 3 + 74) / 4) as u8,
            ((srgb[2] as u16 * 3 + 80) / 4) as u8,
        ];
    }

    // Crisp dark 1.0 m grid line
    if frac_u < 0.018 || frac_u > 0.982 || frac_v < 0.018 || frac_v > 0.982 {
        srgb = [32, 36, 44];
    }

    // Metre coordinate label centred in each 1.0 m x 1.0 m tile (e.g. "0,0", "1,0", "-1,2")
    // Display +v_label = -metre_v so vertical heights above ground read positively ("0,1", "0,2", ...)
    // on vertical faces while staying unambiguous on every face.
    if frac_u > 0.14 && frac_u < 0.86 && frac_v > 0.34 && frac_v < 0.66 {
        let label = format!("{},{}", metre_u, -metre_v);
        let n_chars = label.len();
        let total_cols = n_chars * 8;
        let lx = (frac_u - 0.16) / 0.68;
        let ly = (frac_v - 0.36) / 0.28;
        if (0.0..1.0).contains(&lx) && (0.0..1.0).contains(&ly) {
            // Subtle pale badge behind digits for high readability
            srgb = [250, 250, 252];
            let px = (lx * (total_cols as f64)).floor() as usize;
            let py = (ly * 8.0).floor() as usize;
            let char_idx = px / 8;
            let gx = px % 8;
            if let Some(ch) = label.as_bytes().get(char_idx).map(|&b| b as char) {
                if let Some(rows) = BASIC_FONTS.get(ch) {
                    if py < 8 && ((rows[py] >> gx) & 1 != 0) {
                        srgb = [20, 24, 32];
                    }
                }
            }
        } else if frac_u > 0.145 && frac_u < 0.855 && frac_v > 0.345 && frac_v < 0.655 {
            srgb = [60, 66, 76];
        }
    }

    [
        srgb_u8_to_linear(srgb[0]),
        srgb_u8_to_linear(srgb[1]),
        srgb_u8_to_linear(srgb[2]),
    ]
}
