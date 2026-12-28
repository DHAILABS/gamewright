//! Native input method sessions. Preedit is presentation only.
use super::{Edit, Line, Panel, Rect, boundaries};
use winit::{
    dpi::{PhysicalPosition, PhysicalSize},
    event::Ime,
    window::{ImePurpose, Window},
};

#[derive(Default)]
pub struct Composition {
    text: String,
    cursor: Option<(usize, usize)>,
    enabled: bool,
}
impl Composition {
    pub fn active(&self) -> bool {
        !self.text.is_empty()
    }
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    /// Drop stale events until the next native enable notification.
    pub fn receive(&mut self, event: Ime, edit: &mut Edit, value: &mut String, limit: usize) {
        match event {
            Ime::Disabled => self.reset(),
            Ime::Enabled => {
                self.reset();
                self.enabled = true
            }
            _ if !self.enabled => {}
            Ime::Preedit(text, cursor) => {
                self.text.clear();
                self.cursor = None;
                if text.len() <= limit && super::single_line(&text) {
                    self.cursor = cursor
                        .filter(|&(a, b)| text.is_char_boundary(a) && text.is_char_boundary(b));
                    self.text = text;
                }
            }
            Ime::Commit(text) => {
                self.text.clear();
                self.cursor = None;
                edit.insert(value, &text, limit);
            }
        }
    }
    fn preview(&self, value: &str, edit: Edit) -> (String, Edit, std::ops::Range<usize>) {
        let replace = edit.selection(value);
        let start = replace.start;
        let mut view = value.to_owned();
        view.replace_range(replace, &self.text);
        let edges = boundaries(&view);
        let at = |byte| edges.partition_point(|&i| i < start + byte);
        let end = self.text.len();
        let (a, b) = self.cursor.unwrap_or((end, end));
        let pos = Edit {
            anchor: Some(at(a)),
            caret: Some(at(b)),
        };
        let first = edges.partition_point(|&i| i <= start).saturating_sub(1);
        (view, pos, first..at(end))
    }
}
impl<A> Panel<A> {
    /// Returns the caret in panel pixels, including any centered design offset.
    pub fn compose_line(
        &mut self,
        rect: Rect,
        line: Line<'_>,
        edit: Edit,
        ime: &Composition,
    ) -> Rect {
        if !ime.active() {
            return self.draw_editor(rect, line, Some(edit), None, true);
        }
        let (value, position, span) = ime.preview(line.value, edit);
        self.draw_editor(
            rect,
            Line {
                value: &value,
                ..line
            },
            Some(position),
            Some(span),
            ime.cursor.is_some(),
        )
    }
    pub fn candidate_area(
        &self,
        caret: Rect,
        size: PhysicalSize<u32>,
    ) -> (PhysicalPosition<i32>, PhysicalSize<u32>) {
        let (width, height) = self.dimensions();
        let x = size.width as f64 / width.max(1) as f64;
        let y = size.height as f64 / height.max(1) as f64;
        (
            PhysicalPosition::new(
                (caret[0] as f64 * x).round() as i32,
                (caret[1] as f64 * y).round() as i32,
            ),
            PhysicalSize::new(
                (caret[2] as f64 * x).ceil().max(1.) as u32,
                (caret[3] as f64 * y).ceil().max(1.) as u32,
            ),
        )
    }
}

/// Call on field changes and when leaving or entering a text screen.
pub fn switch_field(window: &Window, composition: &mut Composition, masked: Option<bool>) {
    composition.reset();
    window.set_ime_allowed(false);
    if let Some(masked) = masked {
        window.set_ime_purpose(if masked {
            ImePurpose::Password
        } else {
            ImePurpose::Normal
        });
        window.set_ime_allowed(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn feed(
        c: &mut Composition,
        edit: &mut Edit,
        text: &mut String,
        events: impl IntoIterator<Item = Ime>,
    ) {
        for event in events {
            c.receive(event, edit, text, 16)
        }
    }
    #[test]
    fn selected_text_only_changes_on_commit() {
        let mut c = Composition::default();
        let mut value = String::from("Åsa");
        let mut e = Edit::default();
        e.all();
        feed(
            &mut c,
            &mut e,
            &mut value,
            [Ime::Enabled, Ime::Preedit("Åse".into(), Some((0, 3)))],
        );
        assert_eq!(value, "Åsa");
        let (tmp, sel, span) = c.preview(&value, e);
        assert_eq!(&tmp[sel.selection(&tmp)], "Å");
        assert_eq!(span, 0..3);
        feed(
            &mut c,
            &mut e,
            &mut value,
            [Ime::Preedit(String::new(), None), Ime::Commit("Åse".into())],
        );
        assert_eq!(value, "Åse");
        assert!(!c.active());
        assert_eq!(e.selection(&value), 4..4);
    }
    #[test]
    fn cancel_then_late_or_invalid_input() {
        let mut c = Composition::default();
        let mut value = String::from("ø");
        let mut e = Edit::default();
        feed(
            &mut c,
            &mut e,
            &mut value,
            [Ime::Enabled, Ime::Preedit("ø".into(), Some((1, 500)))],
        );
        assert_eq!(c.cursor, None);
        feed(
            &mut c,
            &mut e,
            &mut value,
            [
                Ime::Disabled,
                Ime::Commit("x".into()),
                Ime::Enabled,
                Ime::Commit("x\ny".into()),
                Ime::Commit("x".repeat(15)),
            ],
        );
        assert!(!c.active());
        assert_eq!(value, "ø");
    }
    #[test]
    fn masked_composition_hides_contents_and_places_popup_on_scaled_screen() {
        let render = |value: &str| {
            let mut panel =
                Panel::<()>::fitted(image::RgbaImage::new(800, 300), [0; 2], [300, 150]);
            let mut c = Composition::default();
            let mut e = Edit::default();
            let mut text = String::new();
            feed(
                &mut c,
                &mut e,
                &mut text,
                [Ime::Enabled, Ime::Preedit(value.into(), None)],
            );
            let caret = panel.compose_line(
                [20, 10, 100, 40],
                Line {
                    value: &text,
                    masked: true,
                    size: 22.,
                    ink: [255; 4],
                    accent: [255; 4],
                    selection: [100; 4],
                },
                e,
                &c,
            );
            let (p, s) = panel.candidate_area(caret, PhysicalSize::new(1600, 600));
            assert_eq!(p.y, 40);
            assert!(p.x > 280 && p.x < 680);
            assert_eq!(s.height, 160);
            panel.pixels
        };
        assert_eq!(render("abc"), render("ØÅß"));
    }
}
