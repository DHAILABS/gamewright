//! Single-line selection and editing. The editor stores offsets only.
//! The caller retains the string and decides whether to expose its contents.
pub mod compose;
use super::{Ink, Panel, Rect};
use ab_glyph::{Font, FontRef, ScaleFont};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, Default)]
pub struct Edit {
    anchor: Option<usize>,
    caret: Option<usize>,
}
#[derive(Clone, Copy)]
pub enum Move {
    Left,
    Right,
    Start,
    End,
}

fn single_line(text: &str) -> bool {
    !text
        .chars()
        .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
}
fn boundaries(s: &str) -> Vec<usize> {
    s.grapheme_indices(true)
        .map(|(i, _)| i)
        .chain([s.len()])
        .collect()
}
impl Edit {
    /// Handle navigation and deletion before parent panel shortcuts.
    pub fn key(
        &mut self,
        text: &mut String,
        key: winit::keyboard::KeyCode,
        shift: bool,
        command: bool,
    ) -> bool {
        use winit::keyboard::KeyCode::*;
        match key {
            ArrowLeft => self.navigate(text, Move::Left, shift),
            ArrowRight => self.navigate(text, Move::Right, shift),
            Home => self.navigate(text, Move::Start, shift),
            End => self.navigate(text, Move::End, shift),
            KeyA if command => self.all(),
            Backspace | Delete => self.delete(text, key == Backspace),
            _ => return false,
        }
        true
    }
    fn ends(&self, n: usize) -> (usize, usize) {
        (
            self.anchor.unwrap_or(n).min(n),
            self.caret.unwrap_or(n).min(n),
        )
    }
    pub fn selection(&self, text: &str) -> Range<usize> {
        let edges = boundaries(text);
        let (a, b) = self.ends(edges.len() - 1);
        edges[a.min(b)]..edges[a.max(b)]
    }
    pub fn all(&mut self) {
        self.anchor = Some(0);
        self.caret = None
    }
    fn place(&mut self, index: usize, extend: bool) {
        if !extend {
            self.anchor = Some(index)
        }
        self.caret = Some(index);
    }
    pub fn navigate(&mut self, text: &str, dir: Move, extend: bool) {
        let n = text.graphemes(true).count();
        let (a, b) = self.ends(n);
        let index = match dir {
            Move::Start => 0,
            Move::End => n,
            Move::Left if a != b && !extend => a.min(b),
            Move::Right if a != b && !extend => a.max(b),
            Move::Left => b.saturating_sub(1),
            Move::Right => (b + 1).min(n),
        };
        self.place(index, extend);
    }
    /// Reject oversized or multiline input as one operation, preserving the selection.
    pub fn insert(&mut self, text: &mut String, value: &str, max_bytes: usize) -> bool {
        let range = self.selection(text);
        if value.is_empty()
            || !single_line(value)
            || (text.len() - range.len()).saturating_add(value.len()) > max_bytes
        {
            return false;
        }
        self.replace(text, range, value);
        true
    }
    fn replace(&mut self, text: &mut String, range: Range<usize>, value: &str) {
        let next = range.start + value.len();
        text.replace_range(range, value);
        // Newly adjacent scalar values can combine into one grapheme.
        self.place(boundaries(text).partition_point(|&i| i < next), false);
    }
    pub fn delete(&mut self, text: &mut String, backwards: bool) {
        if self.selection(text).is_empty() {
            self.navigate(text, if backwards { Move::Left } else { Move::Right }, true);
        }
        self.replace(text, self.selection(text), "");
    }
}

pub struct Line<'a> {
    pub value: &'a str,
    pub masked: bool,
    pub size: f32,
    pub ink: Ink,
    pub accent: Ink,
    pub selection: Ink,
}
struct Layout {
    text: String,
    stops: Vec<f32>,
    first: usize,
    caret: usize,
    anchor: usize,
}
impl Line<'_> {
    fn layout(&self, face: &FontRef<'static>, width: u32, editor: Edit) -> Layout {
        let f = face.as_scaled(self.size);
        let pieces: Vec<_> = self
            .value
            .graphemes(true)
            .map(|g| if self.masked { "•" } else { g })
            .collect();
        let (anchor, caret) = editor.ends(pieces.len());
        let mut stops = vec![0.];
        for piece in &pieces {
            let advance = piece
                .chars()
                .map(|c| f.h_advance(f.glyph_id(crate::font::display_char(face, c))))
                .sum::<f32>();
            stops.push(stops.last().unwrap() + advance);
        }
        let available = width.saturating_sub(3) as f32;
        // Keep a backward selection in view. For a longer selection the
        // caret takes priority and the highlight extends to the visible edge.
        let mut end = caret;
        while end < anchor && stops[end + 1] - stops[caret] <= available {
            end += 1;
        }
        let mut first = caret;
        while first > 0 && stops[end] - stops[first - 1] <= available {
            first -= 1;
        }
        while end < pieces.len() && stops[end + 1] - stops[first] <= available {
            end += 1
        }
        let min = stops[first];
        let max = stops[end] - min;
        for x in &mut stops {
            *x = (*x - min).clamp(0., max);
        }
        stops.truncate(end + 1);
        Layout {
            text: pieces[first..end].concat(),
            stops,
            first,
            caret,
            anchor: anchor.min(end),
        }
    }
}
impl<A> Panel<A> {
    /// Keep text at its requested size. Scroll the visible range to the caret.
    pub fn edit_line(&mut self, rect: Rect, line: Line<'_>, edit: Option<Edit>) {
        self.draw_editor(rect, line, edit, None, true);
    }
    fn draw_editor(
        &mut self,
        [x, y, w, h]: Rect,
        line: Line<'_>,
        edit: Option<Edit>,
        underline: Option<Range<usize>>,
        show_caret: bool,
    ) -> Rect {
        if !line.masked && crate::font::shaped::needed(line.value) {
            return self.shaped_editor([x, y, w, h], line, edit, underline, show_caret);
        }
        let active = edit.is_some();
        let layout = line.layout(
            self.face,
            w,
            edit.unwrap_or(Edit {
                anchor: Some(0),
                caret: Some(0),
            }),
        );
        let offset = |i: usize| layout.stops[i].round() as u32;
        let a = offset(layout.anchor);
        let b = offset(layout.caret);
        if active && a != b {
            self.fill(
                [x + a.min(b), y + 4, a.abs_diff(b), h.saturating_sub(8)],
                line.selection,
            )
        }
        self.text([x, y, w, h], &layout.text, line.size, line.ink, false);
        if let Some(span) = underline {
            let clamp = |idx: usize| offset(idx.min(layout.stops.len() - 1));
            let left = clamp(span.start);
            let right = clamp(span.end);
            if left < right {
                self.fill(
                    [x + left, y + h.saturating_sub(5), right - left, 2],
                    line.accent,
                );
            }
        }
        if active && show_caret {
            self.fill([x + b, y + 6, 2, h.saturating_sub(12)], line.accent)
        }
        self.physical([x + b, y, 2, h])
    }
    pub fn place_caret(
        &self,
        r: Rect,
        line: Line<'_>,
        editor: &mut Edit,
        was_active: bool,
        extend: bool,
    ) {
        if !line.masked && crate::font::shaped::needed(line.value) {
            let run = crate::font::shaped::Line::new(line.value, line.size);
            let caret = if was_active {
                editor.ends(run.cells.len()).1
            } else {
                0
            };
            let px = self.cursor[0].saturating_sub(r[0]) as f32 - scroll(&run, r[2], caret);
            let index = (0..=run.cells.len())
                .min_by(|&a, &b| {
                    (px - run.caret(a))
                        .abs()
                        .total_cmp(&(px - run.caret(b)).abs())
                })
                .unwrap_or(0);
            editor.place(index, extend && was_active);
            return;
        }
        let layout = line.layout(
            self.face,
            r[2],
            if was_active {
                *editor
            } else {
                Edit {
                    anchor: Some(0),
                    caret: Some(0),
                }
            },
        );
        let px = self.cursor[0].saturating_sub(r[0]) as f32;
        let n = layout.stops[layout.first..]
            .windows(2)
            .take_while(|w| px >= (w[0] + w[1]) * 0.5)
            .count();
        editor.place(layout.first + n, extend && was_active)
    }
    pub fn bounds(&self, action: &A) -> Option<Rect>
    where
        A: PartialEq,
    {
        self.zones
            .iter()
            .rev()
            .find(|(_, a)| a == action)
            .map(|(r, _)| *r)
    }
}

fn scroll(shaped: &crate::font::shaped::Line, width: u32, caret: usize) -> f32 {
    let available = width.saturating_sub(3) as f32;
    if shaped.width <= available {
        if shaped.cells.first().is_some_and(|r| r.start > r.end) {
            available - shaped.width
        } else {
            0.
        }
    } else {
        (0.5 * available - shaped.caret(caret)).clamp(available - shaped.width, 0.)
    }
}
impl<A> Panel<A> {
    fn shaped_editor(
        &mut self,
        rect: Rect,
        line: Line<'_>,
        edit: Option<Edit>,
        underline: Option<Range<usize>>,
        show_caret: bool,
    ) -> Rect {
        let [x, y, w, h] = rect;
        let run = crate::font::shaped::Line::new(line.value, line.size);
        let (anchor, caret) = edit.map_or((0, 0), |e| e.ends(run.cells.len()));
        let shift = scroll(&run, w, caret);
        let pixel = |p: f32| x + (shift + p).clamp(0., w as f32).round() as u32;
        let a = anchor.min(caret);
        let b = anchor.max(caret);
        for (i, r) in run.cells.iter().enumerate() {
            let l = pixel(r.start.min(r.end));
            let width = l.abs_diff(pixel(r.start.max(r.end)));
            if width == 0 {
                continue;
            }
            if (a..b).contains(&i) {
                self.fill([l, y + 4, width, h.saturating_sub(8)], line.selection);
            }
            if underline.as_ref().is_some_and(|span| span.contains(&i)) {
                self.fill([l, y + h.saturating_sub(5), width, 2], line.accent);
            }
        }
        self.shaped_text(rect, line.value, &run, line.size, line.ink, shift, 1.);
        let at = pixel(run.caret(caret));
        if edit.is_some() && show_caret {
            self.fill([at, y + 6, 2, h.saturating_sub(12)], line.accent);
        }
        self.physical([at, y, 2, h])
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn combined_characters_delete_as_units() {
        let mut text = String::from("Åsa👩‍🚀");
        let mut edit = Edit::default();
        edit.delete(&mut text, true);
        assert_eq!(text, "Åsa");
        edit.navigate(&text, Move::Start, false);
        edit.navigate(&text, Move::Right, true);
        assert_eq!(&text[edit.selection(&text)], "Å");
        assert!(!edit.insert(&mut text, "\n", 10));
        assert!(!edit.insert(&mut text, "øøø", 7));
        assert!(edit.insert(&mut text, "Å", 4));
        assert_eq!(text, "Åsa");
        edit.delete(&mut text, false);
        assert_eq!(text, "Åa");
        edit.all();
        assert!(edit.insert(&mut text, "Jo", 2));
        assert_eq!(text, "Jo");
    }
    fn plain(value: &str) -> Line<'_> {
        Line {
            value,
            masked: false,
            size: 22.,
            ink: [255; 4],
            accent: [255; 4],
            selection: [100; 4],
        }
    }
    #[test]
    fn physical_scaling_does_not_change_logical_selection() {
        for w in [300, 600, 900] {
            let panel = Panel::<()>::fitted(image::RgbaImage::new(w, w / 2), [33, 14], [300, 150]);
            let mut edit = Edit::default();
            panel.place_caret([20, 0, 200, 40], plain("AAAA"), &mut edit, true, false);
            assert_eq!(edit.selection("AAAA"), 1..1);
        }
    }
    #[test]
    fn backward_selection_remains_visible_at_the_right_edge() {
        let line = plain("a.very.long.nordic.name.å@example.invalid");
        let mut edit = Edit::default();
        edit.navigate(line.value, Move::Left, false);
        for _ in 0..3 {
            edit.navigate(line.value, Move::Left, true)
        }
        let layout = line.layout(&crate::panel::BOLD.face, 94, edit);
        assert!(layout.first > 0);
        assert_eq!(layout.anchor - layout.caret, 3);
        assert_eq!(&line.value[edit.selection(line.value)], "ali");
        assert!(layout.stops[layout.anchor] > layout.stops[layout.caret]);
        assert!(layout.text.contains("ali"));
        edit.all();
        edit.navigate(line.value, Move::Start, true);
        assert_eq!(line.layout(&crate::panel::BOLD.face, 94, edit).caret, 0);
    }
    #[test]
    fn mask_layout_never_contains_the_source() {
        let mut line = plain("xyzÅ12345");
        line.masked = true;
        let all = line.layout(&crate::panel::BOLD.face, 1000, Edit::default());
        let end = line.layout(&crate::panel::BOLD.face, 38, Edit::default());
        assert_eq!(all.text, "•".repeat(9));
        assert!(end.first > 0 && !end.text.is_empty());
        assert!(end.text.chars().all(|c| c == '•'));
    }

    #[test]
    fn rtl_pointer_and_selection() {
        let mut panel = Panel::<()>::new(image::RgbaImage::new(240, 60), [217, 22]);
        let mut edit = Edit::default();
        let value = "السوق";
        panel.place_caret([20, 0, 200, 40], plain(value), &mut edit, true, false);
        assert_eq!(edit.selection(value), 0..0);
        panel.cursor[0] = 20;
        panel.place_caret([20, 0, 200, 40], plain(value), &mut edit, true, true);
        assert_eq!(edit.selection(value), 0..value.len());
        panel.edit_line([20, 0, 200, 40], plain(value), Some(edit));
        assert!(panel.pixels.pixels().any(|p| p.0[3] > 0));
        assert!(
            panel
                .pixels
                .enumerate_pixels()
                .all(|(x, y, p)| p.0[3] == 0 || ((20..220).contains(&x) && y < 40))
        );
    }
}
