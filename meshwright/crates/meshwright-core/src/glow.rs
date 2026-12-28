use crate::math::{linear_to_srgb, Color};

/// Default emissive strength multiplier when `glow` is set without an explicit strength.
pub const DEFAULT_GLOW_STRENGTH: f64 = 2.0;

/// Emissive glow specification attached to a `MaterialSpec` or directly to a `Part`/`Group`.
///
/// Exported in glTF 2.0 as `emissiveFactor` (linear sRGB in `[0, 1]`) together with
/// `KHR_materials_emissive_strength` (`emissiveStrength`). In the `toon` and `realistic`
/// renderers, pixels whose linear radiance exceeds white (`1.0`) contribute a deterministic
/// separable Gaussian bloom halo.
#[derive(Debug, Clone, PartialEq)]
pub struct GlowSpec {
    pub color: Color,
    pub strength: f64,
}

impl GlowSpec {
    pub fn new(color: Color, strength: f64) -> Result<Self, String> {
        if !strength.is_finite() || strength <= 0.0 {
            return Err(format!(
                "glow_strength: invalid value {strength}; must be a finite number > 0"
            ));
        }
        Ok(Self { color, strength })
    }

    /// Linear RGB emissive factor in `[0, 1]` for glTF `emissiveFactor`.
    #[inline]
    pub fn emissive_linear(&self) -> [f32; 3] {
        self.color.to_linear_rgb()
    }

    /// Linear HDR emissive radiance (`emissiveFactor * emissiveStrength`).
    #[inline]
    pub fn hdr_radiance(&self) -> [f32; 3] {
        let lin = self.color.to_linear_rgb();
        let s = self.strength as f32;
        [lin[0] * s, lin[1] * s, lin[2] * s]
    }

    /// Deterministic hash contribution for material caching.
    pub fn mix_hash(&self, h: &mut u64) {
        const FNV_PRIME: u64 = 1099511628211;
        for b in self.color.hex.as_bytes() {
            *h ^= *b as u64;
            *h = h.wrapping_mul(FNV_PRIME);
        }
        let bits = self.strength.to_bits();
        *h ^= bits;
        *h = h.wrapping_mul(FNV_PRIME);
    }
}

/// Deterministic separable Gaussian bloom for linear HDR RGB buffers.
///
/// Extracts only excess radiance strictly brighter than white (`(channel - 1.0).max(0.0)`),
/// blurs it with a small separable 1D Gaussian kernel (horizontal then vertical), and adds
/// the scaled bloom back into `hdr` in place.
///
/// Returns `true` if any pixel exceeded white and bloom was applied, `false` if `hdr` was
/// left completely untouched.
pub fn apply_bloom_hdr(hdr: &mut [[f32; 3]], width: usize, height: usize, intensity: f32) -> bool {
    let n = width * height;
    if n == 0 || hdr.len() != n || intensity <= 0.0 {
        return false;
    }

    // 1. Bright-pass extraction: strictly pixels brighter than white (> 1.0).
    let mut bright = vec![[0.0_f32; 3]; n];
    let mut any_bright = false;
    for (dst, src) in bright.iter_mut().zip(hdr.iter()) {
        let r = (src[0] - 1.0).max(0.0);
        let g = (src[1] - 1.0).max(0.0);
        let b = (src[2] - 1.0).max(0.0);
        if r > 0.0 || g > 0.0 || b > 0.0 {
            *dst = [r, g, b];
            any_bright = true;
        }
    }
    if !any_bright {
        return false;
    }

    // 2. Build normalized symmetric 1D Gaussian kernel scaled to image resolution.
    let radius = (width.min(height) / 30).clamp(6, 22);
    let sigma = (radius as f32) * 0.42;
    let inv_two_sigma2 = 1.0 / (2.0 * sigma * sigma);
    let mut kernel = vec![0.0_f32; radius + 1];
    let mut w_sum = 0.0_f32;
    for (k, slot) in kernel.iter_mut().enumerate() {
        let kf = k as f32;
        let w = (-kf * kf * inv_two_sigma2).exp();
        *slot = w;
        w_sum += if k == 0 { w } else { 2.0 * w };
    }
    let inv_sum = 1.0 / w_sum;
    for w in &mut kernel {
        *w *= inv_sum;
    }

    // 3. Horizontal separable pass: bright -> temp
    let mut temp = vec![[0.0_f32; 3]; n];
    for y in 0..height {
        let row = y * width;
        for x in 0..width {
            let c0 = bright[row + x];
            let w0 = kernel[0];
            let mut acc = [c0[0] * w0, c0[1] * w0, c0[2] * w0];
            for k in 1..=radius {
                let wk = kernel[k];
                let xl = x.saturating_sub(k);
                let xr = (x + k).min(width - 1);
                let pl = bright[row + xl];
                let pr = bright[row + xr];
                acc[0] += (pl[0] + pr[0]) * wk;
                acc[1] += (pl[1] + pr[1]) * wk;
                acc[2] += (pl[2] + pr[2]) * wk;
            }
            temp[row + x] = acc;
        }
    }

    // 4. Vertical separable pass: temp -> add directly into hdr
    for y in 0..height {
        for x in 0..width {
            let c0 = temp[y * width + x];
            let w0 = kernel[0];
            let mut acc = [c0[0] * w0, c0[1] * w0, c0[2] * w0];
            for k in 1..=radius {
                let wk = kernel[k];
                let yt = y.saturating_sub(k);
                let yb = (y + k).min(height - 1);
                let pt = temp[yt * width + x];
                let pb = temp[yb * width + x];
                acc[0] += (pt[0] + pb[0]) * wk;
                acc[1] += (pt[1] + pb[1]) * wk;
                acc[2] += (pt[2] + pb[2]) * wk;
            }
            let dst = &mut hdr[y * width + x];
            dst[0] += acc[0] * intensity;
            dst[1] += acc[1] * intensity;
            dst[2] += acc[2] * intensity;
        }
    }

    true
}

/// Convert a linear HDR pixel to sRGB `[u8; 3]` for toon rendering:
/// - Values in `[0, 1]` map with exact `linear_to_srgb` so palette colours never shift.
/// - Super-white emissive values (`max > 1.0`) softly desaturate slightly toward a hot bright
///   core while clamping cleanly to `[0, 1]`.
#[inline]
pub fn toon_hdr_to_srgb_u8(lin: [f32; 3]) -> [u8; 3] {
    let peak = lin[0].max(lin[1]).max(lin[2]);
    let mapped = if peak <= 1.0 {
        [
            lin[0].clamp(0.0, 1.0),
            lin[1].clamp(0.0, 1.0),
            lin[2].clamp(0.0, 1.0),
        ]
    } else {
        // Softly lift lower channels toward a luminous white-hot core when peak > 1.0
        let excess = (peak - 1.0).min(4.0);
        let lift = (excess / (excess + 2.2)) * 0.55;
        [
            (lin[0] + lift).clamp(0.0, 1.0),
            (lin[1] + lift).clamp(0.0, 1.0),
            (lin[2] + lift).clamp(0.0, 1.0),
        ]
    };
    [
        (linear_to_srgb(mapped[0]) * 255.0).round().clamp(0.0, 255.0) as u8,
        (linear_to_srgb(mapped[1]) * 255.0).round().clamp(0.0, 255.0) as u8,
        (linear_to_srgb(mapped[2]) * 255.0).round().clamp(0.0, 255.0) as u8,
    ]
}
