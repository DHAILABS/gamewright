//! Global-space terrain sampling shared across detail levels.
use glam::{DVec2, DVec3};

/// Piecewise linear centreline, in metres. Shoulders feather the road cut.
#[derive(Debug, Clone)]
pub struct Road {
    pub path: Vec<DVec3>,
    pub half_width: f64,
    pub shoulder: f64,
    pub material: u8,
}
impl Road {
    /// The nearest segment determines grade even at a bend.
    pub fn grade(&self, p: DVec2) -> Option<(f32, f32)> {
        let mut closest = f64::INFINITY;
        let mut y = 0.;
        for edge in self.path.windows(2) {
            let a = edge[0];
            let b = edge[1];
            let start = DVec2::new(a.x, a.z);
            let delta = DVec2::new(b.x, b.z) - start;
            if delta.length_squared() < 1e-12 {
                continue;
            }
            let t = ((p - start).dot(delta) / delta.length_squared()).clamp(0., 1.);
            let d = p.distance(start + t * delta);
            if d < closest {
                closest = d;
                y = a.y + (b.y - a.y) * t;
            }
        }
        let t = ((closest - self.half_width) / self.shoulder.max(0.0001)).clamp(0., 1.);
        (t < 1.).then_some((y as f32, (1. - t * t * (3. - 2. * t)) as f32))
    }
}
/// One thermal erosion step. Adjacent samples exchange opposite amounts
/// above the talus slope, including across tile boundaries.
#[derive(Debug, Clone)]
pub struct Profile {
    pub spacing: f64,
    pub talus: f32,
    pub cliff_slope: f32,
    pub cliff: u8,
    pub roads: Vec<Road>,
}
impl Profile {
    pub fn sample(&self, p: DVec2, base: impl Fn(DVec2) -> (f32, u8)) -> (f32, u8) {
        let (h, mut layer) = base(p);
        let step = self.spacing.max(0.001);
        let mut height = h;
        let mut gradient = 0f32;
        for dir in [DVec2::X, DVec2::Y] {
            let a = base(p - dir * step).0;
            let b = base(p + dir * step).0;
            gradient += ((a - b) / (2. * step as f32)).powi(2);
            for delta in [a - h, b - h] {
                height += 0.125
                    * delta.signum()
                    * (delta.abs() - self.talus.max(0.) * step as f32).max(0.);
            }
        }
        if gradient.sqrt() > self.cliff_slope {
            layer = self.cliff;
        }
        for road in &self.roads {
            if let Some((grade, w)) = road.grade(p) {
                height += (grade - height) * w;
                if w >= 0.5 {
                    layer = road.material;
                }
            }
        }
        (height, layer)
    }
}
#[test]
fn conserves_rock_and_grades_the_bend() {
    let mut profile = Profile {
        spacing: 1.,
        talus: 0.5,
        cliff_slope: 1.,
        cliff: 4,
        roads: vec![],
    };
    let height = |p: DVec2| (if p == DVec2::ZERO { 8. } else { 0. }, 0);
    let apex = profile.sample(DVec2::ZERO, height).0;
    let side = profile.sample(DVec2::X, height);
    assert_eq!(side.1, 4);
    assert!(apex < 8.);
    assert_eq!(apex + 4. * side.0, 8.);
    profile.roads.push(Road {
        path: vec![DVec3::ZERO, DVec3::new(4., 2., 0.), DVec3::new(4., 4., 5.)],
        half_width: 1.,
        shoulder: 1.,
        material: 5,
    });
    assert_eq!(profile.sample(DVec2::new(2., 0.), height), (1., 5));
    assert_eq!(profile.sample(DVec2::new(4., 2.5), height), (3., 5));
    assert_eq!(profile.sample(DVec2::new(2., -1.5), height), (0.5, 5));
}
