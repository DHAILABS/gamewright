//! Image textures: decoding (PNG/JPEG up to 4096 px/side), SHA-256 hashing,
//! seam detection & repair, seeded histogram-preserving stochastic tiling,
//! derived height/normal/roughness/AO maps, style simplifications (painted & toon),
//! and import check sheet rendering.

use std::collections::HashMap;
use std::f64::consts::PI;
use std::io::Cursor;
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Serialize};

use crate::delight::{delight_rgb8, delight_rgb8_fast};
use crate::material::{BaseMaterial, PbrSample};
use crate::math::{linear_to_srgb, linear_to_srgb_u8_fast, round4, srgb_u8_to_linear, Color};
use crate::pbr::{blit_image, draw_badge_label, draw_label_rgb, draw_rect_border};
use crate::render::RenderedImage;

pub const MAX_IMAGE_DIM: u32 = 4096;
/// Seam strength threshold above which `tile="auto"` repairs borders and `image_seam` warns on `tile="plain"`.
pub const SEAM_REPAIR_THRESHOLD: f64 = 0.08;
pub const SEAM_WARN_THRESHOLD: f64 = 0.12;
/// Residual baked-light threshold above which `image_lit` warns.
pub const LIT_WARN_THRESHOLD: f64 = 0.16;
/// Busyness threshold above which `style="toon"` falls back to the image's average colour.
pub const TOON_BUSY_THRESHOLD: f64 = 0.55;
/// Repeat count across a face above which `tile="auto"` breaks repetition and `image_repeats` warns on `tile="plain"`.
pub const REPEATS_AUTO_THRESHOLD: f64 = 2.5;
pub const REPEATS_WARN_THRESHOLD: f64 = 3.0;

const IMAGE_MAPS_CACHE_MAX: usize = 32;

// ---------------------------------------------------------------------------
// Pure-Rust SHA-256 (FIPS 180-4, zero external dependencies)
// ---------------------------------------------------------------------------

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// Compute lowercase hexadecimal SHA-256 digest of `data`.
pub fn sha256_hex(data: &[u8]) -> String {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
        0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0_u32; 64];
    for chunk in padded.chunks_exact(64) {
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = String::with_capacity(64);
    for word in h {
        use std::fmt::Write;
        let _ = write!(&mut out, "{word:08x}");
    }
    out
}

// ---------------------------------------------------------------------------
// PNG / JPEG decoding (up to 4096 px/side)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub has_alpha: bool,
    pub format: &'static str,
    pub rgba: Vec<u8>,
}

pub fn decode_image_bytes(bytes: &[u8]) -> Result<DecodedImage, String> {
    if bytes.len() >= 8 && bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        decode_png_bytes(bytes)
    } else if bytes.len() >= 3 && bytes[0] == 0xff && bytes[1] == 0xd8 && bytes[2] == 0xff {
        decode_jpeg_bytes(bytes)
    } else {
        Err("image: unsupported format; expected a PNG or JPEG file".to_string())
    }
}

fn decode_png_bytes(bytes: &[u8]) -> Result<DecodedImage, String> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("image: failed to decode PNG header: {e}"))?;
    let info_hdr = reader.info();
    let w = info_hdr.width;
    let h = info_hdr.height;
    if w == 0 || h == 0 {
        return Err("image: PNG has zero width or height".to_string());
    }
    if w > MAX_IMAGE_DIM || h > MAX_IMAGE_DIM {
        return Err(format!(
            "image: PNG dimensions {w}x{h} exceed maximum {MAX_IMAGE_DIM}x{MAX_IMAGE_DIM} px"
        ));
    }
    let mut buf = vec![0_u8; reader.output_buffer_size()];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("image: failed to decode PNG pixels: {e}"))?;
    let data = &buf[..info.buffer_size()];
    let num_px = (w as usize) * (h as usize);
    let mut rgba = vec![255_u8; num_px * 4];
    let mut has_alpha = false;

    match info.color_type {
        png::ColorType::Rgb => {
            for i in 0..num_px {
                rgba[i * 4] = data[i * 3];
                rgba[i * 4 + 1] = data[i * 3 + 1];
                rgba[i * 4 + 2] = data[i * 3 + 2];
                rgba[i * 4 + 3] = 255;
            }
        }
        png::ColorType::Rgba => {
            rgba.copy_from_slice(&data[..num_px * 4]);
            has_alpha = data.chunks_exact(4).any(|px| px[3] < 255);
        }
        png::ColorType::Grayscale => {
            for i in 0..num_px {
                let g = data[i];
                rgba[i * 4] = g;
                rgba[i * 4 + 1] = g;
                rgba[i * 4 + 2] = g;
                rgba[i * 4 + 3] = 255;
            }
        }
        png::ColorType::GrayscaleAlpha => {
            for i in 0..num_px {
                let g = data[i * 2];
                let a = data[i * 2 + 1];
                rgba[i * 4] = g;
                rgba[i * 4 + 1] = g;
                rgba[i * 4 + 2] = g;
                rgba[i * 4 + 3] = a;
                if a < 255 {
                    has_alpha = true;
                }
            }
        }
        other => {
            return Err(format!("image: unsupported PNG colour type {other:?}"));
        }
    }

    Ok(DecodedImage {
        width: w,
        height: h,
        has_alpha,
        format: "png",
        rgba,
    })
}

fn decode_jpeg_bytes(bytes: &[u8]) -> Result<DecodedImage, String> {
    let mut decoder = jpeg_decoder::Decoder::new(Cursor::new(bytes));
    decoder
        .read_info()
        .map_err(|e| format!("image: failed to decode JPEG header: {e}"))?;
    let info = decoder
        .info()
        .ok_or_else(|| "image: JPEG missing image header".to_string())?;
    let w = info.width as u32;
    let h = info.height as u32;
    if w == 0 || h == 0 {
        return Err("image: JPEG has zero width or height".to_string());
    }
    if w > MAX_IMAGE_DIM || h > MAX_IMAGE_DIM {
        return Err(format!(
            "image: JPEG dimensions {w}x{h} exceed maximum {MAX_IMAGE_DIM}x{MAX_IMAGE_DIM} px"
        ));
    }
    let pixels = decoder
        .decode()
        .map_err(|e| format!("image: failed to decode JPEG pixels: {e}"))?;
    let num_px = (w as usize) * (h as usize);
    let mut rgba = vec![255_u8; num_px * 4];
    match info.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => {
            for i in 0..num_px {
                rgba[i * 4] = pixels[i * 3];
                rgba[i * 4 + 1] = pixels[i * 3 + 1];
                rgba[i * 4 + 2] = pixels[i * 3 + 2];
                rgba[i * 4 + 3] = 255;
            }
        }
        jpeg_decoder::PixelFormat::L8 => {
            for i in 0..num_px {
                let g = pixels[i];
                rgba[i * 4] = g;
                rgba[i * 4 + 1] = g;
                rgba[i * 4 + 2] = g;
                rgba[i * 4 + 3] = 255;
            }
        }
        jpeg_decoder::PixelFormat::CMYK32 => {
            for i in 0..num_px {
                let c = pixels[i * 4] as f32 / 255.0;
                let m = pixels[i * 4 + 1] as f32 / 255.0;
                let y = pixels[i * 4 + 2] as f32 / 255.0;
                let k = pixels[i * 4 + 3] as f32 / 255.0;
                // Adobe inverted CMYK convention used by jpeg-decoder
                rgba[i * 4] = ((c * k) * 255.0).round().clamp(0.0, 255.0) as u8;
                rgba[i * 4 + 1] = ((m * k) * 255.0).round().clamp(0.0, 255.0) as u8;
                rgba[i * 4 + 2] = ((y * k) * 255.0).round().clamp(0.0, 255.0) as u8;
                rgba[i * 4 + 3] = 255;
            }
        }
        other => {
            return Err(format!("image: unsupported JPEG pixel format {other:?}"));
        }
    }

    Ok(DecodedImage {
        width: w,
        height: h,
        has_alpha: false,
        format: "jpg",
        rgba,
    })
}

fn rgba_to_rgb(rgba: &[u8]) -> Vec<u8> {
    let n = rgba.len() / 4;
    let mut rgb = Vec::with_capacity(n * 3);
    for px in rgba.chunks_exact(4) {
        rgb.push(px[0]);
        rgb.push(px[1]);
        rgb.push(px[2]);
    }
    rgb
}

// ---------------------------------------------------------------------------
// ImageKind & ImageTileMode
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageKind {
    Wood,
    Stone,
    Metal,
    Fabric,
    Ground,
    Plant,
    Painted,
}

impl ImageKind {
    pub const ALL: [Self; 7] = [
        Self::Wood,
        Self::Stone,
        Self::Metal,
        Self::Fabric,
        Self::Ground,
        Self::Plant,
        Self::Painted,
    ];

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "wood" => Ok(Self::Wood),
            "stone" => Ok(Self::Stone),
            "metal" => Ok(Self::Metal),
            "fabric" => Ok(Self::Fabric),
            "ground" => Ok(Self::Ground),
            "plant" => Ok(Self::Plant),
            "painted" => Ok(Self::Painted),
            _ => Err(format!(
                "kind: unknown image kind {raw:?}; valid kinds are 'wood', 'stone', 'metal', 'fabric', 'ground', 'plant', 'painted'"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Wood => "wood",
            Self::Stone => "stone",
            Self::Metal => "metal",
            Self::Fabric => "fabric",
            Self::Ground => "ground",
            Self::Plant => "plant",
            Self::Painted => "painted",
        }
    }

    pub fn default_roughness(self) -> f32 {
        match self {
            Self::Wood => 0.62,
            Self::Stone => 0.80,
            Self::Metal => 0.34,
            Self::Fabric => 0.88,
            Self::Ground => 0.90,
            Self::Plant => 0.68,
            Self::Painted => 0.56,
        }
    }

    pub fn roughness_mod(self) -> f32 {
        match self {
            Self::Wood => 0.16,
            Self::Stone => 0.14,
            Self::Metal => 0.18,
            Self::Fabric => 0.08,
            Self::Ground => 0.10,
            Self::Plant => 0.12,
            Self::Painted => 0.12,
        }
    }

    pub fn normal_strength(self) -> f32 {
        match self {
            Self::Wood => 1.00,
            Self::Stone => 1.35,
            Self::Metal => 0.75,
            Self::Fabric => 0.90,
            Self::Ground => 1.25,
            Self::Plant => 0.80,
            Self::Painted => 0.45,
        }
    }

    pub fn default_metalness(self) -> f32 {
        match self {
            Self::Metal => 0.92,
            _ => 0.0,
        }
    }

    pub fn fallback_base_material(self) -> BaseMaterial {
        match self {
            Self::Wood => BaseMaterial::Oak,
            Self::Stone => BaseMaterial::Granite,
            Self::Metal => BaseMaterial::Steel,
            Self::Fabric => BaseMaterial::Linen,
            Self::Ground => BaseMaterial::Sandstone,
            Self::Plant => BaseMaterial::Bark,
            Self::Painted => BaseMaterial::Plaster,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageTileMode {
    #[default]
    Auto,
    Plain,
    Mirror,
    Blend,
}

impl ImageTileMode {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto" => Ok(Self::Auto),
            "plain" => Ok(Self::Plain),
            "mirror" => Ok(Self::Mirror),
            "blend" => Ok(Self::Blend),
            _ => Err(format!(
                "tile: unknown tile mode {raw:?}; valid modes are 'auto', 'plain', 'mirror', 'blend'"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Plain => "plain",
            Self::Mirror => "mirror",
            Self::Blend => "blend",
        }
    }
}

// ---------------------------------------------------------------------------
// Image Analysis: seams, baked light, busyness, main colours
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImageAnalysis {
    pub seam_strength: f64,
    pub seam_h: f64,
    pub seam_v: f64,
    pub baked_light: f64,
    pub delight_removed: f64,
    pub baked_light_after: f64,
    pub busyness: f64,
    pub average_color: String,
    pub main_colors: Vec<String>,
}

/// Report entry emitted in `report.json` under `"images"` for every picture used in a build.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImageUsedReport {
    pub name: String,
    pub sha256: String,
    pub source: String,
    pub width: u32,
    pub height: u32,
    pub use_kind: String,
    pub size_m: f64,
    pub seam_strength: f64,
    pub baked_light: f64,
    pub delight_removed: f64,
    pub baked_light_after: f64,
    pub busyness: f64,
}

#[inline]
fn rgb_dist_u8(a: &[u8], b: &[u8]) -> f64 {
    let dr = (a[0] as f64 - b[0] as f64) / 255.0;
    let dg = (a[1] as f64 - b[1] as f64) / 255.0;
    let db = (a[2] as f64 - b[2] as f64) / 255.0;
    ((dr * dr + dg * dg + db * db) / 3.0).sqrt()
}

/// Measure horizontal and vertical wraparound seam strength in `[0.0, 1.0]`.
///
/// Compares opposite borders (`x=0` vs `x=W-1` and `y=0` vs `y=H-1`, both 1-px edge and 4-px
/// strip averages) against the image's own interior adjacent-pixel step so noisy-but-seamless
/// textures stay near `0.0` while misaligned seams jump sharply.
pub fn measure_seam_strength(width: u32, height: u32, rgb: &[u8]) -> (f64, f64, f64) {
    let w = width as usize;
    let h = height as usize;
    if w < 4 || h < 4 || rgb.len() < w * h * 3 {
        return (0.0, 0.0, 0.0);
    }

    let strip = (w.min(h) / 64).clamp(2, 6);

    // Horizontal seam: left edge vs right edge
    let mut border_px_h = 0.0_f64;
    let mut border_strip_h = 0.0_f64;
    for y in 0..h {
        let row = y * w;
        let left0 = &rgb[(row) * 3..(row) * 3 + 3];
        let right0 = &rgb[(row + w - 1) * 3..(row + w - 1) * 3 + 3];
        border_px_h += rgb_dist_u8(left0, right0);

        let mut ml = [0.0_f64; 3];
        let mut mr = [0.0_f64; 3];
        for k in 0..strip {
            let il = (row + k) * 3;
            let ir = (row + w - 1 - k) * 3;
            for c in 0..3 {
                ml[c] += rgb[il + c] as f64;
                mr[c] += rgb[ir + c] as f64;
            }
        }
        let inv = 1.0 / (strip as f64 * 255.0);
        let dr = (ml[0] - mr[0]) * inv;
        let dg = (ml[1] - mr[1]) * inv;
        let db = (ml[2] - mr[2]) * inv;
        border_strip_h += ((dr * dr + dg * dg + db * db) / 3.0).sqrt();
    }
    border_px_h /= h as f64;
    border_strip_h /= h as f64;

    // Sample interior vertical lines to establish baseline adjacent step
    let n_samples_x = 12_usize.min(w.saturating_sub(2 * strip + 2)).max(1);
    let mut int_px_h = 0.0_f64;
    let mut int_strip_h = 0.0_f64;
    for si in 0..n_samples_x {
        let sx = strip + ((si + 1) * (w - 2 * strip - 1)) / (n_samples_x + 1);
        let mut spx = 0.0_f64;
        let mut sstr = 0.0_f64;
        for y in 0..h {
            let row = y * w;
            let a = &rgb[(row + sx) * 3..(row + sx) * 3 + 3];
            let b = &rgb[(row + sx + 1) * 3..(row + sx + 1) * 3 + 3];
            spx += rgb_dist_u8(a, b);

            let mut ml = [0.0_f64; 3];
            let mut mr = [0.0_f64; 3];
            for k in 0..strip {
                let il = (row + sx - k) * 3;
                let ir = (row + sx + 1 + k) * 3;
                for c in 0..3 {
                    ml[c] += rgb[il + c] as f64;
                    mr[c] += rgb[ir + c] as f64;
                }
            }
            let inv = 1.0 / (strip as f64 * 255.0);
            let dr = (ml[0] - mr[0]) * inv;
            let dg = (ml[1] - mr[1]) * inv;
            let db = (ml[2] - mr[2]) * inv;
            sstr += ((dr * dr + dg * dg + db * db) / 3.0).sqrt();
        }
        int_px_h += spx / (h as f64);
        int_strip_h += sstr / (h as f64);
    }
    int_px_h /= n_samples_x as f64;
    int_strip_h /= n_samples_x as f64;

    // Vertical seam: top edge vs bottom edge
    let mut border_px_v = 0.0_f64;
    let mut border_strip_v = 0.0_f64;
    for x in 0..w {
        let top0 = &rgb[x * 3..x * 3 + 3];
        let bot0 = &rgb[((h - 1) * w + x) * 3..((h - 1) * w + x) * 3 + 3];
        border_px_v += rgb_dist_u8(top0, bot0);

        let mut mt = [0.0_f64; 3];
        let mut mb = [0.0_f64; 3];
        for k in 0..strip {
            let it = (k * w + x) * 3;
            let ib = ((h - 1 - k) * w + x) * 3;
            for c in 0..3 {
                mt[c] += rgb[it + c] as f64;
                mb[c] += rgb[ib + c] as f64;
            }
        }
        let inv = 1.0 / (strip as f64 * 255.0);
        let dr = (mt[0] - mb[0]) * inv;
        let dg = (mt[1] - mb[1]) * inv;
        let db = (mt[2] - mb[2]) * inv;
        border_strip_v += ((dr * dr + dg * dg + db * db) / 3.0).sqrt();
    }
    border_px_v /= w as f64;
    border_strip_v /= w as f64;

    let n_samples_y = 12_usize.min(h.saturating_sub(2 * strip + 2)).max(1);
    let mut int_px_v = 0.0_f64;
    let mut int_strip_v = 0.0_f64;
    for si in 0..n_samples_y {
        let sy = strip + ((si + 1) * (h - 2 * strip - 1)) / (n_samples_y + 1);
        let mut spx = 0.0_f64;
        let mut sstr = 0.0_f64;
        for x in 0..w {
            let a = &rgb[(sy * w + x) * 3..(sy * w + x) * 3 + 3];
            let b = &rgb[((sy + 1) * w + x) * 3..((sy + 1) * w + x) * 3 + 3];
            spx += rgb_dist_u8(a, b);

            let mut mt = [0.0_f64; 3];
            let mut mb = [0.0_f64; 3];
            for k in 0..strip {
                let it = ((sy - k) * w + x) * 3;
                let ib = ((sy + 1 + k) * w + x) * 3;
                for c in 0..3 {
                    mt[c] += rgb[it + c] as f64;
                    mb[c] += rgb[ib + c] as f64;
                }
            }
            let inv = 1.0 / (strip as f64 * 255.0);
            let dr = (mt[0] - mb[0]) * inv;
            let dg = (mt[1] - mb[1]) * inv;
            let db = (mt[2] - mb[2]) * inv;
            sstr += ((dr * dr + dg * dg + db * db) / 3.0).sqrt();
        }
        int_px_v += spx / (w as f64);
        int_strip_v += sstr / (w as f64);
    }
    int_px_v /= n_samples_y as f64;
    int_strip_v /= n_samples_y as f64;

    let seam_h = (((border_strip_h - int_strip_h * 1.15).max(0.0) * 2.2)
        + ((border_px_h - int_px_h * 1.25).max(0.0) * 1.5))
    .clamp(0.0, 1.0);
    let seam_v = (((border_strip_v - int_strip_v * 1.15).max(0.0) * 2.2)
        + ((border_px_v - int_px_v * 1.25).max(0.0) * 1.5))
    .clamp(0.0, 1.0);
    (seam_h.max(seam_v), seam_h, seam_v)
}

/// Measure visual busyness (high-frequency edge density + colour spread) in `[0.0, 1.0]`.
pub fn measure_busyness(width: u32, height: u32, rgb: &[u8]) -> f64 {
    let w = width as usize;
    let h = height as usize;
    if w < 2 || h < 2 || rgb.len() < w * h * 3 {
        return 0.0;
    }
    // Downsample to at most 256x256 so busyness is resolution-independent!
    let sw = w.min(256);
    let sh = h.min(256);
    let mut small = vec![[0.0_f64; 3]; sw * sh];
    let mut cnt = vec![0_usize; sw * sh];
    for py in 0..h {
        let dy = (py * sh) / h;
        let row = py * w;
        for px in 0..w {
            let dx = (px * sw) / w;
            let i = (row + px) * 3;
            let si = dy * sw + dx;
            small[si][0] += rgb[i] as f64 / 255.0;
            small[si][1] += rgb[i + 1] as f64 / 255.0;
            small[si][2] += rgb[i + 2] as f64 / 255.0;
            cnt[si] += 1;
        }
    }
    for si in 0..(sw * sh) {
        if cnt[si] > 0 {
            let inv = 1.0 / (cnt[si] as f64);
            small[si][0] *= inv;
            small[si][1] *= inv;
            small[si][2] *= inv;
        }
    }

    let mut grad_sum = 0.0_f64;
    let mut strong_edges = 0_usize;
    let mut total = 0_usize;
    for y in 0..sh {
        let y1 = (y + 1) % sh;
        for x in 0..sw {
            let x1 = (x + 1) % sw;
            let c0 = small[y * sw + x];
            let cx = small[y * sw + x1];
            let cy = small[y1 * sw + x];
            let dx = ((cx[0] - c0[0]).powi(2) + (cx[1] - c0[1]).powi(2) + (cx[2] - c0[2]).powi(2))
                .sqrt();
            let dy = ((cy[0] - c0[0]).powi(2) + (cy[1] - c0[1]).powi(2) + (cy[2] - c0[2]).powi(2))
                .sqrt();
            let g = dx.hypot(dy);
            grad_sum += g;
            if g > 0.14 {
                strong_edges += 1;
            }
            total += 1;
        }
    }
    let mean_grad = grad_sum / (total.max(1) as f64);
    let edge_frac = (strong_edges as f64) / (total.max(1) as f64);
    (mean_grad * 3.2 + edge_frac * 0.75).clamp(0.0, 1.0)
}

/// Extract average sRGB hex colour and `k` deterministic dominant sRGB hex colours (k-means++ init).
pub fn extract_dominant_colors(width: u32, height: u32, rgba: &[u8], k: usize) -> (String, Vec<String>) {
    let w = width as usize;
    let h = height as usize;
    let n_px = w * h;
    if n_px == 0 || rgba.len() < n_px * 4 {
        return ("#808080".to_string(), vec!["#808080".to_string()]);
    }

    let stride = (n_px / 4096).max(1);
    let mut samples: Vec<[f64; 3]> = Vec::with_capacity(4096);
    let mut avg_lin = [0.0_f64; 3];
    let mut avg_w = 0.0_f64;
    for idx in (0..n_px).step_by(stride) {
        let a = rgba[idx * 4 + 3] as f64 / 255.0;
        if a < 0.25 {
            continue;
        }
        let r = rgba[idx * 4] as f64 / 255.0;
        let g = rgba[idx * 4 + 1] as f64 / 255.0;
        let b = rgba[idx * 4 + 2] as f64 / 255.0;
        samples.push([r, g, b]);
        avg_lin[0] += srgb_u8_to_linear(rgba[idx * 4]) as f64 * a;
        avg_lin[1] += srgb_u8_to_linear(rgba[idx * 4 + 1]) as f64 * a;
        avg_lin[2] += srgb_u8_to_linear(rgba[idx * 4 + 2]) as f64 * a;
        avg_w += a;
    }
    if samples.is_empty() {
        return ("#808080".to_string(), vec!["#808080".to_string()]);
    }
    let avg_hex = format!(
        "#{:02x}{:02x}{:02x}",
        (linear_to_srgb((avg_lin[0] / avg_w) as f32) * 255.0).round().clamp(0.0, 255.0) as u8,
        (linear_to_srgb((avg_lin[1] / avg_w) as f32) * 255.0).round().clamp(0.0, 255.0) as u8,
        (linear_to_srgb((avg_lin[2] / avg_w) as f32) * 255.0).round().clamp(0.0, 255.0) as u8,
    );

    let k = k.clamp(1, 8).min(samples.len());
    // Deterministic farthest-point seeding starting from sample closest to mean
    let mean_srgb = [
        samples.iter().map(|s| s[0]).sum::<f64>() / samples.len() as f64,
        samples.iter().map(|s| s[1]).sum::<f64>() / samples.len() as f64,
        samples.iter().map(|s| s[2]).sum::<f64>() / samples.len() as f64,
    ];
    let mut centers: Vec<[f64; 3]> = Vec::with_capacity(k);
    centers.push(mean_srgb);
    while centers.len() < k {
        let mut best_d = -1.0_f64;
        let mut best_c = samples[0];
        for s in &samples {
            let mut min_d = f64::INFINITY;
            for c in &centers {
                let d = (s[0] - c[0]).powi(2) + (s[1] - c[1]).powi(2) + (s[2] - c[2]).powi(2);
                if d < min_d {
                    min_d = d;
                }
            }
            if min_d > best_d {
                best_d = min_d;
                best_c = *s;
            }
        }
        if best_d < 1e-6 {
            break;
        }
        centers.push(best_c);
    }

    // 10 deterministic Lloyd k-means iterations
    let mut counts = vec![0_usize; centers.len()];
    for _ in 0..10 {
        let mut sums = vec![[0.0_f64; 3]; centers.len()];
        counts.fill(0);
        for s in &samples {
            let mut best_i = 0_usize;
            let mut best_d = f64::INFINITY;
            for (ci, c) in centers.iter().enumerate() {
                let d = (s[0] - c[0]).powi(2) + (s[1] - c[1]).powi(2) + (s[2] - c[2]).powi(2);
                if d < best_d {
                    best_d = d;
                    best_i = ci;
                }
            }
            sums[best_i][0] += s[0];
            sums[best_i][1] += s[1];
            sums[best_i][2] += s[2];
            counts[best_i] += 1;
        }
        for ci in 0..centers.len() {
            if counts[ci] > 0 {
                let inv = 1.0 / (counts[ci] as f64);
                centers[ci] = [sums[ci][0] * inv, sums[ci][1] * inv, sums[ci][2] * inv];
            }
        }
    }

    let mut ranked: Vec<(usize, [f64; 3])> = counts.into_iter().zip(centers).filter(|(c, _)| *c > 0).collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0));
    let mut main_hexes = Vec::with_capacity(ranked.len());
    for (_, c) in ranked {
        let hex = format!(
            "#{:02x}{:02x}{:02x}",
            (c[0] * 255.0).round().clamp(0.0, 255.0) as u8,
            (c[1] * 255.0).round().clamp(0.0, 255.0) as u8,
            (c[2] * 255.0).round().clamp(0.0, 255.0) as u8,
        );
        if !main_hexes.contains(&hex) {
            main_hexes.push(hex);
        }
    }
    if main_hexes.is_empty() {
        main_hexes.push(avg_hex.clone());
    }
    (avg_hex, main_hexes)
}

pub fn analyze_image_rgba(width: u32, height: u32, rgba: &[u8]) -> ImageAnalysis {
    let rgb = rgba_to_rgb(rgba);
    let (seam_strength, seam_h, seam_v) = measure_seam_strength(width, height, &rgb);
    let delight = delight_rgb8(width, height, &rgb);
    let busyness = measure_busyness(width, height, &delight.rgb);
    let (average_color, main_colors) = extract_dominant_colors(width, height, rgba, 4);
    ImageAnalysis {
        seam_strength: round4(seam_strength),
        seam_h: round4(seam_h),
        seam_v: round4(seam_v),
        baked_light: round4(delight.baked_light_before),
        delight_removed: round4(delight.removed),
        baked_light_after: round4(delight.baked_light_after),
        busyness: round4(busyness),
        average_color,
        main_colors,
    }
}

// ---------------------------------------------------------------------------
// Two-pass 1D seamless border repair (variance-preserving)
// ---------------------------------------------------------------------------

#[inline]
fn smoothstep(edge0: f64, edge1: f64, x: f64) -> f64 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Repair horizontal and vertical wraparound seams via two orthogonal 1D half-shifted
/// variance-preserving blends. Guarantees zero discontinuity across both X and Y borders
/// without introducing any interior seam.
pub fn repair_seams_rgb8(width: u32, height: u32, rgb: &[u8]) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    if w < 8 || h < 8 || rgb.len() < w * h * 3 {
        return rgb.to_vec();
    }

    // Convert to linear RGB and compute mean for variance-preserving blending
    let mut lin = vec![[0.0_f32; 3]; w * h];
    let mut mean = [0.0_f64; 3];
    for i in 0..(w * h) {
        let r = srgb_u8_to_linear(rgb[i * 3]);
        let g = srgb_u8_to_linear(rgb[i * 3 + 1]);
        let b = srgb_u8_to_linear(rgb[i * 3 + 2]);
        lin[i] = [r, g, b];
        mean[0] += r as f64;
        mean[1] += g as f64;
        mean[2] += b as f64;
    }
    let inv_n = 1.0 / ((w * h) as f64);
    let mu = [(mean[0] * inv_n) as f32, (mean[1] * inv_n) as f32, (mean[2] * inv_n) as f32];

    let blend_var = |a: [f32; 3], b: [f32; 3], w_a: f32| -> [f32; 3] {
        let w_b = 1.0 - w_a;
        let inv_norm = 1.0 / (w_a * w_a + w_b * w_b).sqrt().max(1e-5);
        [
            (mu[0] + (w_a * (a[0] - mu[0]) + w_b * (b[0] - mu[0])) * inv_norm).clamp(0.0, 1.0),
            (mu[1] + (w_a * (a[1] - mu[1]) + w_b * (b[1] - mu[1])) * inv_norm).clamp(0.0, 1.0),
            (mu[2] + (w_a * (a[2] - mu[2]) + w_b * (b[2] - mu[2])) * inv_norm).clamp(0.0, 1.0),
        ]
    };

    const BAND: f64 = 0.20;
    // Pick the quietest interior cut in [0.28..0.72] rather than hardcoding w/2,
    // so an interior joint or symmetry edge right at the center is never moved onto the border.
    let mut shift_x = w / 2;
    let mut best_dx = f64::INFINITY;
    let x_lo = (w * 28 / 100).max(2);
    let x_hi = (w * 72 / 100).min(w.saturating_sub(2));
    let y_step = (h / 32).max(1);
    for cand in x_lo..=x_hi {
        let mut diff = 0.0_f64;
        let mut y = 0;
        while y < h {
            let a = lin[y * w + cand - 1];
            let b = lin[y * w + cand];
            diff += ((a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs()) as f64;
            y += y_step;
        }
        if diff < best_dx {
            best_dx = diff;
            shift_x = cand;
        }
    }

    let mut shift_y = h / 2;
    let mut best_dy = f64::INFINITY;
    let y_lo = (h * 28 / 100).max(2);
    let y_hi = (h * 72 / 100).min(h.saturating_sub(2));
    let x_step = (w / 32).max(1);
    for cand in y_lo..=y_hi {
        let mut diff = 0.0_f64;
        let mut x = 0;
        while x < w {
            let a = lin[(cand - 1) * w + x];
            let b = lin[cand * w + x];
            diff += ((a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs()) as f64;
            x += x_step;
        }
        if diff < best_dy {
            best_dy = diff;
            shift_y = cand;
        }
    }

    // Pass 1: horizontal seam repair (parallelized across rows)
    let mut pass1 = vec![[0.0_f32; 3]; w * h];
    let n_threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .clamp(1, 6)
        .min(h.max(1));
    let rows_per_chunk = (h + n_threads - 1) / n_threads;
    let lin_ref = &lin;

    std::thread::scope(|scope| {
        for (chunk_idx, p1_chunk) in pass1.chunks_mut(rows_per_chunk * w).enumerate() {
            let y_start = chunk_idx * rows_per_chunk;
            scope.spawn(move || {
                let rows = p1_chunk.len() / w;
                for dy in 0..rows {
                    let y = y_start + dy;
                    let v = (y as f64) / (h as f64);
                    let wave = 0.02 * (v * PI * 4.0).sin() + 0.012 * (v * PI * 10.0 + 1.3).cos();
                    let band_w = (BAND + wave).clamp(0.10, 0.28);
                    let row = y * w;
                    let dst_row = &mut p1_chunk[dy * w..(dy + 1) * w];
                    for x in 0..w {
                        let u = (x as f64 + 0.5) / (w as f64);
                        let d = u.min(1.0 - u);
                        let wa = smoothstep(0.0, band_w, d) as f32;
                        let orig = lin_ref[row + x];
                        let sh = lin_ref[row + (x + shift_x) % w];
                        dst_row[x] = blend_var(orig, sh, wa);
                    }
                }
            });
        }
    });

    // Pass 2: vertical seam repair on pass1 (parallelized across rows, fast LUT sRGB output)
    let mut out = vec![0_u8; w * h * 3];
    let pass1_ref = &pass1;
    let wave_x: Vec<f64> = (0..w)
        .map(|x| {
            let u = (x as f64) / (w as f64);
            (BAND + 0.02 * (u * PI * 4.0 + 0.7).sin() + 0.012 * (u * PI * 10.0 + 2.1).cos())
                .clamp(0.10, 0.28)
        })
        .collect();
    let wave_x_ref = &wave_x;

    std::thread::scope(|scope| {
        for (chunk_idx, out_chunk) in out.chunks_mut(rows_per_chunk * w * 3).enumerate() {
            let y_start = chunk_idx * rows_per_chunk;
            scope.spawn(move || {
                let rows = out_chunk.len() / (w * 3);
                for dy in 0..rows {
                    let y = y_start + dy;
                    let v = (y as f64 + 0.5) / (h as f64);
                    let d = v.min(1.0 - v);
                    let sy = (y + shift_y) % h;
                    let dst_row = &mut out_chunk[dy * w * 3..(dy + 1) * w * 3];
                    for x in 0..w {
                        let wa = smoothstep(0.0, wave_x_ref[x], d) as f32;
                        let orig = pass1_ref[y * w + x];
                        let sh = pass1_ref[sy * w + x];
                        let c = blend_var(orig, sh, wa);
                        let i = x * 3;
                        dst_row[i] = linear_to_srgb_u8_fast(c[0]);
                        dst_row[i + 1] = linear_to_srgb_u8_fast(c[1]);
                        dst_row[i + 2] = linear_to_srgb_u8_fast(c[2]);
                    }
                }
            });
        }
    });

    out
}

// ---------------------------------------------------------------------------
// Derived height, normal, roughness, micro-AO, painted & toon maps
// ---------------------------------------------------------------------------

/// Derive height (`[0, 1]`), tangent-space normal (`[nx, ny, nz]`), roughness (`[0.04, 1.0]`),
/// and micro-AO (`[0.60, 1.0]`) from an sRGB RGB8 texture.
pub fn derive_pbr_maps_from_rgb8(
    width: u32,
    height: u32,
    rgb: &[u8],
    kind: Option<ImageKind>,
    explicit_roughness: Option<f64>,
    relief: f64,
    periodic: bool,
) -> (Vec<f32>, Vec<[f32; 3]>, Vec<f32>, Vec<f32>) {
    let w = width as usize;
    let h = height as usize;
    let n = w * h;
    if n == 0 || rgb.len() < n * 3 {
        return (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    }

    // 1. Perceptual luminance -> lightly 3x3 smoothed height (avoids single-pixel JPEG noise bloat)
    let mut luma = vec![0.0_f32; n];
    for i in 0..n {
        luma[i] = (0.2126 * rgb[i * 3] as f32
            + 0.7152 * rgb[i * 3 + 1] as f32
            + 0.0722 * rgb[i * 3 + 2] as f32)
            / 255.0;
    }

    let idx_at = |x: isize, y: isize| -> usize {
        let cx = if periodic {
            x.rem_euclid(w as isize) as usize
        } else {
            x.clamp(0, w as isize - 1) as usize
        };
        let cy = if periodic {
            y.rem_euclid(h as isize) as usize
        } else {
            y.clamp(0, h as isize - 1) as usize
        };
        cy * w + cx
    };

    // 3x3 binomial pre-smooth for band-limited normal stability
    let mut smooth_l = vec![0.0_f32; n];
    for y in 0..h {
        let yi = y as isize;
        for x in 0..w {
            let xi = x as isize;
            let c = luma[idx_at(xi, yi)] * 4.0
                + (luma[idx_at(xi - 1, yi)]
                    + luma[idx_at(xi + 1, yi)]
                    + luma[idx_at(xi, yi - 1)]
                    + luma[idx_at(xi, yi + 1)])
                    * 2.0
                + (luma[idx_at(xi - 1, yi - 1)]
                    + luma[idx_at(xi + 1, yi - 1)]
                    + luma[idx_at(xi - 1, yi + 1)]
                    + luma[idx_at(xi + 1, yi + 1)]);
            smooth_l[y * w + x] = c * (1.0 / 16.0);
        }
    }

    // Compute robust luminance span (p05..p95) so height map normalizes gently without clipping
    let mut hist = [0_usize; 256];
    for &v in &smooth_l {
        let bin = (v * 255.0).round().clamp(0.0, 255.0) as usize;
        hist[bin] += 1;
    }
    let mut acc = 0_usize;
    let mut p05 = 0.0_f32;
    let mut p95 = 1.0_f32;
    let mut got05 = false;
    for (b, &cnt) in hist.iter().enumerate() {
        acc += cnt;
        if !got05 && acc * 20 >= n {
            p05 = b as f32 / 255.0;
            got05 = true;
        }
        if acc * 20 >= n * 19 {
            p95 = b as f32 / 255.0;
            break;
        }
    }
    let span = (p95 - p05).max(0.18);

    // Local mean via separable box blur (radius ~5% of size, clamped 2..16) for crevice micro-AO
    let br = ((w.min(h) as f32 * 0.03).round() as usize).clamp(2, 14);
    let local_mean = separable_box_blur_f32(&smooth_l, w, h, br, periodic);

    let mut height_map = vec![0.5_f32; n];
    for i in 0..n {
        let norm_abs = ((smooth_l[i] - p05) / span).clamp(0.0, 1.0);
        let detail_rel = (0.5 + (smooth_l[i] - local_mean[i]) * 2.2).clamp(0.0, 1.0);
        // 65% local detail + 35% global luminance so plank grooves/bricks sink cleanly
        height_map[i] = (0.35 * norm_abs + 0.65 * detail_rel).clamp(0.0, 1.0);
    }

    // 2. Sobel tangent-space normal map from height_map
    // Scale inversely with mild resolution factor so 256px vs 1024px have consistent visual slope.
    let kind_norm_k = kind.map_or(0.85_f32, ImageKind::normal_strength);
    let res_scale = ((w.min(h) as f32) / 512.0).sqrt().clamp(0.65, 1.6);
    let norm_strength = (kind_norm_k * (relief as f32) * 2.4 * res_scale).max(0.0);

    let mut normal_map = vec![[0.0_f32, 0.0, 1.0]; n];
    let base_r = explicit_roughness
        .map(|v| (v as f32).clamp(0.04, 1.0))
        .unwrap_or_else(|| kind.map_or(0.68, ImageKind::default_roughness));
    let r_mod = kind.map_or(0.12, ImageKind::roughness_mod);
    let mut roughness_map = vec![base_r; n];
    let mut micro_ao = vec![1.0_f32; n];

    let n_threads = std::thread::available_parallelism()
        .map(|t| t.get())
        .unwrap_or(2)
        .clamp(1, 6)
        .min(h.max(1));
    let rows_per_chunk = (h + n_threads - 1) / n_threads;
    let hm_ref = &height_map;
    let lm_ref = &local_mean;
    let sl_ref = &smooth_l;

    std::thread::scope(|scope| {
        let nrm_chunks = normal_map.chunks_mut(rows_per_chunk * w);
        let rgh_chunks = roughness_map.chunks_mut(rows_per_chunk * w);
        let ao_chunks = micro_ao.chunks_mut(rows_per_chunk * w);
        for (chunk_idx, ((nrm_c, rgh_c), ao_c)) in
            nrm_chunks.zip(rgh_chunks).zip(ao_chunks).enumerate()
        {
            let y_start = chunk_idx * rows_per_chunk;
            scope.spawn(move || {
                let rows = nrm_c.len() / w;
                for dy in 0..rows {
                    let y = y_start + dy;
                    let yi = y as isize;
                    let dst_off = dy * w;
                    let src_off = y * w;
                    for x in 0..w {
                        let xi = x as isize;
                        let tl = hm_ref[idx_at(xi - 1, yi - 1)];
                        let t = hm_ref[idx_at(xi, yi - 1)];
                        let tr = hm_ref[idx_at(xi + 1, yi - 1)];
                        let l = hm_ref[idx_at(xi - 1, yi)];
                        let r = hm_ref[idx_at(xi + 1, yi)];
                        let bl = hm_ref[idx_at(xi - 1, yi + 1)];
                        let b = hm_ref[idx_at(xi, yi + 1)];
                        let br_v = hm_ref[idx_at(xi + 1, yi + 1)];

                        let dh_dx = ((tr + 2.0 * r + br_v) - (tl + 2.0 * l + bl)) * 0.25;
                        let dh_dy = ((bl + 2.0 * b + br_v) - (tl + 2.0 * t + tr)) * 0.25;
                        let grad_m = dh_dx.hypot(dh_dy);

                        let nx = -dh_dx * norm_strength;
                        let ny = -dh_dy * norm_strength;
                        let nz = 1.0_f32;
                        let inv = 1.0 / (nx * nx + ny * ny + nz * nz).sqrt().max(1e-6);
                        nrm_c[dst_off + x] = [nx * inv, ny * inv, nz * inv];

                        let i = src_off + x;
                        let h_val = hm_ref[i];
                        let dip = (lm_ref[i] - sl_ref[i]).max(0.0);
                        let rv = base_r + (0.5 - h_val) * r_mod * 1.4 + (grad_m * 0.35).min(0.10);
                        rgh_c[dst_off + x] = rv.clamp(0.04, 1.0);
                        ao_c[dst_off + x] = (1.0 - dip * 1.35).clamp(0.62, 1.0);
                    }
                }
            });
        }
    });

    (height_map, normal_map, roughness_map, micro_ao)
}

fn separable_box_blur_f32(src: &[f32], w: usize, h: usize, radius: usize, periodic: bool) -> Vec<f32> {
    if w == 0 || h == 0 {
        return Vec::new();
    }
    if radius == 0 {
        return src.to_vec();
    }
    let r = radius as isize;
    let inv = 1.0 / ((2 * radius + 1) as f32);

    // O(1)-per-pixel sliding window horizontal pass
    let mut tmp = vec![0.0_f32; w * h];
    for y in 0..h {
        let row = y * w;
        let mut sum = 0.0_f64;
        for d in -r..=r {
            let cx = if periodic {
                d.rem_euclid(w as isize) as usize
            } else {
                d.clamp(0, w as isize - 1) as usize
            };
            sum += src[row + cx] as f64;
        }
        tmp[row] = (sum as f32) * inv;
        for x in 1..w {
            let x_out = x as isize - 1 - r;
            let x_in = x as isize + r;
            let c_out = if periodic {
                x_out.rem_euclid(w as isize) as usize
            } else {
                x_out.clamp(0, w as isize - 1) as usize
            };
            let c_in = if periodic {
                x_in.rem_euclid(w as isize) as usize
            } else {
                x_in.clamp(0, w as isize - 1) as usize
            };
            sum += src[row + c_in] as f64 - src[row + c_out] as f64;
            tmp[row + x] = (sum as f32) * inv;
        }
    }

    // O(1)-per-pixel sliding window vertical pass (column-wise, cache-friendly row-major strips)
    let mut out = vec![0.0_f32; w * h];
    let mut col_sum = vec![0.0_f64; w];
    for d in -r..=r {
        let cy = if periodic {
            d.rem_euclid(h as isize) as usize
        } else {
            d.clamp(0, h as isize - 1) as usize
        };
        let srow = &tmp[cy * w..(cy + 1) * w];
        for x in 0..w {
            col_sum[x] += srow[x] as f64;
        }
    }
    for x in 0..w {
        out[x] = (col_sum[x] as f32) * inv;
    }
    for y in 1..h {
        let y_out = y as isize - 1 - r;
        let y_in = y as isize + r;
        let r_out = if periodic {
            y_out.rem_euclid(h as isize) as usize
        } else {
            y_out.clamp(0, h as isize - 1) as usize
        };
        let r_in = if periodic {
            y_in.rem_euclid(h as isize) as usize
        } else {
            y_in.clamp(0, h as isize - 1) as usize
        };
        let row_out = &tmp[r_out * w..(r_out + 1) * w];
        let row_in = &tmp[r_in * w..(r_in + 1) * w];
        let dst = &mut out[y * w..(y + 1) * w];
        for x in 0..w {
            col_sum[x] += row_in[x] as f64 - row_out[x] as f64;
            dst[x] = (col_sum[x] as f32) * inv;
        }
    }
    out
}

/// Downsample RGB8 to `(tw, th)` float sRGB `[0, 1]^3`.
fn downsample_rgb8_f32(w: usize, h: usize, rgb: &[u8], tw: usize, th: usize) -> Vec<[f32; 3]> {
    let mut out = vec![[0.0_f32; 3]; tw * th];
    let mut cnt = vec![0_u32; tw * th];
    for y in 0..h {
        let dy = (y * th) / h;
        let row = y * w;
        for x in 0..w {
            let dx = (x * tw) / w;
            let i = (row + x) * 3;
            let di = dy * tw + dx;
            out[di][0] += rgb[i] as f32 / 255.0;
            out[di][1] += rgb[i + 1] as f32 / 255.0;
            out[di][2] += rgb[i + 2] as f32 / 255.0;
            cnt[di] += 1;
        }
    }
    for di in 0..(tw * th) {
        if cnt[di] > 0 {
            let inv = 1.0 / (cnt[di] as f32);
            out[di][0] *= inv;
            out[di][1] *= inv;
            out[di][2] *= inv;
        }
    }
    out
}

/// Painterly edge-preserving Kuwahara simplification (fewer, broader brush strokes & clean edges)
/// for `style="painted"`.
fn kuwahara_simplify(src: &[[f32; 3]], w: usize, h: usize, radius: usize) -> Vec<[f32; 3]> {
    let mut out = vec![[0.0_f32; 3]; w * h];
    let r = radius as isize;
    let quad_bounds: [(isize, isize, isize, isize); 4] = [
        (-r, 0, -r, 0),
        (0, r, -r, 0),
        (-r, 0, 0, r),
        (0, r, 0, r),
    ];

    let n_threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .clamp(1, 6)
        .min(h.max(1));
    let rows_per_chunk = (h + n_threads - 1) / n_threads;

    std::thread::scope(|scope| {
        for (chunk_idx, chunk) in out.chunks_mut(rows_per_chunk * w).enumerate() {
            let y_start = chunk_idx * rows_per_chunk;
            scope.spawn(move || {
                let rows = chunk.len() / w;
                for dy_local in 0..rows {
                    let y = y_start + dy_local;
                    let dst_row = &mut chunk[dy_local * w..(dy_local + 1) * w];
                    for x in 0..w {
                        let mut best_var = f32::INFINITY;
                        let mut best_mean = src[y * w + x];
                        for &(x0, x1, y0, y1) in &quad_bounds {
                            let mut sum = [0.0_f32; 3];
                            let mut l_sum = 0.0_f32;
                            let mut l_sq = 0.0_f32;
                            let mut n = 0.0_f32;
                            for dy in y0..=y1 {
                                let cy = (y as isize + dy).rem_euclid(h as isize) as usize;
                                let row = cy * w;
                                for dx in x0..=x1 {
                                    let cx = (x as isize + dx).rem_euclid(w as isize) as usize;
                                    let c = src[row + cx];
                                    let l = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
                                    sum[0] += c[0];
                                    sum[1] += c[1];
                                    sum[2] += c[2];
                                    l_sum += l;
                                    l_sq += l * l;
                                    n += 1.0;
                                }
                            }
                            let inv = 1.0 / n.max(1.0);
                            let mean_l = l_sum * inv;
                            let var = (l_sq * inv - mean_l * mean_l).max(0.0);
                            if var < best_var {
                                best_var = var;
                                best_mean = [sum[0] * inv, sum[1] * inv, sum[2] * inv];
                            }
                        }
                        dst_row[x] = best_mean;
                    }
                }
            });
        }
    });
    out
}

/// Build the painterly simplified sRGB buffer (`<= 256x256`) for `style="painted"`.
fn build_painted_simplified(w: usize, h: usize, rgb: &[u8]) -> (u32, u32, Vec<[f32; 3]>) {
    let pw = w.min(256).max(1);
    let ph = h.min(256).max(1);
    let down = downsample_rgb8_f32(w, h, rgb, pw, ph);
    let r = (pw.min(ph) / 48).clamp(2, 4);
    let pass1 = kuwahara_simplify(&down, pw, ph, r);
    let pass2 = kuwahara_simplify(&pass1, pw, ph, (r.saturating_sub(1)).max(1));
    (pw as u32, ph as u32, pass2)
}

/// Build the flat-colour reduced toon buffer (`<= 256x256`) for `style="toon"`.
/// If `busyness >= TOON_BUSY_THRESHOLD`, collapses to the single average colour;
/// otherwise reduces to 4 flat palette clusters with 3x3 majority smoothing.
fn build_toon_quantized(
    w: usize,
    h: usize,
    rgb: &[u8],
    busyness: f64,
    avg_hex: &str,
    main_hexes: &[String],
) -> (u32, u32, Vec<[f32; 3]>, bool) {
    let tw = w.min(256).max(1);
    let th = h.min(256).max(1);
    if busyness >= TOON_BUSY_THRESHOLD || main_hexes.len() <= 1 {
        let avg_col = Color::parse(avg_hex).unwrap_or_else(|_| Color::parse("#808080").unwrap());
        let lin = avg_col.to_linear_rgb();
        let srgb = [
            linear_to_srgb(lin[0]),
            linear_to_srgb(lin[1]),
            linear_to_srgb(lin[2]),
        ];
        return (tw as u32, th as u32, vec![srgb; tw * th], true);
    }

    let palette: Vec<[f32; 3]> = main_hexes
        .iter()
        .take(4)
        .filter_map(|hx| Color::parse(hx).ok())
        .map(|c| {
            let l = c.to_linear_rgb();
            [linear_to_srgb(l[0]), linear_to_srgb(l[1]), linear_to_srgb(l[2])]
        })
        .collect();
    if palette.is_empty() {
        return (tw as u32, th as u32, vec![[0.5, 0.5, 0.5]; tw * th], true);
    }

    // Pre-smooth with 1 Kuwahara pass so flat regions stay clean and un-speckled
    let down = downsample_rgb8_f32(w, h, rgb, tw, th);
    let smooth = kuwahara_simplify(&down, tw, th, (tw.min(th) / 64).clamp(1, 3));

    let mut labels = vec![0_u8; tw * th];
    for (i, c) in smooth.iter().enumerate() {
        let mut best_k = 0_usize;
        let mut best_d = f32::INFINITY;
        for (k, p) in palette.iter().enumerate() {
            let d = (c[0] - p[0]).powi(2) + (c[1] - p[1]).powi(2) + (c[2] - p[2]).powi(2);
            if d < best_d {
                best_d = d;
                best_k = k;
            }
        }
        labels[i] = best_k as u8;
    }

    // 3x3 majority filter to eliminate stray 1-pixel islands
    let mut clean = labels.clone();
    for y in 0..th {
        for x in 0..tw {
            let mut votes = [0_u8; 4];
            for dy in -1_isize..=1 {
                let cy = (y as isize + dy).rem_euclid(th as isize) as usize;
                for dx in -1_isize..=1 {
                    let cx = (x as isize + dx).rem_euclid(tw as isize) as usize;
                    let lb = labels[cy * tw + cx] as usize;
                    if lb < 4 {
                        votes[lb] += 1;
                    }
                }
            }
            let mut best = labels[y * tw + x] as usize;
            let mut best_v = 0_u8;
            for (k, &v) in votes.iter().enumerate() {
                if v > best_v {
                    best_v = v;
                    best = k;
                }
            }
            clean[y * tw + x] = best as u8;
        }
    }

    let out: Vec<[f32; 3]> = clean.iter().map(|&lb| palette[lb as usize]).collect();
    (tw as u32, th as u32, out, false)
}

// ---------------------------------------------------------------------------
// PreparedImageMaps & Global Cache
// ---------------------------------------------------------------------------

#[derive(Debug)]
pub struct PreparedPbrMaps {
    pub albedo_lin: Vec<[f32; 3]>,
    pub mean_lin: [f32; 3],
    pub height_map: Vec<f32>,
    pub normal_map: Vec<[f32; 3]>,
    pub roughness_map: Vec<f32>,
    pub mean_roughness: f32,
    pub micro_ao: Vec<f32>,
}

#[derive(Debug)]
pub struct PreparedPaintedMaps {
    pub painted_w: u32,
    pub painted_h: u32,
    pub painted_srgb: Vec<[f32; 3]>,
    pub painted_mean_srgb: [f32; 3],
}

#[derive(Debug)]
pub struct PreparedToonMaps {
    pub toon_w: u32,
    pub toon_h: u32,
    pub toon_srgb: Vec<[f32; 3]>,
    pub toon_used_average: bool,
}

#[derive(Debug)]
pub struct PreparedImageMaps {
    pub width: u32,
    pub height: u32,
    pub metalness: f32,
    pub seam_repaired: bool,
    pub mean_lin: [f32; 3],
    tiled_rgb: Vec<u8>,
    kind: Option<ImageKind>,
    explicit_roughness: Option<f64>,
    relief: f64,
    busyness: f64,
    average_color: String,
    main_colors: Vec<String>,
    pbr: OnceLock<PreparedPbrMaps>,
    painted: OnceLock<PreparedPaintedMaps>,
    toon: OnceLock<PreparedToonMaps>,
}

impl PreparedImageMaps {
    #[inline]
    pub fn pbr(&self) -> &PreparedPbrMaps {
        self.pbr.get_or_init(|| {
            let w = self.width as usize;
            let h = self.height as usize;
            let n = w * h;
            let mut albedo_lin = Vec::with_capacity(n);
            for px in self.tiled_rgb.chunks_exact(3) {
                albedo_lin.push([
                    srgb_u8_to_linear(px[0]),
                    srgb_u8_to_linear(px[1]),
                    srgb_u8_to_linear(px[2]),
                ]);
            }
            let (height_map, normal_map, roughness_map, micro_ao) = derive_pbr_maps_from_rgb8(
                self.width,
                self.height,
                &self.tiled_rgb,
                self.kind,
                self.explicit_roughness,
                self.relief,
                true,
            );
            let inv_n = 1.0 / (n.max(1) as f64);
            let mean_roughness =
                (roughness_map.iter().map(|&r| r as f64).sum::<f64>() * inv_n) as f32;
            PreparedPbrMaps {
                albedo_lin,
                mean_lin: self.mean_lin,
                height_map,
                normal_map,
                roughness_map,
                mean_roughness,
                micro_ao,
            }
        })
    }

    #[inline]
    pub fn painted(&self) -> &PreparedPaintedMaps {
        self.painted.get_or_init(|| {
            let (painted_w, painted_h, painted_srgb) =
                build_painted_simplified(self.width as usize, self.height as usize, &self.tiled_rgb);
            let mut p_sum = [0.0_f64; 3];
            for c in &painted_srgb {
                p_sum[0] += c[0] as f64;
                p_sum[1] += c[1] as f64;
                p_sum[2] += c[2] as f64;
            }
            let p_inv = 1.0 / (painted_srgb.len().max(1) as f64);
            let painted_mean_srgb = [
                (p_sum[0] * p_inv) as f32,
                (p_sum[1] * p_inv) as f32,
                (p_sum[2] * p_inv) as f32,
            ];
            PreparedPaintedMaps {
                painted_w,
                painted_h,
                painted_srgb,
                painted_mean_srgb,
            }
        })
    }

    #[inline]
    pub fn toon(&self) -> &PreparedToonMaps {
        self.toon.get_or_init(|| {
            let (toon_w, toon_h, toon_srgb, toon_used_average) = build_toon_quantized(
                self.width as usize,
                self.height as usize,
                &self.tiled_rgb,
                self.busyness,
                &self.average_color,
                &self.main_colors,
            );
            PreparedToonMaps {
                toon_w,
                toon_h,
                toon_srgb,
                toon_used_average,
            }
        })
    }

    #[inline]
    pub fn toon_used_average(&self) -> bool {
        self.busyness >= TOON_BUSY_THRESHOLD
    }

    #[inline]
    #[allow(dead_code)]
    pub(crate) fn tiled_rgb(&self) -> &[u8] {
        &self.tiled_rgb
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct PreparedMapsKey {
    sha256: String,
    kind: Option<ImageKind>,
    metal_q: Option<i32>,
    rough_q: Option<i32>,
    relief_q: i32,
    delight: bool,
    repair_seams: bool,
}

struct MapsCache {
    seq: u64,
    entries: HashMap<PreparedMapsKey, (u64, Arc<PreparedImageMaps>)>,
}

static PREPARED_MAPS_CACHE: OnceLock<Mutex<MapsCache>> = OnceLock::new();

pub fn get_or_prepare_image_maps(spec: &ImageSpec) -> Option<Arc<PreparedImageMaps>> {
    let data = spec.data.as_ref()?;
    let repair_seams = match spec.tile {
        ImageTileMode::Auto => data.analysis.seam_strength >= SEAM_REPAIR_THRESHOLD,
        ImageTileMode::Blend => true,
        ImageTileMode::Plain | ImageTileMode::Mirror => false,
    };
    let key = PreparedMapsKey {
        sha256: data.sha256.clone(),
        kind: spec.kind,
        metal_q: spec.metal.map(|v| (v * 10000.0).round() as i32),
        rough_q: spec.roughness.map(|v| (v * 10000.0).round() as i32),
        relief_q: (spec.relief * 10000.0).round() as i32,
        delight: spec.delight,
        repair_seams,
    };

    let cache = PREPARED_MAPS_CACHE.get_or_init(|| {
        Mutex::new(MapsCache {
            seq: 0,
            entries: HashMap::new(),
        })
    });
    if let Ok(mut guard) = cache.lock() {
        guard.seq = guard.seq.wrapping_add(1);
        let seq = guard.seq;
        if let Some((used, hit)) = guard.entries.get_mut(&key) {
            *used = seq;
            return Some(Arc::clone(hit));
        }
    }

    let prepared = Arc::new(build_prepared_maps(data, spec, repair_seams));

    if let Ok(mut guard) = cache.lock() {
        guard.seq = guard.seq.wrapping_add(1);
        let seq = guard.seq;
        if guard.entries.len() >= IMAGE_MAPS_CACHE_MAX && !guard.entries.contains_key(&key) {
            if let Some(oldest) = guard
                .entries
                .iter()
                .min_by_key(|(_, (u, _))| *u)
                .map(|(k, _)| k.clone())
            {
                guard.entries.remove(&oldest);
            }
        }
        guard.entries.insert(key, (seq, Arc::clone(&prepared)));
    }
    Some(prepared)
}

fn build_prepared_maps(
    data: &ImageData,
    spec: &ImageSpec,
    repair_seams: bool,
) -> PreparedImageMaps {
    let raw_rgb = rgba_to_rgb(&data.rgba);
    let working_rgb = if spec.delight {
        delight_rgb8_fast(data.width, data.height, &raw_rgb)
    } else {
        raw_rgb
    };
    let tiled_rgb = if repair_seams {
        repair_seams_rgb8(data.width, data.height, &working_rgb)
    } else {
        working_rgb
    };

    let n = (data.width as usize) * (data.height as usize);
    let mut sum_lin = [0.0_f64; 3];
    for px in tiled_rgb.chunks_exact(3) {
        sum_lin[0] += srgb_u8_to_linear(px[0]) as f64;
        sum_lin[1] += srgb_u8_to_linear(px[1]) as f64;
        sum_lin[2] += srgb_u8_to_linear(px[2]) as f64;
    }
    let inv_n = 1.0 / (n.max(1) as f64);
    let mean_lin = [
        (sum_lin[0] * inv_n) as f32,
        (sum_lin[1] * inv_n) as f32,
        (sum_lin[2] * inv_n) as f32,
    ];

    PreparedImageMaps {
        width: data.width,
        height: data.height,
        metalness: spec.effective_metalness(),
        seam_repaired: repair_seams,
        mean_lin,
        tiled_rgb,
        kind: spec.kind,
        explicit_roughness: spec.roughness,
        relief: spec.relief,
        busyness: data.analysis.busyness,
        average_color: data.analysis.average_color.clone(),
        main_colors: data.analysis.main_colors.clone(),
        pbr: OnceLock::new(),
        painted: OnceLock::new(),
        toon: OnceLock::new(),
    }
}

// ---------------------------------------------------------------------------
// ImageData & ImageSpec
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct ImageData {
    pub name: String,
    pub source: String,
    pub sha256: String,
    pub use_kind: String,
    pub default_size_m: f64,
    pub width: u32,
    pub height: u32,
    pub has_alpha: bool,
    pub rgba: Vec<u8>,
    pub analysis: ImageAnalysis,
}

impl ImageData {
    pub fn from_bytes(
        name: String,
        bytes: &[u8],
        use_kind: String,
        default_size_m: f64,
        source: String,
    ) -> Result<Self, String> {
        Self::from_bytes_with_meta(name, bytes, use_kind, default_size_m, source, None, None)
    }

    pub fn from_bytes_with_meta(
        name: String,
        bytes: &[u8],
        use_kind: String,
        default_size_m: f64,
        source: String,
        cached_sha256: Option<&str>,
        cached_analysis_json: Option<&str>,
    ) -> Result<Self, String> {
        let sha256 = sha256_hex(bytes);
        let decoded = decode_image_bytes(bytes)?;
        let analysis = if cached_sha256 == Some(sha256.as_str()) {
            cached_analysis_json
                .and_then(|s| serde_json::from_str::<ImageAnalysis>(s).ok())
                .unwrap_or_else(|| analyze_image_rgba(decoded.width, decoded.height, &decoded.rgba))
        } else {
            analyze_image_rgba(decoded.width, decoded.height, &decoded.rgba)
        };
        Ok(Self {
            name,
            source,
            sha256,
            use_kind,
            default_size_m: if default_size_m.is_finite() && default_size_m > 0.0 {
                default_size_m
            } else {
                1.0
            },
            width: decoded.width,
            height: decoded.height,
            has_alpha: decoded.has_alpha,
            rgba: decoded.rgba,
            analysis,
        })
    }

    pub fn to_used_report(&self, effective_size_m: f64) -> ImageUsedReport {
        ImageUsedReport {
            name: self.name.clone(),
            sha256: self.sha256.clone(),
            source: self.source.clone(),
            width: self.width,
            height: self.height,
            use_kind: self.use_kind.clone(),
            size_m: round4(effective_size_m),
            seam_strength: self.analysis.seam_strength,
            baked_light: self.analysis.baked_light,
            delight_removed: self.analysis.delight_removed,
            baked_light_after: self.analysis.baked_light_after,
            busyness: self.analysis.busyness,
        }
    }
}

/// Immutable picture specification returned by `mw.image(...)`.
#[derive(Debug, Clone)]
pub struct ImageSpec {
    pub name: String,
    pub data: Option<Arc<ImageData>>,
    pub missing_message: Option<String>,
    pub size_m: f64,
    pub kind: Option<ImageKind>,
    pub metal: Option<f64>,
    pub roughness: Option<f64>,
    pub relief: f64,
    pub delight: bool,
    pub tile: ImageTileMode,
    pub rotate_deg: f64,
    /// Slice 9c `grain="along"`: the image's width (its grain) runs along a tube's or loft's path,
    /// and along the longest axis of other parts (see `grain.rs`).
    pub grain_along: bool,
}

impl PartialEq for ImageSpec {
    fn eq(&self, other: &Self) -> bool {
        let sha_a = self.data.as_ref().map(|d| d.sha256.as_str());
        let sha_b = other.data.as_ref().map(|d| d.sha256.as_str());
        self.name == other.name
            && sha_a == sha_b
            && self.missing_message == other.missing_message
            && (self.size_m - other.size_m).abs() <= 1e-9
            && self.kind == other.kind
            && self.metal == other.metal
            && self.roughness == other.roughness
            && (self.relief - other.relief).abs() <= 1e-9
            && self.delight == other.delight
            && self.tile == other.tile
            && (self.rotate_deg - other.rotate_deg).abs() <= 1e-9
            && self.grain_along == other.grain_along
    }
}

impl ImageSpec {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        data: Arc<ImageData>,
        size: Option<f64>,
        kind: Option<ImageKind>,
        metal: Option<f64>,
        roughness: Option<f64>,
        relief: f64,
        delight: bool,
        tile: ImageTileMode,
        rotate_deg: f64,
    ) -> Result<Self, String> {
        let size_m = match size {
            Some(s) => {
                if !s.is_finite() || s <= 0.0 {
                    return Err(format!("size: invalid value {s}; must be a finite number > 0"));
                }
                s
            }
            None => data.default_size_m,
        };
        if let Some(m) = metal {
            if !m.is_finite() || !(0.0..=1.0).contains(&m) {
                return Err(format!("metal: invalid value {m}; must be in [0.0, 1.0]"));
            }
        }
        if let Some(r) = roughness {
            if !r.is_finite() || !(0.04..=1.0).contains(&r) {
                return Err(format!(
                    "roughness: invalid value {r}; must be in [0.04, 1.0]"
                ));
            }
        }
        if !relief.is_finite() || relief < 0.0 {
            return Err(format!("relief: invalid value {relief}; must be >= 0"));
        }
        if !rotate_deg.is_finite() {
            return Err(format!("rotate: invalid value {rotate_deg}; must be finite"));
        }
        Ok(Self {
            name: data.name.clone(),
            data: Some(data),
            missing_message: None,
            size_m,
            kind,
            metal,
            roughness,
            relief,
            delight,
            tile,
            rotate_deg,
            grain_along: false,
        })
    }

    pub fn missing(name: String, message: String) -> Self {
        Self {
            name,
            data: None,
            missing_message: Some(message),
            size_m: 1.0,
            kind: None,
            metal: None,
            roughness: None,
            relief: 0.5,
            delight: true,
            tile: ImageTileMode::Auto,
            rotate_deg: 0.0,
            grain_along: false,
        }
    }

    pub fn effective_metalness(&self) -> f32 {
        if let Some(m) = self.metal {
            (m as f32).clamp(0.0, 1.0)
        } else if let Some(k) = self.kind {
            k.default_metalness()
        } else {
            0.0
        }
    }

    pub fn is_metallic(&self) -> bool {
        self.effective_metalness() >= 0.5
    }

    pub fn is_wood_aligned(&self) -> bool {
        (self.kind == Some(ImageKind::Wood) || self.grain_along) && self.rotate_deg.abs() < 1e-6
    }

    pub fn fallback_base_material(&self) -> BaseMaterial {
        self.kind
            .map_or(BaseMaterial::Plaster, ImageKind::fallback_base_material)
    }

    pub fn average_color(&self) -> Color {
        if let Some(ref d) = self.data {
            if let Ok(c) = Color::parse_named(self.name.clone(), &d.analysis.average_color) {
                return c;
            }
        }
        Color::parse_named(self.name.clone(), "#808080").expect("valid fallback hex")
    }

    pub fn hash_into(&self, h: &mut u64) {
        fn mix(h: &mut u64, v: u64) {
            *h = (*h ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            *h ^= *h >> 30;
        }
        mix(h, 0x494d_4147_4531_u64);
        for b in self.name.as_bytes() {
            mix(h, *b as u64);
        }
        if let Some(ref d) = self.data {
            for b in d.sha256.as_bytes() {
                mix(h, *b as u64);
            }
        } else {
            mix(h, 0xdead_beef);
        }
        mix(h, (self.size_m * 10000.0).round() as i64 as u64);
        mix(h, self.kind.map_or(0, |k| k as u64 + 1));
        mix(h, self.metal.map_or(u64::MAX, |v| (v * 10000.0).round() as i64 as u64));
        mix(h, self.roughness.map_or(u64::MAX, |v| (v * 10000.0).round() as i64 as u64));
        mix(h, (self.relief * 10000.0).round() as i64 as u64);
        mix(h, self.delight as u64);
        mix(h, self.tile as u64 + 1);
        mix(h, (self.rotate_deg * 1000.0).round() as i64 as u64);
        if self.grain_along {
            // Only mixed in when set, so every existing hash (and cache key) is unchanged.
            mix(h, 0x4752_4149_4e41_u64);
        }
    }

    /// Transform world-metre `(u_m, v_m)` into image tile coordinates `(u, v)`.
    #[inline]
    fn to_tile_uv(&self, u_m: f64, v_m: f64, scale: f64) -> (f64, f64) {
        let eff_w = (self.size_m * scale).max(1e-4);
        let aspect = self
            .data
            .as_ref()
            .map_or(1.0, |d| (d.height as f64) / (d.width.max(1) as f64));
        let eff_h = (eff_w * aspect).max(1e-4);
        let (ru, rv) = if self.rotate_deg.abs() > 1e-6 {
            let rad = self.rotate_deg.to_radians();
            let c = rad.cos();
            let s = rad.sin();
            (u_m * c - v_m * s, u_m * s + v_m * c)
        } else {
            (u_m, v_m)
        };
        (ru / eff_w, rv / eff_h)
    }

    /// Sample derived PBR maps + micro-AO at world-metre `(u_m, v_m)`.
    #[allow(clippy::too_many_arguments)]
    pub fn sample_pbr(
        &self,
        u_m: f64,
        v_m: f64,
        scale: f64,
        seed: i64,
        tint: Option<&Color>,
        break_repeats: bool,
        tile_x: Option<f64>,
    ) -> (PbrSample, f32) {
        let Some(maps) = get_or_prepare_image_maps(self) else {
            let c = self.average_color().to_linear_rgb();
            return (
                PbrSample {
                    base_color: c,
                    roughness: 0.72,
                    metalness: self.effective_metalness(),
                    micro_normal: [0.0, 0.0, 1.0],
                },
                1.0,
            );
        };
        self.sample_pbr_from_maps(&maps, u_m, v_m, scale, seed, tint, break_repeats, tile_x)
    }

    /// Lock-free PBR sampling from pre-resolved `PreparedImageMaps` (hot compose path).
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn sample_pbr_from_maps(
        &self,
        maps: &PreparedImageMaps,
        u_m: f64,
        v_m: f64,
        scale: f64,
        seed: i64,
        tint: Option<&Color>,
        break_repeats: bool,
        tile_x: Option<f64>,
    ) -> (PbrSample, f32) {
        let pbr = maps.pbr();
        let (tu, tv) = self.to_tile_uv(u_m, v_m, scale);
        let use_stochastic = match self.tile {
            ImageTileMode::Blend => true,
            ImageTileMode::Auto => break_repeats,
            ImageTileMode::Plain | ImageTileMode::Mirror => false,
        };
        let tile_period_u = tile_x.and_then(|tx| {
            let eff_w = (self.size_m * scale).max(1e-4);
            let reps = (tx / eff_w).round() as i32;
            if reps >= 1 { Some(reps) } else { None }
        });

        let (mut col, rough, mut nrm, micro_ao) = if use_stochastic {
            sample_pbr_stochastic(pbr, maps.width as usize, maps.height as usize, tu, tv, seed as u64, tile_period_u)
        } else if self.tile == ImageTileMode::Mirror {
            let (mu, su) = mirror_coord(tu);
            let (mv, sv) = mirror_coord(tv);
            let (c, r, mut n, ao) = sample_pbr_bilinear(pbr, maps.width as usize, maps.height as usize, mu, mv);
            n[0] *= su;
            n[1] *= sv;
            (c, r, n, ao)
        } else {
            sample_pbr_bilinear(pbr, maps.width as usize, maps.height as usize, tu.rem_euclid(1.0), tv.rem_euclid(1.0))
        };

        // Rotate micro-normal back when `rotate_deg` rotated the sampled UVs.
        if self.rotate_deg.abs() > 1e-6 {
            let rad = -self.rotate_deg.to_radians();
            let c = rad.cos() as f32;
            let s = rad.sin() as f32;
            nrm = [nrm[0] * c - nrm[1] * s, nrm[0] * s + nrm[1] * c, nrm[2]];
        }

        if let Some(t_col) = tint {
            col = apply_image_tint(col, maps.mean_lin, t_col.to_linear_rgb());
        }

        (
            PbrSample {
                base_color: col,
                roughness: rough.clamp(0.04, 1.0),
                metalness: maps.metalness,
                micro_normal: nrm,
            },
            micro_ao,
        )
    }

    /// Sample painter-simplified sRGB colour `[0, 1]^3` for `style="painted"`.
    pub fn sample_painted_srgb(
        &self,
        u_m: f64,
        v_m: f64,
        scale: f64,
        seed: i64,
        tint: Option<&Color>,
        break_repeats: bool,
        tile_x: Option<f64>,
    ) -> [f32; 3] {
        let Some(maps) = get_or_prepare_image_maps(self) else {
            let l = self.average_color().to_linear_rgb();
            return [linear_to_srgb(l[0]), linear_to_srgb(l[1]), linear_to_srgb(l[2])];
        };
        self.sample_painted_srgb_from_maps(&maps, u_m, v_m, scale, seed, tint, break_repeats, tile_x)
    }

    /// Lock-free painted sampling from pre-resolved `PreparedImageMaps`.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn sample_painted_srgb_from_maps(
        &self,
        maps: &PreparedImageMaps,
        u_m: f64,
        v_m: f64,
        scale: f64,
        seed: i64,
        tint: Option<&Color>,
        break_repeats: bool,
        tile_x: Option<f64>,
    ) -> [f32; 3] {
        let p = maps.painted();
        let (tu, tv) = self.to_tile_uv(u_m, v_m, scale);
        let use_stochastic = match self.tile {
            ImageTileMode::Blend => true,
            ImageTileMode::Auto => break_repeats,
            ImageTileMode::Plain | ImageTileMode::Mirror => false,
        };
        let tile_period_u = tile_x.and_then(|tx| {
            let eff_w = (self.size_m * scale).max(1e-4);
            let reps = (tx / eff_w).round() as i32;
            if reps >= 1 { Some(reps) } else { None }
        });
        let srgb = if use_stochastic {
            sample_rgb_stochastic(
                &p.painted_srgb,
                p.painted_w as usize,
                p.painted_h as usize,
                p.painted_mean_srgb,
                tu,
                tv,
                seed as u64,
                tile_period_u,
            )
        } else if self.tile == ImageTileMode::Mirror {
            let (mu, _) = mirror_coord(tu);
            let (mv, _) = mirror_coord(tv);
            sample_rgb_bilinear(&p.painted_srgb, p.painted_w as usize, p.painted_h as usize, mu, mv)
        } else {
            sample_rgb_bilinear(
                &p.painted_srgb,
                p.painted_w as usize,
                p.painted_h as usize,
                tu.rem_euclid(1.0),
                tv.rem_euclid(1.0),
            )
        };
        if let Some(t_col) = tint {
            let lin = [
                srgb_u8_to_linear((srgb[0] * 255.0).round().clamp(0.0, 255.0) as u8),
                srgb_u8_to_linear((srgb[1] * 255.0).round().clamp(0.0, 255.0) as u8),
                srgb_u8_to_linear((srgb[2] * 255.0).round().clamp(0.0, 255.0) as u8),
            ];
            let tinted = apply_image_tint(lin, maps.mean_lin, t_col.to_linear_rgb());
            [
                linear_to_srgb(tinted[0]),
                linear_to_srgb(tinted[1]),
                linear_to_srgb(tinted[2]),
            ]
        } else {
            srgb
        }
    }

    /// Sample toon flat-quantized linear RGB `[0, 1]^3` for `style="toon"`.
    pub fn sample_toon_linear(
        &self,
        u_m: f64,
        v_m: f64,
        scale: f64,
        seed: i64,
        tint: Option<&Color>,
        break_repeats: bool,
        tile_x: Option<f64>,
    ) -> [f32; 3] {
        let Some(maps) = get_or_prepare_image_maps(self) else {
            return self.average_color().to_linear_rgb();
        };
        self.sample_toon_linear_from_maps(&maps, u_m, v_m, scale, seed, tint, break_repeats, tile_x)
    }

    /// Lock-free toon sampling from pre-resolved `PreparedImageMaps`.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn sample_toon_linear_from_maps(
        &self,
        maps: &PreparedImageMaps,
        u_m: f64,
        v_m: f64,
        scale: f64,
        seed: i64,
        tint: Option<&Color>,
        break_repeats: bool,
        tile_x: Option<f64>,
    ) -> [f32; 3] {
        let t = maps.toon();
        let (tu, tv) = self.to_tile_uv(u_m, v_m, scale);
        let (u, v) = if self.tile == ImageTileMode::Mirror {
            (mirror_coord(tu).0, mirror_coord(tv).0)
        } else if matches!(self.tile, ImageTileMode::Blend)
            || (self.tile == ImageTileMode::Auto && break_repeats)
        {
            // For crisp flat toon regions, pick the winning simplex tile without soft blending
            let tile_period_u = tile_x.and_then(|tx| {
                let eff_w = (self.size_m * scale).max(1e-4);
                let reps = (tx / eff_w).round() as i32;
                if reps >= 1 { Some(reps) } else { None }
            });
            let (v0, v1, v2, w0, w1, w2) = simplex_triangle(tu, tv);
            let best = if w0 >= w1 && w0 >= w2 {
                v0
            } else if w1 >= w2 {
                v1
            } else {
                v2
            };
            let (ox, oy) = tile_vertex_offset(best.0, best.1, seed as u64, tile_period_u);
            ((tu + ox).rem_euclid(1.0), (tv + oy).rem_euclid(1.0))
        } else {
            (tu.rem_euclid(1.0), tv.rem_euclid(1.0))
        };
        // Nearest-neighbor lookup keeps quantized toon patches razor-sharp
        let tw = t.toon_w as usize;
        let th = t.toon_h as usize;
        let px = ((u * tw as f64).floor() as usize).min(tw - 1);
        let py = ((v * th as f64).floor() as usize).min(th - 1);
        let srgb = t.toon_srgb[py * tw + px];
        let mut lin = [
            srgb_u8_to_linear((srgb[0] * 255.0).round().clamp(0.0, 255.0) as u8),
            srgb_u8_to_linear((srgb[1] * 255.0).round().clamp(0.0, 255.0) as u8),
            srgb_u8_to_linear((srgb[2] * 255.0).round().clamp(0.0, 255.0) as u8),
        ];
        if let Some(t_col) = tint {
            lin = apply_image_tint(lin, maps.mean_lin, t_col.to_linear_rgb());
        }
        lin
    }
}

#[inline]
pub(crate) fn apply_image_tint(col: [f32; 3], mean: [f32; 3], tint: [f32; 3]) -> [f32; 3] {
    let mean_luma = (0.2126 * mean[0] + 0.7152 * mean[1] + 0.0722 * mean[2]).max(0.04);
    let px_luma = 0.2126 * col[0] + 0.7152 * col[1] + 0.0722 * col[2];
    let rel_luma = (px_luma / mean_luma).clamp(0.15, 2.2);
    // Blend 70% tinted luminance-matched with 30% original chroma preservation
    [
        (tint[0] * rel_luma * 0.75 + col[0] * (tint[0] / mean[0].max(0.05)).clamp(0.2, 2.5) * 0.25)
            .clamp(0.0, 1.0),
        (tint[1] * rel_luma * 0.75 + col[1] * (tint[1] / mean[1].max(0.05)).clamp(0.2, 2.5) * 0.25)
            .clamp(0.0, 1.0),
        (tint[2] * rel_luma * 0.75 + col[2] * (tint[2] / mean[2].max(0.05)).clamp(0.2, 2.5) * 0.25)
            .clamp(0.0, 1.0),
    ]
}

#[inline]
fn mirror_coord(t: f64) -> (f64, f32) {
    let f = t.rem_euclid(2.0);
    if f <= 1.0 {
        (f, 1.0)
    } else {
        (2.0 - f, -1.0)
    }
}

#[inline]
pub(crate) fn sample_pbr_bilinear(
    pbr: &PreparedPbrMaps,
    w: usize,
    h: usize,
    u: f64,
    v: f64,
) -> ([f32; 3], f32, [f32; 3], f32) {
    let fx = u.rem_euclid(1.0) * (w as f64) - 0.5;
    let fy = v.rem_euclid(1.0) * (h as f64) - 0.5;
    let x0 = (fx.floor() as isize).rem_euclid(w as isize) as usize;
    let y0 = (fy.floor() as isize).rem_euclid(h as isize) as usize;
    let x1 = (x0 + 1) % w;
    let y1 = (y0 + 1) % h;
    let tx = (fx - fx.floor()).clamp(0.0, 1.0) as f32;
    let ty = (fy - fy.floor()).clamp(0.0, 1.0) as f32;

    let i00 = y0 * w + x0;
    let i10 = y0 * w + x1;
    let i01 = y1 * w + x0;
    let i11 = y1 * w + x1;

    let w00 = (1.0 - tx) * (1.0 - ty);
    let w10 = tx * (1.0 - ty);
    let w01 = (1.0 - tx) * ty;
    let w11 = tx * ty;

    let c00 = pbr.albedo_lin[i00];
    let c10 = pbr.albedo_lin[i10];
    let c01 = pbr.albedo_lin[i01];
    let c11 = pbr.albedo_lin[i11];
    let col = [
        c00[0] * w00 + c10[0] * w10 + c01[0] * w01 + c11[0] * w11,
        c00[1] * w00 + c10[1] * w10 + c01[1] * w01 + c11[1] * w11,
        c00[2] * w00 + c10[2] * w10 + c01[2] * w01 + c11[2] * w11,
    ];

    let rough = pbr.roughness_map[i00] * w00
        + pbr.roughness_map[i10] * w10
        + pbr.roughness_map[i01] * w01
        + pbr.roughness_map[i11] * w11;

    let ao = pbr.micro_ao[i00] * w00
        + pbr.micro_ao[i10] * w10
        + pbr.micro_ao[i01] * w01
        + pbr.micro_ao[i11] * w11;

    let n00 = pbr.normal_map[i00];
    let n10 = pbr.normal_map[i10];
    let n01 = pbr.normal_map[i01];
    let n11 = pbr.normal_map[i11];
    let nx = n00[0] * w00 + n10[0] * w10 + n01[0] * w01 + n11[0] * w11;
    let ny = n00[1] * w00 + n10[1] * w10 + n01[1] * w01 + n11[1] * w11;
    let nz = (n00[2] * w00 + n10[2] * w10 + n01[2] * w01 + n11[2] * w11).max(0.05);
    let inv = 1.0 / (nx * nx + ny * ny + nz * nz).sqrt().max(1e-6);

    (col, rough, [nx * inv, ny * inv, nz * inv], ao)
}

#[inline]
fn sample_rgb_bilinear(buf: &[[f32; 3]], w: usize, h: usize, u: f64, v: f64) -> [f32; 3] {
    let fx = u.rem_euclid(1.0) * (w as f64) - 0.5;
    let fy = v.rem_euclid(1.0) * (h as f64) - 0.5;
    let x0 = (fx.floor() as isize).rem_euclid(w as isize) as usize;
    let y0 = (fy.floor() as isize).rem_euclid(h as isize) as usize;
    let x1 = (x0 + 1) % w;
    let y1 = (y0 + 1) % h;
    let tx = (fx - fx.floor()).clamp(0.0, 1.0) as f32;
    let ty = (fy - fy.floor()).clamp(0.0, 1.0) as f32;
    let w00 = (1.0 - tx) * (1.0 - ty);
    let w10 = tx * (1.0 - ty);
    let w01 = (1.0 - tx) * ty;
    let w11 = tx * ty;
    let c00 = buf[y0 * w + x0];
    let c10 = buf[y0 * w + x1];
    let c01 = buf[y1 * w + x0];
    let c11 = buf[y1 * w + x1];
    [
        c00[0] * w00 + c10[0] * w10 + c01[0] * w01 + c11[0] * w11,
        c00[1] * w00 + c10[1] * w10 + c01[1] * w01 + c11[1] * w11,
        c00[2] * w00 + c10[2] * w10 + c01[2] * w01 + c11[2] * w11,
    ]
}

// ---------------------------------------------------------------------------
// Seeded histogram/variance-preserving stochastic tiling (Heitz & Neyret)
// ---------------------------------------------------------------------------

#[inline]
fn hash_tile_u01(ix: i32, iy: i32, seed: u64) -> f64 {
    let mut x = ((ix as u32 as u64) << 32)
        ^ (iy as u32 as u64)
        ^ seed.wrapping_mul(0x517c_c1b7_2722_0a95);
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^= x >> 31;
    ((x >> 11) as f64) * (1.0 / ((1_u64 << 53) as f64))
}

#[inline]
fn simplex_triangle(u: f64, v: f64) -> ((i32, i32), (i32, i32), (i32, i32), f32, f32, f32) {
    // 2D simplex lattice scaled so each triangle spans ~1 tile
    let su = u * 1.1547005383792515; // 2 / sqrt(3)
    let sv = v * 1.1547005383792515;
    let skew = (su + sv) * 0.3660254037844386;
    let ix = (su + skew).floor();
    let iy = (sv + skew).floor();
    let fx = (su + skew) - ix;
    let fy = (sv + skew) - iy;
    let i = ix as i32;
    let j = iy as i32;
    if fx > fy {
        let w0 = (1.0 - fx) as f32;
        let w1 = (fx - fy) as f32;
        let w2 = fy as f32;
        ((i, j), (i + 1, j), (i + 1, j + 1), w0, w1, w2)
    } else {
        let w0 = (1.0 - fy) as f32;
        let w1 = (fy - fx) as f32;
        let w2 = fx as f32;
        ((i, j), (i, j + 1), (i + 1, j + 1), w0, w1, w2)
    }
}

#[inline]
fn tile_vertex_offset(vx: i32, vy: i32, seed: u64, tile_period_u: Option<i32>) -> (f64, f64) {
    let wx = match tile_period_u {
        Some(p) if p > 0 => vx.rem_euclid(p),
        _ => vx,
    };
    let ox = hash_tile_u01(wx, vy, seed ^ 0x1a2b_3c4d);
    let oy = hash_tile_u01(wx, vy, seed ^ 0x5e6f_7788);
    (ox, oy)
}

fn sample_pbr_stochastic(
    pbr: &PreparedPbrMaps,
    w: usize,
    h: usize,
    u: f64,
    v: f64,
    seed: u64,
    tile_period_u: Option<i32>,
) -> ([f32; 3], f32, [f32; 3], f32) {
    let (v0, v1, v2, rw0, rw1, rw2) = simplex_triangle(u, v);
    let mut w0 = rw0 * rw0;
    let mut w1 = rw1 * rw1;
    let mut w2 = rw2 * rw2;
    let wsum = (w0 + w1 + w2).max(1e-6);
    w0 /= wsum;
    w1 /= wsum;
    w2 /= wsum;

    let (o0x, o0y) = tile_vertex_offset(v0.0, v0.1, seed, tile_period_u);
    let (o1x, o1y) = tile_vertex_offset(v1.0, v1.1, seed, tile_period_u);
    let (o2x, o2y) = tile_vertex_offset(v2.0, v2.1, seed, tile_period_u);

    let (c0, r0, n0, a0) = sample_pbr_bilinear(pbr, w, h, u + o0x, v + o0y);
    let (c1, r1, n1, a1) = sample_pbr_bilinear(pbr, w, h, u + o1x, v + o1y);
    let (c2, r2, n2, a2) = sample_pbr_bilinear(pbr, w, h, u + o2x, v + o2y);

    // Variance-preserving blend restores contrast in overlap regions
    let inv_norm = 1.0 / (w0 * w0 + w1 * w1 + w2 * w2).sqrt().max(1e-5);
    let mu = pbr.mean_lin;
    let col = [
        (mu[0] + (w0 * (c0[0] - mu[0]) + w1 * (c1[0] - mu[0]) + w2 * (c2[0] - mu[0])) * inv_norm)
            .clamp(0.0, 1.0),
        (mu[1] + (w0 * (c0[1] - mu[1]) + w1 * (c1[1] - mu[1]) + w2 * (c2[1] - mu[1])) * inv_norm)
            .clamp(0.0, 1.0),
        (mu[2] + (w0 * (c0[2] - mu[2]) + w1 * (c1[2] - mu[2]) + w2 * (c2[2] - mu[2])) * inv_norm)
            .clamp(0.0, 1.0),
    ];
    let mr = pbr.mean_roughness;
    let rough = (mr + (w0 * (r0 - mr) + w1 * (r1 - mr) + w2 * (r2 - mr)) * inv_norm).clamp(0.04, 1.0);
    let ao = (w0 * a0 + w1 * a1 + w2 * a2).clamp(0.5, 1.0);
    let nx = w0 * n0[0] + w1 * n1[0] + w2 * n2[0];
    let ny = w0 * n0[1] + w1 * n1[1] + w2 * n2[1];
    let nz = (w0 * n0[2] + w1 * n1[2] + w2 * n2[2]).max(0.05);
    let inv_n = 1.0 / (nx * nx + ny * ny + nz * nz).sqrt().max(1e-6);
    (col, rough, [nx * inv_n, ny * inv_n, nz * inv_n], ao)
}

#[allow(clippy::too_many_arguments)]
fn sample_rgb_stochastic(
    buf: &[[f32; 3]],
    w: usize,
    h: usize,
    mu: [f32; 3],
    u: f64,
    v: f64,
    seed: u64,
    tile_period_u: Option<i32>,
) -> [f32; 3] {
    let (v0, v1, v2, rw0, rw1, rw2) = simplex_triangle(u, v);
    let mut w0 = rw0 * rw0;
    let mut w1 = rw1 * rw1;
    let mut w2 = rw2 * rw2;
    let wsum = (w0 + w1 + w2).max(1e-6);
    w0 /= wsum;
    w1 /= wsum;
    w2 /= wsum;

    let (o0x, o0y) = tile_vertex_offset(v0.0, v0.1, seed, tile_period_u);
    let (o1x, o1y) = tile_vertex_offset(v1.0, v1.1, seed, tile_period_u);
    let (o2x, o2y) = tile_vertex_offset(v2.0, v2.1, seed, tile_period_u);

    let c0 = sample_rgb_bilinear(buf, w, h, u + o0x, v + o0y);
    let c1 = sample_rgb_bilinear(buf, w, h, u + o1x, v + o1y);
    let c2 = sample_rgb_bilinear(buf, w, h, u + o2x, v + o2y);
    let inv_norm = 1.0 / (w0 * w0 + w1 * w1 + w2 * w2).sqrt().max(1e-5);
    [
        (mu[0] + (w0 * (c0[0] - mu[0]) + w1 * (c1[0] - mu[0]) + w2 * (c2[0] - mu[0])) * inv_norm)
            .clamp(0.0, 1.0),
        (mu[1] + (w0 * (c0[1] - mu[1]) + w1 * (c1[1] - mu[1]) + w2 * (c2[1] - mu[1])) * inv_norm)
            .clamp(0.0, 1.0),
        (mu[2] + (w0 * (c0[2] - mu[2]) + w1 * (c1[2] - mu[2]) + w2 * (c2[2] - mu[2])) * inv_norm)
            .clamp(0.0, 1.0),
    ]
}

/// Slice 73: Exact 2D-periodic stochastic PBR macro-tile sampler on `[0, period_u) x [0, period_v)`.
/// Uses a square-cell triangular partition whose lattice vertices wrap cleanly modulo `(period_u, period_v)`,
/// guaranteeing mathematically seamless borders on both X and Y while breaking repetition via seeded offsets.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sample_pbr_stochastic_periodic_2d(
    pbr: &PreparedPbrMaps,
    w: usize,
    h: usize,
    u: f64,
    v: f64,
    period_u: i32,
    period_v: i32,
    seed: u64,
) -> ([f32; 3], f32, [f32; 3], f32) {
    let pu = period_u.max(1);
    let pv = period_v.max(1);
    let ix = u.floor() as i32;
    let iy = v.floor() as i32;
    let fx = (u - ix as f64).clamp(0.0, 1.0);
    let fy = (v - iy as f64).clamp(0.0, 1.0);

    let (v0, v1, v2, rw0, rw1, rw2) = if fx >= fy {
        (
            (ix, iy),
            (ix + 1, iy),
            (ix + 1, iy + 1),
            (1.0 - fx) as f32,
            (fx - fy) as f32,
            fy as f32,
        )
    } else {
        (
            (ix, iy),
            (ix, iy + 1),
            (ix + 1, iy + 1),
            (1.0 - fy) as f32,
            (fy - fx) as f32,
            fx as f32,
        )
    };

    let mut w0 = rw0 * rw0;
    let mut w1 = rw1 * rw1;
    let mut w2 = rw2 * rw2;
    let wsum = (w0 + w1 + w2).max(1e-6);
    w0 /= wsum;
    w1 /= wsum;
    w2 /= wsum;

    let off = |(vx, vy): (i32, i32)| -> (f64, f64) {
        let wx = vx.rem_euclid(pu);
        let wy = vy.rem_euclid(pv);
        (
            hash_tile_u01(wx, wy, seed ^ 0x1a2b_3c4d),
            hash_tile_u01(wx, wy, seed ^ 0x5e6f_7788),
        )
    };

    let (o0x, o0y) = off(v0);
    let (o1x, o1y) = off(v1);
    let (o2x, o2y) = off(v2);

    let (c0, r0, n0, a0) = sample_pbr_bilinear(pbr, w, h, u + o0x, v + o0y);
    let (c1, r1, n1, a1) = sample_pbr_bilinear(pbr, w, h, u + o1x, v + o1y);
    let (c2, r2, n2, a2) = sample_pbr_bilinear(pbr, w, h, u + o2x, v + o2y);

    let inv_norm = 1.0 / (w0 * w0 + w1 * w1 + w2 * w2).sqrt().max(1e-5);
    let mu = pbr.mean_lin;
    let col = [
        (mu[0] + (w0 * (c0[0] - mu[0]) + w1 * (c1[0] - mu[0]) + w2 * (c2[0] - mu[0])) * inv_norm)
            .clamp(0.0, 1.0),
        (mu[1] + (w0 * (c0[1] - mu[1]) + w1 * (c1[1] - mu[1]) + w2 * (c2[1] - mu[1])) * inv_norm)
            .clamp(0.0, 1.0),
        (mu[2] + (w0 * (c0[2] - mu[2]) + w1 * (c1[2] - mu[2]) + w2 * (c2[2] - mu[2])) * inv_norm)
            .clamp(0.0, 1.0),
    ];
    let mr = pbr.mean_roughness;
    let rough = (mr + (w0 * (r0 - mr) + w1 * (r1 - mr) + w2 * (r2 - mr)) * inv_norm).clamp(0.04, 1.0);
    let ao = (w0 * a0 + w1 * a1 + w2 * a2).clamp(0.5, 1.0);
    let nx = w0 * n0[0] + w1 * n1[0] + w2 * n2[0];
    let ny = w0 * n0[1] + w1 * n1[1] + w2 * n2[1];
    let nz = (w0 * n0[2] + w1 * n1[2] + w2 * n2[2]).max(0.05);
    let inv_n = 1.0 / (nx * nx + ny * ny + nz * nz).sqrt().max(1e-6);
    (col, rough, [nx * inv_n, ny * inv_n, nz * inv_n], ao)
}

// ---------------------------------------------------------------------------
// Import analysis & 1536x1024 diagnostic check image (`textures/<name>_check.png`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageImportResult {
    pub name: String,
    pub format: String,
    pub width: u32,
    pub height: u32,
    pub has_alpha: bool,
    pub bytes: usize,
    pub sha256: String,
    pub use_kind: String,
    pub size_m: f64,
    pub source: String,
    pub analysis: ImageAnalysis,
    pub warnings: Vec<String>,
}

/// Analyze raw PNG/JPEG bytes and render a 1536x1024 diagnostic check PNG:
/// - Row 1: `tiled 2x2` (or alpha checkerboard for decals), `de-lit`, `scores & palette`
/// - Row 2: `height`, `normal`, `roughness`
pub fn analyze_and_render_check_image(
    name: &str,
    bytes: &[u8],
    use_kind: &str,
    size_m: f64,
    source: &str,
) -> Result<(ImageImportResult, Vec<u8>), String> {
    let sha256 = sha256_hex(bytes);
    let decoded = decode_image_bytes(bytes)?;
    let raw_rgb = rgba_to_rgb(&decoded.rgba);
    let (seam_strength, seam_h, seam_v) = measure_seam_strength(decoded.width, decoded.height, &raw_rgb);
    let delight = delight_rgb8(decoded.width, decoded.height, &raw_rgb);
    let busyness = measure_busyness(decoded.width, decoded.height, &delight.rgb);
    let (average_color, main_colors) =
        extract_dominant_colors(decoded.width, decoded.height, &decoded.rgba, 4);

    let analysis = ImageAnalysis {
        seam_strength: round4(seam_strength),
        seam_h: round4(seam_h),
        seam_v: round4(seam_v),
        baked_light: round4(delight.baked_light_before),
        delight_removed: round4(delight.removed),
        baked_light_after: round4(delight.baked_light_after),
        busyness: round4(busyness),
        average_color,
        main_colors,
    };

    let (height_map, normal_map, roughness_map, _) = derive_pbr_maps_from_rgb8(
        decoded.width,
        decoded.height,
        &delight.rgb,
        None,
        None,
        0.5,
        use_kind == "tile",
    );

    let mut warnings = Vec::new();
    if use_kind == "tile" && seam_strength >= SEAM_WARN_THRESHOLD {
        warnings.push(format!(
            "seam detected (strength {:.2}); tile='auto' will repair borders",
            seam_strength
        ));
    }
    if use_kind == "tile" && delight.baked_light_after >= LIT_WARN_THRESHOLD {
        warnings.push(format!(
            "baked light remains after de-lighting ({:.2}); re-generate with flat even lighting",
            delight.baked_light_after
        ));
    }
    if use_kind == "tile" && busyness >= TOON_BUSY_THRESHOLD {
        warnings.push(format!(
            "high visual busyness ({:.2}); toon style will fall back to average colour",
            busyness
        ));
    }

    const TILE: u32 = 512;
    let sheet_w = TILE * 3;
    let sheet_h = TILE * 2;
    let mut sheet = vec![235_u8; (sheet_w as usize) * (sheet_h as usize) * 3];

    // Tile (0,0): tiled 2x2 (or checkerboard preview for decals)
    let mut tile_00 = if use_kind == "decal" {
        render_decal_preview_tile(decoded.width, decoded.height, &decoded.rgba, TILE)
    } else {
        render_tiled_2x2_tile(decoded.width, decoded.height, &raw_rgb, TILE)
    };
    draw_badge_label(
        &mut tile_00,
        TILE as usize,
        TILE as usize,
        8,
        8,
        if use_kind == "decal" {
            "decal preview"
        } else {
            "tiled 2x2"
        },
    );
    blit_image(
        &mut sheet,
        sheet_w as usize,
        sheet_h as usize,
        0,
        0,
        &RenderedImage {
            width: TILE,
            height: TILE,
            rgb: tile_00,
        },
    );

    // Tile (1,0): de-lit picture
    let mut tile_10 = resize_rgb_bilinear(decoded.width, decoded.height, &delight.rgb, TILE, TILE);
    draw_badge_label(
        &mut tile_10,
        TILE as usize,
        TILE as usize,
        8,
        8,
        &format!("de-lit (removed {:.2})", delight.removed),
    );
    blit_image(
        &mut sheet,
        sheet_w as usize,
        sheet_h as usize,
        TILE as usize,
        0,
        &RenderedImage {
            width: TILE,
            height: TILE,
            rgb: tile_10,
        },
    );

    // Tile (2,0): scores & main colours panel
    let tile_20 = render_info_card_tile(
        name,
        decoded.width,
        decoded.height,
        use_kind,
        size_m,
        &analysis,
        &warnings,
        TILE,
    );
    blit_image(
        &mut sheet,
        sheet_w as usize,
        sheet_h as usize,
        (TILE * 2) as usize,
        0,
        &RenderedImage {
            width: TILE,
            height: TILE,
            rgb: tile_20,
        },
    );

    // Tile (0,1): derived height map
    let height_rgb = grayscale_to_rgb8(&height_map);
    let mut tile_01 = resize_rgb_bilinear(decoded.width, decoded.height, &height_rgb, TILE, TILE);
    draw_badge_label(&mut tile_01, TILE as usize, TILE as usize, 8, 8, "height");
    blit_image(
        &mut sheet,
        sheet_w as usize,
        sheet_h as usize,
        0,
        TILE as usize,
        &RenderedImage {
            width: TILE,
            height: TILE,
            rgb: tile_01,
        },
    );

    // Tile (1,1): derived normal map
    let normal_rgb = normals_to_rgb8(&normal_map);
    let mut tile_11 = resize_rgb_bilinear(decoded.width, decoded.height, &normal_rgb, TILE, TILE);
    draw_badge_label(&mut tile_11, TILE as usize, TILE as usize, 8, 8, "normal");
    blit_image(
        &mut sheet,
        sheet_w as usize,
        sheet_h as usize,
        TILE as usize,
        TILE as usize,
        &RenderedImage {
            width: TILE,
            height: TILE,
            rgb: tile_11,
        },
    );

    // Tile (2,1): derived roughness map
    let rough_rgb = grayscale_to_rgb8(&roughness_map);
    let mut tile_21 = resize_rgb_bilinear(decoded.width, decoded.height, &rough_rgb, TILE, TILE);
    draw_badge_label(&mut tile_21, TILE as usize, TILE as usize, 8, 8, "roughness");
    blit_image(
        &mut sheet,
        sheet_w as usize,
        sheet_h as usize,
        (TILE * 2) as usize,
        TILE as usize,
        &RenderedImage {
            width: TILE,
            height: TILE,
            rgb: tile_21,
        },
    );

    // Subtle tile borders
    for ty in 0..2 {
        for tx in 0..3 {
            draw_rect_border(
                &mut sheet,
                sheet_w as usize,
                sheet_h as usize,
                tx * TILE as usize,
                ty * TILE as usize,
                TILE as usize,
                TILE as usize,
                [170, 175, 184],
            );
        }
    }

    // Encode compact JPEG check sheet (target <= 380 KB so MCP payloads stay light).
    const CHECK_MAX_BYTES: usize = 380_000;
    let mut check_jpg = Vec::new();
    for &q in &[84_u8, 76, 68, 60] {
        let cand = crate::bake::encode_rgb8_jpeg(sheet_w, sheet_h, &sheet, q)?;
        check_jpg = cand;
        if check_jpg.len() <= CHECK_MAX_BYTES {
            break;
        }
    }
    if check_jpg.len() > CHECK_MAX_BYTES {
        let small_w = 1152_u32;
        let small_h = 768_u32;
        let small_rgb = resize_rgb_bilinear(sheet_w, sheet_h, &sheet, small_w, small_h);
        for &q in &[78_u8, 70, 62] {
            check_jpg = crate::bake::encode_rgb8_jpeg(small_w, small_h, &small_rgb, q)?;
            if check_jpg.len() <= CHECK_MAX_BYTES {
                break;
            }
        }
    }

    let result = ImageImportResult {
        name: name.to_string(),
        format: decoded.format.to_string(),
        width: decoded.width,
        height: decoded.height,
        has_alpha: decoded.has_alpha,
        bytes: bytes.len(),
        sha256,
        use_kind: use_kind.to_string(),
        size_m: round4(size_m),
        source: source.to_string(),
        analysis,
        warnings,
    };

    Ok((result, check_jpg))
}

/// Same as `analyze_and_render_check_image`, returning the serialized JSON string directly
/// (for thin bindings without `serde_json`).
pub fn analyze_and_render_check_image_json(
    name: &str,
    bytes: &[u8],
    use_kind: &str,
    size_m: f64,
    source: &str,
) -> Result<(String, Vec<u8>), String> {
    let (res, png) = analyze_and_render_check_image(name, bytes, use_kind, size_m, source)?;
    let json = serde_json::to_string(&res)
        .map_err(|e| format!("image: failed to serialize analysis JSON: {e}"))?;
    Ok((json, png))
}

/// Compress (and gently downscale only if needed) an opaque PNG/JPEG into a JPEG fitting within
/// `max_bytes` while leaving the caller's original file untouched. Returns the original bytes
/// verbatim if already within `max_bytes`.
pub fn fit_image_bytes_to_max_bytes(bytes: &[u8], max_bytes: usize) -> Result<Vec<u8>, String> {
    if bytes.len() <= max_bytes {
        return Ok(bytes.to_vec());
    }
    let decoded = decode_image_bytes(bytes)?;
    let raw_rgb = rgba_to_rgb(&decoded.rgba);
    let mut cur_w = decoded.width;
    let mut cur_h = decoded.height;
    let mut cur_rgb = raw_rgb;

    for _step in 0..5 {
        for &q in &[86_u8, 80, 74, 68] {
            let jpg = crate::bake::encode_rgb8_jpeg(cur_w, cur_h, &cur_rgb, q)?;
            if jpg.len() <= max_bytes {
                return Ok(jpg);
            }
        }
        let nw = ((cur_w as f64) * 0.78).round().max(256.0) as u32;
        let nh = ((cur_h as f64) * 0.78).round().max(256.0) as u32;
        if nw == cur_w && nh == cur_h {
            break;
        }
        cur_rgb = resize_rgb_bilinear(cur_w, cur_h, &cur_rgb, nw, nh);
        cur_w = nw;
        cur_h = nh;
    }
    crate::bake::encode_rgb8_jpeg(cur_w, cur_h, &cur_rgb, 65)
}

fn grayscale_to_rgb8(buf: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(buf.len() * 3);
    for &v in buf {
        let u = (v * 255.0).round().clamp(0.0, 255.0) as u8;
        out.push(u);
        out.push(u);
        out.push(u);
    }
    out
}

fn normals_to_rgb8(buf: &[[f32; 3]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(buf.len() * 3);
    for n in buf {
        out.push(((n[0] * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8);
        out.push(((n[1] * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8);
        out.push(((n[2] * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8);
    }
    out
}

fn resize_rgb_bilinear(sw: u32, sh: u32, rgb: &[u8], dw: u32, dh: u32) -> Vec<u8> {
    let sw_u = sw as usize;
    let sh_u = sh as usize;
    let dw_u = dw as usize;
    let dh_u = dh as usize;
    let mut out = vec![0_u8; dw_u * dh_u * 3];
    for y in 0..dh_u {
        let fy = ((y as f64 + 0.5) / dh_u as f64) * (sh_u as f64) - 0.5;
        let y0 = (fy.floor() as isize).clamp(0, sh_u as isize - 1) as usize;
        let y1 = (y0 + 1).min(sh_u - 1);
        let ty = (fy - fy.floor()).clamp(0.0, 1.0);
        for x in 0..dw_u {
            let fx = ((x as f64 + 0.5) / dw_u as f64) * (sw_u as f64) - 0.5;
            let x0 = (fx.floor() as isize).clamp(0, sw_u as isize - 1) as usize;
            let x1 = (x0 + 1).min(sw_u - 1);
            let tx = (fx - fx.floor()).clamp(0.0, 1.0);
            let i00 = (y0 * sw_u + x0) * 3;
            let i10 = (y0 * sw_u + x1) * 3;
            let i01 = (y1 * sw_u + x0) * 3;
            let i11 = (y1 * sw_u + x1) * 3;
            let oi = (y * dw_u + x) * 3;
            for c in 0..3 {
                let top = rgb[i00 + c] as f64 * (1.0 - tx) + rgb[i10 + c] as f64 * tx;
                let bot = rgb[i01 + c] as f64 * (1.0 - tx) + rgb[i11 + c] as f64 * tx;
                out[oi + c] = (top * (1.0 - ty) + bot * ty).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

fn render_tiled_2x2_tile(sw: u32, sh: u32, rgb: &[u8], tile_sz: u32) -> Vec<u8> {
    let half = tile_sz / 2;
    let quad_img = RenderedImage {
        width: half,
        height: half,
        rgb: resize_rgb_bilinear(sw, sh, rgb, half, half),
    };
    let ts = tile_sz as usize;
    let hs = half as usize;
    let mut out = vec![0_u8; ts * ts * 3];
    for qy in 0..2 {
        for qx in 0..2 {
            blit_image(&mut out, ts, ts, qx * hs, qy * hs, &quad_img);
        }
    }
    // Faint tick marks at tile boundary midpoint so reviewer knows exactly where the seam sits
    let mid = hs;
    for k in 0..14 {
        for &pos in &[k, ts - 1 - k] {
            let i1 = (pos * ts + mid) * 3;
            out[i1] = 240;
            out[i1 + 1] = 80;
            out[i1 + 2] = 60;
            let i2 = (mid * ts + pos) * 3;
            out[i2] = 240;
            out[i2 + 1] = 80;
            out[i2 + 2] = 60;
        }
    }
    out
}

fn render_decal_preview_tile(sw: u32, sh: u32, rgba: &[u8], tile_sz: u32) -> Vec<u8> {
    let ts = tile_sz as usize;
    let mut out = vec![0_u8; ts * ts * 3];
    for y in 0..ts {
        for x in 0..ts {
            let chk = ((x / 16) + (y / 16)) & 1 == 0;
            let bg = if chk { 215_u8 } else { 182_u8 };
            let oi = (y * ts + x) * 3;
            out[oi] = bg;
            out[oi + 1] = bg;
            out[oi + 2] = bg;
        }
    }
    let scale = ((ts as f64 - 48.0) / (sw.max(1) as f64))
        .min((ts as f64 - 48.0) / (sh.max(1) as f64));
    let dw = ((sw as f64) * scale).round().clamp(1.0, (ts - 16) as f64) as usize;
    let dh = ((sh as f64) * scale).round().clamp(1.0, (ts - 16) as f64) as usize;
    let ox = (ts - dw) / 2;
    let oy = (ts - dh) / 2;
    let sw_u = sw as usize;
    let sh_u = sh as usize;
    for dy in 0..dh {
        let sy = ((dy * sh_u) / dh).min(sh_u - 1);
        for dx in 0..dw {
            let sx = ((dx * sw_u) / dw).min(sw_u - 1);
            let si = (sy * sw_u + sx) * 4;
            let a = rgba[si + 3] as f32 / 255.0;
            let oi = ((oy + dy) * ts + (ox + dx)) * 3;
            for c in 0..3 {
                out[oi + c] = (rgba[si + c] as f32 * a + out[oi + c] as f32 * (1.0 - a))
                    .round()
                    .clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn render_info_card_tile(
    name: &str,
    w: u32,
    h: u32,
    use_kind: &str,
    size_m: f64,
    analysis: &ImageAnalysis,
    warnings: &[String],
    tile_sz: u32,
) -> Vec<u8> {
    let ts = tile_sz as usize;
    let mut buf = vec![244_u8; ts * ts * 3];
    let fg = [24_u8, 28, 36];
    let mut y = 14_usize;
    let step = 22_usize;

    let lines = [
        format!("image: {name}"),
        format!("size: {w}x{h} px  use: {use_kind}"),
        format!("width: {:.2} m  ({:.0} px/m)", size_m, (w as f64) / size_m.max(1e-4)),
        format!(
            "seam: {:.3} (h {:.3}, v {:.3})",
            analysis.seam_strength, analysis.seam_h, analysis.seam_v
        ),
        format!("baked light: {:.3}", analysis.baked_light),
        format!(
            "after delight: {:.3} (-{:.3})",
            analysis.baked_light_after, analysis.delight_removed
        ),
        format!("busyness: {:.3}", analysis.busyness),
        format!("average: {}", analysis.average_color),
    ];

    for line in &lines {
        draw_label_rgb(&mut buf, ts, ts, 14, y, line, fg);
        y += step;
    }

    // Swatches for main colours
    y += 10;
    draw_label_rgb(&mut buf, ts, ts, 14, y, "main colours:", fg);
    y += 22;
    for (idx, hx) in analysis.main_colors.iter().take(4).enumerate() {
        let sx = 18 + idx * 118;
        let col = Color::parse(hx).unwrap_or_else(|_| Color::parse("#808080").unwrap());
        let lin = col.to_linear_rgb();
        let rgb = [
            (linear_to_srgb(lin[0]) * 255.0).round().clamp(0.0, 255.0) as u8,
            (linear_to_srgb(lin[1]) * 255.0).round().clamp(0.0, 255.0) as u8,
            (linear_to_srgb(lin[2]) * 255.0).round().clamp(0.0, 255.0) as u8,
        ];
        for py in y..(y + 52).min(ts) {
            for px in sx..(sx + 96).min(ts) {
                let oi = (py * ts + px) * 3;
                buf[oi] = rgb[0];
                buf[oi + 1] = rgb[1];
                buf[oi + 2] = rgb[2];
            }
        }
        draw_rect_border(&mut buf, ts, ts, sx, y, 96, 52, [60, 64, 72]);
        draw_label_rgb(&mut buf, ts, ts, sx, y + 58, hx, fg);
    }

    // Warnings (or OK badge)
    y += 92;
    if warnings.is_empty() {
        draw_label_rgb(&mut buf, ts, ts, 14, y, "status: clean", [24, 118, 52]);
    } else {
        draw_label_rgb(&mut buf, ts, ts, 14, y, "notes:", [168, 52, 28]);
        y += 22;
        for wmsg in warnings.iter().take(4) {
            let short = if wmsg.len() > 54 { &wmsg[..54] } else { wmsg.as_str() };
            draw_label_rgb(&mut buf, ts, ts, 14, y, short, [150, 46, 26]);
            y += 20;
        }
    }

    buf
}
