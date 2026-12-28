//! Draw and pick an existing logical overlay in a panel.
use super::*;
use crate::widgets::Rect;

fn scale(base: Rect, target: Rect) -> Option<Vec2> {
    let ratio = target.size / base.size;
    ([base, target]
        .iter()
        .all(|r| r.at.is_finite() && r.size.min_element() > 0. && (r.at + r.size).is_finite())
        && ratio.is_finite()
        && ratio.min_element() > 0.)
        .then_some(ratio)
}
impl Overlay {
    /// Invert in_rect in parent logical units. The right and bottom edges are excluded.
    pub fn pointer_in_rect(base: Rect, target: Rect, pointer: Vec2) -> Option<Vec2> {
        let scale = scale(base, target)?;
        target
            .contains(pointer)
            .then(|| base.at + (pointer - target.at) / scale)
    }
    /// Preserve local glyph density, transform nested scissors and restore the parent clip.
    pub fn in_rect(&mut self, base: Rect, target: Rect, paint: impl FnOnce(&mut Self)) {
        let Some(scale) = scale(base, target) else {
            return;
        };
        let layout = self.layout;
        let board = self.board_scale;
        let size = (base.at + base.size).max(Vec2::ONE);
        let start = self.vertices.len();
        let parent = std::mem::take(&mut self.clips);
        self.board_scale = Vec2::ONE;
        self.layout = Layout {
            size,
            pixels_per_unit: layout.pixels_per_unit * scale.min_element(),
        };
        paint(self);
        self.layout = layout;
        self.board_scale = board;
        let local = std::mem::replace(&mut self.clips, parent);
        if start == self.vertices.len() {
            return;
        }
        let map = |uv: Vec2| (target.at + (uv * size - base.at) * scale) / layout.size;
        for v in &mut self.vertices[start..] {
            let uv = Vec2::new(v[0], -v[1]) * 0.5 + 0.5;
            let ndc = map(uv) * 2. - 1.;
            v[0] = ndc.x;
            v[1] = -ndc.y;
        }
        let prev = self.clips.last().map_or((Vec2::ZERO, Vec2::ONE), |c| c.1);
        let frame = |uv: Vec2| (uv - 0.5) * board + 0.5;
        let lo = prev.0.max(frame(target.at / layout.size));
        let hi = prev.1.min(frame((target.at + target.size) / layout.size));
        self.set_clip_at(start, (lo, hi));
        for (index, (a, b)) in local {
            self.set_clip_at(index, (frame(map(a)).max(lo), frame(map(b)).min(hi)));
        }
        self.set_clip(prev);
    }
}

#[test]
fn button_pixels_map_back_to_local_sheet() {
    use crate::widgets::Control;
    let base = Rect::new(0., 0., 1008., 630.);
    let action = Control {
        bounds: Rect::new(300., 200., 150., 80.),
        action: 42,
    };
    for scale in [0.5, 1., 2.] {
        let mut ui = Overlay::scaled(Mat4::IDENTITY, 1600, 1000, scale);
        let l = ui.layout();
        let target = Rect {
            at: l.size * 0.05,
            size: base.size * 0.56,
        };
        ui.in_rect(base, target, |panel| {
            action.bounds.paint(panel, [1., 0., 0.], 1.);
            panel.text(action.bounds.at + Vec2::new(8., 26.), "Open", [1.; 3]);
        });
        assert_eq!(ui.layout(), l);
        let mut image = image::RgbaImage::new(1600, 1000);
        ui.rasterize(&mut image, &[], &Default::default());
        let pixel = l
            .physical(target.at + action.bounds.center() * 0.56)
            .round();
        assert!(image.get_pixel(pixel.x as u32, pixel.y as u32)[0] > 230);
        let point = Overlay::pointer_in_rect(base, target, l.pixel(pixel)).unwrap();
        assert_eq!(Control::hit(&[action], point), Some(42));
        assert!(Overlay::pointer_in_rect(base, target, target.at + target.size).is_none());
    }
}
#[test]
fn nested_clips_preserve_parent_and_nonzero_origins() {
    let mut ui = Overlay::for_frame(Mat4::IDENTITY, 1008, 630);
    let size = ui.layout().size;
    ui.clip(Vec2::ZERO, size * 0.75);
    let base = Rect::new(10., 20., 100., 100.);
    let target = Rect {
        at: size * 0.2,
        size: size * 0.6,
    };
    ui.in_rect(base, target, |panel| {
        panel.clip(base.at + base.size * 0.5, base.at + base.size);
        panel.rect(base.at, base.size, [1.; 3], 1.);
    });
    let bounds = ui.clips[0].1;
    assert!(bounds.0.distance(Vec2::splat(0.5)) < 1e-5);
    assert!(bounds.1.distance(Vec2::splat(0.75)) < 1e-5);
    assert_eq!(ui.clips.last().unwrap().0, 6);
    assert_eq!(ui.clips.last().unwrap().1.0, Vec2::ZERO);
}
