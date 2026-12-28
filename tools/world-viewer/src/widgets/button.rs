//! One button look per pointer state, shared across clickable overlay controls.
use super::{Color, Rect, Theme};
use crate::{font::Type, overlay::Overlay};
use glam::{Vec2, vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Normal,
    Hover,
    Pressed,
    Disabled,
}
impl State {
    pub fn of(bounds: Rect, cursor: Option<Vec2>, pressed: bool, enabled: bool) -> Self {
        if !enabled {
            Self::Disabled
        } else if cursor.is_some_and(|p| bounds.contains(p)) {
            if pressed { Self::Pressed } else { Self::Hover }
        } else {
            Self::Normal
        }
    }
    pub(crate) fn from_hover(hover: bool, pressed: bool) -> Self {
        if !hover {
            Self::Normal
        } else if pressed {
            Self::Pressed
        } else {
            Self::Hover
        }
    }
}

/// A nine-slice region of the overlay artwork texture (`ArtBook` / `Landscape::set_art`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Image {
    pub uv: [f32; 4],
    pub slice: [f32; 2],
    pub margin: f32,
}
impl Image {
    pub fn draw(self, ui: &mut Overlay, dst: Rect) {
        if self.margin == 0. && self.slice == [0.; 2] {
            ui.banner(dst.at, dst.size, self.uv);
            return;
        }
        let at = vec2(self.uv[0], self.uv[1]);
        let size = vec2(self.uv[2], self.uv[3]).max(Vec2::ZERO);
        let raw = vec2(self.slice[0], self.slice[1]);
        let s = if raw.is_finite() {
            raw.clamp(Vec2::ZERO, size * 0.5)
        } else {
            Vec2::ZERO
        };
        let a = [at, at + s, at + size - s, at + size];
        super::nine_slice_grid(ui, a, dst, self.margin);
    }
}

/// How a button looks in one state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Face {
    pub fill: Color,
    pub opacity: f32,
    pub border: Color,
    pub border_width: f32,
    pub text: Color,
    /// Optional picture behind the label: a region of the game's art texture
    /// (the one `ArtBook`/`Overlay::banner` draw from), stretched nine-slice.
    pub image: Option<Image>,
}

/// One look per state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Buttons {
    pub normal: Face,
    pub hover: Face,
    pub pressed: Face,
    pub disabled: Face,
}
impl Buttons {
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            normal: Face {
                fill: theme.surface,
                opacity: 1.,
                border: theme.border,
                border_width: 1.,
                text: theme.text,
                image: None,
            },
            hover: Face {
                fill: theme.raised,
                opacity: 1.,
                border: theme.accent,
                border_width: 1.,
                text: theme.accent,
                image: None,
            },
            pressed: Face {
                fill: theme.surface.map(|c| c * 0.38),
                opacity: 1.,
                border: theme.accent,
                border_width: 1.,
                text: theme.text,
                image: None,
            },
            disabled: Face {
                fill: theme.surface,
                opacity: 0.55,
                border: theme.border,
                border_width: 1.,
                text: theme.muted,
                image: None,
            },
        }
    }
    pub fn face(&self, state: State) -> &Face {
        match state {
            State::Normal => &self.normal,
            State::Hover => &self.hover,
            State::Pressed => &self.pressed,
            State::Disabled => &self.disabled,
        }
    }
    pub fn draw(&self, ui: &mut Overlay, bounds: Rect, state: State) {
        let face = self.face(state);
        if face.opacity > 0. && face.opacity.is_finite() {
            bounds.paint(ui, face.fill, face.opacity.min(1.));
        }
        if let Some(image) = face.image {
            image.draw(ui, bounds);
        }
        if face.border_width > 0. && face.border_width.is_finite() {
            let w = face.border_width.min(bounds.size.min_element() * 0.5);
            if w > 0. {
                bounds.stroke(ui, face.border, w);
            }
        }
    }
    pub fn label(
        &self,
        ui: &mut Overlay,
        bounds: Rect,
        text: &str,
        font: &'static Type,
        state: State,
    ) {
        let shift = if state == State::Pressed { 1. } else { 0. };
        let p = bounds.center()
            + vec2(
                -font.width(text) * 0.5,
                (font.height() * 0.27).round() + shift,
            );
        ui.label(p, text, font, self.face(state).text);
    }
    pub fn button(
        &self,
        ui: &mut Overlay,
        bounds: Rect,
        text: &str,
        font: &'static Type,
        state: State,
    ) {
        self.draw(ui, bounds, state);
        self.label(ui, bounds, text, font, state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::BODY;

    #[test]
    fn state_priority_prefers_disabled_then_pressed_then_hover() {
        let b = Rect::new(10., 20., 80., 30.);
        let inside = Some(vec2(40., 35.));
        let outside = Some(vec2(5., 35.));
        assert_eq!(State::of(b, inside, true, false), State::Disabled);
        assert_eq!(State::of(b, None, false, false), State::Disabled);
        assert_eq!(State::of(b, inside, true, true), State::Pressed);
        assert_eq!(State::of(b, inside, false, true), State::Hover);
        assert_eq!(State::of(b, outside, true, true), State::Normal);
        assert_eq!(State::of(b, None, true, true), State::Normal);

        let t = Theme {
            surface: [0.1, 0.12, 0.15],
            raised: [0.2, 0.24, 0.3],
            border: [0.3, 0.35, 0.4],
            accent: [0.9, 0.7, 0.3],
            text: [0.95, 0.94, 0.9],
            muted: [0.5, 0.52, 0.56],
            positive: [0.2, 0.8, 0.4],
            heading: &BODY,
            small: &BODY,
        };
        let style = Buttons::from_theme(&t);
        assert_eq!(style.face(State::Normal), &style.normal);
        assert_eq!(style.face(State::Hover), &style.hover);
        assert_eq!(style.face(State::Pressed), &style.pressed);
        assert_eq!(style.face(State::Disabled), &style.disabled);
        assert!(style.pressed.fill[0] < style.normal.fill[0]);
        assert!(style.hover.fill[0] > style.normal.fill[0]);
        assert!(style.disabled.opacity < style.normal.opacity);
    }
}
