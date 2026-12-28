//! Logical action slots with shared layout, hit testing, deadlines and tooltips.
//! The caller owns the clock and action validation.
use crate::{
    overlay::Overlay,
    widgets::{Rect, State, Theme},
};
use glam::{Vec2, vec2};

pub struct Slot<'a, A> {
    pub action: A,
    pub key: &'a str,
    pub title: &'a str,
    pub hint: &'a str,
    pub available_at: i64,
    pub enabled: bool,
}

pub struct Strip<'a, A> {
    pub bounds: Rect,
    pub slots: &'a [Slot<'a, A>],
    pub now: i64,
}

/// An unavailable slot still owns the pointer. A click on it must not
/// fall through to camera or movement controls behind the strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick<A> {
    Outside,
    Gap,
    Disabled(A),
    Cooling(A, i64),
    Ready(A),
}
impl<A> Strip<'_, A> {
    pub fn bounds_of(&self, i: usize) -> Option<Rect> {
        if i >= self.slots.len() {
            return None;
        }
        let width = self.bounds.size.x / self.slots.len() as f32;
        Some(
            Rect {
                at: self.bounds.at + vec2(width * i as f32, 0.),
                size: vec2(width, self.bounds.size.y),
            }
            .inset(1.),
        )
    }
    fn under(&self, cursor: Vec2) -> Option<usize> {
        (0..self.slots.len()).find(|&i| self.bounds_of(i).unwrap().contains(cursor))
    }
    pub fn pick(&self, cursor: Vec2) -> Pick<&A> {
        if !self.bounds.contains(cursor) {
            return Pick::Outside;
        }
        let Some(index) = self.under(cursor) else {
            return Pick::Gap;
        };
        let slot = &self.slots[index];
        if !slot.enabled {
            Pick::Disabled(&slot.action)
        } else if self.now < slot.available_at {
            Pick::Cooling(&slot.action, slot.available_at.saturating_sub(self.now))
        } else {
            Pick::Ready(&slot.action)
        }
    }
    pub fn hit(&self, cursor: Vec2) -> Option<&A> {
        if let Pick::Ready(a) = self.pick(cursor) {
            Some(a)
        } else {
            None
        }
    }
    pub fn draw(&self, ui: &mut Overlay, theme: &Theme, cursor: Option<Vec2>) {
        self.draw_in(ui, theme, cursor, self.bounds)
    }
    pub fn draw_in(&self, ui: &mut Overlay, theme: &Theme, cursor: Option<Vec2>, panel: Rect) {
        let hover = cursor.and_then(|p| self.under(p));
        if let Some(style) = ui.buttons {
            for (i, slot) in self.slots.iter().enumerate() {
                let b = self.bounds_of(i).unwrap();
                let remaining = slot.available_at.saturating_sub(self.now).max(0);
                let ready = slot.enabled && remaining == 0;
                let state = State::of(b, cursor, ui.pressed, ready);
                let shift = if state == State::Pressed { 1. } else { 0. };
                style.draw(ui, b, state);
                ui.label(
                    b.at + vec2(7., 17. + shift),
                    slot.key,
                    theme.small,
                    theme.accent,
                );
                let text = theme.small.fit(slot.title, (b.size.x - 12.).max(0.));
                theme.center(
                    ui,
                    b.center() + vec2(0., 12. + shift),
                    &text,
                    theme.small,
                    style.face(state).text,
                );
                if remaining > 0 {
                    let tenths = remaining / 100 + i64::from(remaining % 100 != 0);
                    theme.right(
                        ui,
                        b.at + vec2(b.size.x - 6., 17.),
                        &format!("{}.{:01}s", tenths / 10, tenths % 10),
                        theme.small,
                        theme.muted,
                    );
                }
            }
            if let (Some(p), Some(i)) = (cursor, hover) {
                let slot = &self.slots[i];
                theme.tooltip_around(ui, p, panel, slot.title, slot.hint)
            }
            return;
        }
        for (i, slot) in self.slots.iter().enumerate() {
            let b = self.bounds_of(i).unwrap();
            let remaining = slot.available_at.saturating_sub(self.now).max(0);
            let ready = slot.enabled && remaining == 0;
            let color = if ready { theme.text } else { theme.muted };
            b.paint(
                ui,
                if hover == Some(i) {
                    theme.raised
                } else {
                    theme.surface
                },
                0.96,
            );
            b.stroke(
                ui,
                if hover == Some(i) {
                    theme.accent
                } else {
                    theme.border
                },
                1.,
            );
            ui.label(b.at + vec2(7., 17.), slot.key, theme.small, theme.accent);
            let text = theme.small.fit(slot.title, (b.size.x - 12.).max(0.));
            theme.center(ui, b.center() + vec2(0., 12.), &text, theme.small, color);
            if remaining > 0 {
                let tenths = remaining / 100 + i64::from(remaining % 100 != 0);
                theme.right(
                    ui,
                    b.at + vec2(b.size.x - 6., 17.),
                    &format!("{}.{:01}s", tenths / 10, tenths % 10),
                    theme.small,
                    theme.muted,
                );
            }
        }
        if let (Some(p), Some(i)) = (cursor, hover) {
            let slot = &self.slots[i];
            theme.tooltip_around(ui, p, panel, slot.title, slot.hint)
        }
    }
}
#[test]
fn availability_and_hit_testing_use_the_same_clock() {
    let slots = [
        Slot {
            action: 1,
            key: "1",
            title: "Lift",
            hint: "",
            available_at: 81,
            enabled: true,
        },
        Slot {
            action: 2,
            key: "2",
            title: "Set",
            hint: "",
            available_at: 0,
            enabled: false,
        },
    ];
    let mut bar = Strip {
        bounds: Rect::new(0., 0., 300., 50.),
        slots: &slots,
        now: 80,
    };
    let first = bar.bounds_of(0).unwrap().center();
    assert_eq!(bar.hit(first), None);
    assert_eq!(bar.pick(first), Pick::Cooling(&1, 1));
    assert_eq!(bar.pick(vec2(150., 25.)), Pick::Gap);
    assert_eq!(bar.pick(vec2(-1., 25.)), Pick::Outside);
    assert_eq!(
        bar.pick(bar.bounds_of(1).unwrap().center()),
        Pick::Disabled(&2)
    );
    bar.now = 81;
    assert_eq!(bar.hit(first), Some(&1));
    assert_eq!(bar.hit(vec2(150., 25.)), None);
    assert_eq!(bar.hit(bar.bounds_of(1).unwrap().center()), None);
    assert_eq!(bar.bounds_of(2), None);
}
