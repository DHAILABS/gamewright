//! Bake a vertical precipitation mask once per mesh. Array coordinates are
//! model-space XZ. Empty columns leave open courtyards exposed.
use glam::{Vec2, Vec3, Vec3Swizzles};
use std::sync::Arc;

#[derive(Default, Clone)]
pub struct Roof(Arc<Columns>);
#[derive(Default)]
struct Columns {
    min: Vec2,
    width: usize,
    pitch: f32,
    heights: Vec<f32>,
    radius: f32,
}
impl Roof {
    /// Sample at column centres. Very large models reduce the resolution
    /// automatically to keep storage below 256 KiB per model.
    pub fn bake(
        triangles: impl Iterator<Item = [Vec3; 3]> + Clone,
        pitch: f32,
    ) -> Result<Self, &'static str> {
        if !pitch.is_finite() || pitch <= 0. {
            return Err("invalid roof grid spacing");
        }
        let (mut lo, mut hi) = (Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY));
        for p in triangles.clone().flatten() {
            if !p.is_finite() {
                return Err("invalid roof vertex");
            }
            lo = lo.min(p.xz());
            hi = hi.max(p.xz());
        }
        if !lo.is_finite() {
            return Ok(Self::default());
        }
        let span = hi - lo;
        let radius = hi.abs().max(lo.abs()).length();
        if !span.is_finite() || !radius.is_finite() {
            return Err("oversized roof");
        }
        let pitch = pitch.max(span.max_element() / 256.);
        let size = (span / pitch).ceil().clamp(Vec2::ONE, Vec2::splat(256.));
        let width = size.x as usize;
        let mut heights = vec![f32::NEG_INFINITY; width * size.y as usize];
        for [a, b, c] in triangles {
            let u = b - a;
            let v = c - a;
            let area = u.xz().perp_dot(v.xz());
            if area.abs() < 1e-9 || !area.is_finite() {
                continue;
            }
            let start = ((a.min(b).min(c).xz() - lo) / pitch).floor().as_uvec2();
            let end = ((a.max(b).max(c).xz() - lo) / pitch)
                .ceil()
                .min(size)
                .as_uvec2();
            for y in start.y..end.y {
                for x in start.x..end.x {
                    let p = lo + (Vec2::new(x as f32, y as f32) + Vec2::splat(0.5)) * pitch;
                    let rel = p - a.xz();
                    let s = rel.perp_dot(v.xz()) / area;
                    let t = u.xz().perp_dot(rel) / area;
                    if s >= -1e-5 && t >= -1e-5 && s + t <= 1.00001 {
                        let h = &mut heights[y as usize * width + x as usize];
                        *h = h.max(a.y + s * u.y + t * v.y);
                    }
                }
            }
        }
        Ok(Self(Arc::new(Columns {
            min: lo,
            width,
            pitch,
            heights,
            radius,
        })))
    }
    pub fn bytes(&self) -> usize {
        self.0.heights.len() * size_of::<f32>()
    }
    fn height(&self, p: Vec2) -> f32 {
        let map = &self.0;
        let q = (p - map.min) / map.pitch;
        if q.x < 0. || q.y < 0. || q.x >= map.width as f32 || q.y >= 256. {
            return f32::NEG_INFINITY;
        }
        map.heights
            .get(q.y as usize * map.width + q.x as usize)
            .copied()
            .unwrap_or(f32::NEG_INFINITY)
    }
}
pub(super) struct Shelter {
    origin: Vec3,
    inverse: Vec2,
    roof: Roof,
    scale: f32,
}
impl Shelter {
    pub(super) fn new(eye: Vec3, roof: &Roof, pose: [f32; 5]) -> Option<Self> {
        let [x, y, z, scale, yaw] = pose;
        let origin = Vec3::new(x, y, z);
        if !pose.iter().all(|v| v.is_finite())
            || scale <= 0.
            || roof.bytes() == 0
            || eye.xz().distance(origin.xz()) > roof.0.radius * scale + super::SIDE * 0.5
        {
            return None;
        }
        Some(Self {
            origin,
            inverse: Vec2::from_angle(-yaw) / scale,
            scale,
            roof: roof.clone(),
        })
    }
    pub(super) fn blocks(&self, p: Vec3) -> bool {
        let q = p - self.origin;
        self.roof.height(self.inverse.rotate(q.xz())) * self.scale >= q.y
    }
}
#[test]
fn transformed_sloping_roof_leaves_openings_and_rejects_distant_instances() {
    let tri = [[
        Vec3::new(0., 2., 0.),
        Vec3::new(4., 4., 0.),
        Vec3::new(0., 2., 2.),
    ]];
    let roof = Roof::bake(tri.into_iter(), 0.1).unwrap();
    assert_eq!(roof.bytes(), 40 * 20 * 4);
    let pose = [1., 1., 2., 2., std::f32::consts::FRAC_PI_2];
    let s = Shelter::new(Vec3::ZERO, &roof, pose).unwrap();
    assert!(s.blocks(Vec3::new(0., 5.9, 4.)));
    assert!(!s.blocks(Vec3::new(0., 6.2, 4.)));
    assert!(!s.blocks(Vec3::new(-2., 2., 8.)));
    assert!(!s.blocks(Vec3::new(3., 0., 4.)));
    assert!(Shelter::new(Vec3::X * 80., &roof, pose).is_none());
    assert!(Roof::bake(tri.into_iter(), 0.).is_err());
    let reversed = Roof::bake([[tri[0][0], tri[0][2], tri[0][1]]].into_iter(), 0.1).unwrap();
    assert_eq!(roof.0.heights, reversed.0.heights);
}

#[test]
fn a_roof_removes_only_covered_particles_and_clear_releases_it() {
    use super::{Atmosphere, Fall, Sample};
    let mut sky = Atmosphere::default();
    sky.set(Sample {
        kind: Fall::Rain,
        rate_mm_h: 10.,
        ..Default::default()
    })
    .unwrap();
    sky.advance(0.5);
    let a = Vec3::new(-15., 3., -15.);
    let b = Vec3::new(15., 3., -15.);
    let c = Vec3::new(-15., 3., 15.);
    let d = Vec3::new(15., 3., 15.);
    let roof = Roof::bake([[a, b, c], [c, d, b]].into_iter(), 0.125).unwrap();
    let frame = |sky: &Atmosphere| {
        let mut hits = vec![];
        sky.append(&mut hits, Vec3::ZERO, Vec3::Z, 0.);
        hits
    };
    let all = frame(&sky);
    sky.shelters(Vec3::ZERO, std::iter::once((&roof, [0., 0., 0., 1., 0.])));
    let filtered = frame(&sky);
    assert!(!filtered.is_empty() && filtered.len() < all.len());
    assert_eq!(
        filtered,
        all.into_iter().filter(|v| v[1] > 3.).collect::<Vec<_>>()
    );
    sky.set(Sample::default()).unwrap();
    sky.shelters(Vec3::ZERO, std::iter::once((&roof, [0., 0., 0., 1., 0.])));
    assert_eq!(Arc::strong_count(&roof.0), 1);
}
