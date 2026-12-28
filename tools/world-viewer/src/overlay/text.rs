//! HUD text in logical units. Measuring and drawing share the same lines
//! including device scale, shaping, whitespace policy and first baseline.
use super::*;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Default, Debug, Clone, Copy, PartialEq)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}
#[derive(Default, Debug, Clone, Copy, PartialEq)]
pub enum Anchor {
    #[default]
    Top,
    Middle,
    Bottom,
    Baseline,
}
#[derive(Default, Debug, Clone, Copy, PartialEq)]
pub enum Wrap {
    /// Honour explicit line breaks. Preserve runs of spaces.
    #[default]
    None,
    /// Prefer word boundaries. Break long words at grapheme boundaries.
    Preserve,
    /// Reflow paragraphs with one space between words.
    Collapse,
}
#[derive(Default, Debug, Clone, Copy)]
pub struct TextStyle {
    pub align: Align,
    pub anchor: Anchor,
    pub wrap: Wrap,
    pub width: Option<f32>,
    pub max_lines: Option<usize>,
    /// Additional vertical space between lines.
    pub leading: f32,
}
#[derive(Debug)]
pub struct TextLine {
    pub text: String,
    pub baseline: Vec2,
    pub width: f32,
}
pub struct TextLayout {
    pub top_left: Vec2,
    pub size: Vec2,
    pub lines: Vec<TextLine>,
    pub truncated: bool,
    font: &'static Type,
    scale: f32,
}

fn rows(font: &Type, text: &str, wrap: Wrap, limit: f32) -> Vec<String> {
    let mut result = vec![];
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        let line = if wrap == Wrap::Collapse {
            raw.split_whitespace().collect::<Vec<_>>().join(" ")
        } else {
            raw.replace('\t', "    ")
        };
        if wrap == Wrap::None || !limit.is_finite() || font.width(&line) <= limit {
            result.push(line);
            continue;
        }
        let mut row = String::new();
        for word in line.split_word_bounds() {
            let old = row.len();
            row.push_str(word);
            if font.width(&row) <= limit {
                continue;
            }
            row.truncate(old);
            if !row.is_empty() {
                if wrap == Wrap::Collapse {
                    row.truncate(row.trim_end().len());
                }
                result.push(std::mem::take(&mut row));
            }
            if wrap == Wrap::Collapse && word.trim().is_empty() {
                continue;
            }
            for glyph in word.graphemes(true) {
                let before = row.len();
                row.push_str(glyph);
                if before > 0 && font.width(&row) > limit {
                    row.truncate(before);
                    result.push(std::mem::take(&mut row));
                    row.push_str(glyph)
                }
            }
        }
        if !row.is_empty() {
            result.push(row)
        }
    }
    result
}
impl Overlay {
    /// Position is the horizontal alignment point and vertical anchor.
    /// Width limits wrapping or truncation, independently of alignment.
    pub fn measure_text(
        &self,
        p: Vec2,
        text: &str,
        font: &'static Type,
        style: TextStyle,
    ) -> TextLayout {
        let scale = self.text_scale(font);
        let limit = style
            .width
            .map(|w| w.max(0.) / scale)
            .unwrap_or(f32::INFINITY);
        let mut lines = rows(font, text, style.wrap, limit);
        let n = style.max_lines.unwrap_or(usize::MAX);
        let mut truncated = lines.len() > n;
        if truncated {
            lines.truncate(n);
            if let Some(last) = lines.last_mut() {
                last.push('…');
            }
        }
        let h = font.height() * scale;
        let advance = h + style.leading.max(0.);
        let height = if lines.is_empty() {
            0.
        } else {
            h + advance * (lines.len() - 1) as f32
        };
        let ascent = font.ascent() * scale;
        let top = p.y
            - match style.anchor {
                Anchor::Top => 0.,
                Anchor::Middle => height * 0.5,
                Anchor::Bottom => height,
                Anchor::Baseline => ascent,
            };
        let offset = match style.align {
            Align::Left => 0.,
            Align::Center => 0.5,
            Align::Right => 1.,
        };
        let mut width = 0f32;
        let lines = lines
            .into_iter()
            .enumerate()
            .map(|(i, mut text)| {
                if font.width(&text) > limit {
                    truncated = true;
                    text = font.fit(&text, limit);
                }
                let w = font.width(&text) * scale;
                width = width.max(w);
                TextLine {
                    text,
                    width: w,
                    baseline: Vec2::new(p.x - offset * w, top + ascent + advance * i as f32),
                }
            })
            .collect();
        TextLayout {
            top_left: Vec2::new(p.x - width * offset, top),
            size: Vec2::new(width, height),
            lines,
            truncated,
            font,
            scale,
        }
    }
    pub fn draw_text(&mut self, layout: &TextLayout, color: Color) {
        for line in &layout.lines {
            self.label_scaled(line.baseline, &line.text, layout.font, color, layout.scale)
        }
    }
    pub fn label_at(
        &mut self,
        p: Vec2,
        text: &str,
        font: &'static Type,
        color: Color,
        style: TextStyle,
    ) -> TextLayout {
        let layout = self.measure_text(p, text, font, style);
        self.draw_text(&layout, color);
        layout
    }
    pub fn label_top_left(&mut self, p: Vec2, text: &str, font: &'static Type, color: Color) {
        self.label_scaled(
            p + Vec2::Y * font.ascent() * self.text_scale(font),
            text,
            font,
            color,
            self.text_scale(font),
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn labels_alignment_spacing_and_wrap() {
        for scale in [0.75, 1., 1.6] {
            let mut ui = Overlay::scaled(Mat4::IDENTITY, 1680, 1050, scale);
            let p = Vec2::new(120., 20.);
            let a = ui.label_at(p, "5   /   9", &BODY, [1.; 3], TextStyle::default());
            assert!(a.lines[0].baseline.y > p.y && a.size.x > ui.text_width(&BODY, "5 / 9"));
            let t = ui.measure_text(
                p,
                "a   b\n\nÅy\nשלום",
                &BODY,
                TextStyle {
                    align: Align::Center,
                    anchor: Anchor::Bottom,
                    ..Default::default()
                },
            );
            assert_eq!(t.lines.len(), 4);
            assert!((p.y - t.top_left.y - t.size.y).abs() < 0.001);
            for l in t.lines {
                assert!((l.baseline.x + 0.5 * l.width - p.x).abs() < 0.001)
            }
            let text = "ab   cde\u{301}f   gh";
            let style = TextStyle {
                width: Some(37.),
                wrap: Wrap::Preserve,
                ..Default::default()
            };
            let w = ui.measure_text(p, text, &BODY, style);
            assert_eq!(
                w.lines.iter().map(|l| l.text.as_str()).collect::<String>(),
                text
            );
            assert!(
                w.lines
                    .iter()
                    .all(|l| l.width <= 37.01 && !l.text.starts_with('\u{301}'))
            );
            let t = ui.measure_text(
                p,
                text,
                &BODY,
                TextStyle {
                    max_lines: Some(1),
                    ..style
                },
            );
            assert!(t.truncated && t.lines[0].text.ends_with('…'));
        }
    }

    #[test]
    fn painted_spacing_and_top_anchor_match_measurement() {
        // Measure actual coverage after glyph rasterization. The second line
        // has three extra spaces and must visibly advance by their full width.
        let mut ui = Overlay::new(Mat4::IDENTITY);
        let mut target = image::RgbaImage::new(SIZE.width, SIZE.height);
        let origin = Vec2::new(16., 0.);
        ui.label_top_left(origin, "H H", &BODY, [1.; 3]);
        ui.label_top_left(origin + Vec2::Y * 40., "H    H", &BODY, [1.; 3]);
        ui.rasterize(&mut target, &[], &image::RgbaImage::new(1, 1));
        let ink = |start| {
            target
                .enumerate_pixels()
                .filter_map(|(x, y, p)| {
                    ((start..start + 40).contains(&y) && p[0] > 100).then(|| (x, y - start))
                })
                .collect::<Vec<_>>()
        };
        let a = ink(0);
        let b = ink(40);
        assert!(!a.is_empty() && a.len() == b.len());
        assert!(a.iter().all(|&(_, y)| y > 0 && (y as f32) < BODY.height()));
        let gap = b.iter().max().unwrap().0 - a.iter().max().unwrap().0;
        assert_eq!(gap as f32, ui.text_width(&BODY, "   "));
    }
}
