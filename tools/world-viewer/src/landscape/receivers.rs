//! Bound the sun texels that any receiver in this camera can read. Keep
//! casters outside the camera, since their shadows may fall inside it.
use glam::{DVec2, DVec3, Mat4};

use super::SUN_SIDE as SIDE;
// Six texels of PCSS, up to 2.6 of normal bias, bilinear sampling and
// a margin for projection rounding and subpixel rasterisation.
const GUARD: f64 = 12. * 2. / SIDE as f64;

fn corners(camera: Mat4, light: Mat4) -> Option<[DVec2; 8]> {
    let vp = camera.as_dmat4();
    if !vp.is_finite() || vp.determinant().abs() < 1e-15 {
        return None;
    }
    let project = light.as_dmat4() * vp.inverse();
    let mut points = [DVec2::ZERO; 8];
    for (i, point) in points.iter_mut().enumerate() {
        let corner = DVec3::new(
            2. * (i & 1) as f64 - 1.,
            (i & 2) as f64 - 1.,
            (i >> 2) as f64,
        );
        let p = project * corner.extend(1.);
        if !p.is_finite() || p.w <= 1e-9 {
            return None;
        }
        *point = DVec2::new(p.x, -p.y) / p.w;
    }
    Some(points)
}

fn scissor(points: &[DVec2; 8]) -> [u32; 4] {
    let mut lo = DVec2::ONE;
    let mut hi = DVec2::NEG_ONE;
    for &point in points {
        lo = lo.min(point);
        hi = hi.max(point);
    }
    let pixels = |p: DVec2| (p.clamp(DVec2::NEG_ONE, DVec2::ONE) + 1.) * (0.5 * SIDE as f64);
    let start = pixels(lo - GUARD).floor().as_uvec2();
    let end = pixels(hi + GUARD).ceil().as_uvec2();
    [start.x, start.y, end.x - start.x, end.y - start.y]
}

// Each projected silhouette edge cuts off a half-plane that no receiver
// can reach. Cover its outside with depth zero so early depth testing can
// reject foliage there before sampling alpha. In the [-1,1] square the
// tangent coordinate and normal coordinate are both bounded by sqrt(2).
fn outside(points: &[DVec2; 8]) -> Vec<[f32; 2]> {
    let mut triangles = Vec::new();
    for i in 0..8 {
        for bit in [1, 2, 4] {
            if i & bit != 0 {
                continue;
            }
            let edge = points[i | bit] - points[i];
            let Some(mut n) = edge.perp().try_normalize() else {
                continue;
            };
            let mut d = n.dot(points[i]);
            if !(-2. ..=2.).contains(&d) {
                continue;
            }
            let mut low = f64::INFINITY;
            let mut high = f64::NEG_INFINITY;
            for p in points {
                low = low.min(p.dot(n));
                high = high.max(p.dot(n));
            }
            if d - low < 1e-7 {
                n = -n;
                d = -low;
            } else if high - d < 1e-7 {
                d = high;
            } else {
                continue;
            }
            d += GUARD;
            if d >= n.x.abs() + n.y.abs() {
                continue;
            }
            let at = n * d;
            let t = n.perp() * 4.;
            triangles.extend([at - t, at + t, n * 6.].map(|v| [v.x as f32, -v.y as f32]));
        }
    }
    triangles
}

pub(super) fn restrict(
    pass: &mut wgpu::RenderPass,
    camera: Mat4,
    light: Mat4,
    r: &super::Renderer,
    pipeline: &wgpu::RenderPipeline,
    stream: &mut super::Stream,
) {
    if let Some(points) = corners(camera, light) {
        let [x, y, w, h] = scissor(&points);
        if w > 0 && h > 0 {
            pass.set_scissor_rect(x, y, w, h);
        }
        let triangles = outside(&points);
        if let Some(buffer) =
            stream.upload(r, "sun receiver mask", bytemuck::cast_slice(&triangles))
        {
            pass.set_pipeline(pipeline);
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..triangles.len() as u32, 0..1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn invalid_projection_leaves_the_full_map() {
        assert!(corners(Mat4::ZERO, Mat4::IDENTITY).is_none());
        assert!(corners(Mat4::IDENTITY, Mat4::NAN).is_none());
    }

    #[test]
    fn every_cut_leaves_room_for_bias_and_soft_shadows() {
        let projection = Mat4::perspective_rh(1.1, 1.6, 0.06, 240.);
        let sun = Vec3::new(-0.4, 0.8, 0.45).normalize();
        let eye = Vec3::new(18., 7., -33.);
        let mut cuts = 0;
        let mut trimmed = 0;
        for half in [24., 68., 260.] {
            let light = super::super::cascade_matrix(eye, sun, half).0;
            for i in 0..32 {
                let a = i as f32 * std::f32::consts::TAU / 32.;
                let dir = Vec3::new(a.sin(), -0.25, a.cos()).normalize();
                let camera = projection * Mat4::look_to_rh(eye, dir, Vec3::Y);
                let points = corners(camera, light).unwrap();
                let [x, y, w, h] = scissor(&points);
                trimmed += usize::from(w < SIDE || h < SIDE);
                let triangles = outside(&points);
                cuts += triangles.len() / 3;
                for p in points {
                    for offset in [DVec2::X, DVec2::Y, -DVec2::X, -DVec2::Y] {
                        let sample = (p + GUARD * offset).clamp(DVec2::NEG_ONE, DVec2::ONE);
                        let px = (sample + 1.) * (SIDE / 2) as f64;
                        assert!((x as f64..=(x + w) as f64).contains(&px.x));
                        assert!((y as f64..=(y + h) as f64).contains(&px.y));
                    }
                    for tri in triangles.chunks_exact(3) {
                        let point = |j: usize| DVec2::new(tri[j][0] as f64, -tri[j][1] as f64);
                        let n = (point(2) - (point(0) + point(1)) * 0.5).normalize();
                        assert!(n.dot(point(0) - p) >= GUARD - 1e-5);
                    }
                }
            }
        }
        assert!(cuts > 0 && trimmed > 0);
    }
}
