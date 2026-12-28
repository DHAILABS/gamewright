//! Software renderer. `./shot` saves the frame it draws, `./play` shows it.

use crate::font;
use crate::game::{Game, Rect, State, TICKS_PER_SECOND};
use crate::level::Level;
use std::fs::File;
use std::io::BufWriter;

/// Pixels per arena unit.
pub const SCALE: usize = 2;

/// Colours are `0x00RRGGBB`.
pub const BACKGROUND: u32 = 0x14161C;
pub const WALL: u32 = 0x5B6C7D;
pub const GATE_CLOSED: u32 = 0x7A4E2D;
pub const GATE_OPEN: u32 = 0x6BCB77;
pub const LANTERN_LIT: u32 = 0xFFE9A8;
pub const LANTERN_DARK: u32 = 0x3A3F4B;
pub const WARDEN: u32 = 0xD1495B;
pub const PLAYER: u32 = 0xF2C14E;
/// Not one of the playfield colours, so the HUD cannot be mistaken for an object.
pub const HUD_TEXT: u32 = 0xE8ECF1;

pub const LANTERN_SIZE: f64 = 4.0;

/// The HUD stays inside a bottom-left area of this size (arena units).
pub const HUD_W: f64 = 120.0;
pub const HUD_H: f64 = 8.0;
/// Pixels per font pixel, the gap between glyphs and the margin around the text.
const HUD_TEXT_SCALE: usize = 2;
const HUD_GLYPH_GAP: usize = 2;
const HUD_MARGIN: usize = 1;

/// An image of the whole arena, rows top to bottom.
pub struct Frame {
    pub w: usize,
    pub h: usize,
    pub pixels: Vec<u32>,
}

impl Frame {
    /// A frame that shows all of `level` at `SCALE` pixels per unit.
    pub fn new(level: &Level) -> Frame {
        let px = |units: f64| ((units * SCALE as f64).round() as usize).max(1);
        let (w, h) = (px(level.arena.x), px(level.arena.y));
        Frame { w, h, pixels: vec![BACKGROUND; w * h] }
    }

    /// Fill a pixel rectangle, clipped to the frame.
    fn fill_px(&mut self, x0: i64, y0: i64, x1: i64, y1: i64, color: u32) {
        let (x0, x1) = (x0.clamp(0, self.w as i64) as usize, x1.clamp(0, self.w as i64) as usize);
        let (y0, y1) = (y0.clamp(0, self.h as i64) as usize, y1.clamp(0, self.h as i64) as usize);
        for y in y0..y1 {
            self.pixels[y * self.w + x0..y * self.w + x1.max(x0)].fill(color);
        }
    }

    /// Fill a rectangle given in arena units. Edges snap to the nearest pixel.
    pub fn fill_rect(&mut self, r: Rect, color: u32) {
        let px = |v: f64| (v * SCALE as f64).round() as i64;
        self.fill_px(px(r.x), px(r.y), px(r.x + r.w), px(r.y + r.h), color);
    }

    /// Draw `text` with its top-left corner at pixel `(x, y)`. Nothing is drawn
    /// outside the pixel rectangle `clip` = `[x0, y0, x1, y1]`.
    fn text(&mut self, text: &str, x: i64, y: i64, clip: [i64; 4], color: u32) {
        let [cx0, cy0, cx1, cy1] = clip;
        let k = HUD_TEXT_SCALE as i64;
        for (i, c) in text.chars().enumerate() {
            let gx = x + (i * text_advance()) as i64;
            for (row, bits) in font::glyph(c).iter().enumerate() {
                for col in 0..font::GLYPH_W {
                    if bits & (1 << (font::GLYPH_W - 1 - col)) != 0 {
                        let (px, py) = (gx + col as i64 * k, y + row as i64 * k);
                        self.fill_px(px.max(cx0), py.max(cy0), (px + k).min(cx1), (py + k).min(cy1), color);
                    }
                }
            }
        }
    }

    /// Nearest-neighbour copy into a `w` × `h` buffer of the same pixel format,
    /// centred, at the largest scale that fits. The rest is filled with `bars`.
    pub fn blit_scaled(&self, out: &mut [u32], w: usize, h: usize, bars: u32) {
        let scale = (w as f64 / self.w as f64).min(h as f64 / self.h as f64);
        let pic_w = ((self.w as f64 * scale) as usize).min(w);
        let pic_h = ((self.h as f64 * scale) as usize).min(h);
        let (left, top) = ((w - pic_w) / 2, (h - pic_h) / 2);
        let source = |v: usize, max: usize| (((v as f64 + 0.5) / scale) as usize).min(max - 1);
        let columns: Vec<usize> = (0..pic_w).map(|x| source(x, self.w)).collect();
        out.fill(bars);
        for y in 0..pic_h {
            let row = &self.pixels[source(y, self.h) * self.w..][..self.w];
            let line = &mut out[(top + y) * w + left..][..pic_w];
            for (pixel, &sx) in line.iter_mut().zip(&columns) {
                *pixel = row[sx];
            }
        }
    }

    /// Tightly packed RGB bytes.
    pub fn rgb(&self) -> Vec<u8> {
        self.pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect()
    }

    pub fn save_png(&self, path: &str) -> Result<(), String> {
        let file = File::create(path).map_err(|e| format!("cannot create {path}: {e}"))?;
        let mut encoder = png::Encoder::new(BufWriter::new(file), self.w as u32, self.h as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|e| format!("cannot write {path}: {e}"))?;
        writer.write_image_data(&self.rgb()).map_err(|e| format!("cannot write {path}: {e}"))?;
        writer.finish().map_err(|e| format!("cannot write {path}: {e}"))
    }
}

fn text_advance() -> usize {
    font::GLYPH_W * HUD_TEXT_SCALE + HUD_GLYPH_GAP
}

fn text_width(text: &str) -> usize {
    (text.chars().count() * text_advance()).saturating_sub(HUD_GLYPH_GAP)
}

/// The HUD line: lanterns lit, lives, time in seconds and, once the game is over,
/// the outcome. Picks the most verbose wording that fits the HUD area.
pub fn hud_text(game: &Game) -> String {
    let (lit, of, lives) = (game.lit_count(), game.lit.len(), game.lives);
    let secs = format!("{:.1}", game.time as f64 / f64::from(TICKS_PER_SECOND));
    let end = match game.state {
        State::Playing => "",
        State::Won => " WON",
        State::Lost => " LOST",
    };
    let room = (HUD_W.min(game.level.arena.x) as usize * SCALE).saturating_sub(2 * HUD_MARGIN);
    let wordings = [
        format!("LIT {lit}/{of} LIVES {lives} TIME {secs}{end}"),
        format!("LIT {lit}/{of} LIVES {lives} T {secs}{end}"),
        format!("L {lit}/{of} V {lives} T {secs}{end}"),
    ];
    let compact = format!("L{lit}/{of} V{lives} T{secs}{end}");
    wordings.into_iter().find(|w| text_width(w) <= room).unwrap_or(compact)
}

/// Draw the whole game. This is the one picture both the PNG and the window show.
/// `frame` must come from `Frame::new` for the game's level.
pub fn draw(game: &Game, frame: &mut Frame) {
    let level = &game.level;
    frame.pixels.fill(BACKGROUND);
    for &wall in &level.walls {
        frame.fill_rect(wall, WALL);
    }
    frame.fill_rect(level.gate, if game.gate_open() { GATE_OPEN } else { GATE_CLOSED });
    for (&lantern, &lit) in level.lanterns.iter().zip(&game.lit) {
        let color = if lit { LANTERN_LIT } else { LANTERN_DARK };
        frame.fill_rect(Rect::centered(lantern, LANTERN_SIZE, LANTERN_SIZE), color);
    }
    for warden in &game.wardens {
        frame.fill_rect(warden.rect(), WARDEN);
    }
    frame.fill_rect(game.player_rect(), PLAYER);

    // The HUD: one line of text, centred in the height of its area.
    let px = |units: f64| (units * SCALE as f64).round() as i64;
    let clip = [0, frame.h as i64 - px(HUD_H), px(HUD_W), frame.h as i64];
    let glyph_h = (font::GLYPH_H * HUD_TEXT_SCALE) as i64;
    let y = clip[1] + (px(HUD_H) - glyph_h) / 2;
    frame.text(&hud_text(game), HUD_MARGIN as i64, y, clip, HUD_TEXT);
}
