//! Fixed-step position constraints for secondary motion, in model-space metres.
use super::*;
pub struct Particles {
    positions: Vec<Vec3>,
    previous: Vec<Vec3>,
    fixed: Vec<bool>,
    links: Vec<(usize, usize, f32)>,
    spans: Vec<(usize, usize, f32, f32, Vec3)>,
}
impl Particles {
    pub fn new(points: Vec<Vec3>, edges: &[(usize, usize)]) -> Result<Self, String> {
        if points.is_empty() || !points.iter().all(|v| v.is_finite()) {
            return Err("invalid particle positions".into());
        }
        let mut links = vec![];
        for &(a, b) in edges {
            if a >= points.len() || b >= points.len() || a == b {
                return Err("invalid constraint".into());
            }
            let d = points[a].distance(points[b]);
            if !d.is_finite() {
                return Err("invalid rest length".into());
            }
            links.push((a, b, d));
        }
        Ok(Self {
            previous: points.clone(),
            fixed: vec![false; points.len()],
            positions: points,
            links,
            spans: vec![],
        })
    }
    /// Horizontal, vertical, diagonal shear and two-step bending constraints.
    pub fn cloth(width: usize, height: usize, spacing: f32) -> Result<Self, String> {
        if width < 2
            || height < 2
            || width.saturating_mul(height) > 65536
            || !spacing.is_finite()
            || spacing <= 0.
        {
            return Err("invalid cloth grid".into());
        }
        let mut points = vec![];
        let mut edges = vec![];
        for y in 0..height {
            for x in 0..width {
                let i = y * width + x;
                points.push(Vec3::new(x as f32, -(y as f32), 0.) * spacing);
                if x > 0 {
                    edges.push((i, i - 1))
                }
                if y > 0 {
                    edges.push((i, i - width))
                }
                if x > 1 {
                    edges.push((i, i - 2))
                }
                if y > 1 {
                    edges.push((i, i - 2 * width))
                }
                if x > 0 && y > 0 {
                    edges.extend([(i, i - width - 1), (i - 1, i - width)])
                }
            }
        }
        let mut grid = Self::new(points, &edges)?;
        grid.fixed[..width].fill(true);
        Ok(grid)
    }
    pub fn points(&self) -> &[Vec3] {
        &self.positions
    }
    pub fn pin(&mut self, index: usize, target: Option<Vec3>) -> Result<(), String> {
        if index >= self.positions.len() || target.is_some_and(|v| !v.is_finite()) {
            return Err("invalid anchor".into());
        }
        self.fixed[index] = target.is_some();
        if let Some(p) = target {
            self.positions[index] = p;
            self.previous[index] = p
        }
        Ok(())
    }
    /// Limit the interior angle of two linked segments. A straight limb
    /// measures 180 degrees. The span follows from the cosine rule.
    pub fn bend(&mut self, [a, p, b]: [usize; 3], [lo, hi]: [f32; 2]) -> Result<(), String> {
        if a == b || !(0.0..=180.).contains(&lo) || !(lo..=180.).contains(&hi) {
            return Err("invalid bend range".into());
        }
        let length = |i| {
            self.links
                .iter()
                .find(|&&(u, v, _)| (u == i && v == p) || (u == p && v == i))
                .map(|l| l.2)
                .filter(|d| *d > 0.)
                .ok_or("expected linked limb")
        };
        let (x, y) = (length(a)?, length(b)?);
        let span = |angle: f32| {
            (x * x + y * y - 2. * x * y * angle.to_radians().cos())
                .max(0.)
                .sqrt()
        };
        let fallback = (self.positions[b] - self.positions[a])
            .try_normalize()
            .unwrap_or(Vec3::X);
        let (min, max) = (span(lo), span(hi));
        if !max.is_finite() || !min.is_finite() || min > max {
            return Err("invalid limb lengths".into());
        }
        self.spans.push((a, b, min, max, fallback));
        Ok(())
    }
    /// Advance 1/120 second. Supply acceleration including gravity and wind.
    pub fn tick(&mut self, acceleration: Vec3, floor: f32) -> Result<(), String> {
        self.tick_against(acceleration, floor, &[])
    }
    /// Project moving joints outside spherical obstacles in model space.
    pub fn tick_against(
        &mut self,
        acceleration: Vec3,
        floor: f32,
        obstacles: &[(Vec3, f32)],
    ) -> Result<(), String> {
        if !acceleration.is_finite()
            || !floor.is_finite()
            || obstacles
                .iter()
                .any(|(p, r)| !p.is_finite() || !r.is_finite() || *r <= 0.)
        {
            return Err("invalid forces".into());
        }
        for (i, p) in self.positions.iter_mut().enumerate() {
            if self.fixed[i] {
                continue;
            }
            let velocity = (*p - self.previous[i]) * 0.992;
            self.previous[i] = *p;
            *p += velocity + acceleration / 14400.;
        }
        for _ in 0..8 {
            for &(a, b, d) in &self.links {
                let ab = self.positions[b] - self.positions[a];
                let error = ab - ab.normalize_or_zero() * d;
                let share = if self.fixed[a] || self.fixed[b] {
                    1.
                } else {
                    0.5
                };
                if !self.fixed[a] {
                    self.positions[a] += error * share;
                }
                if !self.fixed[b] {
                    self.positions[b] -= error * share;
                }
            }
            for &(a, b, min, max, fallback) in &self.spans {
                let line = self.positions[b] - self.positions[a];
                let target = line.length().clamp(min, max);
                let error = line - line.try_normalize().unwrap_or(fallback) * target;
                let correction = if self.fixed[a] || self.fixed[b] {
                    error
                } else {
                    error * 0.5
                };
                if !self.fixed[a] {
                    self.positions[a] += correction;
                }
                if !self.fixed[b] {
                    self.positions[b] -= correction;
                }
            }
            for (i, p) in self.positions.iter_mut().enumerate() {
                if self.fixed[i] {
                    continue;
                }
                for &(center, radius) in obstacles {
                    let d = *p - center;
                    if d.length_squared() < radius * radius {
                        let n = d.try_normalize().unwrap_or(Vec3::Y);
                        let v = *p - self.previous[i];
                        *p = center + n * radius;
                        self.previous[i] = *p - (v - n * v.dot(n).min(0.)) * 0.88;
                    }
                }
                if p.y < floor {
                    p.y = floor;
                    self.previous[i] = p.lerp(self.previous[i], 0.65);
                    self.previous[i].y = floor;
                }
            }
        }
        Ok(())
    }
}
pub struct Ragdoll {
    pub particles: Particles,
    start: Vec<Vec3>,
    pose: Vec<Mat4>,
    parents: Vec<Option<usize>>,
}
impl Ragdoll {
    /// Restrict an elbow or knee by the index of its distal joint.
    pub fn limit_limb(&mut self, tip: usize, degrees: [f32; 2]) -> Result<(), String> {
        let parent = |i| {
            self.parents
                .get(i)
                .copied()
                .flatten()
                .ok_or("limb needs three joints")
        };
        let p = parent(tip)?;
        self.particles.bend([parent(p)?, p, tip], degrees)
    }
    pub fn capture(skin: &Skin, palette: &[Mat4]) -> Result<Self, String> {
        if palette.len() != skin.joints.len() {
            return Err("palette size mismatch".into());
        }
        let start: Vec<_> = skin
            .joints
            .iter()
            .zip(palette)
            .map(|(j, m)| m.transform_point3(j.pivot))
            .collect();
        let mut edges = vec![];
        let parents = skin.parents();
        for (i, &parent) in parents.iter().enumerate() {
            if let Some(p) = parent {
                edges.push((p, i));
                // Keep branch widths stable without locking elbows and knees.
                for (j, &other) in parents[..i].iter().enumerate() {
                    if other == parent {
                        edges.push((i, j))
                    }
                }
            }
        }
        Ok(Self {
            particles: Particles::new(start.clone(), &edges)?,
            start,
            pose: palette.to_vec(),
            parents,
        })
    }
    pub fn palette(&self) -> Vec<Mat4> {
        let points = self.particles.points();
        let mut turns = vec![Quat::IDENTITY; points.len()];
        for (i, &p) in self.parents.iter().enumerate() {
            if let Some(p) = p
                && let (Some(from), Some(to)) = (
                    (self.start[i] - self.start[p]).try_normalize(),
                    (points[i] - points[p]).try_normalize(),
                )
            {
                turns[p] = Quat::from_rotation_arc(from, to);
                turns[i] = turns[p];
            }
        }
        (0..points.len())
            .map(|i| {
                Mat4::from_translation(points[i])
                    * Mat4::from_quat(turns[i])
                    * Mat4::from_translation(-self.start[i])
                    * self.pose[i]
            })
            .collect()
    }
}
impl Skin {
    /// Evaluate named facial shape curves against a base set of body weights.
    pub fn expression(
        &self,
        base: &[f32],
        seconds: f32,
        tracks: &[(&str, &[(f32, f32)])],
    ) -> Result<Vec<f32>, String> {
        if !seconds.is_finite()
            || base.len() > self.morphs.len()
            || !base.iter().all(|v| v.is_finite())
        {
            return Err("invalid shape sample".into());
        }
        let mut weights = base.to_vec();
        weights.resize(self.morphs.len(), 0.);
        for &(name, keys) in tracks {
            let i = self
                .morph(name)
                .ok_or_else(|| format!("unknown shape {name}"))?;
            if keys.is_empty()
                || !keys.iter().all(|(t, v)| t.is_finite() && v.is_finite())
                || keys.windows(2).any(|k| k[0].0 >= k[1].0)
            {
                return Err("invalid shape curve".into());
            }
            let n = keys.partition_point(|&(t, _)| t <= seconds);
            let (t, a) = keys[n.saturating_sub(1)];
            weights[i] = if n == 0 || n == keys.len() {
                a
            } else {
                let (u, b) = keys[n];
                a + (b - a) * (seconds - t) / (u - t)
            };
        }
        Ok(weights)
    }
}
#[test]
fn cloth_moves_in_wind_and_doll_settles_on_floor() {
    let mut cloth = Particles::cloth(6, 8, 0.1).unwrap();
    for _ in 0..120 {
        cloth.tick(Vec3::new(0., -9.81, 6.), -2.).unwrap()
    }
    assert_eq!(cloth.points()[0], Vec3::ZERO);
    assert!(cloth.points()[47].z > 0.1);
    let mut skin = Skin::default();
    for i in 0..3usize {
        let pivot = Vec3::new(i as f32, 1., 0.);
        skin.joints.push(Joint {
            name: i.to_string(),
            parent: i.checked_sub(1),
            pivot,
            bind: Mat4::from_translation(pivot),
        });
    }
    let mut doll = Ragdoll::capture(&skin, &[Mat4::IDENTITY; 3]).unwrap();
    for _ in 0..180 {
        doll.particles.tick(-Vec3::Y * 9.81, 0.).unwrap()
    }
    assert!(skin.joint_position(&doll.palette(), "1").unwrap().y.abs() < 0.001);
    skin.morphs.push(Morph {
        name: "blink".into(),
        moves: vec![],
        joints: vec![],
    });
    assert_eq!(
        skin.expression(&[], 0.25, &[("blink", &[(0., 0.), (0.5, 1.)])])
            .unwrap(),
        [0.5]
    );
}

impl Particles {
    /// Pin the root of a strand. All remaining segments can swing freely.
    pub fn strand(root: Vec3, step: Vec3, segments: usize) -> Result<Self, String> {
        if !(1..=512).contains(&segments) || step.length_squared() < 1e-10 {
            return Err("invalid strand".into());
        }
        let mut strand = Self::new(
            (0..=segments).map(|i| root + step * i as f32).collect(),
            &(0..segments).map(|i| (i, i + 1)).collect::<Vec<_>>(),
        )?;
        strand.pin(0, Some(root))?;
        Ok(strand)
    }
    /// Instantaneous velocity change in metres per second.
    pub fn kick(&mut self, index: usize, velocity: Vec3) -> Result<(), String> {
        if !velocity.is_finite() || self.fixed.get(index) != Some(&false) {
            return Err("invalid or pinned point".into());
        }
        self.previous[index] -= velocity / 120.;
        Ok(())
    }
}
#[test]
fn wind_moves_the_tip_but_not_the_socket() {
    let mut strand = Particles::strand(Vec3::Y, Vec3::NEG_Y * 0.08, 6).unwrap();
    assert!(strand.kick(0, Vec3::X).is_err());
    strand.kick(6, Vec3::X * 2.).unwrap();
    for _ in 0..16 {
        strand.tick(Vec3::new(1., -9.81, 0.), 0.).unwrap();
    }
    assert_eq!(strand.points()[0], Vec3::Y);
    assert!(strand.points()[6].x > 0.08);
    assert!(
        strand
            .points()
            .windows(2)
            .all(|p| (p[0].distance(p[1]) - 0.08).abs() < 0.003)
    );
}

#[test]
fn bend_and_contact_share_solver() {
    let mut p = Particles::new(vec![Vec3::ZERO, Vec3::X, Vec3::X * 2.], &[(0, 1), (1, 2)]).unwrap();
    p.pin(0, Some(Vec3::ZERO)).unwrap();
    assert!(p.bend([0, 2, 1], [1., 90.]).is_err());
    p.bend([0, 1, 2], [85., 150.]).unwrap();
    let sphere = (Vec3::new(0., -1., 0.), 0.28);
    p.kick(2, Vec3::Y * -2.).unwrap();
    for _ in 0..180 {
        p.tick_against(Vec3::Y * -9.81, -2., &[sphere]).unwrap();
    }
    let [a, b, c] = p.points() else {
        unreachable!()
    };
    let angle = (*a - *b).angle_between(*c - *b).to_degrees();
    assert!((84.0..=151.).contains(&angle), "{angle}");
    assert!(p.points().iter().all(|v| v.distance(sphere.0) > 0.2799));
}
