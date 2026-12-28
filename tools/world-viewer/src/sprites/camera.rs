//! A 2D camera in logical overlay units. An anchor of zero is fixed at the
//! viewport centre. Parallax changes camera translation only.
use super::{Region, Sprite};
use crate::overlay::Overlay;
use glam::{UVec2, Vec2};

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    centre: Vec2,
    half: Vec2,
    rot: Vec2,
    scale: f32,
    angle: f32,
}
impl Camera {
    pub fn new(viewport: Vec2, centre: Vec2, zoom: f32, angle: f32) -> Option<Self> {
        if !viewport.is_finite()
            || viewport.min_element() <= 0.
            || !centre.is_finite()
            || !angle.is_finite()
            || !zoom.is_finite()
            || zoom <= 0.
        {
            return None;
        }
        Some(Self {
            centre,
            half: viewport * 0.5,
            rot: Vec2::from_angle(-angle),
            scale: zoom,
            angle,
        })
    }
    /// Pass the result through project/unproject for a scrolling layer.
    pub fn layer(self, factor: Vec2, anchor: Vec2) -> Option<Self> {
        let centre = anchor + (self.centre - anchor) * factor;
        centre.is_finite().then_some(Self { centre, ..self })
    }
    pub fn project(self, p: Vec2) -> Vec2 {
        self.half + self.rot.rotate(p - self.centre) * self.scale
    }
    pub fn unproject(self, p: Vec2) -> Vec2 {
        self.centre + Vec2::new(self.rot.x, -self.rot.y).rotate(p - self.half) / self.scale
    }
    /// Pivot-aware viewport culling. Negative scales are supported.
    pub fn visible(self, sprite: Sprite) -> Option<Sprite> {
        let s = Sprite {
            position: self.project(sprite.position),
            size: sprite.size * self.scale,
            angle: sprite.angle - self.angle,
            ..sprite
        };
        if !s.valid() {
            return None;
        }
        let corners = [Vec2::ZERO, Vec2::X, Vec2::Y, Vec2::ONE].map(|v| s.point(v));
        let lo = corners.into_iter().reduce(Vec2::min)?;
        let hi = corners.into_iter().reduce(Vec2::max)?;
        (lo.cmplt(self.half * 2.).all() && hi.cmpgt(Vec2::ZERO).all()).then_some(s)
    }
    /// Preserve painter order while skipping off-screen quads.
    pub fn draw(self, overlay: &mut Overlay, items: impl IntoIterator<Item = Sprite>) -> usize {
        let mut n = 0;
        for sprite in items {
            if let Some(s) = self.visible(sprite) {
                overlay.draw_sprite(s);
                n += 1;
            }
        }
        n
    }
    /// Last painted nontransparent texel at a logical cursor position.
    pub fn pick(
        self,
        items: &[Sprite],
        layers: &[image::RgbaImage],
        at: Vec2,
        alpha: f32,
    ) -> Option<usize> {
        if !at.cmpge(Vec2::ZERO).all() || !at.cmplt(self.half * 2.).all() {
            return None;
        }
        let p = self.unproject(at);
        items.iter().rposition(|s| s.hit(p, layers, alpha))
    }
}

impl Region {
    /// A packed, nonuniform atlas rectangle. End texels are sampled at centres.
    pub fn rect(layer: u32, image: UVec2, origin: UVec2, size: UVec2) -> Option<Self> {
        if size.min_element() == 0 || size.cmpgt(image).any() || origin.cmpgt(image - size).any() {
            return None;
        }
        Some(Self {
            layer,
            start: (origin.as_vec2() + Vec2::splat(0.5)) / image.as_vec2(),
            extent: (size - UVec2::ONE).as_vec2() / image.as_vec2(),
        })
    }
}

#[test]
fn rotate_zoom_parallax_and_pick() {
    use glam::{Mat4, uvec2, vec2};
    let c = Camera::new(vec2(320., 180.), vec2(100., 200.), 2.2, 0.75).unwrap();
    let p = vec2(120., 203.);
    let background = c.layer(Vec2::splat(0.25), Vec2::ZERO).unwrap();
    assert_eq!(background.project(vec2(25., 50.)), vec2(160., 90.));
    let atlas = Region::rect(0, uvec2(32, 64), uvec2(10, 2), uvec2(12, 25)).unwrap();
    assert!(Region::rect(0, uvec2(32, 64), UVec2::MAX, UVec2::ONE).is_none());
    let sprite = Sprite::centered(atlas, p, vec2(-20., 32.));
    let target = c.project(p);
    assert!(c.unproject(target).distance(p) < 0.0001);
    let mut other = sprite;
    other.position.y += 150.;
    assert!(c.visible(other).is_none());
    let s = c.visible(sprite).unwrap();
    assert!(s.point(Vec2::Y).distance(c.project(sprite.point(Vec2::Y))) < 0.0001);
    let image = image::RgbaImage::from_pixel(32, 64, image::Rgba([255; 4]));
    assert_eq!(
        c.pick(&[sprite, sprite, other], &[image], target, 0.8),
        Some(1)
    );
    let mut o = Overlay::for_frame(Mat4::IDENTITY, 320, 180);
    assert_eq!(c.draw(&mut o, [sprite, other]), 1);
    assert_eq!(o.vertices().len(), 6);
}
