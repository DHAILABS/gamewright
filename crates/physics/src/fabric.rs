//! Position-based rope and fabric at the engine clock. All positions in
//! metres. Distance constraints use XPBD compliance in metres per newton.
use glam::Vec3;

struct Link {
    ends: [usize; 2],
    rest: f32,
    compliance: f32,
    lambda: f32,
}
pub struct Fabric {
    at: Vec<Vec3>,
    old: Vec<Vec3>,
    mass_inv: Vec<f32>,
    links: Vec<Link>,
}
#[derive(Clone, Copy)]
pub struct Sphere {
    pub at: Vec3,
    pub radius: f32,
}

impl Fabric {
    /// Row-major rectangle with structural and shear constraints. One row
    /// produces a rope. Pin any vertices before stepping.
    pub fn grid(size: [usize; 2], pitch: f32, mass: f32, compliance: f32) -> Option<Self> {
        let [w, h] = size;
        let n = w.checked_mul(h)?;
        if w < 2
            || h == 0
            || n > 65536
            || !(0.001..=100.).contains(&pitch)
            || !(0.0001..=1000.).contains(&mass)
            || !(0.0..=10.).contains(&compliance)
        {
            return None;
        }
        let at: Vec<_> = (0..n)
            .map(|i| Vec3::new((i % w) as f32, -((i / w) as f32), 0.) * pitch)
            .collect();
        let mut links = vec![];
        for i in 0..n {
            let mut join = |j: usize, soft| {
                links.push(Link {
                    ends: [i, j],
                    rest: at[i].distance(at[j]),
                    compliance: compliance * soft,
                    lambda: 0.,
                })
            };
            if i % w > 0 {
                join(i - 1, 1.);
            }
            if i >= w {
                join(i - w, 1.);
                if i % w > 0 {
                    join(i - w - 1, 2.);
                }
                if i % w + 1 < w {
                    join(i - w + 1, 2.);
                }
            }
        }
        Some(Self {
            old: at.clone(),
            at,
            links,
            mass_inv: vec![1. / mass; n],
        })
    }
    pub fn points(&self) -> &[Vec3] {
        &self.at
    }
    pub fn pin(&mut self, i: usize, p: Vec3) -> bool {
        if i >= self.at.len() || !p.is_finite() || p.abs().max_element() > 1e6 {
            return false;
        }
        self.at[i] = p;
        self.old[i] = p;
        self.mass_inv[i] = 0.;
        true
    }
    pub fn release(&mut self, i: usize, mass: f32) -> bool {
        if i >= self.at.len() || !(0.0001..=1000.).contains(&mass) {
            return false;
        }
        self.mass_inv[i] = 1. / mass;
        true
    }
    /// Sever structural and shear constraints across a seam.
    pub fn cut(&mut self, mut breaks: impl FnMut([usize; 2]) -> bool) -> usize {
        let n = self.links.len();
        self.links.retain(|link| !breaks(link.ends));
        n - self.links.len()
    }
    pub fn step(&mut self, acceleration: Vec3, floor: f32, spheres: &[Sphere]) -> bool {
        if !floor.is_finite()
            || !acceleration.is_finite()
            || acceleration.abs().max_element() > 10000.
            || spheres
                .iter()
                .any(|s| !s.at.is_finite() || !(0.001..=10000.).contains(&s.radius))
        {
            return false;
        }
        let dt2 = super::DT * super::DT;
        for i in 0..self.at.len() {
            if self.mass_inv[i] == 0. {
                continue;
            }
            let delta = (self.at[i] - self.old[i]) * 0.987 + acceleration * dt2;
            self.old[i] = self.at[i];
            self.at[i] += delta;
        }
        for link in &mut self.links {
            link.lambda = 0.;
        }
        for _ in 0..6 {
            for l in &mut self.links {
                let [a, b] = l.ends;
                let wa = self.mass_inv[a];
                let wb = self.mass_inv[b];
                if wa + wb == 0. {
                    continue;
                }
                let delta = self.at[b] - self.at[a];
                let len = delta.length();
                let alpha = l.compliance / dt2;
                let change = (l.rest - len - alpha * l.lambda) / (wa + wb + alpha);
                l.lambda += change;
                let corr = if len > 1e-7 {
                    delta * (change / len)
                } else {
                    Vec3::X * change
                };
                self.at[a] -= corr * wa;
                self.at[b] += corr * wb;
            }
            for (i, p) in self.at.iter_mut().enumerate() {
                if self.mass_inv[i] == 0. {
                    continue;
                }
                for s in spheres {
                    let delta = *p - s.at;
                    if delta.length_squared() < s.radius * s.radius {
                        *p = s.at + delta.normalize_or(Vec3::Z) * s.radius
                    }
                }
                p.y = p.y.max(floor);
            }
        }
        true
    }
}
#[test]
fn sails_collide_then_separate() {
    let mut f = Fabric::grid([8, 6], 0.3, 0.03, 0.0002).unwrap();
    let pole = Sphere {
        at: Vec3::new(1., -1., 0.5),
        radius: 0.54,
    };
    for i in 0..8 {
        assert!(f.pin(i, f.points()[i]));
    }
    let wind = Vec3::new(0., -9.81, 4.);
    for _ in 0..240 {
        assert!(f.step(wind, -3., &[pole]));
    }
    assert_eq!(f.points()[0], Vec3::ZERO);
    assert!(f.points().iter().all(|p| p.distance(pole.at) > 0.539));
    assert!(f.points()[47].z > 0.1);
    assert!(f.cut(|[a, b]| (a >= 24) != (b >= 24)) > 0);
    for _ in 0..120 {
        f.step(-Vec3::Y * 9.81, -3., &[]);
    }
    assert!(f.points()[24..].iter().all(|p| p.y >= -3. && p.y < -2.95));
    assert!(f.points()[16].y > -1.);
    assert!(!f.step(Vec3::NAN, 0., &[]));
}
#[test]
fn rope_support_and_release() {
    let mut f = Fabric::grid([9, 1], 0.25, 0.1, 0.00001).unwrap();
    f.pin(0, Vec3::ZERO);
    for _ in 0..600 {
        f.step(-9.81 * Vec3::Y, -4., &[]);
    }
    assert!((f.points()[8].y + 2.).abs() < 0.06);
    f.release(0, 0.1);
    for _ in 0..200 {
        f.step(-9.81 * Vec3::Y, -4., &[]);
    }
    assert!((f.points()[0].y + 4.).abs() < 0.01);
}

/// Plastic strain permanently changes rest lengths. Ratios are relative to the
/// current rest length. Call before stepping, after impulses or pin movement.
impl Fabric {
    pub fn deform(
        &mut self,
        yield_strain: f32,
        creep: f32,
        tear_strain: f32,
    ) -> Option<Vec<[usize; 2]>> {
        if !(0.0..=1.).contains(&creep)
            || !yield_strain.is_finite()
            || yield_strain < 0.
            || !tear_strain.is_finite()
            || tear_strain <= yield_strain
        {
            return None;
        }
        let mut torn = vec![];
        self.links.retain_mut(|l| {
            let [i, j] = l.ends;
            let length = self.at[i].distance(self.at[j]);
            let strain = length / l.rest - 1.;
            if strain > tear_strain {
                torn.push(l.ends);
                return false;
            }
            if strain.abs() > yield_strain {
                l.rest = (l.rest + (length - l.rest) * creep).max(0.0001);
            }
            true
        });
        Some(torn)
    }
    /// Spatial hash contact projection for folded fabric and ropes.
    pub fn separate(&mut self, diameter: f32) -> Option<usize> {
        if !(0.0001..=10.).contains(&diameter) {
            return None;
        }
        let mut grid = std::collections::HashMap::<[i64; 3], Vec<usize>>::new();
        let mut count = 0;
        for i in 0..self.at.len() {
            let key = (self.at[i] / diameter).floor().as_i64vec3();
            for x in -1..=1 {
                for y in -1..=1 {
                    for z in -1..=1 {
                        if let Some(items) = grid.get(&[key.x + x, key.y + y, key.z + z]) {
                            for &j in items {
                                let d = self.at[i] - self.at[j];
                                let sum = self.mass_inv[i] + self.mass_inv[j];
                                if d.length_squared() < diameter * diameter && sum > 0. {
                                    let offset =
                                        d.normalize_or(Vec3::Z) * ((diameter - d.length()) / sum);
                                    self.at[i] += offset * self.mass_inv[i];
                                    self.at[j] -= offset * self.mass_inv[j];
                                    count += 1;
                                }
                            }
                        }
                    }
                }
            }
            grid.entry(key.to_array()).or_default().push(i);
        }
        Some(count)
    }
    /// Volumetric spring lattice with face and body diagonals.
    pub fn lattice(size: [usize; 3], pitch: f32, mass: f32, compliance: f32) -> Option<Self> {
        let [w, h, d] = size;
        let n = w.checked_mul(h)?.checked_mul(d)?;
        if n > 65536 || h < 2 || d < 2 {
            return None;
        }
        let mut f = Self::grid([w, h], pitch, mass, compliance)?;
        let layer = w * h;
        for z in 1..d {
            for i in 0..layer {
                let id = f.at.len();
                let p = f.at[i] + Vec3::Z * z as f32 * pitch;
                f.at.push(p);
                f.old.push(p);
                f.mass_inv.push(1. / mass);
                for k in [z - 1, z] {
                    for y in (i / w).saturating_sub(1)..=(i / w + 1).min(h - 1) {
                        for x in (i % w).saturating_sub(1)..=(i % w + 1).min(w - 1) {
                            let j = k * layer + y * w + x;
                            if j < id {
                                f.links.push(Link {
                                    ends: [j, id],
                                    rest: p.distance(f.at[j]),
                                    compliance,
                                    lambda: 0.,
                                });
                            }
                        }
                    }
                }
            }
        }
        Some(f)
    }
}
#[test]
fn folded_and_torn() {
    let mut f = Fabric::lattice([3, 3, 3], 0.2, 1., 0.01).unwrap();
    assert_eq!(f.points().len(), 27);
    f.pin(0, f.at[26]);
    assert!(f.separate(0.05).unwrap() > 0);
    assert!(!f.deform(0.1, 0.2, 0.45).unwrap().is_empty());
    assert!(f.step(Vec3::NEG_Y * 9.81, -0.4, &[]));
    assert!(f.points().iter().all(|p| p.is_finite()));
}
