//! Append procedural scenery to a CPU triangle list shared by native and web games.
use glam::{Quat, Vec3, vec3};
use std::f32::consts::TAU;
pub type Colour = [f32; 3];
pub struct Shapes<'a>(pub &'a mut crate::rigid::Mesh);
impl Shapes<'_> {
    fn face(&mut self, v: [Vec3; 4], c: Colour) {
        for i in [0, 1, 2, 0, 2, 3] {
            let p = v[i];
            self.0.push([p.x, p.y, p.z, c[0], c[1], c[2]])
        }
    }
    pub fn block(&mut self, p: Vec3, size: Vec3, c: Colour) {
        self.oriented(p, size, Quat::IDENTITY, c)
    }
    pub fn oriented(&mut self, p: Vec3, size: Vec3, q: Quat, c: Colour) {
        for (x, y, z) in [
            (Vec3::X, Vec3::Y, Vec3::Z),
            (Vec3::Y, Vec3::Z, Vec3::X),
            (Vec3::Z, Vec3::X, Vec3::Y),
        ] {
            for d in [-1., 1.] {
                self.face(
                    [
                        z * d - x - y * d,
                        z * d + x - y * d,
                        z * d + x + y * d,
                        z * d - x + y * d,
                    ]
                    .map(|v| p + q * (v * size * 0.5)),
                    c,
                )
            }
        }
    }
    pub fn turn(&mut self, p: Vec3, n: u32, profile: &[(f32, f32)], c: Colour) {
        for i in 0..n {
            let point = |k: u32, (radius, h): (f32, f32)| {
                let a = (i + k) as f32 * TAU / n as f32;
                p + vec3(radius * a.sin(), h, radius * a.cos())
            };
            for w in profile.windows(2) {
                self.face(
                    [
                        point(0, w[0]),
                        point(1, w[0]),
                        point(1, w[1]),
                        point(0, w[1]),
                    ],
                    c,
                )
            }
        }
    }
}
