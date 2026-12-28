//! Slice 37: the core's half of the house style.
//!
//! - [`palette_from_image`]: the main colours of a picture (a game screenshot), by k-means in
//!   CIE Lab, seeded, deterministic to the byte on any machine: Lab values are rounded to
//!   hundredths and held as integers before clustering, so the clustering itself is integer
//!   arithmetic and the output (8-bit colours and shares in thousandths) carries no float noise.
//! - [`compose_board_json`]: a plain picture board (pictures fitted into boxes, filled boxes and
//!   bitmap text) for the interview's sheets and `house_style_check`.

use std::collections::BTreeMap;

use crate::image::decode_image_bytes;
use crate::render::{draw_text, RenderedImage};
use crate::serde_json::Value;

/// One colour of a palette taken from a picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaletteSwatch {
    pub rgb: [u8; 3],
    /// Share of the sampled picture, in thousandths (the shares add up to about 1000).
    pub share_permille: u32,
    /// CIE Lab (D65) in hundredths: L 0..10000, a and b about -12800..12700.
    pub lab: [i32; 3],
}

/// Longest side of the sampling grid: a 4096 px screenshot is read at every 26th pixel.
const SAMPLE_SIDE: u32 = 160;
const MAX_ITERATIONS: usize = 40;
pub const MAX_PALETTE: usize = 12;

fn srgb_to_linear(c: u8) -> f64 {
    let v = c as f64 / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(v: f64) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let s = if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

const WHITE: [f64; 3] = [0.950_47, 1.0, 1.088_83];
const DELTA: f64 = 6.0 / 29.0;

fn lab_f(t: f64) -> f64 {
    if t > DELTA * DELTA * DELTA {
        t.cbrt()
    } else {
        t / (3.0 * DELTA * DELTA) + 4.0 / 29.0
    }
}

fn lab_f_inv(t: f64) -> f64 {
    if t > DELTA {
        t * t * t
    } else {
        3.0 * DELTA * DELTA * (t - 4.0 / 29.0)
    }
}

/// sRGB (8-bit) to CIE Lab (D65), as floats.
pub fn rgb_to_lab(rgb: [u8; 3]) -> [f64; 3] {
    let r = srgb_to_linear(rgb[0]);
    let g = srgb_to_linear(rgb[1]);
    let b = srgb_to_linear(rgb[2]);
    let x = 0.412_456_4 * r + 0.357_576_1 * g + 0.180_437_5 * b;
    let y = 0.212_672_9 * r + 0.715_152_2 * g + 0.072_175_0 * b;
    let z = 0.019_333_9 * r + 0.119_192_0 * g + 0.950_304_1 * b;
    let fx = lab_f(x / WHITE[0]);
    let fy = lab_f(y / WHITE[1]);
    let fz = lab_f(z / WHITE[2]);
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

/// CIE Lab (D65) to sRGB (8-bit), clamped to the gamut.
pub fn lab_to_rgb(lab: [f64; 3]) -> [u8; 3] {
    let fy = (lab[0] + 16.0) / 116.0;
    let fx = fy + lab[1] / 500.0;
    let fz = fy - lab[2] / 200.0;
    let x = WHITE[0] * lab_f_inv(fx);
    let y = WHITE[1] * lab_f_inv(fy);
    let z = WHITE[2] * lab_f_inv(fz);
    let r = 3.240_454_2 * x - 1.537_138_5 * y - 0.498_531_4 * z;
    let g = -0.969_266_0 * x + 1.876_010_8 * y + 0.041_556_0 * z;
    let b = 0.055_643_4 * x - 0.204_025_9 * y + 1.057_225_2 * z;
    [linear_to_srgb(r), linear_to_srgb(g), linear_to_srgb(b)]
}

fn lab_int(rgb: [u8; 3]) -> [i64; 3] {
    let l = rgb_to_lab(rgb);
    [(l[0] * 100.0).round() as i64, (l[1] * 100.0).round() as i64, (l[2] * 100.0).round() as i64]
}

fn dist2(a: [i64; 3], b: [i64; 3]) -> i64 {
    let d0 = a[0] - b[0];
    let d1 = a[1] - b[1];
    let d2 = a[2] - b[2];
    d0 * d0 + d1 * d1 + d2 * d2
}

struct SplitMix(u64);

impl SplitMix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    /// A number in 0..n (n > 0), without modulo bias that matters here.
    fn below(&mut self, n: u128) -> u128 {
        ((self.next() as u128) * n) >> 64
    }
}

fn rounded_div(sum: i64, w: i64) -> i64 {
    if sum >= 0 {
        (2 * sum + w) / (2 * w)
    } else {
        -((-2 * sum + w) / (2 * w))
    }
}

/// The main colours of a PNG or JPEG picture: at most `k` (1..=12), largest share first.
///
/// Pixels more than half transparent are skipped. The picture is sampled on a grid of at most
/// 160 px a side, identical colours are counted once with their weight, and k-means++ seeded with
/// `seed` then Lloyd's iterations run on integer Lab (hundredths). The same picture and seed give
/// the same palette on every machine.
pub fn palette_from_image(bytes: &[u8], k: usize, seed: u64) -> Result<Vec<PaletteSwatch>, String> {
    if k == 0 || k > MAX_PALETTE {
        return Err(format!("palette_from_image: colours must be 1 to {MAX_PALETTE}, got {k}"));
    }
    let img = decode_image_bytes(bytes)?;
    let (w, h) = (img.width, img.height);
    let step = w.max(h).div_ceil(SAMPLE_SIDE).max(1);
    let mut counts: BTreeMap<[u8; 3], i64> = BTreeMap::new();
    let mut y = step / 2;
    while y < h {
        let mut x = step / 2;
        while x < w {
            let p = ((y * w + x) * 4) as usize;
            if img.rgba[p + 3] >= 128 {
                *counts.entry([img.rgba[p], img.rgba[p + 1], img.rgba[p + 2]]).or_insert(0) += 1;
            }
            x += step;
        }
        y += step;
    }
    if counts.is_empty() {
        return Err("palette_from_image: the picture has no opaque pixels".to_string());
    }
    // Points in a fixed order (by colour), each with its Lab and weight.
    let pts: Vec<([i64; 3], i64)> = counts.iter().map(|(rgb, n)| (lab_int(*rgb), *n)).collect();
    let total: i64 = pts.iter().map(|p| p.1).sum();
    let k = k.min(pts.len());

    // k-means++: the first centre by weight, each next one by weight times squared distance.
    let mut rng = SplitMix(seed ^ 0x6d65_7368_7772_6967);
    let mut centres: Vec<[i64; 3]> = Vec::with_capacity(k);
    let mut pick = rng.below(total as u128) as i64;
    for p in &pts {
        if pick < p.1 {
            centres.push(p.0);
            break;
        }
        pick -= p.1;
    }
    while centres.len() < k {
        let scores: Vec<u128> = pts
            .iter()
            .map(|p| {
                let d = centres.iter().map(|c| dist2(p.0, *c)).min().unwrap_or(0);
                (d as u128) * (p.1 as u128)
            })
            .collect();
        let sum: u128 = scores.iter().sum();
        if sum == 0 {
            break;
        }
        let mut pick = rng.below(sum);
        for (i, s) in scores.iter().enumerate() {
            if pick < *s {
                centres.push(pts[i].0);
                break;
            }
            pick -= *s;
        }
    }

    let mut assign = vec![usize::MAX; pts.len()];
    for _ in 0..MAX_ITERATIONS {
        let mut changed = false;
        for (i, p) in pts.iter().enumerate() {
            let mut best = 0usize;
            let mut best_d = i64::MAX;
            for (ci, c) in centres.iter().enumerate() {
                let d = dist2(p.0, *c);
                if d < best_d {
                    best_d = d;
                    best = ci;
                }
            }
            if assign[i] != best {
                assign[i] = best;
                changed = true;
            }
        }
        let mut sums = vec![[0i64; 3]; centres.len()];
        let mut weights = vec![0i64; centres.len()];
        for (i, p) in pts.iter().enumerate() {
            let c = assign[i];
            for a in 0..3 {
                sums[c][a] += p.0[a] * p.1;
            }
            weights[c] += p.1;
        }
        for (ci, c) in centres.iter_mut().enumerate() {
            if weights[ci] > 0 {
                for a in 0..3 {
                    c[a] = rounded_div(sums[ci][a], weights[ci]);
                }
            }
        }
        if !changed {
            break;
        }
    }

    let mut weights = vec![0i64; centres.len()];
    for (i, p) in pts.iter().enumerate() {
        weights[assign[i]] += p.1;
    }
    let mut out: Vec<PaletteSwatch> = centres
        .iter()
        .zip(weights.iter())
        .filter(|(_, w)| **w > 0)
        .map(|(c, w)| {
            let lab = [c[0] as f64 / 100.0, c[1] as f64 / 100.0, c[2] as f64 / 100.0];
            PaletteSwatch {
                rgb: lab_to_rgb(lab),
                share_permille: ((*w * 1000 + total / 2) / total) as u32,
                lab: [c[0] as i32, c[1] as i32, c[2] as i32],
            }
        })
        .collect();
    out.sort_by(|a, b| b.share_permille.cmp(&a.share_permille).then(a.lab.cmp(&b.lab)));
    Ok(out)
}

fn parse_hex(v: Option<&Value>, fallback: [u8; 3]) -> [u8; 3] {
    let Some(s) = v.and_then(Value::as_str) else {
        return fallback;
    };
    let s = s.trim_start_matches('#');
    if s.len() != 6 {
        return fallback;
    }
    let p = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(0);
    [p(0), p(2), p(4)]
}

fn num(op: &Value, key: &str) -> i64 {
    op.get(key).and_then(Value::as_f64).map(|f| f.round() as i64).unwrap_or(0)
}

fn fill_rect(img: &mut RenderedImage, x: i64, y: i64, w: i64, h: i64, rgb: [u8; 3]) {
    let (iw, ih) = (img.width as i64, img.height as i64);
    for yy in y.max(0)..(y + h).min(ih) {
        for xx in x.max(0)..(x + w).min(iw) {
            let p = ((yy * iw + xx) * 3) as usize;
            img.rgb[p..p + 3].copy_from_slice(&rgb);
        }
    }
}

/// Fit a picture into a box (keeping its proportions, centred), averaging the source pixels that
/// fall in each target pixel; transparent pixels show the board beneath.
fn blit_fit(img: &mut RenderedImage, src_bytes: &[u8], x: i64, y: i64, w: i64, h: i64) -> Result<(), String> {
    let src = decode_image_bytes(src_bytes)?;
    if w <= 0 || h <= 0 {
        return Ok(());
    }
    let (sw, sh) = (src.width as f64, src.height as f64);
    let scale = (w as f64 / sw).min(h as f64 / sh);
    let tw = ((sw * scale).round() as i64).max(1);
    let th = ((sh * scale).round() as i64).max(1);
    let ox = x + (w - tw) / 2;
    let oy = y + (h - th) / 2;
    let (iw, ih) = (img.width as i64, img.height as i64);
    for ty in 0..th {
        let py = oy + ty;
        if py < 0 || py >= ih {
            continue;
        }
        let sy0 = ((ty as f64) / scale).floor() as u32;
        let sy1 = ((((ty + 1) as f64) / scale).ceil() as u32).clamp(sy0 + 1, src.height);
        for tx in 0..tw {
            let px = ox + tx;
            if px < 0 || px >= iw {
                continue;
            }
            let sx0 = ((tx as f64) / scale).floor() as u32;
            let sx1 = ((((tx + 1) as f64) / scale).ceil() as u32).clamp(sx0 + 1, src.width);
            let mut acc = [0u64; 4];
            let mut n = 0u64;
            for sy in sy0.min(src.height - 1)..sy1 {
                for sx in sx0.min(src.width - 1)..sx1 {
                    let p = ((sy * src.width + sx) * 4) as usize;
                    let a = src.rgba[p + 3] as u64;
                    acc[0] += src.rgba[p] as u64 * a;
                    acc[1] += src.rgba[p + 1] as u64 * a;
                    acc[2] += src.rgba[p + 2] as u64 * a;
                    acc[3] += a;
                    n += 1;
                }
            }
            if n == 0 || acc[3] == 0 {
                continue;
            }
            let alpha = acc[3] as f64 / (n as f64 * 255.0);
            let q = ((py * iw + px) * 3) as usize;
            for c in 0..3 {
                let s = acc[c] as f64 / acc[3] as f64;
                let d = img.rgb[q + c] as f64;
                img.rgb[q + c] = (s * alpha + d * (1.0 - alpha)).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    Ok(())
}

/// A picture board from a JSON spec: `{"width", "height", "background": "#hex", "ops": [...]}`
/// with ops `{"op": "image", "image": i, "x", "y", "w", "h"}` (the i-th picture fitted into the
/// box), `{"op": "rect", "x", "y", "w", "h", "color"}` and `{"op": "text", "x", "y", "text",
/// "scale", "color"}` (8 px bitmap glyphs times `scale`). Returns PNG bytes.
pub fn compose_board_json(spec_json: &str, images: &[Vec<u8>]) -> Result<Vec<u8>, String> {
    let spec: Value = crate::serde_json::from_str(spec_json).map_err(|e| format!("board: {e}"))?;
    let w = num(&spec, "width");
    let h = num(&spec, "height");
    if !(1..=8192).contains(&w) || !(1..=8192).contains(&h) {
        return Err(format!("board: size {w}x{h} out of range"));
    }
    let bg = parse_hex(spec.get("background"), [236, 237, 240]);
    let mut img = RenderedImage { width: w as u32, height: h as u32, rgb: bg.repeat((w * h) as usize) };
    let empty = Vec::new();
    for op in spec.get("ops").and_then(Value::as_array).unwrap_or(&empty) {
        match op.get("op").and_then(Value::as_str).unwrap_or("") {
            "rect" => fill_rect(
                &mut img,
                num(op, "x"),
                num(op, "y"),
                num(op, "w"),
                num(op, "h"),
                parse_hex(op.get("color"), [0, 0, 0]),
            ),
            "text" => {
                let (x, y) = (num(op, "x"), num(op, "y"));
                if x >= 0 && y >= 0 {
                    let scale = num(op, "scale").clamp(1, 8) as usize;
                    let text = op.get("text").and_then(Value::as_str).unwrap_or("");
                    let col = parse_hex(op.get("color"), [24, 26, 32]);
                    let (iw, ih) = (img.width as usize, img.height as usize);
                    draw_text(&mut img.rgb, iw, ih, x as usize, y as usize, text, scale, col);
                }
            }
            "image" => {
                let idx = num(op, "image");
                let Some(bytes) = usize::try_from(idx).ok().and_then(|i| images.get(i)) else {
                    return Err(format!("board: no picture {idx}"));
                };
                blit_fit(&mut img, bytes, num(op, "x"), num(op, "y"), num(op, "w"), num(op, "h"))?;
            }
            other => return Err(format!("board: unknown op {other:?}")),
        }
    }
    img.encode_png()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stripes_png() -> Vec<u8> {
        // Three bands: 50% brown, 30% green, 20% near-white, with a little noise in each.
        let (w, h) = (200u32, 100u32);
        let mut rgb = Vec::with_capacity((w * h * 3) as usize);
        for y in 0..h {
            for x in 0..w {
                let n = ((x * 7 + y * 13) % 5) as u8;
                let c = if x < 100 {
                    [120 + n, 80, 40]
                } else if x < 160 {
                    [40, 120 + n, 50]
                } else {
                    [235, 233 + n, 228]
                };
                rgb.extend_from_slice(&c);
            }
        }
        RenderedImage { width: w, height: h, rgb }.encode_png().unwrap()
    }

    #[test]
    fn palette_is_deterministic_and_finds_the_bands() {
        let png = stripes_png();
        let a = palette_from_image(&png, 3, 0).unwrap();
        let b = palette_from_image(&png, 3, 0).unwrap();
        assert_eq!(a, b);
        assert_eq!(a.len(), 3);
        let shares: Vec<u32> = a.iter().map(|s| s.share_permille).collect();
        assert_eq!(shares, vec![500, 300, 200]);
        assert!(a[0].rgb[0] > a[0].rgb[2], "the largest band is brown: {:?}", a[0].rgb);
        assert!(a[1].rgb[1] > a[1].rgb[0], "then green: {:?}", a[1].rgb);
    }

    #[test]
    fn palette_caps_at_the_colours_present() {
        let png = RenderedImage { width: 4, height: 4, rgb: [10u8, 20, 30].repeat(16) }.encode_png().unwrap();
        let p = palette_from_image(&png, 12, 7).unwrap();
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].rgb, [10, 20, 30]);
        assert!(palette_from_image(&png, 13, 0).is_err());
    }

    #[test]
    fn lab_round_trips() {
        for rgb in [[0u8, 0, 0], [255, 255, 255], [123, 45, 200], [12, 240, 99]] {
            assert_eq!(lab_to_rgb(rgb_to_lab(rgb)), rgb);
        }
    }

    #[test]
    fn board_draws_boxes_text_and_pictures() {
        let pic = RenderedImage { width: 2, height: 2, rgb: [255u8, 0, 0].repeat(4) }.encode_png().unwrap();
        let spec = r##"{"width": 40, "height": 20, "background": "#ffffff", "ops": [
            {"op": "rect", "x": 0, "y": 0, "w": 10, "h": 10, "color": "#00ff00"},
            {"op": "image", "image": 0, "x": 20, "y": 0, "w": 20, "h": 20},
            {"op": "text", "x": 0, "y": 12, "text": "A", "scale": 1}]}"##;
        let png = compose_board_json(spec, &[pic]).unwrap();
        let img = crate::model_reference::decode_png_rgb(&png).unwrap();
        assert_eq!(&img.rgb[0..3], &[0, 255, 0]);
        let p = ((10 * 40 + 30) * 3) as usize;
        assert_eq!(&img.rgb[p..p + 3], &[255, 0, 0]);
        assert!(compose_board_json(spec, &[]).is_err());
    }
}
