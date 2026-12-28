use glam::{Vec2, Vec3};
use gw_room::{DOOR, Layout, Observation, Pose};
pub use world_viewer::font::{FONT, glyph};

pub fn lamp_offset(width: f32) -> f32 {
    1.35_f32.min(width * 0.5 - 0.14)
}
pub type Vertex = [f32; 10];
type Color = [f32; 3];
const OAK: Color = [0.16, 0.063, 0.029];
const BRASS: Color = [0.8, 0.46, 0.11];
const IRON: Color = [0.035, 0.048, 0.074];
const TEAL: Color = [0.012, 0.23, 0.24];
const STONE: Color = [0.28, 0.32, 0.42];

#[derive(Default)]
pub struct Geometry(pub Vec<Vertex>);
impl Geometry {
    fn tri(&mut self, a: Vec3, b: Vec3, c: Vec3, color: Color, kind: f32) {
        let n = (b - a).cross(c - a).normalize();
        for p in [a, b, c] {
            self.0.push([
                p.x, p.y, p.z, n.x, n.y, n.z, color[0], color[1], color[2], kind,
            ]);
        }
    }
    fn quad(&mut self, center: Vec3, u: Vec3, v: Vec3, color: Color, kind: f32) {
        let a = center - u - v;
        let c = center + u + v;
        self.tri(a, center + u - v, c, color, kind);
        self.tri(c, center - u + v, a, color, kind);
    }
    fn block(&mut self, p: [f32; 3], size: [f32; 3], color: Color) {
        let center = Vec3::from_array(p);
        let axes = [
            Vec3::X * size[0] * 0.5,
            Vec3::Y * size[1] * 0.5,
            Vec3::Z * size[2] * 0.5,
        ];
        for i in 0..3 {
            let a = axes[i];
            let b = axes[(i + 1) % 3];
            let c = axes[(i + 2) % 3];
            self.quad(center + a, b, c, color, 0.);
            self.quad(center - a, c, b, color, 0.);
        }
    }
    fn jewel(&mut self, center: Vec3, size: f32, color: Color, kind: f32) {
        let ring = |i: i32| {
            let a = i as f32 * std::f32::consts::FRAC_PI_3;
            center + Vec3::new(a.cos(), 0., a.sin()) * size
        };
        for i in 0..6 {
            self.tri(
                center + Vec3::Y * size * 1.65,
                ring(i + 1),
                ring(i),
                color,
                kind,
            );
            self.tri(
                center - Vec3::Y * size * 1.65,
                ring(i),
                ring(i + 1),
                color,
                kind,
            );
        }
    }
    fn lamp(&mut self, x: f32) {
        self.block([x, 1.62, 0.22], [0.12, 0.42, 0.26], IRON);
        self.block([x, 1.52, 0.37], [0.22, 0.09, 0.22], BRASS);
        self.block([x, 1.96, 0.37], [0.23, 0.07, 0.23], IRON);
        self.jewel(Vec3::new(x, 1.74, 0.37), 0.12, [1., 0.49, 0.1], 2.);
        for dx in [-0.09, 0.09] {
            self.block([x + dx, 1.75, 0.45], [0.016, 0.42, 0.016], IRON);
        }
    }
    fn transform_from(&mut self, start: usize, pose: Pose) {
        for v in &mut self.0[start..] {
            let p = pose.point3(Vec3::from_slice(v));
            let n = pose.vector3(Vec3::from_slice(&v[3..]));
            v[..3].copy_from_slice(&p.to_array());
            v[3..6].copy_from_slice(&n.to_array());
        }
    }
    fn door(&mut self, moving: bool, pending: bool) {
        for v in include_bytes!("door.bin").as_chunks::<40>().0 {
            let mut vertex: Vertex = std::array::from_fn(|i| {
                f32::from_le_bytes(v[4 * i..4 * i + 4].try_into().unwrap())
            });
            if (vertex[9] == 1.) != moving {
                continue;
            }
            if moving {
                vertex[1] += DOOR.pivot.y;
                if pending {
                    vertex[9] = 5.;
                }
            }
            self.0.push(vertex);
        }
    }
    pub fn leaves(
        &mut self,
        layout: &Layout,
        state: &Observation,
        exported: Option<&super::archive::Leaves>,
    ) {
        for part in &layout.partitions {
            let door = &state.doors[&part.id];
            let start = self.0.len();
            if let Some(leaves) = exported {
                self.0.extend_from_slice(&leaves[&part.id].0);
                if door.pending.is_some() {
                    for v in &mut self.0[start..] {
                        if v[9] == 1. {
                            v[9] = 5.;
                        }
                    }
                }
            } else {
                self.door(true, door.pending.is_some());
            }
            self.transform_from(start, part.leaf_pose(door.angle_deg));
        }
    }
    pub fn hall(layout: &Layout) -> Self {
        let mut g = Self::default();
        let Vec2 { x: rx, y: rz } = layout.half_size;
        let ends = [-rz - 0.11, rz + 0.11].map(|z| {
            (
                Pose {
                    xz: Vec2::new(0., z),
                    yaw_deg: 0.,
                },
                rx,
                false,
            )
        });
        for (pose, half, partition) in ends.into_iter().chain(
            layout
                .partitions
                .iter()
                .map(|p| (p.pose, p.width * 0.5, true)),
        ) {
            let first = g.0.len();
            let z = 0.;
            let jamb = DOOR.opening * 0.5 + 0.205;
            if partition {
                g.door(false, false);
                for sign in [-1., 1.] {
                    g.block(
                        [sign * (half + jamb) * 0.5, 1.8, z],
                        [half - jamb, 3.6, 0.18],
                        IRON,
                    );
                }
                g.block(
                    [0., (3.6 + DOOR.lintel) * 0.5, z],
                    [jamb * 2., 3.6 - DOOR.lintel, 0.18],
                    IRON,
                );
            } else {
                g.block([0., 1.8, z], [half * 2. + 0.05, 3.6, 0.18], IRON);
            }
            for row in 0..9 {
                let y = row as f32 * 0.4 + 0.2;
                for side in [-1., 1.] {
                    let start = if partition && y < DOOR.lintel {
                        jamb
                    } else {
                        0.
                    };
                    let w = (half - start) / 3.;
                    for i in 0..3 {
                        let x = side * (start + (i as f32 + 0.5) * w);
                        let tint = 0.52 + ((i + row * 7) % 5) as f32 * 0.062;
                        g.block(
                            [x, y, z],
                            [w - 0.009, 0.392, 0.245],
                            STONE.map(|v| v * tint),
                        );
                    }
                }
            }
            for x in [-half + 0.2, -0.79, 0.79, half - 0.2] {
                g.block([x, 1.8, z], [0.16, 3.6, 0.33], OAK);
                for y in [0.15, 2.28, 3.28] {
                    g.block([x, y, z], [0.194, 0.14, 0.36], IRON);
                }
            }
            g.block([0., 2.25, z], [half * 2., 0.17, 0.37], OAK);
            for sign in [-1., 1.] {
                if partition {
                    g.lamp(sign * lamp_offset(half * 2.));
                }
                let x = sign * (half - 0.88);
                if half >= 2.4 {
                    let z = if partition { 0.155 } else { 0.28 };
                    g.block([x, 1.96, z], [0.75, 2.06, 0.032], TEAL);
                    for dx in [-0.315, 0.315] {
                        g.block([x + dx, 1.96, z + 0.022], [0.023, 2.06, 0.018], BRASS);
                    }
                    for y in [1., 2.91] {
                        g.block([x, y, z + 0.02], [0.76, 0.035, 0.024], BRASS);
                    }
                    g.jewel(Vec3::new(x, 1.98, z + 0.036), 0.23, BRASS, 0.);
                }
            }
            g.transform_from(first, pose);
        }
        for sign in [-1., 1.] {
            g.block([sign * (rx + 0.1), 1.8, 0.], [0.2, 3.6, 2. * rz], STONE);
            for z in 1 - rz.ceil() as i32..rz.ceil() as i32 {
                g.block([sign * rx, 1.8, z as f32], [0.16, 3.6, 0.18], OAK);
            }
            for y in [0.18, 1.1, 2.85] {
                g.block([sign * rx, y, 0.], [0.2, 0.11, 2. * rz], OAK);
            }
        }
        g.block([0., 3.65, 0.], [2. * rx, 0.12, 2. * rz], OAK);
        for z in 1 - rz.ceil() as i32..rz.ceil() as i32 {
            g.block([0., 3.4, z as f32], [2. * rx, 0.34, 0.21], OAK);
        }
        g.block([0., -0.07, 0.], [2. * rx, 0.07, 2. * rz], IRON);
        for i in 0..(rx * 10.).ceil() as i32 {
            for j in 0..rz.ceil() as i32 {
                let tone = 0.72 + ((i * 3 + j * 7) % 9) as f32 * 0.05;
                g.block(
                    [-rx + 0.1 + i as f32 * 0.2, -0.04, -rz + 1. + j as f32 * 2.],
                    [0.197, 0.08, 1.993],
                    OAK.map(|v| v * tone),
                );
            }
        }
        for z in [-0.46 * rz, 0.46 * rz] {
            g.block([0., 0.004, z], [1.36, 0.008, 0.788 * rz], TEAL);
            for x in [-0.62, -0.56, 0.56, 0.62] {
                g.block([x, 0.01, z], [0.022, 0.005, 0.788 * rz], BRASS);
            }
            for i in -3..=3 {
                let a = Vec3::new(0., 0.014, z + i as f32 * 0.1 * rz);
                let u = Vec3::new(0.095, 0., 0.095);
                let v = Vec3::new(0.095, 0., -0.095);
                g.quad(a, u, v, BRASS, 0.);
                g.quad(a + Vec3::Y * 0.002, u * 0.7, v * 0.7, TEAL, 0.);
            }
        }
        for (y, w, h, c) in [
            (0.1, 0.84, 0.2, IRON),
            (0.49, 0.62, 0.58, STONE),
            (0.8, 0.77, 0.08, BRASS),
            (0.88, 0.84, 0.08, IRON),
        ] {
            g.block([layout.altar.x, y, layout.altar.y], [w, h, w], c);
        }
        g.jewel(
            Vec3::new(layout.altar.x, 1.41, layout.altar.y),
            0.23,
            [0.04, 1., 0.85],
            3.,
        );
        // Brass spokes and luminous glass on the far wall.
        let center = Vec3::new(0., 1.95, -rz + 0.16);
        for i in 0..24 {
            let angle = i as f32 * std::f32::consts::TAU / 24.;
            let radial = Vec3::new(angle.cos(), angle.sin(), 0.);
            let tangent = Vec3::new(-angle.sin(), angle.cos(), 0.);
            g.quad(
                center + radial * 0.79,
                radial * 0.046,
                tangent * 0.108,
                BRASS,
                0.,
            );
            g.quad(
                center + radial * 0.62,
                radial * 0.09,
                tangent * 0.052,
                [0.025, 0.52, 0.63],
                2.,
            );
            if i % 3 == 0 {
                g.quad(
                    center + radial * 0.36 + Vec3::Z * 0.02,
                    radial * 0.43,
                    tangent * 0.012,
                    BRASS,
                    0.,
                );
            }
        }
        g
    }
    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color) {
        self.quad(
            Vec3::new(x + w * 0.5, y + h * 0.5, 0.),
            Vec3::X * w * 0.5,
            Vec3::Y * h * 0.5,
            color,
            4.,
        );
    }
    pub fn width(text: &str) -> f32 {
        text.bytes().map(|b| glyph(b).advance).sum()
    }
    pub fn text(&mut self, mut x: f32, y: f32, text: &str, color: Color) {
        for b in text.bytes() {
            let glyph = glyph(b);
            for &(dx, dy, a) in &glyph.pixels {
                let start = self.0.len();
                self.rect(x + dx, y + dy, 1., 1., color);
                for v in &mut self.0[start..] {
                    v[5] = a;
                }
            }
            x += glyph.advance;
        }
    }
}
