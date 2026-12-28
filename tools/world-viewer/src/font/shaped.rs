//! Single-line OpenType shaping. Bidi runs are visual, clusters stay logical.
use super::*;
use ab_glyph::GlyphId;
use rustybuzz::{Direction, Face, UnicodeBuffer};
use std::ops::Range;
use unicode_bidi::BidiInfo;
use unicode_segmentation::UnicodeSegmentation;

struct Family {
    outlines: FontRef<'static>,
    face: Face<'static>,
}
impl Family {
    fn new(bytes: &'static [u8]) -> Self {
        Self {
            outlines: FontRef::try_from_slice(bytes).unwrap(),
            face: Face::from_slice(bytes, 0).unwrap(),
        }
    }
}
static FAMILY: LazyLock<[Family; 4]> = LazyLock::new(|| {
    [
        Family::new(FONT),
        Family::new(include_bytes!("NotoSansArabic-Bold.ttf")),
        Family::new(include_bytes!("NotoSansHebrew-Bold.ttf")),
        Family::new(include_bytes!("NotoSansDevanagari-Bold.ttf")),
    ]
});
pub(crate) fn face(index: usize) -> &'static FontRef<'static> {
    &FAMILY[index].outlines
}
pub(crate) fn needed(text: &str) -> bool {
    !text.is_ascii() && text.chars().any(|ch|matches!(ch as u32,0x300..=0x36f|0x590..=0x9ff|0x1ab0..=0x1aff|0x1dc0..=0x1dff|0x200c..=0x200f|0x202a..=0x202e|0x2066..=0x2069|0xfb1d..=0xfdff|0xfe70..=0xfeff))
}
fn select(g: &str) -> usize {
    FAMILY
        .iter()
        .position(|f| {
            g.chars()
                .all(|ch| matches!(ch as u32, 0x200c | 0x200d) || f.outlines.glyph_id(ch).0 != 0)
        })
        .unwrap_or(0)
}
pub(crate) struct Placed {
    pub font: usize,
    pub id: GlyphId,
    pub x: f32,
    pub y: f32,
    pub size: f32,
}
pub struct Line {
    pub width: f32,
    pub(crate) glyphs: Vec<Placed>,
    // Each grapheme has logical start and end positions. RTL is decreasing.
    pub cells: Vec<Range<f32>>,
}
impl Line {
    /// Sizes use the primary face's line height in logical pixels.
    pub fn new(text: &str, height: f32) -> Self {
        let edges: Vec<_> = text
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .chain([text.len()])
            .collect();
        let mut out = Self {
            width: 0.,
            glyphs: vec![],
            cells: vec![0.0..0.0; edges.len() - 1],
        };
        let bidi = BidiInfo::new(text, None);
        for paragraph in &bidi.paragraphs {
            let (levels, runs) = bidi.visual_runs(paragraph, paragraph.range.clone());
            for run in runs {
                let rtl = levels[run.start].is_rtl();
                let mut segments: Vec<(usize, Range<usize>)> = vec![];
                for (offset, g) in text[run.clone()].grapheme_indices(true) {
                    let start = run.start + offset;
                    let font = select(g);
                    if let Some((last, range)) = segments.last_mut()
                        && *last == font
                    {
                        range.end += g.len();
                    } else {
                        segments.push((font, start..start + g.len()));
                    }
                }
                if rtl {
                    segments.reverse();
                }
                for (font, segment) in segments {
                    out.segment(text, segment, font, rtl, height, &edges);
                }
            }
        }
        out
    }
    fn segment(
        &mut self,
        text: &str,
        segment: Range<usize>,
        font: usize,
        rtl: bool,
        height: f32,
        edges: &[usize],
    ) {
        let mut buffer = UnicodeBuffer::new();
        buffer.push_str(&text[segment.clone()]);
        buffer.set_direction(if rtl {
            Direction::RightToLeft
        } else {
            Direction::LeftToRight
        });
        buffer.guess_segment_properties();
        let f = &FAMILY[font];
        let shaped = rustybuzz::shape(&f.face, &[], buffer);
        let factor = height / face(0).height_unscaled() * FAMILY[0].face.units_per_em() as f32
            / f.face.units_per_em() as f32;
        let size = factor * f.outlines.height_unscaled();
        let mut spans: Vec<(usize, f32, f32)> = vec![];
        for (g, p) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
            let byte = segment.start + g.cluster as usize;
            let at = edges[edges.partition_point(|&e| e <= byte).saturating_sub(1)];
            let first = self.width;
            self.glyphs.push(Placed {
                font,
                id: GlyphId(g.glyph_id as u16),
                x: first + p.x_offset as f32 * factor,
                y: -(p.y_offset as f32) * factor,
                size,
            });
            self.width += p.x_advance as f32 * factor;
            if let Some((key, _, end)) = spans.last_mut()
                && *key == at
            {
                *end = self.width;
            } else {
                spans.push((at, first, self.width));
            }
        }
        if rtl {
            spans.reverse();
        }
        for (idx, &(offset, left, right)) in spans.iter().enumerate() {
            let next = spans.get(idx + 1).map_or(segment.end, |p| p.0);
            let start = edges.partition_point(|&e| e < offset);
            let end = edges.partition_point(|&e| e < next);
            let (a, b) = if rtl { (right, left) } else { (left, right) };
            for i in start..end {
                let x = |k| a + (b - a) * (k - start) as f32 / (end - start) as f32;
                self.cells[i] = x(i)..x(i + 1);
            }
        }
    }
    pub fn missing(&self) -> usize {
        self.glyphs.iter().filter(|g| g.id.0 == 0).count()
    }
    pub fn glyph_count(&self) -> usize {
        self.glyphs.len()
    }
    pub fn caret(&self, index: usize) -> f32 {
        self.cells
            .get(index)
            .map(|r| r.start)
            .or_else(|| self.cells.last().map(|r| r.end))
            .unwrap_or(0.)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn glyph_coverage_and_logical_order() {
        for word in ["السوق", "ירושלים", "नमस्ते", "Åsa שלום 42", "Åse"]
        {
            let run = Line::new(word, 30.);
            assert_eq!(run.missing(), 0, "{word}");
            assert!(run.width > 5.);
            assert_eq!(run.cells.len(), word.graphemes(true).count());
            let advances = run
                .cells
                .iter()
                .map(|r| (r.end - r.start).abs())
                .sum::<f32>();
            assert!(
                (advances - run.width).abs() < 0.002,
                "{word}: {advances} {}",
                run.width
            );
        }
        let joined = Line::new("لا", 30.);
        assert_eq!(joined.glyph_count(), 1);
        assert!(joined.caret(0) > joined.caret(1) && joined.caret(1) > joined.caret(2));
        let mixed = Line::new("A שלום 123", 30.);
        assert!(mixed.cells[2].start > mixed.cells[5].start);
        assert!(mixed.cells[7].start < mixed.cells[9].start);
    }
}
