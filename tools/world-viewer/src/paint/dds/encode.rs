use super::*;
use crate::materials::filter::SRGB;
use crate::paint::blocks::ramp;
use image::Rgba;

type Block = [[u8; 4]; 16];

/// Produce a DDS on the CPU. Opaque images use BC1, images with any
/// non-opaque texel use BC3, and positive-Z normal maps use BC5.
pub fn cook(image: &RgbaImage, usage: Usage) -> Result<Vec<u8>> {
    let size = [image.width(), image.height()];
    validate(size)?;
    let opaque = image.pixels().all(|p| p[3] == 255);
    let kind = if usage == Usage::Normal {
        ensure!(
            opaque && image.pixels().all(|p| p[2] >= 127),
            "normal maps require positive Z and opaque alpha"
        );
        Compression::Bc5
    } else if opaque {
        Compression::Bc1
    } else {
        Compression::Bc3
    };
    let mut out = header(size, kind, usage == Usage::Colour);
    let mut owned;
    let mut level = image;
    loop {
        let (w, h) = level.dimensions();
        for y in (0..h).step_by(4) {
            for x in (0..w).step_by(4) {
                let pixels: Block = std::array::from_fn(|i| {
                    let u = (x + i as u32 % 4).min(w - 1);
                    let v = (y + i as u32 / 4).min(h - 1);
                    level.get_pixel(u, v).0
                });
                match kind {
                    Compression::Bc5 => {
                        let xy = pixels.map(|p| unit([p[0] as f64, p[1] as f64, p[2] as f64]));
                        out.extend(scalar(xy.map(|v| v[0])));
                        out.extend(scalar(xy.map(|v| v[1])));
                    }
                    Compression::Bc1 | Compression::Bc3 => {
                        if kind == Compression::Bc3 {
                            out.extend(scalar(pixels.map(|p| p[3])));
                        }
                        out.extend(rgb(&pixels, usage == Usage::Colour));
                    }
                }
            }
        }
        if w == 1 && h == 1 {
            break;
        }
        owned = downsample(level, usage);
        level = &owned;
    }
    Ok(out)
}

fn unit(colour: [f64; 3]) -> [u8; 3] {
    let [x, y, z] = colour.map(|c| c - 127.5);
    let z = z.max(0.);
    let len = (x * x + y * y + z * z).sqrt();
    if len < 1. {
        return [128, 128, 255];
    }
    [x, y, z].map(|n| (127.5 + 127.5 * n / len).round() as u8)
}

// Exact pixel coverage in integer units. For odd sides, the last row and
// column contribute proportionally instead of being dropped or duplicated.
fn downsample(src: &RgbaImage, usage: Usage) -> RgbaImage {
    let (w, h) = src.dimensions();
    let (nx, ny) = ((w / 2).max(1), (h / 2).max(1));
    let total = u64::from(w) * u64::from(h);
    RgbaImage::from_fn(nx, ny, |x, y| {
        let (l, r, t, b) = (x * w, (x + 1) * w, y * h, (y + 1) * h);
        let mut sum = [0u64; 4];
        for j in t / ny..b.div_ceil(ny) {
            let dy = b.min((j + 1) * ny) - t.max(j * ny);
            for i in l / nx..r.div_ceil(nx) {
                let dx = r.min((i + 1) * nx) - l.max(i * nx);
                let weight = u64::from(dx * dy);
                let p = src.get_pixel(i, j);
                sum[3] += weight * u64::from(p[3]);
                for c in 0..3 {
                    let k = u64::from(p[c]);
                    sum[c] += weight
                        * match usage {
                            Usage::Colour => {
                                u64::from(SRGB.decode[p[c] as usize]) * u64::from(p[3])
                            }
                            Usage::Orm if c == 1 => k * k,
                            _ => k,
                        };
                }
            }
        }
        let mean = |s: u64| (s + total / 2) / total;
        let mut pixel = sum.map(|s| mean(s) as u8);
        match usage {
            Usage::Colour => {
                for c in 0..3 {
                    pixel[c] = if sum[3] == 0 {
                        0
                    } else {
                        SRGB.encode[((sum[c] + sum[3] / 2) / sum[3]) as usize]
                    };
                }
            }
            Usage::Normal => {
                let rgb = unit(std::array::from_fn(|c| sum[c] as f64 / total as f64));
                pixel[..3].copy_from_slice(&rgb);
            }
            Usage::Orm => pixel[1] = (sum[1] as f64 / total as f64).sqrt().round() as u8,
            Usage::Linear => (),
        }
        Rgba(pixel)
    })
}

// Test both the eight-interpolant mode and the six-interpolant mode
// with explicit 0 and 255. BC3 alpha and each BC5 axis share this layout.
fn scalar(values: [u8; 16]) -> [u8; 8] {
    let min = *values.iter().min().unwrap();
    let max = *values.iter().max().unwrap();
    if min == max {
        return (min as u64).to_le_bytes();
    }
    let mut best = (u32::MAX, 0u64);
    let mut fit = |a: u8, b: u8| {
        let table = ramp(a, b);
        let mut bits = u64::from(a) | (u64::from(b) << 8);
        let mut cost = 0;
        for (i, v) in values.iter().enumerate() {
            let mut nearest = (u32::MAX, 0);
            for (j, &p) in table.iter().enumerate() {
                nearest = nearest.min((u32::from(v.abs_diff(p)), j));
            }
            cost += nearest.0 * nearest.0;
            bits |= (nearest.1 as u64) << (16 + i * 3);
        }
        best = best.min((cost, bits));
    };
    fit(max, min);
    if min == 0 || max == 255 {
        let mut middle = values.into_iter().filter(|&v| v != 0 && v != 255);
        if let Some(first) = middle.next() {
            let (lo, hi) = middle.fold((first, first), |(l, h), v| (l.min(v), h.max(v)));
            fit(lo, hi);
        }
    }
    best.1.to_le_bytes()
}

fn pack(rgb: [u8; 3]) -> u16 {
    let [r, g, b] = rgb.map(u16::from);
    ((r * 31 + 127) / 255) << 11 | ((g * 63 + 127) / 255) << 5 | ((b * 31 + 127) / 255)
}

fn endpoints(a: u16, b: u16) -> (u16, u16) {
    // Always use the four-colour mode, even for uniform opaque black.
    if a != b {
        (a.max(b), a.min(b))
    } else if a == 0 {
        (1, 0)
    } else {
        (a, a - 1)
    }
}

fn rgb(block: &Block, alpha_weighted: bool) -> [u8; 8] {
    // Seed with the most separated pair of visible texels, then solve a
    // two-endpoint least-squares fit for the current palette assignments.
    let weight = |p: &[u8; 4]| if alpha_weighted { p[3] as i64 } else { 255 };
    let distance = |a: &[u8; 4], b: &[u8; 4]| {
        let sq = |k: usize| (i32::from(a[k]) - i32::from(b[k])).pow(2);
        2 * sq(0) + 3 * sq(1) + sq(2)
    };
    let mut extent = -1;
    let mut pair = (1, 0);
    for (i, p) in block.iter().enumerate() {
        if weight(p) == 0 {
            continue;
        }
        for q in &block[..=i] {
            if weight(q) == 0 {
                continue;
            }
            let d = distance(p, q);
            if d > extent {
                extent = d;
                pair = endpoints(pack([p[0], p[1], p[2]]), pack([q[0], q[1], q[2]]));
            }
        }
    }
    let mut best = (i64::MAX, 0u64);
    for _ in 0..4 {
        let (a, b) = pair;
        let palette = Compression::Bc1.colours(a, b);
        let mut bits = u64::from(a) | (u64::from(b) << 16);
        let (mut aa, mut ab, mut bb) = (0i64, 0i64, 0i64);
        let (mut ax, mut bx) = ([0i64; 3], [0i64; 3]);
        let mut error = 0;
        for (i, p) in block.iter().enumerate() {
            let w = weight(p);
            if w == 0 {
                continue;
            }
            let mut nearest = (i32::MAX, 0);
            for (j, q) in palette.iter().enumerate() {
                nearest = nearest.min((distance(p, q), j));
            }
            bits |= (nearest.1 as u64) << (32 + i * 2);
            error += i64::from(nearest.0) * w;
            let s = [3, 0, 2, 1][nearest.1];
            let t = 3 - s;
            aa += w * s * s;
            ab += w * s * t;
            bb += w * t * t;
            for k in 0..3 {
                let v = i64::from(p[k]) * w * 3;
                ax[k] += s * v;
                bx[k] += t * v;
            }
        }
        if error >= best.0 {
            break;
        }
        best = (error, bits);
        let det = aa * bb - ab * ab;
        if det == 0 || error == 0 {
            break;
        }
        let clamp = |n: i64| ((n + det / 2) / det).clamp(0, 255) as u8;
        let next = endpoints(
            pack(std::array::from_fn(|k| clamp(bb * ax[k] - ab * bx[k]))),
            pack(std::array::from_fn(|k| clamp(aa * bx[k] - ab * ax[k]))),
        );
        if pair == next {
            break;
        }
        pair = next;
    }
    best.1.to_le_bytes()
}
