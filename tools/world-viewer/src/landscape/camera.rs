//! Model cameras. Positions use metres with Y up, pixels use the fitted
//! design rectangle. The same unjittered matrices drive rendering and picks.
use super::{Batch, Camera, Sight};
use crate::renderer::DESIGN_SIZE;
use glam::{Mat4, Quat, Vec2, Vec3};

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Lens {
    /// Radians, measured vertically.
    Perspective { fov_y: f32 },
    /// Full height of the visible rectangle in world metres.
    Orthographic { height: f32 },
}
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct Rig {
    eye: Vec3,
    target: Vec3,
    up: Vec3,
    lens: Lens,
    near: f32,
    far: f32,
}
#[derive(Clone, Copy, Debug)]
pub struct Ray {
    pub origin: Vec3,
    pub direction: Vec3,
    pub length: f32,
}
impl Ray {
    /// Entry distance from the near plane. A ray starting inside returns zero.
    pub fn bounds(self, low: Vec3, high: Vec3) -> Option<f32> {
        if !low.is_finite() || !high.is_finite() || low.cmpgt(high).any() {
            return None;
        }
        let (mut enter, mut leave) = (0_f32, self.length);
        for k in 0..3 {
            let d = self.direction[k];
            if d.abs() < 1e-8 {
                if !(low[k]..=high[k]).contains(&self.origin[k]) {
                    return None;
                }
            } else {
                let a = (low[k] - self.origin[k]) / d;
                let b = (high[k] - self.origin[k]) / d;
                enter = enter.max(a.min(b));
                leave = leave.min(a.max(b));
                if leave < enter {
                    return None;
                }
            }
        }
        Some(enter)
    }
    pub fn sphere(self, center: Vec3, radius: f32) -> Option<f32> {
        if !center.is_finite() || !radius.is_finite() || radius < 0. {
            return None;
        }
        let v = center - self.origin;
        let along = v.dot(self.direction);
        let sq = radius * radius - v.cross(self.direction).length_squared();
        if sq < 0. {
            return None;
        }
        let near = along - sq.sqrt();
        (along + sq.sqrt() >= 0. && near <= self.length).then_some(near.max(0.))
    }
    /// Intersect a horizontal plane within the clip interval.
    pub fn plane(self, y: f32) -> Option<Vec3> {
        if self.direction.y.abs() < 1e-7 {
            return None;
        }
        let t = (y - self.origin.y) / self.direction.y;
        (0.0..=self.length)
            .contains(&t)
            .then(|| self.origin + t * self.direction)
    }
    /// First crossing of a sampled surface. The callback takes world (x,z).
    /// Missing samples break continuity, so holes cannot produce hits.
    pub fn terrain(
        self,
        spacing: f32,
        mut height: impl FnMut(Vec2) -> Option<f32>,
    ) -> Option<Vec3> {
        if !spacing.is_finite() || spacing <= 0. {
            return None;
        }
        let n = (self.length / spacing).ceil().clamp(1., 16384.) as usize;
        let at = |t: f32| self.origin + self.direction * t;
        let mut sample = |t| {
            let p = at(t);
            let h = height(Vec2::new(p.x, p.z))?;
            h.is_finite().then_some(p.y - h)
        };
        let mut prior = None;
        for i in 0..=n {
            let mut hi = self.length * (i as f32 / n as f32);
            let Some(gap) = sample(hi) else {
                prior = None;
                continue;
            };
            if gap == 0. {
                return Some(at(hi));
            }
            if let Some((mut lo, above)) = prior
                && above != (gap > 0.)
            {
                for _ in 0..16 {
                    let mid = (lo + hi) * 0.5;
                    if (sample(mid)? > 0.) == above {
                        lo = mid
                    } else {
                        hi = mid
                    }
                }
                return Some(at((lo + hi) * 0.5));
            }
            prior = Some((hi, gap > 0.));
        }
        None
    }
}
impl Rig {
    pub fn look_at(eye: Vec3, target: Vec3, up: Vec3, lens: Lens) -> anyhow::Result<Self> {
        let forward = (target - eye)
            .try_normalize()
            .ok_or_else(|| anyhow::anyhow!("invalid camera direction"))?;
        let right = forward
            .cross(up)
            .try_normalize()
            .ok_or_else(|| anyhow::anyhow!("camera up parallel to view"))?;
        let mut rig = Self {
            eye,
            target,
            up: right.cross(forward),
            lens,
            near: 0.05,
            far: 500.,
        };
        rig.set_lens(lens)?;
        Ok(rig)
    }
    pub fn perspective(eye: Vec3, target: Vec3, fov_y: f32) -> anyhow::Result<Self> {
        Self::look_at(eye, target, Vec3::Y, Lens::Perspective { fov_y })
    }
    pub fn orthographic(eye: Vec3, target: Vec3, up: Vec3, height: f32) -> anyhow::Result<Self> {
        Self::look_at(eye, target, up, Lens::Orthographic { height })
    }
    pub fn isometric(target: Vec3, height: f32) -> anyhow::Result<Self> {
        Self::orthographic(target + Vec3::ONE * 24., target, Vec3::Y, height)
    }
    pub fn top_down(target: Vec3, height: f32) -> anyhow::Result<Self> {
        Self::orthographic(target + Vec3::Y * 32., target, Vec3::NEG_Z, height)
    }
    pub fn set_clip(&mut self, near: f32, far: f32) -> anyhow::Result<()> {
        anyhow::ensure!(
            near.is_finite()
                && near > 0.
                && far.is_finite()
                && far > near
                && (near * far / (far - near)).is_finite(),
            "invalid clip planes"
        );
        self.near = near;
        self.far = far;
        Ok(())
    }
    pub fn set_lens(&mut self, lens: Lens) -> anyhow::Result<()> {
        anyhow::ensure!(
            match lens {
                Lens::Orthographic { height } => (0.001..=1e6).contains(&height),
                Lens::Perspective { fov_y } => (0.01..3.13).contains(&fov_y),
            },
            "invalid camera lens"
        );
        self.lens = lens;
        Ok(())
    }
    pub fn eye(self) -> Vec3 {
        self.eye
    }
    pub fn target(self) -> Vec3 {
        self.target
    }
    pub fn lens(self) -> Lens {
        self.lens
    }
    pub fn forward(self) -> Vec3 {
        (self.target - self.eye).normalize()
    }
    pub fn view(self) -> Mat4 {
        Mat4::look_to_rh(self.eye, self.forward(), self.up)
    }
    pub fn projection(self) -> Mat4 {
        let aspect = DESIGN_SIZE.x / DESIGN_SIZE.y;
        match self.lens {
            Lens::Perspective { fov_y } => Mat4::perspective_rh(fov_y, aspect, self.near, self.far),
            Lens::Orthographic { height } => {
                let h = 0.5 * height;
                let w = h * aspect;
                Mat4::orthographic_rh(-w, w, -h, h, self.near, self.far)
            }
        }
    }
    pub fn project(self, p: Vec3) -> Option<Vec2> {
        let c = self.projection() * self.view() * p.extend(1.);
        if !c.is_finite() || c.w <= 0. || c.z < 0. || c.z > c.w {
            return None;
        }
        let uv = Vec2::new(c.x, -c.y) / c.w * 0.5 + Vec2::splat(0.5);
        (uv.min_element() >= 0. && uv.max_element() < 1.).then_some(uv * DESIGN_SIZE)
    }
    pub fn ray(self, pixel: Vec2) -> Option<Ray> {
        if !pixel.is_finite() || pixel.min_element() < 0. || pixel.cmpge(DESIGN_SIZE).any() {
            return None;
        }
        // Work in camera space to avoid a far-plane subtraction at large coordinates.
        let xy = (pixel / DESIGN_SIZE * 2. - Vec2::ONE) * Vec2::new(1., -1.);
        let p = self.projection();
        let f = self.forward();
        let offset = f.cross(self.up) * (xy.x / p.x_axis.x) + self.up * (xy.y / p.y_axis.y);
        let (start, dir) = match self.lens {
            Lens::Orthographic { .. } => (self.eye + offset, f),
            Lens::Perspective { .. } => (self.eye, f + offset),
        };
        Some(Ray {
            origin: start + self.near * dir,
            direction: dir.normalize(),
            length: (self.far - self.near) * dir.length(),
        })
    }
    pub fn pick(self, pixel: Vec2, y: f32) -> Option<Vec3> {
        self.ray(pixel)?.plane(y)
    }
    pub fn pan(&mut self, delta: Vec3) -> bool {
        let (eye, target) = (self.eye + delta, self.target + delta);
        if (target - eye).try_normalize().is_none() {
            return false;
        }
        self.eye = eye;
        self.target = target;
        true
    }
    pub fn drag(&mut self, from: Vec2, to: Vec2, y: f32) -> bool {
        let (Some(a), Some(b)) = (self.pick(from, y), self.pick(to, y)) else {
            return false;
        };
        self.pan(a - b)
    }
    /// A factor above one magnifies. Preserve the world point under the pointer.
    pub fn zoom_at(&mut self, pixel: Vec2, y: f32, factor: f32) -> bool {
        if factor <= 0. || !factor.is_finite() {
            return false;
        }
        let mut next = *self;
        let lens = match self.lens {
            Lens::Perspective { fov_y } => Lens::Perspective {
                fov_y: 2. * ((0.5 * fov_y).tan() / factor).atan(),
            },
            Lens::Orthographic { height } => Lens::Orthographic {
                height: height / factor,
            },
        };
        if next.set_lens(lens).is_err() {
            return false;
        }
        let (Some(a), Some(b)) = (self.pick(pixel, y), next.pick(pixel, y)) else {
            return false;
        };
        if !next.pan(a - b) {
            return false;
        }
        *self = next;
        true
    }
    pub fn orbit(&mut self, yaw: f32, pitch: f32) -> bool {
        if !yaw.is_finite() || !pitch.is_finite() {
            return false;
        }
        let r = Quat::from_rotation_y(yaw)
            * Quat::from_axis_angle(self.forward().cross(self.up).normalize(), pitch);
        self.eye = self.target + r * (self.eye - self.target);
        self.up = r * self.up;
        true
    }
    pub fn camera(self, models: &[Batch]) -> Camera<'_> {
        Camera::Scene { rig: self, models }
    }
    pub(super) fn sight(self) -> Sight {
        Sight {
            eye: self.eye,
            forward: self.forward(),
        }
    }
    pub(super) fn reflected(mut self, y: f32) -> Self {
        self.eye.y = 2. * y - self.eye.y;
        self.target.y = 2. * y - self.target.y;
        self.up.x *= -1.;
        self.up.z *= -1.;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lenses_and_anchored_motion() {
        for mut r in [
            Rig::isometric(Vec3::ZERO, 14.).unwrap(),
            Rig::top_down(Vec3::ZERO, 14.).unwrap(),
            Rig::perspective(Vec3::new(0., 10., 13.), Vec3::ZERO, 1.).unwrap(),
        ] {
            let pixel = Vec2::new(320., 261.);
            let p = r.pick(pixel, 0.).unwrap();
            assert!(r.project(p).unwrap().distance(pixel) < 0.001);
            assert!(
                r.ray(pixel)
                    .unwrap()
                    .terrain(0.4, |q| Some(q.x * 0.1))
                    .is_some_and(|w| (w.y - 0.1 * w.x).abs() < 1e-4)
            );
            assert!(r.zoom_at(pixel, 0., 1.8));
            assert!(p.distance(r.pick(pixel, 0.).unwrap()) < 0.001);
            assert!(r.drag(pixel, DESIGN_SIZE / 2., 0.));
            assert!(r.project(p).unwrap().distance(DESIGN_SIZE / 2.) < 0.002);
            let old = r.lens();
            assert!(r.set_lens(Lens::Orthographic { height: f32::NAN }).is_err());
            assert_eq!(r.lens(), old);
            assert!(r.set_clip(2., 1.).is_err() && r.ray(Vec2::NEG_X).is_none());
            assert!(r.project(r.eye() - r.forward()).is_none());
        }
    }
    #[test]
    fn parallel_equal_scale_and_true_isometry() {
        let r = Rig::isometric(Vec3::ZERO, 16.).unwrap();
        let a = r.project(Vec3::ZERO).unwrap();
        let d = |v| r.project(v).unwrap().distance(a);
        assert!((d(Vec3::X) - d(Vec3::Y)).abs() < 0.001 && (d(Vec3::X) - d(Vec3::Z)).abs() < 0.001);
        assert!((d(Vec3::X) - d(Vec3::X + r.forward() * 8.)).abs() < 0.001);
        assert!(
            r.ray(Vec2::ZERO)
                .unwrap()
                .direction
                .abs_diff_eq(r.forward(), 1e-6)
        );
    }
}

#[test]
fn hits_respect_parallel_axes_and_clips() {
    let rig = Rig::top_down(Vec3::ZERO, 8.).unwrap();
    let ray = rig.ray(DESIGN_SIZE / 2.).unwrap();
    let d = ray.bounds(-Vec3::ONE, Vec3::ONE).unwrap();
    assert_eq!(Some(d), ray.sphere(Vec3::ZERO, 1.));
    assert!(ray.bounds(Vec3::X, Vec3::ONE).is_none());
    assert!(ray.sphere(Vec3::Y * 33., 0.1).is_none());
    assert!(ray.bounds(Vec3::splat(-700.), Vec3::splat(-600.)).is_none());
    assert!(ray.terrain(0.2, |_| None).is_none());
}

/// Verify the actual model pass, including instance placement, culling and
/// shader projection. Two same-size magenta blocks are 6 m and 18 m away.
#[cfg(test)]
#[test]
#[ignore = "headless GPU and stock ground textures"]
fn rendered_model_scale_and_screen_position() -> anyhow::Result<()> {
    use crate::desktop::{
        Quality,
        architecture::{Ground, Mesh, stage_on},
    };
    use crate::renderer::Renderer;
    use glam::vec3;
    let mut r = Renderer::headless()?;
    let mut stage = stage_on(&mut r, Quality::Low, Ground::Stone)?;
    stage.palette.haze.near = 60.;
    stage.palette.haze.far = 80.;
    let mut mesh = Mesh::default();
    mesh.block(Vec3::ZERO, vec3(1.5, 1.5, 0.05), [2., 0., 2.]);
    let mut batch = mesh.batch(&r);
    let centers = [vec3(-2., 3., 6.), vec3(2., 3., -6.)];
    batch.place(&r, &centers.map(|v| [v.x, v.y, v.z, 1., 0.]));
    let eye = vec3(0., 3., 12.);
    let aim = vec3(0., 3., 0.);
    for (width, height) in [(1008, 630), (1360, 566), (720, 960)] {
        r.resize_frame(width, height);
        for (i, rig) in [
            Rig::orthographic(eye, aim, Vec3::Y, 10.)?,
            Rig::perspective(eye, aim, 1.)?,
        ]
        .into_iter()
        .enumerate()
        {
            stage.draw(
                &mut r,
                None,
                aim,
                rig.camera(std::slice::from_ref(&batch)),
                |ui| {
                    for center in centers {
                        assert!(ui.project(center).distance(rig.project(center).unwrap()) < 0.01);
                    }
                },
            );
            let image = r.readback()?;
            let mut widths = [0; 2];
            for (n, center) in centers.into_iter().enumerate() {
                let frame = Vec2::new(width as f32, height as f32);
                let scale = (frame / DESIGN_SIZE).min_element();
                let pixel =
                    (rig.project(center).unwrap() - DESIGN_SIZE * 0.5) * scale + frame * 0.5;
                let xs: Vec<_> = (0..image.width())
                    .filter(|&x| {
                        let [red, green, blue, _] = image[(x, pixel.y as u32)].0;
                        (x < image.width() / 2) == (n == 0)
                            && red.saturating_sub(green) > 60
                            && blue.saturating_sub(green) > 60
                    })
                    .collect();
                assert!(xs.len() >= 12, "missing block {n}, lens {:?}", rig.lens());
                let mid = (*xs.first().unwrap() + *xs.last().unwrap() + 1) as f32 * 0.5;
                assert!(
                    (mid - pixel.x).abs() < 3.,
                    "projected {pixel:?}, rendered x {mid}"
                );
                widths[n] = xs.len();
            }
            eprintln!("{:?} measured widths in pixels {widths:?}", rig.lens());
            if i == 0 {
                assert!(widths[0].abs_diff(widths[1]) <= 2);
            } else {
                assert!((2.85..3.15).contains(&(widths[0] as f32 / widths[1] as f32)));
            }
        }
    }
    Ok(())
}
