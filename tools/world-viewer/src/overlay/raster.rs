//! The HUD drawn on the CPU: for pages that are painted onto a picture, and for offline pictures
//! on a machine with no GPU adapter (not even a software one). It follows `canvas.wgsl` `fs_ui`
//! for every kind of vertex but the map overview, which it leaves out: solid and gradient colour,
//! icons (one image per layer, untiled), artwork (the scene's art book) and glyph coverage. The
//! layout fills the complete image. Blending is done in linear light and written as sRGB, as the
//! GPU does on its sRGB target.
//!
//! Only the rectangle the vertices touch is read and written. A large one is cut into bands of
//! rows, each drawn by a thread of its own.
use super::{Overlay, UV};
use crate::font::Glyph;
use glam::{DVec2, Vec2, dvec2};
use image::RgbaImage;
use std::{collections::HashMap, sync::LazyLock};

/// Pixels below which one thread is the fastest.
const SMALL: usize = 60_000;
const MOST_BANDS: usize = 8;

static LINEAR: LazyLock<[f32; 256]> = LazyLock::new(|| {
    std::array::from_fn(|c| {
        let c = c as f32 / 255.;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    })
});
/// By the square root of the light, which spreads the dark end out as sRGB does.
const FINE: usize = 8192;
static STORED: LazyLock<Vec<u8>> = LazyLock::new(|| {
    (0..=FINE)
        .map(|i| {
            let c = (i as f32 / FINE as f32).powi(2);
            let s = if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1. / 2.4) - 0.055 };
            (s * 255.).round() as u8
        })
        .collect()
});
fn stored(c: f32) -> u8 {
    STORED[(c.clamp(0., 1.).sqrt() * FINE as f32).round() as usize]
}
fn sample(img: &RgbaImage, uv: [f32; 2]) -> [f32; 4] {
    let at = |v: f32, n: u32| ((v * n as f32).floor() as i64).clamp(0, i64::from(n) - 1) as u32;
    let p = img.get_pixel(at(uv[0], img.width()), at(uv[1], img.height())).0;
    [LINEAR[p[0] as usize], LINEAR[p[1] as usize], LINEAR[p[2] as usize], p[3] as f32 / 255.]
}

enum Paint<'a> {
    /// One colour, with its opacity last.
    Flat([f32; 4]),
    Blend,
    Glyph { cover: &'a [f32], size: [u32; 2], local: [Vec2; 3] },
    Image(&'a RgbaImage),
}
struct Triangle<'a> {
    p: [DVec2; 3],
    v: &'a [[f32; 9]; 3],
    /// The pixels it may touch: first and end.
    lo: [u32; 2],
    hi: [u32; 2],
    area: f64,
    paint: Paint<'a>,
}

/// Rows `y0..` of the touched rectangle, in linear light.
struct Band {
    x0: u32,
    x1: u32,
    y0: u32,
    y1: u32,
    light: Vec<[f32; 3]>,
}
impl Band {
    fn draw(&mut self, t: &Triangle<'_>) {
        let sign = t.area.signum();
        let size = 1. / t.area.abs();
        // Which side of an edge a point is on, by its place along the row. Both triangles of an
        // edge get the same number with the other sign, so a pixel on it belongs to one of them,
        // or see-through surfaces show a seam.
        let edges = [(1, 2), (2, 0), (0, 1)].map(|(i, j)| {
            let (a, b) = (t.p[i], t.p[j]);
            let e = (b - a) * sign;
            (a, b, (a.y - b.y) * sign, e.y < 0. || e.y == 0. && e.x > 0.)
        });
        let width = (self.x1 - self.x0) as usize;
        for y in t.lo[1].max(self.y0)..t.hi[1].min(self.y1) {
            let c = dvec2(0.5, f64::from(y) + 0.5);
            let base = edges.map(|(a, b, ..)| (a - c).perp_dot(b - c) * sign);
            let (mut from, mut to) = (f64::from(t.lo[0]), f64::from(t.hi[0]));
            for (d, (.., step, _)) in base.iter().zip(&edges) {
                if *step > 0. {
                    from = from.max((-d / step).floor());
                } else if *step < 0. {
                    to = to.min((d / -step).ceil() + 1.);
                } else if *d < 0. {
                    to = from;
                }
            }
            if from >= to { continue; }
            let row = (y - self.y0) as usize * width;
            for x in from as u32..to as u32 {
                let k = f64::from(x);
                let d: [f64; 3] = std::array::from_fn(|i| base[i] + edges[i].2 * k);
                if (0..3).any(|i| !(d[i] > 0. || d[i] == 0. && edges[i].3)) { continue; }
                let b = d.map(|d| (d * size) as f32);
                let at = |i: usize| t.v[0][i] * b[0] + t.v[1][i] * b[1] + t.v[2][i] * b[2];
                let [r, g, bl, a] = match &t.paint {
                    Paint::Flat(c) => *c,
                    Paint::Blend => [at(3), at(4), at(5), at(2)],
                    Paint::Glyph { cover, size, local } => {
                        let l = local[0] * b[0] + local[1] * b[1] + local[2] * b[2];
                        let at = |v: f32, n: u32| ((v * n as f32).max(0.) as u32).min(n - 1);
                        let (x, y) = (at(l.x, size[0]), at(l.y, size[1]));
                        [t.v[0][3], t.v[0][4], t.v[0][5], cover[(y * size[0] + x) as usize]]
                    }
                    Paint::Image(img) => {
                        let [r, g, bl, a] = sample(img, [at(6), at(7)]);
                        if t.v[0][2] < -2.5 {
                            [r, g, bl, a]
                        } else {
                            [r * at(3), g * at(4), bl * at(5), a * -t.v[0][2]]
                        }
                    }
                };
                let a = a.clamp(0., 1.);
                if a <= 0. { continue; }
                let under = &mut self.light[row + (x - self.x0) as usize];
                *under = [
                    under[0] * (1. - a) + r * a,
                    under[1] * (1. - a) + g * a,
                    under[2] * (1. - a) + bl * a,
                ];
            }
        }
    }
}

impl Overlay {
    pub fn rasterize(&self, image: &mut RgbaImage, icons: &[RgbaImage], art: &RgbaImage) {
        let (w, h) = image.dimensions();
        if w == 0 || h == 0 { return; }
        // One coverage grid per glyph, so that a pixel needs no search.
        let mut grids: HashMap<*const Glyph, Vec<f32>> = Default::default();
        for (_, g) in &self.glyphs {
            grids.entry(std::ptr::from_ref::<Glyph>(g)).or_insert_with(|| {
                let mut grid = vec![0.; (g.size[0] * g.size[1]) as usize];
                for &(x, y, a) in &g.pixels {
                    grid[(y - g.origin[1]) as usize * g.size[0] as usize + (x - g.origin[0]) as usize] = a;
                }
                grid
            });
        }
        let work = self.triangles([w, h], &grids, icons, art);
        let Some(first) = work.first() else { return };
        let (mut lo, mut hi) = (first.lo, first.hi);
        for t in &work {
            for i in 0..2 {
                lo[i] = lo[i].min(t.lo[i]);
                hi[i] = hi[i].max(t.hi[i]);
            }
        }
        let [wide, high] = [(hi[0] - lo[0]) as usize, (hi[1] - lo[1]) as usize];
        let bands = if wide * high < SMALL {
            1
        } else {
            std::thread::available_parallelism().map_or(1, std::num::NonZero::get).min(MOST_BANDS)
        };
        let rows = high.div_ceil(bands);
        let stride = w as usize * 4;
        let touched = &mut image.as_mut()[lo[1] as usize * stride..hi[1] as usize * stride];
        let draw = |i: usize, pixels: &mut [u8]| {
            let y0 = lo[1] + (i * rows) as u32;
            let y1 = y0 + (pixels.len() / stride) as u32;
            let span = lo[0] as usize * 4..hi[0] as usize * 4;
            let light = pixels
                .chunks_exact(stride)
                .flat_map(|row| row[span.clone()].as_chunks::<4>().0)
                .map(|p| [LINEAR[p[0] as usize], LINEAR[p[1] as usize], LINEAR[p[2] as usize]])
                .collect();
            let mut band = Band { x0: lo[0], x1: hi[0], y0, y1, light };
            for t in work.iter().filter(|t| t.lo[1] < y1 && t.hi[1] > y0) { band.draw(t); }
            let out = pixels.chunks_exact_mut(stride).flat_map(|row| row[span.clone()].as_chunks_mut::<4>().0);
            for (p, c) in out.zip(&band.light) {
                *p = [stored(c[0]), stored(c[1]), stored(c[2]), 255];
            }
        };
        if bands == 1 { return draw(0, touched); }
        std::thread::scope(|scope| {
            for (i, pixels) in touched.chunks_mut(rows * stride).enumerate() {
                let draw = &draw;
                scope.spawn(move || draw(i, pixels));
            }
        });
    }

    fn triangles<'a>(
        &'a self, [w, h]: [u32; 2], grids: &'a HashMap<*const Glyph, Vec<f32>>,
        icons: &'a [RgbaImage], art: &'a RgbaImage,
    ) -> Vec<Triangle<'a>> {
        let frame = Vec2::new(w as f32, h as f32);
        let glyph_at: HashMap<usize, &Glyph> = self.glyphs.iter().map(|(i, g)| (*i, *g)).collect();
        let mut clips = self.clips.iter().peekable();
        let mut bounds = (Vec2::ZERO, frame);
        let mut work = Vec::with_capacity(self.vertices.len() / 3);
        for (t, v) in self.vertices.as_chunks::<3>().0.iter().enumerate() {
            let first = t * 3;
            while let Some((_, (a, b))) = clips.next_if(|c| c.0 <= first) {
                let on = |v: Vec2| (v * frame).round().clamp(Vec2::ZERO, frame);
                bounds = (on(*a), on(*b));
            }
            let mode = v[0][2];
            if mode < -3.5 { continue; }
            let p = v.map(|v| {
                (dvec2(f64::from(v[0]) + 1., 1. - f64::from(v[1]))) * frame.as_dvec2() * 0.5
            });
            let area = (p[1] - p[0]).perp_dot(p[2] - p[0]);
            if area.is_nan() || area.abs() < 1e-6 { continue; }
            let (bl, bh) = (bounds.0.as_dvec2(), bounds.1.as_dvec2());
            let lo = p[0].min(p[1]).min(p[2]).floor().max(bl).as_uvec2().to_array();
            let hi = p[0].max(p[1]).max(p[2]).ceil().min(bh).max(DVec2::ZERO).as_uvec2().to_array();
            if lo[0] >= hi[0] || lo[1] >= hi[1] { continue; }
            let paint = if mode >= 0. {
                let c = v.map(|v| [v[3], v[4], v[5], v[2]]);
                if c[0] == c[1] && c[1] == c[2] { Paint::Flat(c[0]) } else { Paint::Blend }
            } else if mode < -2.5 {
                Paint::Image(art)
            } else if mode < -1.5 {
                // A glyph's six vertices start where `glyph` recorded it, which is anywhere
                // among single triangles.
                let start = if glyph_at.contains_key(&first) { first } else { first.saturating_sub(3) };
                let Some(g) = glyph_at.get(&start) else { continue };
                Paint::Glyph {
                    cover: &grids[&std::ptr::from_ref::<Glyph>(g)],
                    size: [g.size[0], g.size[1]],
                    local: std::array::from_fn(|k| Vec2::from_array(UV[(first - start + k) % 6])),
                }
            } else {
                let Some(img) = icons.get(v[0][8].round() as usize) else { continue };
                Paint::Image(img)
            };
            if let Paint::Image(img) = &paint && (img.width() == 0 || img.height() == 0) { continue; }
            work.push(Triangle { p, v, lo, hi, area, paint });
        }
        work
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{Mat4, vec2};
    use image::Rgba;

    fn page(w: u32, h: u32) -> Overlay {
        Overlay::scaled(Mat4::IDENTITY, w, h, 1080. / h as f32)
    }
    /// Two halves of a see-through square meet without a seam, also where threads meet.
    #[test]
    fn a_large_square_has_one_colour_and_leaves_the_rest_alone() {
        for (w, h) in [(97, 61), (1200, 900)] {
            let mut ui = page(w, h);
            let whole = ui.layout().size;
            ui.rect(whole * 0.25, whole * 0.5, [1.; 3], 0.5);
            let mut image = RgbaImage::from_pixel(w, h, Rgba([10, 20, 30, 7]));
            ui.rasterize(&mut image, &[], &Default::default());
            let middle = *image.get_pixel(w / 2, h / 2);
            assert!(middle[0] > 180 && middle[3] == 255, "{middle:?}");
            for (x, y) in (w * 3 / 10..w * 7 / 10).flat_map(|x| (h * 3 / 10..h * 7 / 10).map(move |y| (x, y))) {
                assert_eq!(*image.get_pixel(x, y), middle, "a seam at {x} {y} of {w} x {h}");
            }
            assert_eq!(image.get_pixel(1, 1).0, [10, 20, 30, 7]);
        }
    }
    #[test]
    fn a_thin_slanted_line_stays_whole() {
        let mut ui = page(1200, 900);
        let whole = ui.layout().size;
        ui.line(whole * vec2(0.1, 0.1), whole * vec2(0.9, 0.8), 3., [1.; 3], 1.);
        let mut image = RgbaImage::from_pixel(1200, 900, Rgba([0, 0, 0, 255]));
        ui.rasterize(&mut image, &[], &Default::default());
        for x in 140..1060 {
            let lit = (0..900).filter(|y| image.get_pixel(x, *y)[0] == 255).count();
            assert!((2..=8).contains(&lit), "{lit} pixels at column {x}");
        }
    }
    #[test]
    fn every_stored_colour_comes_back_as_it_was() {
        for c in 0..=255_u8 {
            assert_eq!(stored(LINEAR[c as usize]), c);
        }
    }
}
