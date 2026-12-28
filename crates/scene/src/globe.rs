//! Orthographic globe camera. Geographic coordinates are [latitude, longitude]
//! in degrees. Screen coordinates are pixels with the origin at top left.
#[derive(Clone, Copy)]
pub struct Globe {
    pub center: [f64; 2],
    pub origin: [f64; 2],
    pub radius: f64,
}
fn wrap(lon: f64) -> f64 {
    (lon + 180.).rem_euclid(360.) - 180.
}
impl Globe {
    fn normal(self, [x, y]: [f64; 2]) -> Option<[f64; 3]> {
        let u = (x - self.origin[0]) / self.radius;
        let v = (self.origin[1] - y) / self.radius;
        let z = (1. - u * u - v * v).sqrt();
        z.is_finite().then_some([u, v, z])
    }
    pub fn point(self, pixel: [f64; 2]) -> Option<[f64; 2]> {
        let [u, v, z] = self.normal(pixel)?;
        let (s, c) = self.center[0].to_radians().sin_cos();
        Some([
            (v * c + z * s).clamp(-1., 1.).asin().to_degrees(),
            wrap(self.center[1] + u.atan2(z * c - v * s).to_degrees()),
        ])
    }
    pub fn project(self, [lat, lng]: [f64; 2]) -> Option<[f64; 2]> {
        let (s, c) = self.center[0].to_radians().sin_cos();
        let (a, b) = lat.to_radians().sin_cos();
        let (x, y) = (lng - self.center[1]).to_radians().sin_cos();
        if s * a + c * b * y < 0. {
            return None;
        }
        Some([
            self.origin[0] + self.radius * b * x,
            self.origin[1] - self.radius * (c * a - s * b * y),
        ])
    }
    /// Solve for the new centre that keeps a geographic point under the pointer.
    pub fn centered_on(self, [lat, lon]: [f64; 2], pixel: [f64; 2]) -> Option<[f64; 2]> {
        let [u, v, z] = self.normal(pixel)?;
        let a = (lat.to_radians().sin() / v.hypot(z)).clamp(-1., 1.).asin() - v.atan2(z);
        let b = lon - u.atan2(z * a.cos() - v * a.sin()).to_degrees();
        a.is_finite()
            .then_some([a.to_degrees().clamp(-90., 90.), wrap(b)])
    }
}
/// Fractional XYZ tile coordinates, with the Web Mercator latitude cutoff.
pub fn tile_xy([lat, lon]: [f64; 2], z: u32) -> [f64; 2] {
    let n = 2f64.powi(z as i32);
    [
        (wrap(lon) + 180.) / 360. * n,
        (1. - lat
            .clamp(-85.05112877, 85.05112877)
            .to_radians()
            .tan()
            .asinh()
            / std::f64::consts::PI)
            * n
            / 2.,
    ]
}
#[test]
fn geographic_round_trip() {
    let g = Globe {
        center: [54., 179.],
        origin: [30., 40.],
        radius: 25.,
    };
    let p = g.project([55., -170.]).unwrap();
    let [lat, lon] = g.point(p).unwrap();
    assert!((lat - 55.).abs() < 1e-8 && (lon + 170.).abs() < 1e-8);
    assert!(g.project([-54., -1.]).is_none());
    assert_eq!(tile_xy([0., 180.], 4), [0., 8.]);
}
