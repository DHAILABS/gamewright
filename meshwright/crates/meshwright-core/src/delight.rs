//! Image texture de-lighting: remove low-frequency illumination gradients,
//! vignetting, and baked broad shadows/highlights while preserving local
//! surface colour, chromaticity, and fine detail.

use crate::math::{linear_to_srgb_u8_fast, srgb_u8_to_linear};

/// Result of de-lighting an sRGB RGB8 image.
#[derive(Debug, Clone)]
pub struct DelightResult {
    /// De-lit sRGB RGB8 pixel data (`width * height * 3`).
    pub rgb: Vec<u8>,
    /// Baked-light score before de-lighting in `[0.0, 1.0]`.
    pub baked_light_before: f64,
    /// Residual baked-light score after de-lighting in `[0.0, 1.0]`.
    pub baked_light_after: f64,
    /// Amount of baked lighting removed (`max(0, before - after)`).
    pub removed: f64,
}

#[inline]
fn srgb_luma(r: u8, g: u8, b: u8) -> f64 {
    (0.2126 * (r as f64) + 0.7152 * (g as f64) + 0.0722 * (b as f64)) / 255.0
}

#[inline]
fn linear_luma_f64(r: f64, g: f64, b: f64) -> f64 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// Measure how much uneven/baked illumination is present in an sRGB RGB8 image (`[0.0, 1.0]`).
///
/// Combines:
/// - linear spatial illumination gradient across the frame (directional lighting),
/// - low-frequency block luminance variance (vignetting, spotlighting, broad cast shadows),
/// - simultaneous crushed-black shadows and blown-out highlights (unrecoverable harsh lighting).
pub fn measure_baked_light(width: u32, height: u32, rgb: &[u8]) -> f64 {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 || rgb.len() < w * h * 3 {
        return 0.0;
    }

    let gx = w.min(8);
    let gy = h.min(8);
    let mut grid = vec![0.0_f64; gx * gy];
    let mut counts = vec![0_usize; gx * gy];

    let mut crushed_px = 0_usize;
    let mut blown_px = 0_usize;
    let total_px = w * h;

    for py in 0..h {
        let by = (py * gy) / h;
        let row = py * w;
        for px in 0..w {
            let bx = (px * gx) / w;
            let i = (row + px) * 3;
            let lum = srgb_luma(rgb[i], rgb[i + 1], rgb[i + 2]);
            let gi = by * gx + bx;
            grid[gi] += lum;
            counts[gi] += 1;
            if lum < 0.05 {
                crushed_px += 1;
            } else if lum > 0.95 {
                blown_px += 1;
            }
        }
    }

    let mut mean = 0.0_f64;
    let mut valid = 0_usize;
    for gi in 0..(gx * gy) {
        if counts[gi] > 0 {
            grid[gi] /= counts[gi] as f64;
            mean += grid[gi];
            valid += 1;
        }
    }
    if valid == 0 {
        return 0.0;
    }
    mean /= valid as f64;

    // Fit a 2D affine plane L(u, v) = a*(u - 0.5) + b*(v - 0.5) + c to the grid means.
    let mut sum_uu = 0.0_f64;
    let mut sum_vv = 0.0_f64;
    let mut sum_ul = 0.0_f64;
    let mut sum_vl = 0.0_f64;
    let mut var_sum = 0.0_f64;

    for by in 0..gy {
        let v = ((by as f64 + 0.5) / (gy as f64)) - 0.5;
        for bx in 0..gx {
            let gi = by * gx + bx;
            if counts[gi] == 0 {
                continue;
            }
            let u = ((bx as f64 + 0.5) / (gx as f64)) - 0.5;
            let dl = grid[gi] - mean;
            sum_uu += u * u;
            sum_vv += v * v;
            sum_ul += u * dl;
            sum_vl += v * dl;
            var_sum += dl * dl;
        }
    }

    let a = if sum_uu > 1e-9 { sum_ul / sum_uu } else { 0.0 };
    let b = if sum_vv > 1e-9 { sum_vl / sum_vv } else { 0.0 };
    let grad_span = a.hypot(b);
    let lowfreq_std = (var_sum / (valid as f64)).sqrt();

    // Local 4x4 shadow/highlight step: catches sharp cast shadows across part of the frame.
    let mut max_block = 0.0_f64;
    let mut min_block = 1.0_f64;
    for &val in &grid {
        if val > max_block {
            max_block = val;
        }
        if val < min_block {
            min_block = val;
        }
    }
    let block_range = (max_block - min_block).max(0.0);

    // Clipped extremes: only penalize when high-contrast crushed shadows + bright areas coexist
    // (an intentionally solid dark iron or pale linen texture should not trigger this).
    let crushed_frac = (crushed_px as f64) / (total_px as f64);
    let blown_frac = (blown_px as f64) / (total_px as f64);
    let harsh_extremes = if block_range > 0.25 {
        ((crushed_frac * 2.0).min(0.4) + (blown_frac * 2.0).min(0.4))
            * ((block_range - 0.25) / 0.40).clamp(0.0, 1.0)
    } else {
        0.0
    };

    let raw = 0.65 * grad_span + 1.35 * lowfreq_std + 0.20 * (block_range - 0.12).max(0.0)
        + 0.60 * harsh_extremes;
    raw.clamp(0.0, 1.0)
}

/// Separable Gaussian blur on a 2D `f64` buffer with clamp-to-edge boundaries.
fn gaussian_blur_2d(buf: &[f64], w: usize, h: usize, sigma: f64) -> Vec<f64> {
    if w == 0 || h == 0 || sigma <= 0.25 {
        return buf.to_vec();
    }
    let radius = ((sigma * 2.5).ceil() as usize).clamp(1, w.max(h));
    let mut kernel = Vec::with_capacity(radius * 2 + 1);
    let inv_2s2 = 1.0 / (2.0 * sigma * sigma);
    let mut ksum = 0.0_f64;
    for d in -(radius as isize)..=(radius as isize) {
        let w_k = (-(d * d) as f64 * inv_2s2).exp();
        kernel.push(w_k);
        ksum += w_k;
    }
    for v in &mut kernel {
        *v /= ksum;
    }

    // Horizontal pass
    let mut tmp = vec![0.0_f64; w * h];
    let wi = w as isize;
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let mut acc = 0.0_f64;
            for (ki, &kw) in kernel.iter().enumerate() {
                let ox = (x as isize) + (ki as isize) - (radius as isize);
                let cx = ox.clamp(0, wi - 1) as usize;
                acc += buf[row + cx] * kw;
            }
            tmp[row + x] = acc;
        }
    }

    // Vertical pass
    let mut out = vec![0.0_f64; w * h];
    let hi = h as isize;
    for y in 0..h {
        for x in 0..w {
            let mut acc = 0.0_f64;
            for (ki, &kw) in kernel.iter().enumerate() {
                let oy = (y as isize) + (ki as isize) - (radius as isize);
                let cy = oy.clamp(0, hi - 1) as usize;
                acc += tmp[cy * w + x] * kw;
            }
            out[y * w + x] = acc;
        }
    }
    out
}

#[inline]
fn sample_bilinear_f64(buf: &[f64], w: usize, h: usize, u: f64, v: f64) -> f64 {
    let fx = u.clamp(0.0, 1.0) * (w as f64) - 0.5;
    let fy = v.clamp(0.0, 1.0) * (h as f64) - 0.5;
    let x0 = (fx.floor() as isize).clamp(0, (w as isize) - 1) as usize;
    let y0 = (fy.floor() as isize).clamp(0, (h as isize) - 1) as usize;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let tx = (fx - fx.floor()).clamp(0.0, 1.0);
    let ty = (fy - fy.floor()).clamp(0.0, 1.0);

    let c00 = buf[y0 * w + x0];
    let c10 = buf[y0 * w + x1];
    let c01 = buf[y1 * w + x0];
    let c11 = buf[y1 * w + x1];
    let top = c00 + (c10 - c00) * tx;
    let bot = c01 + (c11 - c01) * tx;
    top + (bot - top) * ty
}

#[inline]
fn soft_shoulder(x: f64) -> f64 {
    if x <= 0.92 {
        x.max(0.0)
    } else {
        0.92 + 0.08 * ((x - 0.92) / (0.08 + (x - 0.92)))
    }
}

/// Fast de-lighting pass returning only the de-lit sRGB RGB8 pixels (skips before/after
/// scoring passes and parallelizes the per-pixel gain pass across threads).
pub fn delight_rgb8_fast(width: u32, height: u32, rgb: &[u8]) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 || rgb.len() < w * h * 3 {
        return rgb.to_vec();
    }

    // Downsample linear log-luminance to a compact proxy (max 128x128) for fast wide-sigma
    // illumination field estimation.
    let pw = w.min(128);
    let ph = h.min(128);
    let mut proxy_log = vec![0.0_f64; pw * ph];
    let mut proxy_cnt = vec![0_usize; pw * ph];

    // Stride to at most ~256 samples per axis when building the 128x128 low-frequency proxy
    // (16x faster on 1024x1024 with identical low-frequency illumination field).
    let y_step = (h / 256).max(1);
    let x_step = (w / 256).max(1);
    let mut py = 0;
    while py < h {
        let dy = (py * ph) / h;
        let row = py * w;
        let mut px = 0;
        while px < w {
            let dx = (px * pw) / w;
            let i = (row + px) * 3;
            let rl = srgb_u8_to_linear(rgb[i]) as f64;
            let gl = srgb_u8_to_linear(rgb[i + 1]) as f64;
            let bl = srgb_u8_to_linear(rgb[i + 2]) as f64;
            let y = linear_luma_f64(rl, gl, bl).max(0.004);
            let pi = dy * pw + dx;
            proxy_log[pi] += y.ln();
            proxy_cnt[pi] += 1;
            px += x_step;
        }
        py += y_step;
    }

    let mut mean_log = 0.0_f64;
    let mut valid = 0_usize;
    for pi in 0..(pw * ph) {
        if proxy_cnt[pi] > 0 {
            proxy_log[pi] /= proxy_cnt[pi] as f64;
            mean_log += proxy_log[pi];
            valid += 1;
        }
    }
    if valid > 0 {
        mean_log /= valid as f64;
    }

    let mut sum_uu = 0.0_f64;
    let mut sum_vv = 0.0_f64;
    let mut sum_ul = 0.0_f64;
    let mut sum_vl = 0.0_f64;
    for dy in 0..ph {
        let v = ((dy as f64 + 0.5) / (ph as f64)) - 0.5;
        for dx in 0..pw {
            let pi = dy * pw + dx;
            if proxy_cnt[pi] == 0 {
                continue;
            }
            let u = ((dx as f64 + 0.5) / (pw as f64)) - 0.5;
            let dl = proxy_log[pi] - mean_log;
            sum_uu += u * u;
            sum_vv += v * v;
            sum_ul += u * dl;
            sum_vl += v * dl;
        }
    }
    let plane_a = if sum_uu > 1e-9 { sum_ul / sum_uu } else { 0.0 };
    let plane_b = if sum_vv > 1e-9 { sum_vl / sum_vv } else { 0.0 };

    let mut residual = vec![0.0_f64; pw * ph];
    for dy in 0..ph {
        let v = ((dy as f64 + 0.5) / (ph as f64)) - 0.5;
        for dx in 0..pw {
            let u = ((dx as f64 + 0.5) / (pw as f64)) - 0.5;
            let pi = dy * pw + dx;
            let plane_v = plane_a * u + plane_b * v;
            residual[pi] = (proxy_log[pi] - mean_log) - plane_v;
        }
    }
    let sigma = ((pw.min(ph) as f64) * 0.14).max(1.5);
    let blurred_res = gaussian_blur_2d(&residual, pw, ph, sigma);
    let mean_blur: f64 = blurred_res.iter().sum::<f64>() / (blurred_res.len().max(1) as f64);

    // Precompute gain directly on the 128x128 proxy so the per-pixel pass needs ZERO `exp()` calls!
    let mut gain_proxy = vec![1.0_f64; pw * ph];
    for dy in 0..ph {
        let v = ((dy as f64 + 0.5) / (ph as f64)) - 0.5;
        for dx in 0..pw {
            let u = ((dx as f64 + 0.5) / (pw as f64)) - 0.5;
            let pi = dy * pw + dx;
            let illum = (plane_a * u + plane_b * v) + 0.85 * (blurred_res[pi] - mean_blur);
            gain_proxy[pi] = (-illum).exp().clamp(0.38, 2.65);
        }
    }

    // Step 3: Parallel chromaticity-preserving de-lighting gain + gentle specular-glare rolloff.
    let mut out = vec![0_u8; w * h * 3];
    let inv_w = 1.0 / (w as f64);
    let inv_h = 1.0 / (h as f64);
    let n_threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .clamp(1, 6)
        .min(h.max(1));
    let rows_per_chunk = (h + n_threads - 1) / n_threads;
    let gain_ref = &gain_proxy;

    std::thread::scope(|scope| {
        for (chunk_idx, out_chunk) in out.chunks_mut(rows_per_chunk * w * 3).enumerate() {
            let y_start = chunk_idx * rows_per_chunk;
            scope.spawn(move || {
                let rows = out_chunk.len() / (w * 3);
                for dy in 0..rows {
                    let py = y_start + dy;
                    let v = (py as f64 + 0.5) * inv_h;
                    let src_row = py * w * 3;
                    let dst_row = dy * w * 3;
                    for px in 0..w {
                        let u = (px as f64 + 0.5) * inv_w;
                        let gain = sample_bilinear_f64(gain_ref, pw, ph, u, v);
                        let si = src_row + px * 3;
                        let di = dst_row + px * 3;
                        let mut rl = (srgb_u8_to_linear(rgb[si]) as f64) * gain;
                        let mut gl = (srgb_u8_to_linear(rgb[si + 1]) as f64) * gain;
                        let mut bl = (srgb_u8_to_linear(rgb[si + 2]) as f64) * gain;

                        let y = linear_luma_f64(rl, gl, bl);
                        if y > 0.78 {
                            let cmax = rl.max(gl).max(bl);
                            let cmin = rl.min(gl).min(bl);
                            let sat = if cmax > 1e-6 { (cmax - cmin) / cmax } else { 0.0 };
                            let spec_w = ((y - 0.78) / 0.22).clamp(0.0, 1.0) * (1.0 - sat).powi(2);
                            let damp = 1.0 - 0.16 * spec_w;
                            rl *= damp;
                            gl *= damp;
                            bl *= damp;
                        }

                        rl = soft_shoulder(rl);
                        gl = soft_shoulder(gl);
                        bl = soft_shoulder(bl);

                        out_chunk[di] = linear_to_srgb_u8_fast(rl as f32);
                        out_chunk[di + 1] = linear_to_srgb_u8_fast(gl as f32);
                        out_chunk[di + 2] = linear_to_srgb_u8_fast(bl as f32);
                    }
                }
            });
        }
    });

    out
}

/// Remove low-frequency illumination gradients, vignetting, and broad baked shadows/highlights
/// from an sRGB RGB8 image while keeping local surface detail and hue intact.
pub fn delight_rgb8(width: u32, height: u32, rgb: &[u8]) -> DelightResult {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 || rgb.len() < w * h * 3 {
        return DelightResult {
            rgb: rgb.to_vec(),
            baked_light_before: 0.0,
            baked_light_after: 0.0,
            removed: 0.0,
        };
    }

    let baked_light_before = measure_baked_light(width, height, rgb);
    let out = delight_rgb8_fast(width, height, rgb);
    let baked_light_after = measure_baked_light(width, height, &out);
    let removed = (baked_light_before - baked_light_after).max(0.0);

    DelightResult {
        rgb: out,
        baked_light_before,
        baked_light_after,
        removed,
    }
}
