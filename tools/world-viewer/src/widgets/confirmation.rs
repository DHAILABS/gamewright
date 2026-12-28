//! Review one exact action. A modal owns all pointer input until dismissed.
//! Callers supply press edges and clear the review when their snapshot changes.
use super::*;

pub struct Confirmation<T>(Option<T>);
impl<T> Default for Confirmation<T> {
    fn default() -> Self {
        Self(None)
    }
}
impl<T> Confirmation<T> {
    pub fn review(&mut self, action: T) -> bool {
        if self.0.is_some() {
            return false;
        }
        self.0 = Some(action);
        true
    }
    pub fn current(&self) -> Option<&T> {
        self.0.as_ref()
    }
    pub fn cancel(&mut self) {
        self.0 = None;
    }
    /// Recheck against authoritative state and consume even if stale.
    pub fn accept(&mut self, valid: impl FnOnce(&T) -> bool) -> Option<T> {
        self.0.take().filter(valid)
    }
}
#[derive(Debug, PartialEq, Eq)]
pub enum Decision {
    Cancel,
    Accept,
}
#[derive(Clone, Copy)]
pub struct Dialog {
    pub bounds: Rect,
}
impl Dialog {
    pub fn buttons(self) -> [Rect; 2] {
        let b = self.bounds.inset(20.);
        let w = (b.size.x - 14.) / 2.;
        let y = b.at.y + b.size.y - 40.;
        [
            Rect::new(b.at.x, y, w, 40.),
            Rect::new(b.at.x + w + 14., y, w, 40.),
        ]
    }
    pub fn hit(self, p: Vec2) -> Option<Decision> {
        let [back, yes] = self.buttons();
        if back.contains(p) {
            Some(Decision::Cancel)
        } else if yes.contains(p) {
            Some(Decision::Accept)
        } else {
            None
        }
    }
    pub fn draw(
        self,
        ui: &mut Overlay,
        theme: &Theme,
        cursor: Option<Vec2>,
        title: &str,
        detail: &str,
        labels: [&str; 2],
    ) {
        let b = self.bounds;
        theme.frame(ui, b);
        let width = b.size.x - 42.;
        let at = vec2(b.center().x, b.at.y);
        theme.center(
            ui,
            at + Vec2::Y * 42.,
            &theme.heading.fit(title, width),
            theme.heading,
            theme.accent,
        );
        theme.center(
            ui,
            at + Vec2::Y * 79.,
            &theme.small.fit(detail, width),
            theme.small,
            theme.text,
        );
        for (rect, title) in self.buttons().into_iter().zip(labels) {
            theme.key(
                ui,
                rect,
                &theme.small.fit(title, rect.size.x - 12.),
                cursor.is_some_and(|p| rect.contains(p)),
            );
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reviews_are_exclusive_and_single_use() {
        let mut review = Confirmation::default();
        assert!(review.review(4));
        assert!(!review.review(5));
        assert_eq!(review.accept(|x| *x == 4), Some(4));
        assert!(review.accept(|_| true).is_none());
        review.review(6);
        assert!(review.accept(|x| *x == 5).is_none());
        assert!(review.current().is_none());
        review.review(7);
        review.cancel();
        assert!(review.accept(|_| true).is_none());
    }
    #[test]
    fn translated_buttons_share_layout_with_pointer() {
        let d = Dialog {
            bounds: Rect::new(100., 250., 420., 180.),
        };
        let [back, yes] = d.buttons();
        assert_eq!(d.hit(back.center()), Some(Decision::Cancel));
        assert_eq!(d.hit(yes.center()), Some(Decision::Accept));
        assert_eq!(d.hit(back.center().lerp(yes.center(), 0.5)), None);
        assert_eq!(d.hit(Vec2::ZERO), None);
    }
}
