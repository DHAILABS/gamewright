pub mod shaped;
use ab_glyph::{Font, FontRef, ScaleFont};
use std::sync::{LazyLock, OnceLock};
use unicode_segmentation::UnicodeSegmentation;
pub const FONT: &[u8] = include_bytes!("../../../games/room/font/NotoSans-Bold.ttf");
/// Use visible equivalents for common UI symbols absent from the chosen face.
pub(crate) fn display_char(face: &FontRef<'_>, ch: char) -> char {
    let candidates: &[char] = match ch {
        '−' => &['–', '-'],
        '×' => &['x'],
        '•' => &['·', '*'],
        '’' => &['\''],
        _ => return ch,
    };
    if face.glyph_id(ch).0 != 0 {
        return ch;
    }
    candidates
        .iter()
        .copied()
        .find(|&c| face.glyph_id(c).0 != 0)
        .unwrap_or(ch)
}
pub struct Glyph {
    pub advance: f32,
    pub(crate) origin: [f32; 2],
    pub(crate) size: [u32; 2],
    pub pixels: Vec<(f32, f32, f32)>,
}
/// A font at a fixed logical size. Physical rasters share the same advances.
type Atlas = Vec<OnceLock<Glyph>>;
pub struct Type {
    fallback: [[OnceLock<Atlas>; 4]; 4],
    pub(crate) face: FontRef<'static>,
    height: f32,
    proportional: bool,
    cache: [Vec<OnceLock<Glyph>>; 4],
    /// Dark outlines and shadows behind the glyphs, for text over the world.
    halo: Atlas,
    fallback_halo: [OnceLock<Atlas>; 4],
}
impl Type {
    pub fn new(bytes: &'static [u8], height: f32) -> Self {
        let face = FontRef::try_from_slice(bytes).expect("invalid embedded font");
        let count = face.glyph_count();
        let blank = || (0..count).map(|_| OnceLock::new()).collect();
        let cache = std::array::from_fn(|_| blank());
        Self {
            face,
            fallback: Default::default(),
            height,
            proportional:false,
            cache,
            halo: blank(),
            fallback_halo: Default::default(),
        }
    }
    /// CSS sizes measure the em, while ab_glyph scales by ascent minus descent.
    /// Keep fractional advances until the final glyph placement for these faces.
    pub fn em(bytes: &'static [u8], px: f32) -> Self {
        let face=FontRef::try_from_slice(bytes).expect("invalid embedded font");
        let mut font=Self::new(bytes,px*face.height_unscaled()/face.units_per_em().expect("missing units per em"));
        font.proportional=true;
        font
    }
    pub(crate) fn shape(&self, text: &str) -> Option<shaped::Line> {
        shaped::needed(text).then(|| shaped::Line::new(text, self.height))
    }
    /// Baseline distance below the line top in logical units.
    pub fn ascent(&self) -> f32 {
        self.face.as_scaled(self.height).ascent()
    }
    /// Positive depth below the baseline.
    pub fn descent(&self) -> f32 {
        -self.face.as_scaled(self.height).descent()
    }
    pub fn height(&self) -> f32 {
        self.height
    }
    pub fn width(&self, text: &str) -> f32 {
        if let Some(line) = self.shape(text) {
            return line.width;
        }
        let font = self.face.as_scaled(self.height);
        text.chars()
            .map(|ch| {
                let a=font.h_advance(self.face.glyph_id(display_char(&self.face,ch)));
                if self.proportional {a} else {a.round()}
            })
            .sum()
    }
    pub(crate) fn raster(&'static self, ch: char, density: u32) -> &'static Glyph {
        let ch = display_char(&self.face, ch);
        let id = self.face.glyph_id(ch);
        let cache = &self.cache[density as usize - 1];
        Self::cached(&self.face, cache, id, self.height, density, self.proportional)
    }
    pub(crate) fn placed(&'static self, g: &shaped::Placed, density: u32) -> &'static Glyph {
        let face = shaped::face(g.font);
        let cache = self.fallback[g.font][density as usize - 1]
            .get_or_init(|| (0..face.glyph_count()).map(|_| OnceLock::new()).collect());
        Self::cached(face, cache, g.id, g.size, density,false)
    }
    /// Draw the letters of `text` and their halos ahead of need. A halo takes about a
    /// millisecond, so call it away from the frame.
    pub fn prepare(&'static self, text: &str) {
        for ch in text.chars() {
            for density in 1..=3 { self.raster(ch, density); }
            self.halo(ch);
        }
    }
    /// The dark halo of a glyph, one raster for every density: it is soft anyway.
    pub(crate) fn halo(&'static self, ch: char) -> &'static Glyph {
        let id = self.face.glyph_id(display_char(&self.face, ch));
        self.halo[id.0 as usize].get_or_init(|| halo(self.raster(ch, 1), self.height))
    }
    pub(crate) fn placed_halo(&'static self, g: &shaped::Placed) -> &'static Glyph {
        let cache = self.fallback_halo[g.font]
            .get_or_init(|| (0..shaped::face(g.font).glyph_count()).map(|_| OnceLock::new()).collect());
        cache[g.id.0 as usize].get_or_init(|| halo(self.placed(g, 1), self.height))
    }
    fn cached(
        face: &FontRef<'static>,
        cache: &'static Atlas,
        id: ab_glyph::GlyphId,
        height: f32,
        density: u32,
        proportional: bool,
    ) -> &'static Glyph {
        cache[id.0 as usize].get_or_init(|| {
            let font = face.as_scaled(height * density as f32);
            let a=face.as_scaled(height).h_advance(id);
            let advance=if proportional {a} else {a.round()};
            let mut glyph = Glyph {
                advance,
                pixels: vec![],
                origin: [0.; 2],
                size: [0; 2],
            };
            if let Some(line) = font.outline_glyph(id.with_scale(font.scale())) {
                let b = line.px_bounds();
                glyph.origin = [b.min.x, b.min.y];
                glyph.size = [b.width() as u32, b.height() as u32];
                line.draw(|x, y, a| {
                    if a > 0. {
                        glyph
                            .pixels
                            .push((b.min.x + x as f32, b.min.y + y as f32, a))
                    }
                });
            }
            glyph
        })
    }
}
/// A firm outline with a close and a wider shadow. The outline is as wide round
/// every size of text, which is what holds small letters on snow. Titles, with
/// their heavy strokes, take a lighter one.
fn halo(glyph: &Glyph, height: f32) -> Glyph {
    if glyph.pixels.is_empty() {
        return Glyph { advance: glyph.advance, origin: [0.; 2], size: [0; 2], pixels: vec![] };
    }
    let title = height > 46.;
    // Sizes are from a page 720 high; a frame at scale 1 has 1080 units.
    let k = 1.5 * (height / 20.).clamp(0.4, 1.);
    let (reach, firm) = if title { (2. * k, 0.72) } else { (1.9 * k, 0.92) };
    let (near, far) = (1.2 * k, 3. * k);
    let pad = (reach + near + 2.5 * far).ceil() as usize;
    let (w, h) = (glyph.size[0] as usize + 2 * pad, glyph.size[1] as usize + 2 * pad);
    let mut letter = vec![0f32; w * h];
    for &(x, y, a) in &glyph.pixels {
        letter[((y - glyph.origin[1]) as usize + pad) * w + (x - glyph.origin[0]) as usize + pad] = a;
    }
    // Grow the letter by a disc with a soft rim.
    let r = reach.ceil() as isize;
    let mut out = vec![0f32; w * h];
    for (i, &a) in letter.iter().enumerate().filter(|(_, a)| **a > 0.) {
        let (x, y) = ((i % w) as isize, (i / w) as isize);
        for dy in -r..=r {
            for dx in -r..=r {
                let cover = (reach + 0.5 - ((dx * dx + dy * dy) as f32).sqrt()).clamp(0., 1.);
                let to = &mut out[(y + dy) as usize * w + (x + dx) as usize];
                *to = to.max(a * cover * firm);
            }
        }
    }
    let over = |a: f32, b: f32| a + b * (1. - a);
    let close = blurred(&out, w, h, near);
    let drop = k.round() as usize;
    for i in 0..w * h {
        out[i] = over(out[i], if i >= drop * w { close[i - drop * w] } else { 0. });
    }
    let wide = blurred(&out, w, h, far);
    let origin = glyph.origin.map(|v| v - pad as f32);
    let pixels = (0..w * h).filter_map(|i| {
        // Chosen on a page that blends stored values. The frame blends light.
        let a = 1. - (1. - over(out[i], wide[i] * if title { 0.66 } else { 0.9 }).min(1.)).powf(2.2);
        (a > 0.004).then_some((origin[0] + (i % w) as f32, origin[1] + (i / w) as f32, a))
    }).collect();
    Glyph { advance: glyph.advance, origin, size: [w as u32, h as u32], pixels }
}
fn blurred(source: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    let n = (2.5 * sigma).ceil() as isize;
    let kernel: Vec<f32> = (-n..=n).map(|i| (-0.5 * (i as f32 / sigma).powi(2)).exp()).collect();
    let sum: f32 = kernel.iter().sum();
    let pass = |from: &[f32], along_x: bool| -> Vec<f32> {
        (0..w * h).map(|i| {
            let (x, y) = ((i % w) as isize, (i / w) as isize);
            (-n..=n).zip(&kernel).filter_map(|(d, k)| {
                let (x, y) = if along_x { (x + d, y) } else { (x, y + d) };
                ((0..w as isize).contains(&x) && (0..h as isize).contains(&y))
                    .then(|| from[y as usize * w + x as usize] * k)
            }).sum::<f32>() / sum
        }).collect()
    };
    pass(&pass(source, true), false)
}
pub static BODY: LazyLock<Type> = LazyLock::new(|| Type::new(FONT, 19.));
pub fn character(ch: char) -> &'static Glyph {
    BODY.raster(ch, 1)
}
pub fn glyph(b: u8) -> &'static Glyph {
    character(char::from(b))
}
pub fn fit(text: &str, width: f32) -> String {
    BODY.fit(text, width)
}
#[test]
fn nordic_text_fits() {
    let name = "Åsmund’s cellar";
    assert_ne!(character('Å').pixels, character('?').pixels);
    assert_eq!(fit(name, 350.), name);
    let short = fit(name, 70.);
    assert!(short.starts_with('Å') && short.ends_with('…'));
    assert!(short.chars().map(|c| character(c).advance).sum::<f32>() <= 70.);
}
impl Type {
    /// Preserve graphemes and remeasure shaped output with the final ellipsis.
    pub fn fit(&self, text: &str, width: f32) -> String {
        if self.width(text) <= width {
            return text.to_string();
        }
        if self.width("…") > width {
            return String::new();
        }
        if !shaped::needed(text) {
            let mut left = width - self.width("…");
            for (i, g) in text.grapheme_indices(true) {
                left -= self.width(g);
                if left < 0. {
                    return format!("{}…", text[..i].trim_end());
                }
            }
            return text.into();
        }
        let mut line = String::new();
        for g in text.graphemes(true) {
            let at = line.len();
            line.push_str(g);
            line.push('…');
            if self.width(&line) > width {
                line.truncate(at);
                break;
            }
            line.pop();
        }
        format!("{}…", line.trim_end())
    }
    /// Reflows words and collapses whitespace. Use overlay Wrap::Preserve for fixed gaps.
    pub fn wrap(&self, text: &str, width: f32) -> Vec<String> {
        let mut rows = Vec::new();
        for paragraph in text.lines() {
            let mut line = String::new();
            for word in paragraph.split_whitespace() {
                if !line.is_empty()
                    && self.width(&line) + self.width(" ") + self.width(word) > width
                {
                    rows.push(std::mem::take(&mut line));
                }
                if !line.is_empty() {
                    line.push(' ')
                }
                if self.width(word) <= width {
                    line.push_str(word);
                    continue;
                }
                for g in word.graphemes(true) {
                    let at = line.len();
                    line.push_str(g);
                    if at > 0 && self.width(&line) > width {
                        line.truncate(at);
                        rows.push(std::mem::take(&mut line));
                        line.push_str(g);
                    }
                }
            }
            rows.push(line)
        }
        rows
    }
}
#[test]
fn widths_do_not_depend_on_display_density() {
    for density in 1..=4 {
        let width: f32 = "Åsmund"
            .chars()
            .map(|c| BODY.raster(c, density).advance)
            .sum();
        assert_eq!(width, BODY.width("Åsmund"));
    }
    for row in BODY.wrap("Åsmund at the riverside\nLongwordwithoutspaces", 65.) {
        assert!(BODY.width(&row) <= 65.)
    }
    assert!(BODY.width(&BODY.fit("Åsmund’s cellar", 62.)) <= 62.);
}

#[test]
fn ui_symbols_use_visible_advances() {
    for ch in "−×•’".chars() {
        assert_ne!(BODY.face.glyph_id(display_char(&BODY.face, ch)).0, 0);
        let glyph = character(ch);
        assert!(!glyph.pixels.is_empty());
        assert_eq!(glyph.advance, BODY.width(&ch.to_string()));
    }
}

#[test]
fn shaped_fitting_and_rasters() {
    for text in ["سلام 42", "בוקר טוב", "नमस्ते", "Åse"] {
        let line = BODY.shape(text).unwrap();
        assert!(
            line.glyphs
                .iter()
                .any(|g| !BODY.placed(g, 2).pixels.is_empty())
        );
        for width in [5., 30., 50., 80.] {
            let short = BODY.fit(text, width);
            assert!(BODY.width(&short) <= width);
        }
    }
}
