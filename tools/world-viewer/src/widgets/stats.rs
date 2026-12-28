//! Read-only stat tables with selection, relative or absolute progress,
//! and a public inspection tree shared with pointer navigation.
use super::{
    collection::{Collection, Page, Rows},
    *,
};
#[derive(Clone, Debug, serde::Serialize)]
pub struct Stat {
    pub id: String,
    pub label: String,
    pub value: String,
    pub detail: String,
    pub progress: Option<[u64; 2]>,
}
impl Stat {
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        value: impl ToString,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            value: value.to_string(),
            detail: detail.into(),
            progress: None,
        }
    }
    pub fn progress(mut self, current: u64, cap: Option<u64>) -> Self {
        self.progress = cap.filter(|&v| v > 0).map(|v| [current, v]);
        self
    }
}
#[derive(Default)]
pub struct Table<const N: usize> {
    data: Collection<Stat, N>,
}
impl<const N: usize> Table<N> {
    pub fn update(&mut self, rows: Vec<Stat>) {
        self.data.replace(rows, |_| true, |a, b| a.id == b.id);
    }
    pub fn current(&self) -> Option<&Stat> {
        self.data.current()
    }
    pub fn move_by(&mut self, delta: isize) {
        self.data
            .select(self.data.selected().saturating_add_signed(delta));
    }
    pub fn click(&mut self, layout: Rows, p: Vec2) -> bool {
        if let Some(i) = self.data.hit(layout, p) {
            self.data.select(i);
            true
        } else {
            false
        }
    }
    pub fn inspect(&self, layout: Rows) -> Page<Stat> {
        self.data.inspect(layout, Clone::clone)
    }
    pub fn visible_count(&self) -> usize {
        self.data.range().len()
    }
    pub fn pages(&self) -> (usize, usize) {
        (
            if self.data.is_empty() {
                0
            } else {
                self.data.page() + 1
            },
            self.data.pages(),
        )
    }
    pub fn draw(&self, ui: &mut Overlay, theme: &Theme, layout: Rows, cursor: Option<Vec2>) {
        if let Some(style) = ui.buttons {
            for (slot, (index, row)) in self.data.items().enumerate() {
                let b = layout.bounds(slot);
                let selected = self.data.selected() == index;
                let hovered = cursor.is_some_and(|p| b.contains(p));
                let state = if hovered && ui.pressed {
                    State::Pressed
                } else if selected || hovered {
                    State::Hover
                } else {
                    State::Normal
                };
                let shift = if state == State::Pressed { 1. } else { 0. };
                style.draw(ui, b, state);
                if selected {
                    ui.rect(b.at, vec2(3., b.size.y), theme.accent, 1.);
                }
                let color = style.face(state).text;
                let width = (b.size.x - 32.).max(0.);
                let max_value = width * 0.42;
                let y = b.center().y + 5. + shift;
                let value = theme.small.fit(&row.value, max_value);
                let text = theme.small.fit(
                    &row.label,
                    (width - theme.small.width(&value) - 10.).max(0.),
                );
                ui.label(vec2(b.at.x + 12., y), &text, theme.small, color);
                theme.right(
                    ui,
                    vec2(b.at.x + b.size.x - 12., y),
                    &value,
                    theme.small,
                    color,
                );
                if let Some([n, cap]) = row.progress {
                    let f = (n as f64 / cap as f64).min(1.) as f32;
                    let at = b.at + vec2(12., b.size.y - 3.);
                    let size = vec2((b.size.x - 24.).max(0.), 2.);
                    ui.rect(at, size, theme.surface, 1.);
                    ui.rect(at, size * vec2(f, 1.), theme.positive, 1.);
                }
            }
            return;
        }
        for (slot, (index, row)) in self.data.items().enumerate() {
            let b = layout.bounds(slot);
            let selected = self.data.selected() == index;
            let hovered = cursor.is_some_and(|p| b.contains(p));
            b.paint(
                ui,
                theme.raised,
                if selected || hovered {
                    1.
                } else if index % 2 == 0 {
                    0.62
                } else {
                    0.32
                },
            );
            if selected {
                ui.rect(b.at, vec2(3., b.size.y), theme.accent, 1.);
            }
            let color = if selected || hovered {
                theme.accent
            } else {
                theme.text
            };
            let width = (b.size.x - 32.).max(0.);
            let max_value = width * 0.42;
            let y = b.center().y + 5.;
            let value = theme.small.fit(&row.value, max_value);
            let text = theme.small.fit(
                &row.label,
                (width - theme.small.width(&value) - 10.).max(0.),
            );
            ui.label(vec2(b.at.x + 12., y), &text, theme.small, color);
            theme.right(
                ui,
                vec2(b.at.x + b.size.x - 12., y),
                &value,
                theme.small,
                color,
            );
            if let Some([n, cap]) = row.progress {
                let f = (n as f64 / cap as f64).min(1.) as f32;
                let at = b.at + vec2(12., b.size.y - 3.);
                let size = vec2((b.size.x - 24.).max(0.), 2.);
                ui.rect(at, size, theme.surface, 1.);
                ui.rect(at, size * vec2(f, 1.), theme.positive, 1.);
            }
        }
    }
}
#[test]
fn progress_updates_keep_selected_stat_and_hit_order() {
    let rows = Rows {
        first: Rect::new(0., 0., 180., 30.),
        gap: 3.,
    };
    let stat =
        |n: i32| Stat::new(format!("stat-{n}"), "Rank", n, "Description").progress(5, Some(10));
    let mut t = Table::<2>::default();
    assert_eq!(t.pages(), (0, 0));
    t.update((0..5).map(stat).collect());
    t.move_by(2);
    assert!(!t.click(rows, vec2(10., 31.)));
    assert!(t.click(rows, vec2(10., 40.)));
    assert_eq!(t.current().unwrap().id, "stat-3");
    t.update((0..5).rev().map(stat).collect());
    let view = t.inspect(rows);
    assert_eq!((view.number, view.pages), (1, 3));
    assert!(view.rows[1].selected);
    assert_eq!(view.rows[1].item.progress, Some([5, 10]));
    assert_eq!(stat(1).progress(0, Some(0)).progress, None);
}
