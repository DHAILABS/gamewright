//! Event-driven menus. A hit target is emitted with the pixels it owns.
//!
//! A panel is painted into a picture, or, made with `Panel::on`, laid out into an overlay that the
//! graphics card draws (`page::Screen`). The calls are the same.
pub mod edit;
pub mod semantics;
use ab_glyph::{Font, FontRef, ScaleFont};
use crate::{font::Type, overlay::{Overlay, linear}, widgets};
use glam::vec2;
use image::{Pixel, Rgba, RgbaImage};
use std::sync::{Arc, LazyLock};
pub type Rect = [u32; 4];
pub type Ink = [u8; 4];
static BOLD: LazyLock<Type> = LazyLock::new(|| Type::new(crate::font::FONT, 20.));
pub struct Panel<A> {
    pub access: crate::accessibility::Preferences,
    /// Empty where an overlay is laid out.
    pub pixels: RgbaImage,
    over: Option<Box<Overlay>>,
    /// The size of the overlay's frame.
    frame: Option<[u32; 2]>,
    font: &'static Type,
    face: &'static FontRef<'static>,
    density: f32,
    origin: [i32; 2],
    zones: Vec<(Rect, A)>,
    pub cursor: [u32; 2],
}
impl<A> Panel<A> {
    pub fn new(pixels: RgbaImage, cursor: [u32; 2]) -> Self {
        Self {
            access: Default::default(),
            pixels,
            over: None,
            frame: None,
            font: &BOLD,
            face: &BOLD.face,
            density: 1.,
            origin: [0; 2],
            cursor,
            zones: vec![],
        }
    }
    /// Keep the original hit boxes centred on a full-bleed physical background.
    pub fn fitted(pixels: RgbaImage, cursor: [u32; 2], design: [u32; 2]) -> Self {
        let dims = [pixels.width(), pixels.height()];
        let density = (dims[0] as f32 / design[0].max(1) as f32)
            .min(dims[1] as f32 / design[1].max(1) as f32);
        let origin = std::array::from_fn(|i| {
            (dims[i].saturating_sub((design[i] as f32 * density).round() as u32) / 2) as i32
        });
        Self {
            density,
            origin,
            ..Self::new(pixels, cursor)
        }
    }
    /// Full-window design coordinates matching `widgets::Layout::new(w, h, scale)`.
    pub fn scaled(pixels: RgbaImage, cursor: [u32; 2], scale: f32) -> Self {
        let layout = crate::widgets::Layout::new(pixels.width(), pixels.height(), scale);
        Self {
            density: layout.pixels_per_unit,
            origin: [0; 2],
            ..Self::new(pixels, cursor)
        }
    }
    /// A page laid out into `over`, in the units of its layout. Nothing is painted here.
    pub fn on(over: Overlay, cursor: [u32; 2]) -> Self {
        Self {
            density: over.layout().pixels_per_unit,
            frame: Some(over.frame()),
            over: Some(over.into()),
            ..Self::new(RgbaImage::default(), cursor)
        }
    }
    /// The overlay the page is laid out into.
    pub fn over(&mut self) -> &mut Overlay {
        self.over.as_mut().expect("a page laid out into an overlay")
    }
    /// Take the overlay, to draw it. What can be pressed stays.
    pub fn lift(&mut self) -> Option<Overlay> {
        self.over.take().map(|ui| *ui)
    }
    pub fn dimensions(&self) -> (u32, u32) {
        self.frame.map_or_else(|| self.pixels.dimensions(), <(u32, u32)>::from)
    }
    /// `rect` on whole pixels, in the units of the overlay.
    pub fn placed(&self, rect: Rect) -> widgets::Rect {
        let k = self.over.as_ref().map_or(1., |ui| ui.pixel_size());
        let [x, y, w, h] = self.physical(rect).map(|v| v as f32 * k);
        widgets::Rect::new(x, y, w, h)
    }
    /// Lay `picture` over `rect`, from its part `cut` (x, y, width, height).
    pub fn picture(&mut self, album: &mut crate::page::Album, picture: &Arc<RgbaImage>, cut: Rect, rect: Rect) {
        let r = self.placed(rect);
        if let Some(uv) = album.lay(picture, cut) {
            self.over().banner(r.at, r.size, uv)
        }
    }
    /// Run `paint` in the design units of `base`, scaled evenly into `target` of this page. The
    /// pointer goes in with it and what can be pressed comes back out. Nothing is drawn outside.
    pub fn in_rect(&mut self, base: Rect, target: Rect, paint: impl FnOnce(&mut Self)) {
        let scale = (target[2] as f32 / base[2].max(1) as f32)
            .min(target[3] as f32 / base[3].max(1) as f32)
            .max(f32::EPSILON);
        let density = self.density * scale;
        let corner = [0, 1].map(|i| self.origin[i] + (target[i] as f32 * self.density).round() as i32);
        let cursor = [0, 1].map(|i| {
            let c = self.cursor[i];
            if c >= target[i] && c < target[i].saturating_add(target[i + 2]) {
                base[i].saturating_add(((c - target[i]) as f32 / scale).floor() as u32)
            } else {
                u32::MAX / 2
            }
        });
        let mut part = Self {
            access: self.access,
            over: self.over.take(),
            frame: self.frame,
            font: self.font,
            face: self.face,
            density,
            origin: [0, 1].map(|i| corner[i] - (base[i] as f32 * density).round() as i32),
            ..Self::new(std::mem::take(&mut self.pixels), cursor)
        };
        let bounds = part.placed(base);
        if let Some(ui) = &mut part.over {
            ui.clip(bounds.at, bounds.at + bounds.size)
        }
        paint(&mut part);
        if let Some(ui) = &mut part.over {
            ui.reset_clip()
        }
        self.over = part.over;
        self.pixels = part.pixels;
        let at = |v: u32, i: usize| (target[i] as f32 + (v as f32 - base[i] as f32) * scale).round().max(0.) as u32;
        for ([x, y, w, h], a) in part.zones {
            let (l, t) = (at(x, 0), at(y, 1));
            let (r, b) = (at(x.saturating_add(w), 0), at(y.saturating_add(h), 1));
            self.zones.push(([l, t, r.saturating_sub(l), b.saturating_sub(t)], a));
        }
    }
    /// Write all text in the face of `font`, typed lines too. The sizes stay the panel's own.
    pub fn write_in(&mut self, font: &'static Type) {
        self.font = font;
        self.face = &font.face;
    }
    pub fn density(&self) -> f32 {
        self.density
    }
    pub fn origin(&self) -> [u32; 2] {
        self.origin.map(|v| v.max(0) as u32)
    }
    pub fn layout(&self) -> crate::widgets::Layout {
        let (w, h) = self.dimensions();
        let (w, h) = (w.max(1) as f32, h.max(1) as f32);
        crate::widgets::Layout {
            size: glam::vec2(w, h) / self.density.max(f32::EPSILON),
            pixels_per_unit: self.density,
        }
    }
    fn physical(&self, [x, y, w, h]: Rect) -> Rect {
        let px = |v: u32| (v as f32 * self.density).round() as u32;
        [
            self.origin[0].saturating_add_unsigned(px(x)).max(0) as u32,
            self.origin[1].saturating_add_unsigned(px(y)).max(0) as u32,
            px(x.saturating_add(w)) - px(x),
            px(y.saturating_add(h)) - px(y),
        ]
    }
    pub fn sprite(&mut self, image: &RgbaImage, x: u32, y: u32) {
        let [x, y, w, h] = self.physical([x, y, image.width(), image.height()]);
        let scaled;
        let pic = if image.dimensions() == (w, h) {
            image
        } else {
            scaled = image::imageops::resize(image, w, h, image::imageops::FilterType::Triangle);
            &scaled
        };
        image::imageops::overlay(&mut self.pixels, pic, x.into(), y.into());
    }
    pub fn contains(&self, [x, y, w, h]: Rect) -> bool {
        let [a, b] = self.cursor;
        (x..x.saturating_add(w)).contains(&a) && (y..y.saturating_add(h)).contains(&b)
    }
    pub fn hit(&self) -> Option<&A> {
        self.zones
            .iter()
            .rev()
            .find(|(r, _)| self.contains(*r))
            .map(|(_, a)| a)
    }
    pub fn zone(&mut self, r: Rect, a: A) {
        self.zones.push((r, a))
    }
    pub fn fill(&mut self, [x, y, w, h]: Rect, color: Ink) {
        if self.over.is_some() {
            let r = self.placed([x, y, w, h]);
            if r.size.min_element() > 0. {
                self.over().rect(r.at, r.size, linear(color), f32::from(color[3]) / 255.);
            }
            return;
        }
        let [x, y, w, h] = self.physical([x, y, w, h]);
        let stride = self.pixels.width();
        if x >= stride {
            return;
        }
        let end = x.saturating_add(w).min(stride);
        for row in y..y.saturating_add(h).min(self.pixels.height()) {
            let start = (row * stride + x) as usize * 4;
            let line = &mut self.pixels.as_mut()[start..start + 4 * (end - x) as usize];
            for p in line.as_chunks_mut::<4>().0 {
                p.copy_from_slice(&color)
            }
        }
    }
    pub fn text(&mut self, [x, y, w, h]: Rect, s: &str, size: f32, ink: Ink, center: bool) {
        let ink = if self.access.contrast && !s.is_empty() && ink[3] > 0 {
            let dark = ink[..3].iter().all(|c| *c < 85);
            let fg = if dark { 0 } else { 255 };
            let bg = 255 - fg;
            let margin = if center && w > 6 { 2 } else { 0 };
            self.fill(
                [
                    x.saturating_add(margin),
                    y.saturating_add(2),
                    w - 2 * margin,
                    h.saturating_sub(4),
                ],
                [bg, bg, bg, 255],
            );
            [fg, fg, fg, ink[3]]
        } else {
            ink
        };
        if crate::font::shaped::needed(s) {
            let line = crate::font::shaped::Line::new(s, size);
            let scale = (w as f32 / line.width.max(1.)).min(1.);
            let off = if center {
                (w as f32 - line.width * scale).max(0.) * 0.5
            } else {
                0.
            };
            self.shaped_text([x, y, w, h], s, &line, size, ink, off, scale);
            return;
        }
        if self.over.is_some() {
            let r = self.placed([x, y, w, h]);
            let width = self.font.width(s) * size / self.font.height() * self.density / self.per_unit();
            let fit = (r.size.x / width.max(1.)).min(1.);
            let left = if center { (r.size.x - width).max(0.) * 0.5 } else { 0. };
            return self.write(r, s, size * fit, ink, left);
        }
        let [x, y, w, h] = self.physical([x, y, w, h]);
        let size = size * self.density;
        let face = self.face;
        let scale = face.as_scaled(size);
        let width: f32 = s
            .chars()
            .map(|c| scale.h_advance(scale.glyph_id(crate::font::display_char(face, c))))
            .sum();
        let f = face.as_scaled(size * (w as f32 / width.max(1.)).min(1.));
        let mut pen = x as f32
            + if center {
                (w as f32 - width).max(0.) * 0.5
            } else {
                0.
            };
        let baseline = y as f32 + (h as f32 + f.ascent() + f.descent()) * 0.5;
        for ch in s.chars() {
            let mut g = f.scaled_glyph(crate::font::display_char(face, ch));
            g.position = ab_glyph::point(pen, baseline.round());
            pen += f.h_advance(g.id);
            if let Some(o) = face.outline_glyph(g) {
                let p = o.px_bounds().min;
                o.draw(|dx, dy, a| {
                    if let Some(pixel) = self.pixels.get_pixel_mut_checked(
                        (p.x as i32 + dx as i32) as u32,
                        (p.y as i32 + dy as i32) as u32,
                    ) {
                        let mut c = ink;
                        c[3] = (ink[3] as f32 * a) as u8;
                        pixel.blend(&Rgba(c))
                    }
                })
            }
        }
    }
}
impl<A> Panel<A> {
    /// Pixels to a unit of the overlay.
    fn per_unit(&self) -> f32 {
        self.over.as_ref().map_or(1., |ui| ui.layout().pixels_per_unit)
    }
    /// One line in the middle of the height of `r`, `left` of its units from its edge.
    fn write(&mut self, r: widgets::Rect, s: &str, size: f32, ink: Ink, left: f32) {
        let font = self.font;
        let factor = size / font.height() * self.density / self.per_unit();
        let (up, down) = (font.ascent() * factor, font.descent() * factor);
        let base = vec2(r.at.x + left, r.at.y + (r.size.y + up - down) * 0.5);
        let ui = self.over();
        // The contrast is this panel's own work.
        let access = std::mem::take(&mut ui.access);
        ui.label_scaled(base, s, font, linear(ink), factor);
        ui.access = access;
    }
}
#[test]
fn topmost_hit_owns_shared_edge() {
    let mut p = Panel::new(RgbaImage::new(20, 20), [10, 10]);
    p.zone([0, 0, 20, 20], 1);
    p.zone([10, 10, 10, 10], 2);
    assert_eq!(p.hit(), Some(&2));
    p.cursor = [20, 10];
    assert_eq!(p.hit(), None)
}

/// Captures the topmost target on press. A release elsewhere never activates it.
pub struct ButtonFeedback<A> {
    pub enabled: bool,
    held: Option<(Rect, A)>,
}
impl<A> Default for ButtonFeedback<A> {
    fn default() -> Self {
        Self {
            enabled: true,
            held: None,
        }
    }
}
impl<A: Copy + Eq> ButtonFeedback<A> {
    fn target(panel: &Panel<A>) -> Option<(Rect, A)> {
        panel
            .zones
            .iter()
            .rev()
            .find(|(r, _)| panel.contains(*r))
            .copied()
    }
    pub fn cancel(&mut self) {
        self.held = None
    }
    pub fn press(&mut self, panel: &Panel<A>) {
        self.held = Self::target(panel)
    }
    pub fn release(&mut self, panel: &Panel<A>) -> Option<A> {
        let held = self.held.take()?;
        (Some(held) == Self::target(panel)).then_some(held.1)
    }
    /// Shift the face down into its frame and draw a contrasting edge.
    pub fn paint(&self, panel: &mut Panel<A>, accent: Ink) {
        if !self.enabled || self.held != Self::target(panel) {
            return;
        }
        let Some(([x, y, w, h], _)) = self.held else {
            return;
        };
        let rect = [x, y, w, h];
        if panel.over.is_some() {
            panel.fill([x, y, w, 4], [9, 7, 6, 255]);
            panel.fill([x, (y + h).saturating_sub(3), w, 3], accent);
            return;
        }
        let [x, y, w, h] = panel.physical(rect);
        if w < 4
            || h < 6
            || x.saturating_add(w) > panel.pixels.width()
            || y.saturating_add(h) > panel.pixels.height()
        {
            return;
        }
        let stride = panel.pixels.width() as usize * 4;
        let pixels = panel.pixels.as_mut();
        for j in (y..y + h - 2).rev() {
            let start = j as usize * stride + x as usize * 4;
            pixels.copy_within(start..start + w as usize * 4, start + 2 * stride);
        }
        let [x, y, w, h] = rect;
        panel.fill([x, y, w, 4], [9, 7, 6, 255]);
        panel.fill([x, y + h - 3, w, 3], accent);
    }
    /// Highlight the topmost target under the pointer while no button is held.
    pub fn paint_hover(&self, panel: &mut Panel<A>, accent: Ink) {
        if !self.enabled || self.held.is_some() {
            return;
        }
        let Some((rect, _)) = Self::target(panel) else {
            return;
        };
        let [px, py, pw, ph] = panel.physical(rect);
        let [x, y, w, h] = rect;
        if w < 4
            || h < 4
            || pw < 4
            || ph < 4
            || px.saturating_add(pw) > panel.dimensions().0
            || py.saturating_add(ph) > panel.dimensions().1
        {
            return;
        }
        let mut tint = accent;
        tint[3] = (u16::from(accent[3]) * 36 / 255) as u8;
        if panel.over.is_some() {
            panel.fill(rect, tint);
        } else {
            let rgba = Rgba(tint);
            for row in py..py + ph {
                for col in px..px + pw {
                    panel.pixels.get_pixel_mut(col, row).blend(&rgba);
                }
            }
        }
        for edge in [[x, y, w, 1], [x, y + h - 1, w, 1], [x, y, 1, h], [x + w - 1, y, 1, h]] {
            panel.fill(edge, accent);
        }
    }
}
#[test]
fn feedback_toggle_preserves_clicks() {
    let mut p = Panel::new(RgbaImage::new(10, 10), [2, 2]);
    p.zone([0, 0, 8, 8], 1);
    let mut b = ButtonFeedback::default();
    b.press(&p);
    let old = p.pixels.clone();
    b.paint(&mut p, [255; 4]);
    assert_ne!(p.pixels, old);
    p.cursor = [9, 9];
    assert_eq!(b.release(&p), None);
    p.cursor = [2, 2];
    b.enabled = false;
    b.press(&p);
    p.pixels = old.clone();
    b.paint(&mut p, [255; 4]);
    assert_eq!(p.pixels, old);
    assert_eq!(b.release(&p), Some(1));
    b.enabled = true;
    p.pixels = old.clone();
    b.paint_hover(&mut p, [200, 160, 80, 255]);
    let hovered = p.pixels.clone();
    assert_ne!(hovered, old);
    assert_eq!(hovered.get_pixel(0, 0).0, [200, 160, 80, 255]);
    assert!(hovered.get_pixel(4, 4).0[0] > 0);
    p.pixels = old.clone();
    b.press(&p);
    b.paint_hover(&mut p, [200, 160, 80, 255]);
    assert_eq!(p.pixels, old);
    b.cancel();
    p.cursor = [9, 9];
    b.paint_hover(&mut p, [200, 160, 80, 255]);
    assert_eq!(p.pixels, old);
}

/// Shared loading stage for a worker and its presentation thread.
#[derive(Clone, Default)]
pub struct Progress(
    Arc<std::sync::Mutex<&'static str>>,
    Arc<std::sync::atomic::AtomicBool>,
);
impl Progress {
    /// Signal a worker to stop at its next safe boundary. Existing blocking
    /// calls still run to completion. Use a fresh Progress for the next job.
    pub fn cancel(&self) {
        self.1.store(true, std::sync::atomic::Ordering::Release)
    }
    pub fn cancelled(&self) -> bool {
        self.1.load(std::sync::atomic::Ordering::Acquire)
    }
    pub fn stage(&self, s: &'static str) {
        *self.0.lock().unwrap() = s
    }
    pub fn current(&self) -> &'static str {
        *self.0.lock().unwrap()
    }
}

impl<A> Panel<A> {
    /// A moving indicator when the task has no measurable total.
    pub fn activity(
        &mut self,
        [x, y, w, h]: Rect,
        elapsed: std::time::Duration,
        track: Ink,
        accent: Ink,
    ) {
        self.fill([x, y, w, h], track);
        let size = (w / 9).max(1);
        let span = w.saturating_sub(size).max(1);
        let offset = (elapsed.as_millis() / 3 % (2 * span as u128)) as u32;
        self.fill(
            [x + offset.min(2 * span - offset), y, size.min(w), h],
            accent,
        );
    }
}

#[test]
fn wide_panel_centres_art_and_preserves_click_coordinates() {
    let mut p = Panel::fitted(RgbaImage::new(160, 60), [12, 7], [50, 30]);
    p.fill([10, 5, 4, 4], [255; 4]);
    p.zone([10, 5, 4, 4], true);
    assert_eq!(p.pixels.get_pixel(54, 14).0, [255; 4]);
    assert_eq!(p.hit(), Some(&true));
}

/// Logical navigation commands shared by keyboard, gamepad and replay drivers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Navigate {
    Next,
    Previous,
    Up,
    Down,
    Left,
    Right,
}
impl<A: Copy + Eq> Panel<A> {
    pub fn has_action(&self, a: A) -> bool {
        self.zones
            .iter()
            .any(|(r, b)| a == *b && r[2] > 0 && r[3] > 0)
    }
    /// Tab follows declaration order. Directional moves first prefer
    /// overlapping rows/columns, then distance to the target's edge.
    pub fn navigate(
        &self,
        from: Option<A>,
        dir: Navigate,
        enabled: impl Fn(A) -> bool,
    ) -> Option<A> {
        use Navigate::*;
        let items: Vec<_> = self
            .zones
            .iter()
            .copied()
            .filter(|(r, a)| r[2] > 0 && r[3] > 0 && enabled(*a))
            .collect();
        let Some(current) = items.iter().position(|(_, a)| Some(*a) == from) else {
            return if matches!(dir, Previous | Up | Left) {
                items.last()
            } else {
                items.first()
            }
            .map(|(_, a)| *a);
        };
        let n = items.len();
        match dir {
            Next => return Some(items[(current + 1) % n].1),
            Previous => return Some(items[(current + n - 1) % n].1),
            _ => {}
        }
        let axis = usize::from(matches!(dir, Up | Down));
        let sign = if matches!(dir, Left | Up) { -1 } else { 1 };
        let center = |r: Rect, i: usize| 2 * i64::from(r[i]) + i64::from(r[i + 2]);
        let src = items[current].0;
        items
            .iter()
            .filter_map(|&(r, a)| {
                let delta = |i: usize| center(r, i) - center(src, i);
                let gap = |i: usize| {
                    (delta(i).abs() - i64::from(src[i + 2]) - i64::from(r[i + 2])).max(0)
                };
                let forward = sign * delta(axis);
                if forward <= 0 {
                    return None;
                }
                let side = gap(1 - axis);
                Some((
                    (
                        side > 0,
                        gap(axis) + side * 2,
                        delta(1 - axis).abs(),
                        forward,
                    ),
                    a,
                ))
            })
            .min_by_key(|(score, _)| *score)
            .map(|(_, a)| a)
            .or(from)
    }
    /// Focus is independent of mouse hover and click capture.
    pub fn focus_ring(&mut self, a: A, ink: Ink) {
        let Some(&([x, y, w, h], _)) = self.zones.iter().find(|(_, b)| a == *b) else {
            return;
        };
        if w < 6 || h < 6 {
            return;
        }
        for rect in [
            [x, y, w, 2],
            [x, y + h - 2, w, 2],
            [x, y, 2, h],
            [x + w - 2, y, 2, h],
        ] {
            self.fill(rect, ink);
        }
    }
}
#[test]
fn focus_tracks_actions_across_reflow_without_moving_the_pointer() {
    use Navigate::*;
    let mut p = Panel::new(RgbaImage::new(200, 120), [12, 12]);
    assert_eq!(p.navigate(None, Next, |_| true), None);
    p.zone([10, 10, 40, 30], 1);
    p.zone([100, 10, 50, 30], 2);
    p.zone([10, 60, 40, 30], 3);
    p.zone([100, 60, 50, 30], 4);
    assert_eq!(p.navigate(Some(1), Right, |_| true), Some(2));
    assert_eq!(p.navigate(Some(1), Down, |_| true), Some(3));
    assert_eq!(p.navigate(Some(1), Previous, |a| a != 4), Some(3));
    assert_eq!(p.navigate(Some(4), Down, |_| true), Some(4));
    assert_eq!(p.navigate(Some(5), Next, |_| true), Some(1));
    p.focus_ring(3, [255; 4]);
    assert_eq!(p.pixels.get_pixel(10, 60).0, [255; 4]);
    assert_eq!(p.hit(), Some(&1));
}

impl<A> Panel<A> {
    /// Rasterize the shaped run of `text` at output density. Positions are logical.
    #[allow(clippy::too_many_arguments)]
    fn shaped_text(
        &mut self,
        rect: Rect,
        text: &str,
        line: &crate::font::shaped::Line,
        size: f32,
        ink: Ink,
        offset: f32,
        scale: f32,
    ) {
        use crate::font::shaped::face;
        if self.over.is_some() {
            let r = self.placed(rect);
            let left = offset * self.density / self.per_unit();
            // A line longer than its field is drawn as far as the field goes.
            if left < 0. || line.width * scale > rect[2] as f32 {
                let old = self.over().clip_within(r.at, r.at + r.size);
                self.write(r, text, size * scale, ink, left);
                self.over().set_clip(old);
            } else {
                self.write(r, text, size * scale, ink, left);
            }
            return;
        }
        let [x, y, w, h] = self.physical(rect);
        if w == 0 || h == 0 || scale <= 0. {
            return;
        }
        let density = self.density * scale;
        let base = face(0).as_scaled(size * density);
        let baseline = (y as f32 + (h as f32 + base.ascent() + base.descent()) * 0.5).round();
        for glyph in &line.glyphs {
            let at = ab_glyph::point(
                x as f32 + offset * self.density + glyph.x * density,
                baseline + glyph.y * density,
            );
            let g = glyph.id.with_scale_and_position(glyph.size * density, at);
            if let Some(outline) = face(glyph.font).outline_glyph(g) {
                let origin = outline.px_bounds().min;
                outline.draw(|dx, dy, coverage| {
                    let u = (origin.x as i32 + dx as i32) as u32;
                    let v = (origin.y as i32 + dy as i32) as u32;
                    if (x..x.saturating_add(w)).contains(&u)
                        && (y..y.saturating_add(h)).contains(&v)
                        && let Some(pixel) = self.pixels.get_pixel_mut_checked(u, v)
                    {
                        let mut color = ink;
                        color[3] = (ink[3] as f32 * coverage) as u8;
                        pixel.blend(&Rgba(color));
                    }
                });
            }
        }
    }
}

#[test]
fn scaled_panel_tracks_the_window_and_hit_zones() {
    let mut panel = Panel::scaled(RgbaImage::new(1280, 720), [45, 38], 1.5);
    assert_eq!(panel.layout(), crate::widgets::Layout::new(1280, 720, 1.5));
    assert_eq!(panel.origin(), [0, 0]);
    assert_eq!(panel.density(), 1.);
    panel.zone([40, 30, 24, 18], 7);
    assert_eq!(panel.hit(), Some(&7));
}
