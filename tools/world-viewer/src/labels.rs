//! Priority placement for projected HUD labels in logical overlay pixels.
//! Stable input order breaks ties. Geometry occlusion remains a caller decision.
use crate::{overlay::Overlay, widgets::Rect};
use glam::{Vec2, Vec3, vec2};

#[derive(Debug, PartialEq)]
pub struct Label<T> {
    pub item: T,
    pub anchor: Vec2,
    pub bounds: Rect,
}

struct Request<T> {
    priority: i32,
    anchor: Vec2,
    size: Vec2,
    item: T,
}

pub struct Labels<T> {
    safe: Rect,
    clearance: f32,
    reserved: Vec<Rect>,
    requests: Vec<Request<T>>,
}

fn overlaps(a: Rect, b: Rect) -> bool {
    a.at.cmplt(b.at + b.size).all() && b.at.cmplt(a.at + a.size).all()
}

impl<T> Labels<T> {
    pub fn new(safe: Rect) -> Self {
        Self {
            safe,
            clearance: 14.,
            reserved: Vec::new(),
            requests: Vec::new(),
        }
    }
    /// Minimum gap between the anchor centre and a label, in logical pixels.
    pub fn clearance(&mut self, pixels: f32) {
        self.clearance = pixels.max(10.);
    }
    pub fn reserve(&mut self, area: Rect) {
        self.reserved.push(area);
    }
    pub fn world(&mut self, ui: &Overlay, point: Vec3, size: Vec2, priority: i32, item: T) {
        if let Some(p) = ui.visible(point) {
            self.screen(p, size, priority, item)
        }
    }
    pub fn screen(&mut self, anchor: Vec2, size: Vec2, priority: i32, item: T) {
        if !self.safe.contains(anchor)
            || !size.is_finite()
            || size.min_element() <= 0.
            || size.cmpgt(self.safe.size).any()
        {
            return;
        }
        self.requests.push(Request {
            priority,
            anchor,
            size,
            item,
        })
    }
    /// Try above, below, then beside the anchor. A crowded point may have no label.
    /// Returned bounds can be used for hit-testing without another projection.
    pub fn place(mut self, limit: usize) -> Vec<Label<T>> {
        self.requests.sort_by_key(|r| std::cmp::Reverse(r.priority));
        let mut placed = Vec::new();
        for Request {
            anchor, size, item, ..
        } in self.requests
        {
            if placed.len() >= limit {
                break;
            }
            let margin = size * 0.5 + Vec2::splat(self.clearance);
            let offsets = [
                vec2(0., -margin.y),
                vec2(0., margin.y),
                vec2(margin.x, 0.),
                vec2(-margin.x, 0.),
            ];
            for offset in offsets {
                let at = (anchor + offset - size * 0.5)
                    .clamp(self.safe.at, self.safe.at + self.safe.size - size);
                let bounds = Rect { at, size };
                if bounds.inset(1. - self.clearance).contains(anchor)
                    || self
                        .reserved
                        .iter()
                        .any(|&r| overlaps(bounds.inset(-3.), r))
                {
                    continue;
                }
                self.reserved.push(bounds);
                placed.push(Label {
                    item,
                    anchor,
                    bounds,
                });
                break;
            }
        }
        placed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Mat4;
    #[test]
    fn large_markers_allow_labels_beyond_their_border() {
        let mut labels = Labels::new(Rect::new(0., 0., 300., 300.));
        labels.reserve(Rect::new(125., 125., 50., 50.));
        labels.clearance(30.);
        labels.screen(vec2(150., 150.), vec2(80., 25.), 1, ());
        let placed = labels.place(1);
        assert_eq!(placed[0].bounds.at, vec2(110., 95.));
    }
    #[test]
    fn camera_rejects_behind_near_far_and_outside() {
        let ui = Overlay::new(Mat4::perspective_rh(1., 1.6, 0.1, 100.));
        let mut labels = Labels::new(Rect::new(0., 0., 1008., 630.));
        for p in [
            Vec3::Z,
            -Vec3::Z * 0.03,
            -Vec3::Z * 200.,
            Vec3::new(5., 0., -1.),
            -Vec3::Z,
        ] {
            labels.world(&ui, p, vec2(100., 25.), 1, p)
        }
        let got = labels.place(12);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].item, -Vec3::Z);
        assert_eq!(got[0].anchor, vec2(504., 315.));
    }
    #[test]
    fn density_keeps_target_safe_and_clear_of_hud() {
        let layout = || {
            let mut labels = Labels::new(Rect::new(20., 20., 400., 220.));
            labels.reserve(Rect::new(20., 20., 400., 55.));
            for i in 0..2000 {
                labels.screen(vec2(185., 90.), vec2(85., 24.), i % 2, i)
            }
            labels.screen(vec2(184., 90.), vec2(130., 30.), 100, 2000);
            labels.screen(vec2(21., 239.), vec2(126., 22.), 50, 2001);
            labels.place(16)
        };
        let got = layout();
        assert_eq!(got, layout());
        assert_eq!(got[0].item, 2000);
        assert_eq!(got[1].item, 2001);
        for (i, m) in got.iter().enumerate() {
            assert!(m.bounds.at.y >= 75. && m.bounds.at.x >= 20.);
            assert!((m.bounds.at + m.bounds.size).cmple(vec2(420., 240.)).all());
            assert!(!got[..i].iter().any(|n| overlaps(n.bounds, m.bounds)));
        }
    }
}

/// Clickable bounds in painter order. Supply only final, visible labels.
/// Pointer capture survives a repaint only while the original target stays
/// under the press. Relative camera motion counts even with a locked cursor.
pub struct Targets<T> {
    regions: Vec<(Rect, T)>,
    pressed: Option<(T, Vec2, f32)>,
}
impl<T> Default for Targets<T> {
    fn default() -> Self {
        Self {
            regions: Vec::new(),
            pressed: None,
        }
    }
}
impl<T: Copy + Eq> Targets<T> {
    pub fn hit(&self, p: Vec2) -> Option<T> {
        self.regions
            .iter()
            .rev()
            .find(|(bounds, _)| bounds.contains(p))
            .map(|x| x.1)
    }
    pub fn update(&mut self, regions: impl IntoIterator<Item = (Rect, T)>) {
        self.regions.clear();
        self.regions.extend(regions);
        if let Some((id, p, _)) = self.pressed
            && self.hit(p) != Some(id)
        {
            self.cancel()
        }
    }
    pub fn press(&mut self, p: Option<Vec2>) {
        self.pressed = p.and_then(|p| self.hit(p).map(|id| (id, p, 0.)));
    }
    pub fn motion(&mut self, delta: Vec2) {
        if let Some((_, _, distance)) = &mut self.pressed {
            *distance += delta.length();
            if !distance.is_finite() || *distance > 4. {
                self.cancel()
            }
        }
    }
    pub fn cancel(&mut self) {
        self.pressed = None;
    }
    pub fn release(&mut self) -> Option<T> {
        self.pressed.take().map(|(id, _, _)| id)
    }
}
#[test]
fn click_tracks_presented_identity_and_rejects_camera_drags() {
    let mut targets = Targets::default();
    let area = Rect::new(20., 10., 120., 25.);
    let p = Some(area.center());
    targets.update([(area, 1), (area, 2)]);
    targets.press(p);
    targets.motion(Vec2::X);
    targets.update([(area, 2)]);
    assert_eq!(targets.release(), Some(2));
    assert_eq!(targets.release(), None);
    targets.press(p);
    targets.update([(area, 1)]);
    targets.update([(area, 2)]);
    assert_eq!(targets.release(), None);
    targets.press(p);
    targets.motion(3. * Vec2::X);
    targets.motion(-3. * Vec2::X);
    assert_eq!(targets.release(), None);
    targets.press(p);
    targets.update([]);
    assert_eq!(targets.release(), None);
}
