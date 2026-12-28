//! Sprite-sheet regions, time sampling and pivot transforms for the 2D overlay.
//! Screen coordinates grow down and positive angles turn clockwise.
mod camera;
pub use camera::Camera;
use crate::overlay::{Overlay, UV};
use glam::{UVec2, Vec2};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Region {
    layer: u32,
    start: Vec2,
    extent: Vec2,
}
impl Region {
    pub fn layer(layer: u32) -> Self {
        Self {
            layer,
            start: Vec2::ZERO,
            extent: Vec2::ONE,
        }
    }
    /// Row-major cell, sampling within the texel centres to prevent bleeding.
    pub fn cell(layer: u32, image: UVec2, grid: UVec2, index: u32) -> Option<Self> {
        if image.min_element() == 0
            || grid.min_element() == 0
            || image % grid != UVec2::ZERO
            || index >= grid.x.checked_mul(grid.y)?
        {
            return None;
        }
        let size = image / grid;
        let corner = UVec2::new(index % grid.x, index / grid.x) * size;
        Self::rect(layer,image,corner,size)
    }
    fn map(self, t: Vec2) -> Vec2 {
        self.start + self.extent * t
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Sprite {
    pub image: Region,
    pub position: Vec2,
    /// Negative dimensions mirror about the pivot.
    pub size: Vec2,
    pub pivot: Vec2,
    pub angle: f32,
    /// Linear RGB and opacity.
    pub tint: [f32; 4],
}
impl Sprite {
    pub fn centered(image: Region, position: Vec2, size: Vec2) -> Self {
        Self {
            image,
            position,
            size,
            pivot: Vec2::splat(0.5),
            angle: 0.,
            tint: [1.; 4],
        }
    }
    fn valid(&self) -> bool {
        self.position.is_finite()
            && self.pivot.is_finite()
            && self.size.is_finite()
            && self.size.abs().min_element() > 0.
            && self.angle.is_finite()
            && self.tint.iter().all(|v| v.is_finite())
            && self.tint[3] > 0.
    }
    pub fn point(self, unit: Vec2) -> Vec2 {
        self.position + Vec2::from_angle(self.angle).rotate((unit - self.pivot) * self.size)
    }
    /// Invert the same transform used by the renderer. Right and bottom
    /// edges are exclusive in local coordinates.
    pub fn pick(self, at: Vec2) -> Option<Vec2> {
        if !self.valid() {
            return None;
        }
        let local =
            Vec2::from_angle(-self.angle).rotate(at - self.position) / self.size + self.pivot;
        (local.cmpge(Vec2::ZERO).all() && local.cmplt(Vec2::ONE).all())
            .then(|| self.image.map(local))
    }
    pub fn hit(self, at: Vec2, layers: &[image::RgbaImage], threshold: f32) -> bool {
        let Some(uv) = self.pick(at) else {
            return false;
        };
        let Some(img) = layers.get(self.image.layer as usize) else {
            return false;
        };
        img.get_pixel_checked(
            (uv.x * img.width() as f32) as u32,
            (uv.y * img.height() as f32) as u32,
        )
        .is_some_and(|p| p[3] as f32 * self.tint[3].min(1.) / 255. > threshold.max(0.))
    }
}
impl Overlay {
    pub fn draw_sprite(&mut self, sprite: Sprite) {
        if !sprite.valid() {
            return;
        }
        let [r, g, b, opacity] = sprite.tint;
        let rot = Vec2::from_angle(sprite.angle);
        let half = self.layout().size * 0.5;
        for [u, v] in UV {
            let unit = Vec2::new(u, v);
            let uv = self.art.map_uv(sprite.image.layer, sprite.image.map(unit));
            let p = (sprite.position + rot.rotate((unit - sprite.pivot) * sprite.size)) / half
                - Vec2::ONE;
            self.vertices.push([
                p.x,
                -p.y,
                -opacity.min(1.),
                r,
                g,
                b,
                uv.x,
                uv.y,
                sprite.image.layer as f32,
            ]);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Once,
    Loop,
    PingPong,
}
pub struct Clip {
    frames: Vec<Region>,
    interval: Duration,
    mode: Mode,
}
impl Clip {
    pub fn new(frames: Vec<Region>, interval: Duration, mode: Mode) -> Option<Self> {
        (!frames.is_empty() && !interval.is_zero()).then_some(Self {
            frames,
            interval,
            mode,
        })
    }
    pub fn at(&self, time: Duration) -> Region {
        let phase = time.as_nanos() / self.interval.as_nanos();
        let n = self.frames.len() as u128;
        let index = match self.mode {
            Mode::Once => phase.min(n - 1),
            Mode::Loop => phase % n,
            Mode::PingPong if n == 1 => 0,
            Mode::PingPong => {
                let period = 2 * (n - 1);
                let i = phase % period;
                i.min(period - i)
            }
        };
        self.frames[index as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transformed_pick_and_alpha() {
        let mut texture = image::RgbaImage::new(4, 2);
        texture.put_pixel(2, 0, image::Rgba([255; 4]));
        let layers = [texture];
        let image = Region::cell(0, UVec2::new(4, 2), UVec2::new(2, 1), 1).unwrap();
        for angle in [0., 0.47, 1.23, 2.7] {
            for w in [-100., 100.] {
                let mut sprite = Sprite::centered(image, Vec2::new(5., 13.), Vec2::new(w, 30.));
                sprite.angle = angle;
                sprite.pivot = Vec2::new(0.12, 0.96);
                sprite.tint[3] = 0.6;
                let at = sprite.point(Vec2::splat(0.1));
                assert!(sprite.hit(at, &layers, 0.5));
                assert!(!sprite.hit(at, &layers, 0.7));
                assert!(!sprite.hit(sprite.point(Vec2::splat(0.8)), &layers, 0.1));
                assert_eq!(sprite.pick(sprite.point(Vec2::splat(1.02))), None);
                assert_eq!(sprite.point(sprite.pivot), sprite.position);
            }
        }
    }
    #[test]
    fn frame_boundaries_and_invalid_grids() {
        for grid in [UVec2::ZERO, UVec2::new(3, 1), UVec2::new(1, 0)] {
            assert!(Region::cell(0, UVec2::splat(4), grid, 0).is_none());
        }
        let size = Duration::from_millis(125);
        let frames = (0..3).map(Region::layer).collect::<Vec<_>>();
        assert!(Clip::new(vec![], size, Mode::Once).is_none());
        assert!(Clip::new(frames.clone(), Duration::ZERO, Mode::Loop).is_none());
        for (mode, seq) in [
            (Mode::Loop, [0, 1, 2, 0, 1, 2]),
            (Mode::Once, [0, 1, 2, 2, 2, 2]),
            (Mode::PingPong, [0, 1, 2, 1, 0, 1]),
        ] {
            let clip = Clip::new(frames.clone(), size, mode).unwrap();
            for (i, expected) in seq.into_iter().enumerate() {
                assert_eq!(clip.at(size * i as u32).layer, expected);
                assert_eq!(
                    clip.at(size * (i as u32 + 1) - Duration::from_nanos(1))
                        .layer,
                    expected
                );
            }
        }
    }
}
