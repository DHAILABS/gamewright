//! Single-line, left-to-right editing. Document offsets are grapheme indices.
//! Hosts own clipboard policy and submit/cancel behaviour.
use super::{BODY, Overlay, Rect};
use glam::vec2;
use unicode_segmentation::UnicodeSegmentation;
use crate::host::KeyEvent;
use winit::{
    keyboard::{KeyCode::*, PhysicalKey},
};

#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    Insert(String),
    Preedit(String),
    Home(bool),
    End(bool),
    Left(bool),
    Right(bool),
    Delete,
    Backspace,
    All,
    Copy,
    Cut,
    Paste,
    Undo,
    Redo,
    Submit,
    Cancel,
}

impl Edit {
    pub fn key(event: &KeyEvent, shift: bool, command: bool) -> Option<Self> {
        if !event.state.is_pressed() {
            return None;
        }
        let PhysicalKey::Code(key) = event.physical_key else {
            return None;
        };
        Some(match key {
            ArrowLeft => Self::Left(shift),
            ArrowRight => Self::Right(shift),
            Home => Self::Home(shift),
            End => Self::End(shift),
            Backspace => Self::Backspace,
            Delete => Self::Delete,
            Enter | NumpadEnter => Self::Submit,
            Escape => Self::Cancel,
            KeyA if command => Self::All,
            KeyC if command => Self::Copy,
            KeyX if command => Self::Cut,
            KeyV if command => Self::Paste,
            KeyZ if command && !shift => Self::Undo,
            KeyZ | KeyY if command => Self::Redo,
            _ if !command => Self::Insert(event.text.as_ref()?.to_string()),
            _ => return None,
        })
    }
}

#[derive(Default, Clone)]
struct Document {
    text: String,
    anchor: usize,
    caret: usize,
}
impl Document {
    fn byte(&self, i: usize) -> usize {
        self.text
            .grapheme_indices(true)
            .nth(i)
            .map_or(self.text.len(), |p| p.0)
    }
    fn pick(&self) -> std::ops::Range<usize> {
        self.byte(self.anchor.min(self.caret))..self.byte(self.anchor.max(self.caret))
    }
    fn go(&mut self, i: usize, extend: bool) {
        self.caret = i.min(self.text.graphemes(true).count());
        if !extend {
            self.anchor = self.caret
        }
    }
}

pub struct TextField {
    doc: Document,
    limit: usize,
    composition: String,
    undo: Vec<Document>,
    redo: Vec<Document>,
    pub enabled: bool,
}
impl TextField {
    pub fn new(initial: &str, limit: usize) -> Self {
        let mut field = Self {
            doc: Document::default(),
            limit: limit.min(4096),
            composition: String::new(),
            undo: vec![],
            redo: vec![],
            enabled: true,
        };
        field.replace(initial);
        field.undo.clear();
        field
    }
    pub fn text(&self) -> &str {
        &self.doc.text
    }
    pub fn selection(&self) -> (usize, usize) {
        (self.doc.anchor, self.doc.caret)
    }
    pub fn selected(&self) -> &str {
        &self.doc.text[self.doc.pick()]
    }
    pub fn insert(&mut self, s: &str) {
        if self.enabled {
            self.replace(s)
        }
    }
    fn replace(&mut self, s: &str) {
        let range = self.doc.pick();
        let mut result = self.doc.text.clone();
        let remaining = self.limit.saturating_sub(
            result.graphemes(true).count() - self.selected().graphemes(true).count(),
        );
        let paste: String = s
            .graphemes(true)
            .filter(|g| !g.chars().any(char::is_control))
            .take(remaining)
            .collect();
        if (!s.is_empty() && paste.is_empty()) || paste.len() + result.len() - range.len() > 16384 {
            return;
        }
        let cursor = range.start + paste.len();
        result.replace_range(range, &paste);
        if result == self.doc.text {
            return;
        }
        self.redo.clear();
        if self.undo.len() >= 32 {
            self.undo.remove(0);
        }
        self.undo.push(self.doc.clone());
        let caret = result[..cursor].graphemes(true).count();
        self.doc = Document {
            text: result,
            anchor: caret,
            caret,
        };
    }
    pub fn apply(&mut self, edit: &Edit, clipboard: &mut String) {
        if !self.enabled {
            return;
        }
        self.composition.clear();
        let d = &mut self.doc;
        match edit {
            Edit::Preedit(s) => self.composition = s.graphemes(true).take(self.limit).collect(),
            Edit::Insert(s) => self.replace(s),
            Edit::Home(b) => d.go(0, *b),
            Edit::End(b) => d.go(usize::MAX, *b),
            Edit::Left(b) => d.go(
                if !b && d.anchor != d.caret {
                    d.caret.min(d.anchor)
                } else {
                    d.caret.saturating_sub(1)
                },
                *b,
            ),
            Edit::Right(b) => d.go(
                if !b && d.anchor != d.caret {
                    d.caret.max(d.anchor)
                } else {
                    d.caret + 1
                },
                *b,
            ),
            Edit::All => {
                d.anchor = 0;
                d.go(usize::MAX, true)
            }
            Edit::Backspace | Edit::Delete => {
                let prev = d.clone();
                if d.caret == d.anchor {
                    d.go(
                        if *edit == Edit::Backspace {
                            d.caret.saturating_sub(1)
                        } else {
                            d.caret + 1
                        },
                        true,
                    )
                }
                if d.anchor != d.caret {
                    self.replace("");
                    *self.undo.last_mut().unwrap() = prev;
                }
            }
            Edit::Copy | Edit::Cut => {
                *clipboard = self.selected().to_owned();
                if *edit == Edit::Cut {
                    self.replace("")
                }
            }
            Edit::Paste => self.replace(clipboard),
            Edit::Undo => {
                if let Some(item) = self.undo.pop() {
                    self.redo.push(std::mem::replace(d, item));
                }
            }
            Edit::Redo => {
                if let Some(item) = self.redo.pop() {
                    self.undo.push(std::mem::replace(d, item));
                }
            }
            Edit::Submit | Edit::Cancel => {}
        }
    }
    /// Paint the selection and pre-edit span inside a scrolling viewport.
    pub fn draw(&self, o: &mut Overlay, r: Rect, focused: bool) {
        let d = &self.doc;
        let width = |i| o.text_width(&BODY, &d.text[..d.byte(i)]);
        let (anchor, caret) = (width(d.anchor), width(d.caret));
        let pre = o.text_width(&BODY, &self.composition);
        let scroll = (caret + pre + 18. - r.size.x).max(0.);
        let x = r.at.x + 8. - scroll;
        let y = r.at.y + r.size.y * 0.72;
        o.rect(r.at, r.size, [0.034, 0.069, 0.09], 1.);
        o.clip(r.at, r.at + r.size);
        if focused && self.enabled {
            o.rect(
                vec2(x + caret.min(anchor), r.at.y + 3.),
                vec2((caret - anchor).abs(), r.size.y - 6.),
                [0.04, 0.32, 0.4],
                0.96,
            );
            o.rect(
                vec2(x + caret + pre, r.at.y + 6.),
                vec2(2., r.size.y - 12.),
                [1., 0.7, 0.26],
                1.,
            );
        }
        let color = if self.enabled {
            [0.98, 0.92, 0.8]
        } else {
            [0.56; 3]
        };
        let mut label = d.text.clone();
        label.insert_str(d.byte(d.caret), &self.composition);
        o.text(vec2(x, y), &label, color);
        if pre > 0. {
            o.rect(vec2(x + caret, y + 3.), vec2(pre, 2.), color, 1.);
        }
        o.reset_clip();
    }
}

#[test]
fn cluster_selection_clipboard_and_ime() {
    use Edit::*;
    let mut field = TextField::new("a\u{301}👩‍🚀b", 4);
    let mut clipboard = String::new();
    for e in [Left(false), Left(true), Cut] {
        field.apply(&e, &mut clipboard)
    }
    assert_eq!(clipboard, "👩‍🚀");
    assert_eq!(field.text(), "a\u{301}b");
    for e in [
        Paste,
        End(false),
        Backspace,
        Undo,
        Redo,
        Preedit("海".into()),
    ] {
        field.apply(&e, &mut clipboard)
    }
    assert_eq!(field.selection(), (2, 2));
    field.insert("林\n森山");
    assert_eq!(field.text(), "a\u{301}👩‍🚀林森");
    field.enabled = false;
    field.apply(&Backspace, &mut clipboard);
    assert_eq!(field.selection(), (4, 4));
}
