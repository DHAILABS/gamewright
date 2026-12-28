//! Full-window UI coordinates. Offsets are measured from corresponding
//! points on the viewport and the panel (negative goes left or up).
use super::Rect;
use glam::{Vec2, vec2};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub size: Vec2,
    pub pixels_per_unit: f32,
}
impl Layout {
    pub fn new(width: u32, height: u32, scale: f32) -> Self {
        let h = height.max(1) as f32;
        let scale = if scale.is_finite() {
            scale.clamp(0.5, 2.)
        } else {
            1.
        };
        let pixels_per_unit = h * scale / 1080.;
        Self {
            size: vec2(width.max(1) as f32, h) / pixels_per_unit,
            pixels_per_unit,
        }
    }
    pub fn pixel(self, point: Vec2) -> Vec2 {
        point / self.pixels_per_unit
    }
    pub fn physical(self, p: Vec2) -> Vec2 {
        p * self.pixels_per_unit
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    #[default]
    TopLeft,
    Top,
    TopRight,
    Left,
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}
impl Anchor {
    pub const ALL: [Self; 9] = [
        Self::TopLeft,
        Self::Top,
        Self::TopRight,
        Self::Left,
        Self::Center,
        Self::Right,
        Self::BottomLeft,
        Self::Bottom,
        Self::BottomRight,
    ];
    pub fn fraction(self) -> Vec2 {
        let i = self as usize;
        vec2((i % 3) as f32, (i / 3) as f32) * 0.5
    }
}
/// Each edge is a fraction of the parent plus a signed design-unit offset.
/// Coincident fractions make a fixed-size child. Separated fractions stretch it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Anchors {
    pub min: Vec2,
    pub max: Vec2,
    pub offset_min: Vec2,
    pub offset_max: Vec2,
}
impl Anchors {
    pub fn rect(self, parent: Rect) -> Rect {
        let start = parent.size * self.min + self.offset_min;
        let end = parent.size * self.max + self.offset_max;
        Rect {
            at: parent.at + start,
            size: (end - start).max(Vec2::ZERO),
        }
    }
}

/// Align a point on a child to a point on another rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Dock {
    pub target: Anchor,
    pub own: Anchor,
    pub offset: Vec2,
}
impl Dock {
    pub const fn new(target: Anchor, own: Anchor, offset: Vec2) -> Self {
        Self {
            target,
            own,
            offset,
        }
    }
    pub fn anchors(self, size: Vec2) -> Anchors {
        let point = self.target.fraction();
        let start = self.offset - size * self.own.fraction();
        Anchors {
            min: point,
            max: point,
            offset_min: start,
            offset_max: start + size,
        }
    }
    /// Mirror both attachment points and the gap on an overflowing axis
    /// if that reduces overflow, then clamp. Oversized children start at zero.
    pub fn rect(self, layout: Layout, parent: Rect, size: Vec2) -> Rect {
        let mut at = self.anchors(size).rect(parent).at;
        let opposite = parent.at * 2. + parent.size - size - at;
        let limit = (layout.size - size).max(Vec2::ZERO);
        for axis in 0..2 {
            let hi = limit[axis];
            let overflow = |p: f32| (p - p.clamp(0., hi)).abs();
            if overflow(opposite[axis]) < overflow(at[axis]) {
                at[axis] = opposite[axis];
            }
        }
        Rect {
            at: at.clamp(Vec2::ZERO, limit),
            size,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub anchor: Anchor,
    pub offset: Vec2,
}
impl Place {
    pub const fn new(anchor: Anchor, offset: Vec2) -> Self {
        Self { anchor, offset }
    }
    pub fn rect(self, layout: Layout, size: Vec2) -> Rect {
        self.inside(
            Rect {
                at: Vec2::ZERO,
                size: layout.size,
            },
            size,
        )
    }
    pub fn inside(self, parent: Rect, size: Vec2) -> Rect {
        let at = Dock::new(self.anchor, self.anchor, self.offset)
            .anchors(size)
            .rect(parent)
            .at;
        Rect { at, size }
    }
    /// Vertical siblings aligned as a group. Bottom anchors grow upward.
    /// When the group exceeds the viewport, preserve gaps and let it overflow.
    pub fn stack(self, layout: Layout, sizes: &[Vec2], gap: f32) -> Vec<Rect> {
        let gap = gap.max(0.);
        let height =
            sizes.iter().map(|s| s.y).sum::<f32>() + gap * sizes.len().saturating_sub(1) as f32;
        let align = self.anchor.fraction();
        let upwards = align.y == 1.;
        let mut edge = (layout.size.y - height) * align.y + self.offset.y;
        if upwards {
            edge += height;
        }
        sizes
            .iter()
            .map(|&size| {
                let x = (layout.size.x - size.x) * align.x + self.offset.x;
                let y = if upwards { edge - size.y } else { edge };
                edge += if upwards {
                    -(size.y + gap)
                } else {
                    size.y + gap
                };
                Rect {
                    at: vec2(x, y),
                    size,
                }
            })
            .collect()
    }
    pub fn nearest(layout: Layout, rect: Rect) -> Self {
        let span = layout.size - rect.size;
        let anchor = Anchor::ALL
            .into_iter()
            .min_by(|a, b| {
                let distance = |anchor: Anchor| rect.at.distance_squared(span * anchor.fraction());
                distance(*a).total_cmp(&distance(*b))
            })
            .unwrap();
        Self::new(anchor, rect.at - span * anchor.fraction())
    }
}
#[derive(Clone, Debug)]
struct Grab {
    pointer: Vec2,
    delta: Vec2,
    start: Place,
    dock: Option<Dock>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Movable {
    pub place: Place,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dock: Option<Dock>,
    #[serde(skip)]
    parent: Option<Rect>,
    #[serde(skip)]
    grab: Option<Grab>,
}
impl Movable {
    pub const fn new(place: Place) -> Self {
        Self {
            place,
            dock: None,
            parent: None,
            grab: None,
        }
    }
    /// Establish a relationship once. The game retains the reference to the parent.
    pub fn dock(&mut self, dock: Dock, parent: Rect) {
        self.grab = None;
        self.dock = Some(dock);
        self.parent = Some(parent);
    }
    /// Refresh the resolved parent after loading or reflow. Does not re-dock a dragged panel.
    pub fn set_parent(&mut self, parent: Rect) {
        self.parent = Some(parent);
    }
    pub fn docking(&self) -> Option<Dock> {
        self.dock
    }
    fn clamp(layout: Layout, size: Vec2, title_height: f32, at: Vec2) -> Rect {
        let title = vec2(size.x, title_height.clamp(0., size.y.max(0.)));
        Rect {
            at: at
                .max(Vec2::ZERO)
                .min((layout.size - title).max(Vec2::ZERO)),
            size,
        }
    }
    /// Clamp only the title. Panels wider than the viewport align to the left.
    pub fn rect(&self, layout: Layout, size: Vec2, title_height: f32) -> Rect {
        if let (Some(dock), Some(parent)) = (self.dock, self.parent) {
            return dock.rect(layout, parent, size);
        }
        Self::clamp(layout, size, title_height, self.place.rect(layout, size).at)
    }
    pub fn pressing_title(&self, layout: Layout, size: Vec2, title_height: f32, p: Vec2) -> bool {
        let rect = self.rect(layout, size, title_height);
        rect.contains(p) && p.y < rect.at.y + title_height
    }
    /// True captures this pointer. Do not forward it to the world.
    pub fn press(&mut self, layout: Layout, size: Vec2, title_height: f32, p: Vec2) -> bool {
        if self.dragging() {
            return true;
        }
        if !self.pressing_title(layout, size, title_height, p) {
            return false;
        }
        self.grab = Some(Grab {
            pointer: p,
            delta: p - self.rect(layout, size, title_height).at,
            start: self.place,
            dock: self.dock,
        });
        true
    }
    pub fn drag(&mut self, layout: Layout, size: Vec2, title_height: f32, p: Vec2) -> bool {
        let Some(grab) = &self.grab else {
            return false;
        };
        if p.is_finite() && (self.dock.is_none() || p != grab.pointer) {
            self.dock = None;
            self.place = Place::nearest(
                layout,
                Self::clamp(layout, size, title_height, p - grab.delta),
            );
        }
        true
    }
    pub fn dragging(&self) -> bool {
        self.grab.is_some()
    }
    pub fn release(&mut self) -> Option<Place> {
        self.grab.take().map(|_| self.place)
    }
    pub fn cancel(&mut self) {
        if let Some(grab) = self.grab.take() {
            self.dock = grab.dock;
            self.place = grab.start
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const WINDOWS: [(u32, u32); 4] = [(1024, 640), (1920, 1200), (3440, 1440), (3840, 2160)];
    #[test]
    fn anchors_drag_and_restore() {
        let size = vec2(240., 170.);
        for (w, h) in WINDOWS {
            for scale in [0.5, 1., 2.] {
                let l = Layout::new(w, h, scale);
                for anchor in Anchor::ALL {
                    let offset = (Vec2::ONE - anchor.fraction() * 2.) * 8.;
                    let rect = Place::new(anchor, offset).rect(l, size);
                    assert!(
                        rect.at.cmpge(Vec2::ZERO).all() && (rect.at + size).cmple(l.size).all()
                    );
                    let a = anchor.fraction();
                    assert!(
                        (l.physical(rect.at + size * a - offset) - vec2(w as f32, h as f32) * a)
                            .length()
                            < 0.001
                    );
                }
                let mut m = Movable::new(Place::default());
                assert!(!m.press(l, size, 24., vec2(3., 42.)));
                assert!(m.press(l, size, 24., vec2(9., 7.)));
                assert!(m.drag(l, size, 24., l.size - size - vec2(10., 20.) + vec2(9., 7.)));
                let p = m.release().unwrap();
                assert_eq!(p.anchor, Anchor::BottomRight);
                let saved = serde_json::to_string(&p).unwrap();
                let mut restored = Movable::new(serde_json::from_str(&saved).unwrap());
                let l = Layout::new(1920, 1080, 1.);
                let r = restored.rect(l, size, 24.);
                assert!((l.size - size - r.at - vec2(10., 20.)).length() < 0.001);
                restored.press(l, size, 24., r.at);
                restored.drag(l, size, 24., vec2(-22., 9999.));
                assert_eq!(restored.rect(l, size, 24.).at, vec2(0., 1056.));
                restored.cancel();
                assert_eq!(restored.place, p);
            }
        }
    }
    #[test]
    fn fractional_children_and_stacks_follow_parent() {
        for (w, h) in WINDOWS.into_iter().chain([(1280, 720), (1911, 1184)]) {
            for scale in [0.5, 2.] {
                let l = Layout::new(w, h, scale);
                let place = Place::new(Anchor::TopRight, vec2(-12., 10.));
                let sizes = [vec2(185., 55.), vec2(242., 94.), vec2(153., 72.)];
                let panels = place.stack(l, &sizes, 7.);
                assert_eq!(panels[0], place.rect(l, sizes[0]));
                for pair in panels.windows(2) {
                    assert_eq!(pair[1].at.y, pair[0].at.y + pair[0].size.y + 7.);
                    assert_eq!(pair[1].at.x + pair[1].size.x, l.size.x - 12.);
                }
                let up = Place::new(Anchor::BottomRight, vec2(-12., -10.)).stack(l, &sizes, 7.);
                assert_eq!(up[1].at.y + up[1].size.y + 7., up[0].at.y);
                assert!(place.stack(l, &[], 7.).is_empty());
                let row = Anchors {
                    min: vec2(0., 0.5),
                    max: vec2(1., 0.5),
                    offset_min: vec2(8., -10.),
                    offset_max: vec2(-8., 10.),
                };
                let row: Anchors =
                    serde_json::from_str(&serde_json::to_string(&row).unwrap()).unwrap();
                for parent in panels {
                    let r = row.rect(parent);
                    assert_eq!(r.center(), parent.center());
                    assert_eq!(r.size, vec2(parent.size.x - 16., 20.));
                    let button = Place::new(Anchor::TopRight, vec2(-4., 5.))
                        .inside(parent, Vec2::splat(20.));
                    assert_eq!(button.at, parent.at + vec2(parent.size.x - 24., 5.));
                }
            }
        }
    }

    #[test]
    fn popup_flips_clamps_and_undocks_only_on_drag() {
        for (w, h) in WINDOWS.into_iter().chain([(1280, 720), (1911, 1184)]) {
            for scale in [0.5, 2.] {
                let l = Layout::new(w, h, scale);
                let dock = Dock::new(Anchor::TopRight, Anchor::TopLeft, vec2(8., 0.));
                let size = vec2(170., 96.);
                let parent = Rect::new(20., 24., 94., 28.);
                let right = dock.rect(l, parent, size);
                assert_eq!(right.at, vec2(122., 24.));
                let edge = Rect {
                    at: l.size - parent.size,
                    ..parent
                };
                assert_eq!(
                    dock.rect(l, edge, size).at,
                    vec2(edge.at.x - 178., l.size.y - 96.)
                );
                let below = Dock::new(Anchor::Bottom, Anchor::Top, vec2(0., 6.));
                assert_eq!(below.rect(l, edge, size).at.y, edge.at.y - 102.);
                assert_eq!(dock.rect(l, edge, l.size * 2.).at, Vec2::ZERO);
                let mut m = Movable::new(Place::default());
                m.dock(dock, parent);
                let mut m: Movable =
                    serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
                m.set_parent(parent);
                assert_eq!(m.rect(l, size, 25.), right);
                let point = right.at + vec2(3., 8.);
                assert!(!m.press(l, size, 25., point + vec2(0., 30.)));
                assert!(m.press(l, size, 25., point));
                m.drag(l, size, 25., point);
                m.release();
                assert_eq!(m.docking(), Some(dock));
                m.press(l, size, 25., point);
                m.drag(l, size, 25., point + Vec2::splat(40.));
                assert!(m.docking().is_none());
                m.set_parent(edge);
                m.cancel();
                assert_eq!(m.rect(l, size, 25.), dock.rect(l, edge, size));
                m.set_parent(parent);
                m.press(l, size, 25., point);
                m.drag(l, size, 25., point + Vec2::splat(40.));
                let saved = m.release().unwrap();
                m.set_parent(edge);
                assert_eq!(m.rect(l, size, 25.), saved.rect(l, size));
                assert_eq!(m.rect(l, size, 25.).at, right.at + Vec2::splat(40.));
            }
        }
    }
}
