//! A page on the graphics card: a picture behind it, the page as it was laid out into an overlay,
//! and in it one picture that is on the card already, such as a figure drawn a moment ago.
//!
//! What a page shows of pictures lies on one sheet (`Album`), and each is sent to the card once.
//! Moving the pointer lays the page out again: its corners go to the card and nothing else.
use crate::{landscape::Canvas, overlay::Overlay, panel::Rect, renderer::Renderer};
use glam::{Vec2, vec2};
use image::{Rgba, RgbaImage};
use std::{collections::HashMap, sync::Arc};
use wgpu as w;

/// Width and height of the sheet.
const EDGE: u32 = 2048;

/// The pictures of a page on one sheet, each with its own edge repeated round it.
pub struct Album {
    sheet: RgbaImage,
    /// Where the next picture goes, and how high the shelf it stands on is.
    next: [u32; 2],
    shelf: u32,
    /// By its place in memory, which a picture that is kept here does not give up.
    kept: HashMap<usize, (Arc<RgbaImage>, [u32; 2])>,
    /// What the card has not got yet.
    new: Vec<Rect>,
    full: bool,
}
impl Default for Album {
    fn default() -> Self {
        Self { sheet: RgbaImage::new(1, 1), next: [0; 2], shelf: 0, kept: HashMap::new(), new: vec![], full: false }
    }
}
impl Album {
    /// Where the part `cut` (x, y, width, height) of `picture` lies on the sheet, for
    /// `Overlay::banner`. None: there is no room for it (`turned`).
    pub fn lay(&mut self, picture: &Arc<RgbaImage>, cut: Rect) -> Option<[f32; 4]> {
        let key = Arc::as_ptr(picture) as usize;
        let at = match self.kept.get(&key) {
            Some((_, at)) => *at,
            None => {
                let at = self.room(picture.dimensions());
                self.full |= at.is_none();
                let at = at?;
                self.copy(picture, at);
                self.kept.insert(key, (picture.clone(), at));
                at
            }
        };
        let [x, y, w, h] = cut.map(|v| v as f32 / EDGE as f32);
        Some([at[0] as f32 / EDGE as f32 + x, at[1] as f32 / EDGE as f32 + y, w, h])
    }
    fn room(&mut self, (w, h): (u32, u32)) -> Option<[u32; 2]> {
        let (w, h) = (w + 2, h + 2);
        if self.next[0] + w > EDGE {
            self.next = [0, self.next[1] + self.shelf];
            self.shelf = 0;
        }
        if w > EDGE || self.next[1] + h > EDGE {
            return None;
        }
        let at = self.next.map(|v| v + 1);
        self.next[0] += w;
        self.shelf = self.shelf.max(h);
        Some(at)
    }
    fn copy(&mut self, picture: &RgbaImage, at: [u32; 2]) {
        let (w, h) = picture.dimensions();
        if w == 0 || h == 0 {
            return;
        }
        if self.sheet.width() != EDGE {
            self.sheet = RgbaImage::new(EDGE, EDGE);
        }
        for y in 0..h + 2 {
            for x in 0..w + 2 {
                let p = [x, y].map(|v| v.saturating_sub(1));
                let (px, py) = (p[0].min(w - 1), p[1].min(h - 1));
                let mut c = *picture.get_pixel(px, py);
                if c[3] == 0 {
                    c = beside(picture, px, py);
                }
                self.sheet.put_pixel(at[0] - 1 + x, at[1] - 1 + y, c);
            }
        }
        self.new.push([at[0] - 1, at[1] - 1, w + 2, h + 2]);
    }
    /// Whether a page asked for more than there is room for. The sheet is empty then, and the page
    /// is laid out once more with nothing on it but its own pictures.
    pub fn turned(&mut self) -> bool {
        let full = std::mem::take(&mut self.full);
        if full {
            self.next = [0; 2];
            self.shelf = 0;
            self.kept.clear();
            self.new.clear();
        }
        full
    }
    /// The sheet, for `Overlay::rasterize`.
    pub fn sheet(&self) -> &RgbaImage {
        &self.sheet
    }
}
/// A clear pixel with the colour of what stands beside it, so that no dark line comes between
/// them where the picture is drawn in another size.
fn beside(picture: &RgbaImage, x: u32, y: u32) -> Rgba<u8> {
    let (mut sum, mut n) = ([0u32; 3], 0);
    for j in y.saturating_sub(1)..=(y + 1).min(picture.height() - 1) {
        for i in x.saturating_sub(1)..=(x + 1).min(picture.width() - 1) {
            let p = picture.get_pixel(i, j);
            if p[3] > 0 {
                (0..3).for_each(|k| sum[k] += u32::from(p[k]));
                n += 1;
            }
        }
    }
    let [r, g, b] = sum.map(|v| v.checked_div(n).unwrap_or(0) as u8);
    Rgba([r, g, b, 0])
}

/// Lay the picture behind the page over the whole of it: as large as it must be, cut at two sides.
/// `size` is its own. Toward the left it lies in shadow, for the words that stand there.
pub fn behind(ui: &mut Overlay, size: [u32; 2]) {
    let page = ui.layout().size;
    let size = vec2(size[0] as f32, size[1] as f32);
    let size = size * (page / size).max_element();
    ui.icon((page - size) * 0.5, size, 0);
    // From 90 of 255 to the full light in the middle, as steps of the light the eye sees.
    const STEPS: usize = 24;
    let edge = page.x * 550. / 1008.;
    let shade = |i: usize| {
        let seen = (90. + 165. * i as f32 / STEPS as f32) / 255.;
        [0., 0., 0., 1. - seen.powf(2.2)]
    };
    let wide = edge / STEPS as f32;
    for i in 0..STEPS {
        let (a, b) = (shade(i), shade(i + 1));
        ui.gradient(vec2(wide * i as f32, 0.), vec2(wide, page.y), [a, b, b, a]);
    }
}
/// Lay the picture that `Screen::draw` is given over this rectangle.
pub fn figure(ui: &mut Overlay, at: Vec2, size: Vec2) {
    ui.overview(at + size * 0.5, size, Vec2::splat(0.5), Vec2::ONE, 0.);
}

pub struct Screen {
    canvas: Canvas,
    sheet: w::Texture,
    /// The card has nothing of the album yet.
    empty: bool,
    figure: Option<w::Texture>,
}
impl Screen {
    /// `picture` is what `behind` shows.
    pub fn new(r: &Renderer, picture: &RgbaImage) -> anyhow::Result<Self> {
        let sheet = r.new_picture([EDGE; 2]);
        let canvas = Canvas::with_art(r, std::slice::from_ref(picture), &sheet)?;
        Ok(Self { canvas, sheet, empty: true, figure: None })
    }
    /// Draw the page with its pictures, and `figure` where `page::figure` stands in it. The same
    /// page can be drawn again with another figure.
    pub fn draw(&mut self, r: &Renderer, target: Option<&w::Texture>, page: &mut Overlay, album: &mut Album, figure: Option<&w::Texture>) {
        let used = album.next[1] + album.shelf;
        let new = std::mem::take(&mut album.new);
        let new = if std::mem::take(&mut self.empty) && used > 0 { vec![[0, 0, EDGE, used]] } else { new };
        for part in new {
            self.send(r, &album.sheet, part);
        }
        if self.figure.as_ref() != figure {
            self.figure = figure.cloned();
            self.canvas.show(r, figure);
        }
        self.canvas.draw_page(r, target, |_| (), page);
    }
    fn send(&self, r: &Renderer, sheet: &RgbaImage, [x, y, width, height]: Rect) {
        let mut target = self.sheet.as_image_copy();
        target.origin = w::Origin3d { x, y, z: 0 };
        r.queue().write_texture(
            target,
            sheet.as_raw(),
            w::TexelCopyBufferLayout {
                offset: 4 * (u64::from(y) * u64::from(EDGE) + u64::from(x)),
                bytes_per_row: Some(4 * EDGE),
                rows_per_image: None,
            },
            w::Extent3d { width, height, depth_or_array_layers: 1 },
        );
    }
}
