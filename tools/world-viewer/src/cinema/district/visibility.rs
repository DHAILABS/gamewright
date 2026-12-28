use super::*;
/// Conservative maximum-depth pyramid. Use 1 for empty pixels, ordinary 0..1 depth.
pub struct Pyramid(Vec<(usize, usize, Vec<f32>)>);
impl Pyramid {
    pub fn new(mut w: usize, mut h: usize, depth: &[f32]) -> Result<Self> {
        ensure!(
            w > 0
                && h > 0
                && w.checked_mul(h) == Some(depth.len())
                && depth.iter().all(|v| (0.0..=1.).contains(v)),
            "bad depth map"
        );
        let mut all = vec![(w, h, depth.to_vec())];
        while w > 1 || h > 1 {
            let (x, y) = (w.div_ceil(2), h.div_ceil(2));
            let mut next = vec![0f32; x * y];
            for (i, &z) in all.last().unwrap().2.iter().enumerate() {
                let k = i / w / 2 * x + i % w / 2;
                next[k] = next[k].max(z);
            }
            all.push((x, y, next));
            w = x;
            h = y;
        }
        Ok(Self(all))
    }
    pub fn occluded(&self, vp: Mat4, p: Vec3, r: f32) -> bool {
        let (mut lo, mut hi) = (Vec3::ONE, Vec3::NEG_ONE);
        for i in 0..8 {
            let e = |bit| if i & bit == 0 { -r } else { r };
            let q = vp * (p + Vec3::new(e(1), e(2), e(4))).extend(1.);
            if !q.is_finite() || q.w <= 0. || q.z <= 0. {
                return false;
            }
            lo = lo.min(q.truncate() / q.w);
            hi = hi.max(q.truncate() / q.w);
        }
        if lo.x > hi.x || lo.y > hi.y {
            return false;
        }
        let (w, h, _) = self.0[0];
        let xy = |x: f32, y: f32| {
            (
                ((x * 0.5 + 0.5) * w as f32) as usize,
                ((0.5 - y * 0.5) * h as f32) as usize,
            )
        };
        let ((a, b), (c, d)) = (xy(lo.x, hi.y), xy(hi.x, lo.y));
        let span = (c - a).max(d - b).max(1);
        let k = (span.ilog2() as usize)
            .saturating_sub(1)
            .min(self.0.len() - 1);
        let (stride, rows, ref depths) = self.0[k];
        (b >> k..=(d >> k).min(rows - 1)).all(|y| {
            (a >> k..=(c >> k).min(stride - 1)).all(|x| depths[y * stride + x] + 0.0002 < lo.z)
        })
    }
}
/// Scale internal shading at a frame boundary. The display resolution stays fixed.
#[derive(Default)]
pub struct Resolution {
    pressure: i32,
}
impl Resolution {
    pub fn sample(&mut self, ms: f32, target: f32, scale: f32) -> Option<f32> {
        if !ms.is_finite()
            || !target.is_finite()
            || target <= 0.
            || ms < 0.
            || !(0.25..=1.).contains(&scale)
        {
            return None;
        }
        self.pressure = if ms > target * 1.06 {
            self.pressure.max(0) + 1
        } else if ms < target * 0.78 {
            self.pressure.min(0) - 1
        } else {
            0
        };
        if self.pressure < 4 && self.pressure > -45 {
            return None;
        }
        let step = if self.pressure >= 4 { -0.1 } else { 0.05 };
        self.pressure = 0;
        let next = (scale + step).clamp(0.25, 1.);
        (next != scale).then_some(next)
    }
}
impl Scene {
    pub fn rescale(
        &mut self,
        plan: &mut Plan,
        cache: &PipelineCache,
        root: &Path,
        history: &mut History,
        scale: f32,
    ) -> Result<()> {
        let previous = std::mem::replace(&mut plan.scale, scale);
        match Scene::bind(
            &self.device,
            &self.queue,
            self.extent,
            self.geometry.clone(),
            cache,
            plan,
            root,
        ) {
            Ok(new) => {
                *self = new;
                history.reset();
                Ok(())
            }
            Err(e) => {
                plan.scale = previous;
                Err(e)
            }
        }
    }
}
#[test]
fn hole_and_near_plane_survive() {
    let mut d = vec![0.1; 63];
    d[31] = 1.;
    let p = Pyramid::new(9, 7, &d).unwrap();
    assert!(!p.occluded(Mat4::IDENTITY, Vec3::Z * 0.5, 0.13));
    assert!(p.occluded(Mat4::IDENTITY, Vec3::new(-0.65, 0., 0.5), 0.1));
    assert!(!p.occluded(Mat4::IDENTITY, Vec3::ZERO, 0.2));
    let mut r = Resolution::default();
    for _ in 0..3 {
        assert_eq!(r.sample(20., 16., 1.), None);
    }
    assert_eq!(r.sample(20., 16., 1.), Some(0.9));
    for _ in 0..44 {
        assert_eq!(r.sample(7., 16., 0.9), None);
    }
    assert_eq!(r.sample(7., 16., 0.9), Some(0.95));
}
