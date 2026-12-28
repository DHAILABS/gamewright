//! Two-column shortcut reference. Hit testing and drawing share the same bounds.
use super::{Rect, Theme};
use crate::{font::BODY, overlay::Overlay};
use glam::{Vec2, vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Language,
    Close,
}
pub struct Group<'a> {
    pub title: &'a str,
    pub rows: Vec<(&'a str, &'a str)>,
}
pub struct Guide<'a> {
    pub title: &'a str,
    pub language: &'a str,
    pub close: &'a str,
    pub footer: &'a str,
    pub groups: [Group<'a>; 2],
}

const FRAME: Rect = Rect::new(83., 93., 842., 444.);
const LANGUAGE: Rect = Rect::new(595., 108., 166., 36.);
const CLOSE: Rect = Rect::new(771., 108., 132., 36.);
impl Guide<'_> {
    pub const SIZE: Vec2 = vec2(842., 444.);
    pub const TITLE_HEIGHT: f32 = 64.;
    pub fn buttons_in(frame: Rect) -> (Rect, Rect) {
        let sx = frame.size.x / FRAME.size.x;
        let sy = frame.size.y / FRAME.size.y;
        let map = |r: Rect| {
            Rect::new(
                frame.at.x + (r.at.x - FRAME.at.x) * sx,
                frame.at.y + (r.at.y - FRAME.at.y) * sy,
                r.size.x * sx,
                r.size.y * sy,
            )
        };
        (map(LANGUAGE), map(CLOSE))
    }
    pub fn hit_in(frame: Rect, at: Vec2) -> Option<Button> {
        let (lang, close) = Self::buttons_in(frame);
        if lang.contains(at) {
            Some(Button::Language)
        } else if close.contains(at) {
            Some(Button::Close)
        } else {
            None
        }
    }
    pub fn hit(at: Vec2) -> Option<Button> {
        Self::hit_in(FRAME, at)
    }
    /// Reject text overflow during content checks, before runtime truncation.
    pub fn fits(&self, t: &Theme) -> bool {
        t.heading.width(self.title) <= 391.
            && t.small.width(self.footer) <= 790.
            && t.small.width(self.language) <= 110.
            && t.small.width(self.close) <= 76.
            && self.groups.iter().all(|g| {
                g.rows.len() <= 7
                    && BODY.width(g.title) <= 365.
                    && g.rows
                        .iter()
                        .all(|(k, h)| t.small.width(k) <= 106. && t.small.width(h) <= 226.)
            })
    }
    pub fn draw(&self, ui: &mut Overlay, t: &Theme, icon: u32, pointer: Option<Vec2>) {
        self.draw_in(ui, t, icon, pointer, FRAME);
    }
    pub fn draw_in(
        &self,
        ui: &mut Overlay,
        t: &Theme,
        icon: u32,
        pointer: Option<Vec2>,
        frame: Rect,
    ) {
        ui.rect(Vec2::ZERO, ui.layout().size, [0.001, 0.004, 0.009], 0.66);
        let sx = frame.size.x / FRAME.size.x;
        let sy = frame.size.y / FRAME.size.y;
        let pt = |x: f32, y: f32| {
            vec2(
                frame.at.x + (x - FRAME.at.x) * sx,
                frame.at.y + (y - FRAME.at.y) * sy,
            )
        };
        let (lang, close) = Self::buttons_in(frame);
        t.panel(ui, frame);
        Rect::new(
            frame.at.x + 1.,
            frame.at.y + 1.,
            frame.size.x - 2.,
            64. * sy,
        )
        .shade(ui, t.raised, t.surface);
        ui.icon(pt(105., 105.), Vec2::splat(ui.icon_size(42. * sy.min(sx))), icon);
        let head_scale = ui.text_height(t.heading) / t.heading.height().max(f32::EPSILON);
        let small_scale = ui.text_height(t.small) / t.small.height().max(f32::EPSILON);
        let body_scale = ui.text_height(&BODY) / BODY.height().max(f32::EPSILON);
        ui.label(
            pt(160., 134.),
            &t.heading.fit(self.title, 391. * sx / head_scale),
            t.heading,
            t.accent,
        );
        for (b, k, text) in [(lang, "F2", self.language), (close, "F1", self.close)] {
            if ui.buttons.is_none() {
                b.stroke(ui, t.border, 1.);
            }
            t.prompt(
                ui,
                b,
                k,
                &t.small.fit(text, (b.size.x - 56. * sx) / small_scale),
                pointer.is_some_and(|p| b.contains(p)),
            );
        }
        t.rule(ui, pt(104., 158.), 800. * sx);
        ui.line(pt(504., 184.), pt(504., 471.), 1., t.border, 0.75);
        let step = if self.groups.iter().any(|g| g.rows.len() > 6) {
            39. * sy
        } else {
            44. * sy
        };
        for (i, g) in self.groups.iter().enumerate() {
            let gx = 108. + i as f32 * 412.;
            let x = frame.at.x + (gx - FRAME.at.x) * sx;
            ui.diamond(pt(gx + 6., 190.), 4., t.accent);
            ui.text(
                pt(gx + 20., 195.),
                &BODY.fit(g.title, 365. * sx / body_scale),
                t.positive,
            );
            for (n, &(key, label)) in g.rows.iter().take(7).enumerate() {
                let y = frame.at.y + (211. - FRAME.at.y) * sy + step * n as f32;
                if n % 2 == 0 {
                    ui.rect(vec2(x, y), vec2(378. * sx, step - 2.), t.raised, 0.47);
                }
                let key = t.small.fit(key, 106. * sx / small_scale);
                let w = (ui.text_width(t.small, &key) + 18. * sx).max(42. * sx);
                t.key_cap(
                    ui,
                    Rect::new(x + 9. * sx, y + ((step - 30. * sy) * 0.5_f32).floor(), w, 28. * sy),
                    &key,
                    false,
                );
                ui.label(
                    vec2(x + 143. * sx, y + (step * 0.5_f32).floor() + 4. * sy),
                    &t.small.fit(label, 226. * sx / small_scale),
                    t.small,
                    t.text,
                );
            }
        }
        t.rule(ui, pt(104., 489.), 800. * sx);
        t.center(
            ui,
            pt(504., 519.),
            &t.small.fit(self.footer, 790. * sx / small_scale),
            t.small,
            t.muted,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn moved_guide_uses_the_same_button_bounds_for_input() {
        let frame = Rect::new(380., 250., 790., 420.);
        let (lang, close) = Guide::buttons_in(frame);
        assert_eq!(Guide::hit_in(frame, lang.center()), Some(Button::Language));
        assert_eq!(Guide::hit_in(frame, close.center()), Some(Button::Close));
        assert_eq!(Guide::hit_in(frame, CLOSE.center()), None);
    }
    #[test]
    fn only_visible_controls_receive_input() {
        assert_eq!(Guide::hit(CLOSE.center()), Some(Button::Close));
        assert_eq!(Guide::hit(LANGUAGE.center()), Some(Button::Language));
        assert_eq!(Guide::hit(FRAME.center()), None);
        assert_eq!(Guide::hit(Vec2::ZERO), None);
    }
}
