//! CPU light maps for small layered rooms, maps and inventory puzzles.
use glam::{UVec2, Vec2, Vec3};
#[derive(Clone, Copy, Default)]
pub struct Tile {
    pub id: u16,
    pub solid: bool,
    pub opaque: bool,
}
pub struct Layers {
    size: UVec2,
    data: Vec<Vec<Tile>>,
}
#[derive(Clone, Copy)]
pub struct Lamp {
    pub at: Vec2,
    pub radius: f32,
    pub color: Vec3,
}
#[derive(Clone, Copy, Debug)]
pub struct Ball {
    pub at: Vec2,
    pub velocity: Vec2,
    pub radius: f32,
}
impl Layers {
    pub fn new(size: UVec2, n: usize) -> Option<Self> {
        if size.min_element() == 0 || size.max_element() > 2048 || !(1..=16).contains(&n) {
            return None;
        }
        let area = (size.x * size.y) as usize;
        (area * n <= 4_194_304).then(|| Self {
            size,
            data: vec![vec![Tile::default(); area]; n],
        })
    }
    fn index(&self, c: UVec2) -> Option<usize> {
        c.cmplt(self.size)
            .all()
            .then(|| (c.x + self.size.x * c.y) as usize)
    }
    pub fn put(&mut self, layer: usize, c: UVec2, t: Tile) -> Option<Tile> {
        let i = self.index(c)?;
        Some(std::mem::replace(&mut self.data.get_mut(layer)?[i], t))
    }
    pub fn top(&self, c: UVec2) -> Option<u16> {
        let i = self.index(c)?;
        self.data
            .iter()
            .rev()
            .find(|l| l[i].id != 0)
            .map(|l| l[i].id)
    }
    fn hit(&self, p: Vec2, shadow: bool) -> bool {
        if !p.is_finite() || p.min_element() < 0. {
            return true;
        }
        self.index(p.as_uvec2()).is_none_or(|i| {
            self.data
                .iter()
                .any(|l| if shadow { l[i].opaque } else { l[i].solid })
        })
    }
    pub fn light(&self, p: Vec2, lamps: &[Lamp], ambient: Vec3) -> Vec3 {
        let mut rgb = ambient;
        for l in lamps {
            let delta = p - l.at;
            let d = delta.length();
            if !d.is_finite()
                || !l.radius.is_finite()
                || !l.color.is_finite()
                || d >= l.radius
                || self.hit(l.at, true)
            {
                continue;
            }
            let n = (d * 5.).ceil().min(16000.) as usize;
            if (1..n).any(|i| self.hit(l.at + delta * (i as f32 / n as f32), true)) {
                continue;
            }
            rgb += l.color * (1. - (d / l.radius).powi(2)).powi(2)
        }
        rgb
    }
    /// A normal sampled from an XY tangent-space sprite map (+Z towards
    /// the camera). Opaque map cells cast shadows along both types of ray.
    pub fn shade(
        &self,
        p: Vec2,
        normal: Vec3,
        height: f32,
        lamps: &[Lamp],
        sun: Vec3,
        radiance: Vec3,
        ambient: Vec3,
    ) -> Vec3 {
        let Some(n) = normal.try_normalize() else {
            return ambient;
        };
        if !p.is_finite() || !height.is_finite() || height < 0. || self.hit(p, true) {
            return ambient;
        }
        let mut result = ambient;
        let response = |l: Vec3| {
            let diffuse = n.dot(l).max(0.);
            let spec = n.dot((l + Vec3::Z).normalize_or_zero()).max(0.).powi(24);
            diffuse * (1. + spec * 0.32)
        };
        for lamp in lamps {
            let l = (lamp.at - p).extend(height).normalize_or_zero();
            result += response(l) * self.light(p, std::slice::from_ref(lamp), Vec3::ZERO);
        }
        if let Some(l) = sun
            .try_normalize()
            .filter(|v| v.z > 0. && radiance.is_finite())
        {
            let step = l.truncate().normalize_or_zero() * 0.2;
            let mut ray = p;
            for _ in 0..(self.size.x + self.size.y) * 5 + 1 {
                ray += step;
                if step == Vec2::ZERO
                    || ray.min_element() < 0.
                    || ray.cmpge(self.size.as_vec2()).any()
                {
                    result += response(l) * radiance;
                    break;
                }
                if self.hit(ray, true) {
                    break;
                }
            }
        }
        result
    }
    /// Adaptive substeps and axis-separated contact response for small moving disks.
    pub fn step(&self, ball: &mut Ball, dt: f32, restitution: f32) -> bool {
        if !ball.velocity.is_finite()
            || !ball.at.is_finite()
            || !(0.01..=0.5).contains(&ball.radius)
            || !(0.0..=1.).contains(&dt)
            || !(0.0..=1.).contains(&restitution)
        {
            return false;
        }
        let n = (ball.velocity.length() * dt * 2. / ball.radius)
            .ceil()
            .max(1.) as usize;
        if n > 2048 {
            return false;
        }
        for _ in 0..n {
            for axis in 0..2 {
                let mut p = ball.at;
                p[axis] += ball.velocity[axis] * dt / n as f32;
                if (0..8).any(|i| {
                    self.hit(
                        p + Vec2::from_angle(i as f32 * std::f32::consts::FRAC_PI_4) * ball.radius,
                        false,
                    )
                }) {
                    ball.velocity[axis] *= -restitution;
                } else {
                    ball.at = p
                }
            }
        }
        true
    }
}
#[test]
fn moving_crate_casts_shadow_and_stops_ball() {
    let mut m = Layers::new(UVec2::new(12, 8), 3).unwrap();
    let lamp = Lamp {
        at: Vec2::new(2., 3.5),
        color: Vec3::ONE,
        radius: 12.,
    };
    let c = UVec2::new(5, 3);
    let p = Vec2::new(7., 3.5);
    m.put(
        0,
        c,
        Tile {
            id: 1,
            ..Default::default()
        },
    );
    let item = Tile {
        id: 2,
        solid: true,
        opaque: true,
    };
    m.put(2, c, item);
    assert_eq!(m.light(p, &[lamp], Vec3::ZERO), Vec3::ZERO);
    let mut b = Ball {
        at: lamp.at,
        radius: 0.2,
        velocity: Vec2::X * 50.,
    };
    assert!(m.step(&mut b, 0.09, 0.8));
    assert!(b.at.x < 5. && b.velocity.x < 0.);
    m.put(2, c, Tile::default());
    assert_eq!(m.top(c), Some(1));
    assert!(m.light(p, &[lamp], Vec3::ZERO).x > 0.5)
}

#[test]
fn normal_map_and_directional_occlusion() {
    let mut map = Layers::new(UVec2::new(6, 5), 1).unwrap();
    let point = Vec2::splat(1.5);
    let sample = |map: &Layers, n| {
        map.shade(
            point,
            n,
            1.,
            &[],
            Vec3::new(1., 0., 1.),
            Vec3::ONE,
            Vec3::ZERO,
        )
    };
    assert!(sample(&map, Vec3::X).x > 0.6);
    assert_eq!(sample(&map, -Vec3::X), Vec3::ZERO);
    map.put(
        0,
        UVec2::new(4, 1),
        Tile {
            id: 1,
            opaque: true,
            solid: false,
        },
    );
    assert_eq!(sample(&map, Vec3::X), Vec3::ZERO);
}
