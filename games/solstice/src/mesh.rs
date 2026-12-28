use super::*;
pub type Color = Vec3;
pub const GOLD: Color = vec3(0.92, 0.42, 0.065);
const TIMBER: Color = vec3(0.245, 0.039, 0.019);
const RED: Color = vec3(0.58, 0.058, 0.037);
const TILE: Color = vec3(0.013, 0.088, 0.136);
const SHADOW: Color = vec3(0.052, 0.079, 0.117);
const STONE: Color = vec3(0.30, 0.315, 0.35);
const PINE: Color = vec3(0.023, 0.108, 0.106);
const SNOW: Color = vec3(0.86, 0.93, 1.);
const ICE: Color = vec3(0.16, 0.68, 0.94);
const LIGHT: Color = vec3(1., 0.31, 0.051);
#[derive(Default)]
pub struct Mesh(pub Vec<f32>);
fn dir(a: f32) -> Vec3 {
    vec3(a.cos(), 0., a.sin())
}
impl Mesh {
    pub fn point(&mut self, p: Vec3, n: Vec3, c: Vec3, kind: f32) {
        self.0
            .extend([p.x, p.y, p.z, n.x, n.y, n.z, c.x, c.y, c.z, kind]);
    }
    fn tri(&mut self, a: Vec3, b: Vec3, c: Vec3, t: Vec3, k: f32) {
        let n = (b - a).cross(c - a).normalize_or_zero();
        for q in [a, b, c] {
            self.point(q, n, t, k);
        }
    }
    fn quad(&mut self, a: Vec3, b: Vec3, c: Vec3, d: Vec3, t: Vec3, k: f32) {
        self.tri(a, b, c, t, k);
        self.tri(c, d, a, t, k);
    }
    fn block(&mut self, p: Vec3, s: Vec3, c: Vec3, k: f32) {
        let mut x = Vec3::X * s.x * 0.5;
        let mut y = Vec3::Y * s.y * 0.5;
        let mut z = Vec3::Z * s.z * 0.5;
        for _ in 0..3 {
            for w in [-1., 1.] {
                let m = p + w * z;
                self.quad(
                    m - x * w - y,
                    m + x * w - y,
                    m + x * w + y,
                    m - x * w + y,
                    c,
                    k,
                );
            }
            (x, y, z) = (y, z, x);
        }
    }
    fn rod(&mut self, p: Vec3, b: Vec3, r: f32, h: f32, t: Vec3, k: f32, sides: usize) {
        let axis = (b - p).normalize_or_zero();
        let x = axis.any_orthonormal_vector();
        let y = axis.cross(x);
        let ring = |i| {
            let a = TAU * i as f32 / sides as f32;
            x * a.cos() + y * a.sin()
        };
        for i in 0..sides {
            let (l, n) = (ring(i), ring(i + 1));
            self.tri(p + r * l, p + r * n, b + h * n, t, k);
            if h > 0.001 {
                self.tri(b + h * n, b + h * l, p + r * l, t, k);
                self.tri(b, b + h * l, b + h * n, t, k);
            }
            if r > 0.001 {
                self.tri(p, p + r * n, p + r * l, t, k);
            }
        }
    }
    fn post(&mut self, p: Vec3, ht: f32, r: f32, r2: f32, c: Vec3, k: f32, sides: usize) {
        self.rod(p, p + Vec3::Y * ht, r, r2, c, k, sides);
    }
    fn gem(&mut self, p: Vec3, r: f32, c: Vec3, k: f32) {
        self.post(p, r * 1.55, r, 0., c, k, 6);
        self.post(p, -r * 1.55, r, 0., c, k, 6);
    }
    fn boulder(&mut self, p: Vec3, s: Vec3, seed: u32) {
        let mut last = [p; 6];
        for j in 0..3 {
            let mut next = [p; 6];
            for (i, v) in next.iter_mut().enumerate() {
                let f = hash(seed + 100 * j + i as u32);
                *v = p + s
                    * (dir(i as f32 * TAU / 6. + j as f32 * 0.24)
                        * [1.1, 0.95, 0.65][j as usize]
                        * (0.8 + 0.3 * f)
                        + vec3(0.2 * f, [0., 0.59, 0.86][j as usize] + f * 0.16, 0.));
            }
            for i in 0..6 {
                let h = (i + 1) % 6;
                if j > 0 {
                    let c = SHADOW.lerp(STONE, hash(seed + i as u32 * 5) * 0.65);
                    self.quad(last[h], last[i], next[i], next[h], c, 0.);
                }
                if j == 2 {
                    self.tri(p + s * Vec3::Y * 1.1, next[h], next[i], SNOW, 0.);
                }
            }
            last = next;
        }
    }
    fn fir(&mut self, p: Vec3, h: f32, id: u32, near: bool) {
        let sides = if near { 10 } else { 6 };
        let rings = if near { 5 } else { 3 };
        let tone = PINE.lerp(vec3(0.033, 0.235, 0.202), hash(id));
        if near {
            self.post(
                p - Vec3::Y * 0.3,
                h * 0.75,
                0.024 * h,
                0.009 * h,
                SHADOW,
                0.,
                5,
            );
        }
        for j in 0..rings {
            let y = j as f32 / rings as f32;
            let r = h * (0.195 - y * 0.121) * (0.88 + 0.18 * hash(id * 17 + j));
            let center = p + Vec3::Y * h * (0.121 + y * 0.745);
            let tip = center + Vec3::Y * h * (0.385 - y * 0.12);
            let rim = |i: u32| {
                let f = hash(id * 11 + i + 135 * j);
                center
                    + r * (dir(2. * PI * i as f32 / sides as f32
                        + id as f32 * 0.032
                        + j as f32 * 0.4)
                        * (0.76 + 0.34 * f)
                        + Vec3::Y * (0.48 * f - 0.19))
            };
            for i in 0..sides {
                let (a, b) = (rim(i), rim((i + 1) % sides));
                let a1 = a.lerp(tip, 0.19 + 0.19 * hash(id + i));
                let b1 = b.lerp(tip, 0.19 + 0.19 * hash(id + (i + 1) % sides));
                self.quad(a, a1, b1, b, tone, 2.);
                self.tri(a1, tip, b1, SNOW * (0.72 + 0.28 * hash(id * 4 + i)), 2.);
                if near {
                    let m = (a + b) * 0.5 - Vec3::Y * 0.14 * r;
                    self.tri(a1, m, b1, SNOW * 0.8, 2.);
                    self.tri(a, center, b, tone * 0.42, 2.);
                }
            }
        }
    }
    fn lantern(&mut self, p: Vec3, size: f32) {
        self.post(p, 0.26 * size, 0.38 * size, 0.28 * size, STONE, 0., 6);
        self.post(
            p + Vec3::Y * 0.2 * size,
            0.84 * size,
            0.145 * size,
            0.11 * size,
            SHADOW,
            0.,
            6,
        );
        for (y, h, a, b, c, k) in [
            (1., 0.14, 0.37, 0.42, STONE, 0.),
            (1.14, 0.42, 0.248, 0.265, LIGHT, 4.),
            (1.56, 0.24, 0.52, 0.15, TILE, 0.),
            (1.64, 0.2, 0.472, 0.13, SNOW, 0.),
            (1.8, 0.25, 0.11, 0.004, GOLD, 3.),
        ] {
            self.post(
                p + Vec3::Y * y * size,
                h * size,
                a * size,
                b * size,
                c,
                k,
                6,
            );
        }
        for i in 0..4 {
            self.post(
                p + (dir(0.75 + PI * i as f32 * 0.5) * 0.238 + Vec3::Y * 1.14) * size,
                size * 0.43,
                0.034 * size,
                0.03 * size,
                TIMBER,
                0.,
                4,
            );
        }
    }
    fn arch(&mut self, p: Vec3, w: f32, s: f32) {
        let q = |x, y, z| p + vec3(x, y, z) * s;
        for side in [-1., 1.] {
            let x = w * side;
            self.post(q(x, -0.5, 0.), 5.3 * s, 0.255 * s, 0.221 * s, RED, 0., 10);
            for (y, h, r, c, k) in [
                (-0.24, 1., 0.32, SHADOW, 0.),
                (0.65, 0.14, 0.34, GOLD, 3.),
                (3.5, 0.28, 0.29, TIMBER, 0.),
                (4.3, 0.18, 0.33, GOLD, 3.),
                (4.5, 0.3, 0.43, RED, 0.),
            ] {
                self.post(q(x, y, 0.), s * h, r * s, r * s, c, k, 8);
            }
            self.rod(
                q(x, 3.3, 0.),
                q(x - side * 1.3, 4.63, 0.),
                s * 0.11,
                s * 0.11,
                TIMBER,
                0.,
                6,
            );
            self.rod(
                q(x - side * 0.67, 4.56, -0.2),
                q(x - side * 0.67, 3.4, -0.2),
                0.024,
                0.024,
                GOLD,
                3.,
                4,
            );
            self.gem(q(x - side * 0.67, 3.16, -0.2), 0.205 * s, LIGHT, 4.);
        }
        for i in 0..24 {
            let x = (i as f32 / 12. - 1.) * (w + 1.24);
            let y = 4.7 + 0.48 * (x / (w + 1.24)).powi(4);
            for (ht, wid, c, k) in [
                (y, 0.78, TIMBER, 0.),
                (y + 0.18, 1.05, TILE, 0.),
                (y + 0.31, 1.1, SNOW, 0.),
            ] {
                self.block(q(x, ht, 0.), vec3((w + 1.26) / 11., 0.18, wid) * s, c, k);
            }
        }
        self.block(
            q(0., 3.95, 0.),
            vec3(2. * w + 1.58, 0.23, 0.32) * s,
            RED,
            0.,
        );
        self.block(q(0., 4.21, -0.27), vec3(0.7, 1.16, 0.17) * s, GOLD, 3.);
        self.block(q(0., 4.21, -0.39), vec3(0.59, 1.05, 0.12) * s, TILE, 0.);
        self.gem(q(0., 4.21, -0.48), 0.207 * s, ICE, 14.);
    }
    fn pagoda(&mut self, p: Vec3, s: f32, levels: usize) {
        self.post(
            p - Vec3::Y * 4.,
            5. * s + 4.,
            s * 3.,
            s * 2.6,
            SHADOW,
            0.,
            8,
        );
        for j in 0..levels {
            let r = s * (3.25 - j as f32 * 0.29);
            let b = p + Vec3::Y * (0.72 + j as f32 * 2.72) * s;
            self.block(
                b + Vec3::Y * 0.76 * s,
                vec3(r * 1.09, s * 2.1, r * 1.09),
                TIMBER,
                0.,
            );
            for side in [-1., 1.] {
                for i in -3..=3 {
                    let t = i as f32 * r * 0.147;
                    for (m, dim) in [
                        (
                            vec3(t, s * 0.89, side * 0.55 * r),
                            vec3(0.11 * r, 0.98 * s, 0.08),
                        ),
                        (
                            vec3(side * 0.55 * r, s * 0.89, t),
                            vec3(0.08, 0.98 * s, 0.11 * r),
                        ),
                    ] {
                        self.block(b + m, dim, LIGHT, 5.);
                    }
                }
            }
            for side in 0..4 {
                let x = dir(side as f32 * PI * 0.5);
                let z = dir((side + 1) as f32 * PI * 0.5);
                for i in 0..12 {
                    let lip = |k: usize| {
                        let u = k as f32 / 6. - 1.;
                        b + ((x + z * u) * r + Vec3::Y * s * (1.66 + 0.58 * u.powi(4)))
                    };
                    let (a, h) = (lip(i), lip(i + 1));
                    let top = b + Vec3::Y * 3.62 * s;
                    self.quad(a, h, h - Vec3::Y * 0.23, a - Vec3::Y * 0.23, RED, 0.);
                    self.rod(a, h, 0.055 * s, 0.055 * s, GOLD, 3., 4);
                    self.tri(h, a, top, TILE, 0.);
                    self.tri(
                        h + Vec3::Y * 0.06,
                        a + Vec3::Y * 0.06,
                        top - Vec3::Y * 0.12,
                        SNOW * 0.88,
                        0.,
                    );
                    self.rod(a, top, 0.035 * s, 0.018 * s, TILE, 0., 4);
                    if i == 0 {
                        self.gem(a - Vec3::Y * 0.51 * s, s * 0.23, LIGHT, 4.);
                    }
                }
            }
        }
        let top = p + Vec3::Y * (levels as f32 * 2.72 + 1.52) * s;
        self.post(top, s * 2.6, s * 0.19, 0., GOLD, 3., 7);
        for i in 0..4 {
            self.post(
                top + Vec3::Y * (0.4 * i as f32) * s,
                0.18 * s,
                (0.53 - i as f32 * 0.09) * s,
                0.09 * s,
                GOLD,
                3.,
                8,
            );
        }
    }
}

pub fn valley() -> Mesh {
    let mut m = Mesh::default();
    let edge = |x, z| at(x as f32 * 0.38 - 22.8, z as f32 * 0.38 - 14.);
    for x in 0..120 {
        for z in 0..216 {
            for (i, j) in [
                (x, z),
                (x, z + 1),
                (x + 1, z + 1),
                (x, z),
                (x + 1, z + 1),
                (x + 1, z),
            ] {
                let v = edge(i, j);
                let n = (edge(i, j + 1) - edge(i, j - 1))
                    .cross(edge(i + 1, j) - edge(i - 1, j))
                    .normalize();
                m.point(v, n, SNOW, 1.);
            }
        }
    }
    for i in 0..84 {
        let a = TAU * (i as f32 / 84.);
        let p = vec3(0., -8., 27.) + dir(a) * (54. + hash(i) * 43.);
        let size = vec3(18. + hash(i + 32) * 20., 16. + hash(i + 56) * 29., 21.);
        let peak = p + size * vec3(0.1, 0.9, 0.06);
        for j in 0..13 {
            let corner =
                |j| p + size * dir(TAU * j as f32 / 13.) * (0.65 + hash(i * 21 + j) * 0.42);
            let (a, b) = (corner(j), corner((j + 1) % 13));
            let snowline = |v: Vec3, j| v.lerp(peak, 0.49 + 0.38 * hash(i * 99 + j));
            let (c, d) = (snowline(a, j), snowline(b, (j + 1) % 13));
            m.quad(a, c, d, b, TILE, 0.);
            m.tri(d, c, peak, SNOW * 0.87, 0.);
        }
    }
    for i in 0..620u32 {
        let z = hash(i * 31 + 5) * 81. - 12.;
        let x = (4.6 + hash(i * 71 + 3) * 17.) * if i % 2 == 0 { -1. } else { 1. };
        let p = at(x, z);
        if (x.abs() < 7. && z < 1.)
            || (x > 0. && x < 10. && z > 34. && z < 43.)
            || water(x, z) < 1.03
            || (x.abs() < 8. && z > 41.)
            || (x > 0. && (z - 29.).abs() < 7.)
        {
            continue;
        }
        let h = 3.7 + hash(i * 3 + 17) * 8.2;
        m.fir(p - Vec3::Y * 0.29, h, i, x.abs() < 11.);
    }
    for i in 0..172 {
        let z = hash(i * 31 + 11) * 76. - 10.;
        let x = (3.85 + hash(i * 7 + 6) * 16.) * if i % 2 == 0 { -1. } else { 1. };
        if x.abs() < 5. || water(x, z) < 0.94 {
            continue;
        }
        let scale = 0.49 + hash(i * 19) * 1.4;
        m.boulder(at(x, z) - Vec3::Y * 0.5, vec3(1.15, 1.67, 0.81) * scale, i);
    }
    for side in [-1., 1.] {
        for z in [0., 5., 11.5, 15., 37.6, 42., 47., 53.] {
            m.lantern(at(side * 2.83, z), 1.03);
        }
        for i in 0..6 {
            let base = at(3.8 * side, 19. + i as f32 * 3.) - Vec3::Y * 1.5;
            m.post(base, 2.42, 0.15, 0.12, SHADOW, 0., 6);
            m.gem(base + Vec3::Y * 2.52, 0.217, ICE, 14.);
        }
        for i in 0..18 {
            let p = at(side * (5. + hash(i) * 2.), -3. + i as f32 * 1.12);
            m.post(p - Vec3::Y * 0.2, 1.75, 0.198, 0.176, RED, 0., 8);
            m.gem(p + Vec3::Y * 1.7, 0.184, GOLD, 3.);
        }
    }
    m.pagoda(at(12., 30.), 1.08, 4);
    m.pagoda(at(-12., 45.), 1.38, 5);
    m.pagoda(at(9.6, 54.), 0.82, 3);
    m.pagoda(at(0., 63.), 1.05, 5);
    for (z, s) in [(2., 1.13), (9., 1.), (15.8, 0.89), (39.6, 1.), (49., 1.32)] {
        m.arch(at(0., z), 3.15, s);
    }
    // The bramble and ice seals are separate obstacles with persistent dissolve times.
    for i in 0..58 {
        let x = 7. * hash(i * 6 + 3) - 3.5;
        let mut p = vec3(x, 0.22, 8.53 + hash(i) * 1.1);
        for j in 0..4 {
            let b = p + vec3(
                hash(i * 19 + j) * 1.5 - 0.75,
                0.35 + 0.58 * hash(i + j * 91),
                0.32 * hash(i + j * 7) - 0.16,
            );
            m.rod(
                p,
                b,
                0.175 - 0.039 * j as f32,
                0.16 - 0.038 * j as f32,
                TIMBER * 0.55,
                6.,
                5,
            );
            m.rod(p, p + vec3(0.4, 0.3, -0.21), 0.115, 0., RED, 6., 4);
            p = b;
        }
        let q = vec3(x, 0.07, 39.05 + hash(i) * 1.12);
        m.rod(
            q,
            q + vec3(x * 0.28, 1.5 + hash(i * 41) * 2.68, 0.4 * hash(i + 2)),
            0.63,
            0.025,
            ICE,
            7.,
            5,
        );
    }
    let c = TARGETS[3] + Vec3::Y * 0.36;
    for i in 0..56 {
        let ring = |j| {
            let a = TAU * j as f32 / 56.;
            c + vec3(a.cos(), a.sin(), 0.) * 2.42
        };
        let (a, b) = (ring(i), ring(i + 1));
        m.rod(
            a,
            b,
            0.215,
            0.215,
            if i % 7 == 0 { GOLD } else { SHADOW },
            0.,
            8,
        );
        if i % 2 == 0 {
            m.gem(a - Vec3::Z * 0.21, 0.113, GOLD, 3.);
        }
        m.tri(c, a, b, TILE, 8.);
    }
    // Tufts with per-vertex wind weights.
    for i in 0..3100 {
        let z = -4. + hash(i * 97 + 31) * 61.;
        let x = (2.18 + hash(i * 47) * 8.) * if i % 2 == 0 { -1. } else { 1. };
        let p = at(x, z);
        if p.y < 0.12 {
            continue;
        }
        let tip = p + vec3(0.09 * hash(i), 0.13 + 0.31 * hash(i + 5), 0.);
        for u in [p - Vec3::X * 0.041, p + Vec3::X * 0.041, tip] {
            m.point(
                u,
                Vec3::Y,
                vec3(0.32, 0.28, 0.091),
                if u == tip { 13. } else { 12. },
            );
        }
    }
    m
}

pub fn lake() -> Mesh {
    let mut m = Mesh::default();
    let at = |x, z| vec3(x as f32 * 0.25 - 15.5, 0., z as f32 * 0.25 + 16.);
    for x in 0..124 {
        for z in 0..88 {
            m.quad(
                at(x, z),
                at(x, z + 1),
                at(x + 1, z + 1),
                at(x + 1, z),
                ICE,
                10.,
            );
        }
    }
    m
}

pub fn traveler(g: &Game) -> Mesh {
    let mut m = Mesh::default();
    let t = g.seconds();
    let move_by = (g.speed / 4.).min(1.);
    let bob = move_by * 0.048 * (g.stride * 2.).cos();
    let pose = |x: f32, y: f32, z: f32| {
        g.pos
            + vec3(
                x * g.yaw.cos() + z * g.yaw.sin(),
                y + bob,
                z * g.yaw.cos() - x * g.yaw.sin(),
            )
    };
    let robe = vec3(0.038, 0.051, 0.099);
    for side in [-1., 1.] {
        let march = g.stride.sin() * side * move_by;
        let rise = move_by * (side * g.stride.cos()).max(0.) * 0.23;
        let boot = pose(side * 0.136, 0.085 + rise - bob, march * 0.316);
        let knee = pose(
            side * 0.14,
            0.417 + rise * 0.38,
            0.064 + march * 0.15 + 0.106 * rise,
        );
        m.rod(
            pose(side * 0.118, 0.76, 0.),
            knee,
            0.125,
            0.098,
            robe,
            0.,
            7,
        );
        m.rod(knee, boot, 0.109, 0.083, TIMBER * 0.45, 0., 7);
        m.rod(
            boot,
            boot + vec3(g.yaw.sin(), 0., g.yaw.cos()) * 0.165,
            0.115,
            0.086,
            SHADOW,
            0.,
            8,
        );
        let arm = pose(side * 0.265, 1.23, 0.);
        let hand = pose(
            side * 0.45,
            0.891 + 0.29 * ease(t - g.cast.start, 1., 0.26),
            0.18 - 0.12 * march,
        );
        m.rod(arm, hand, 0.146, 0.081, robe, 0., 8);
        m.gem(arm, 0.159, GOLD, 3.);
        m.rod(hand, hand + Vec3::Y * 0.096, 0.117, 0.105, GOLD, 3., 8);
        if side > 0. {
            let b = hand + vec3(0., 0.77, 0.14);
            m.rod(hand - vec3(0., 0.78, 0.141), b, 0.031, 0.032, GOLD, 3., 6);
            m.gem(b + Vec3::Y * 0.11, 0.106, ICE, 14.);
            for k in [-1., 1.] {
                m.rod(
                    b - Vec3::Y * 0.09,
                    b + vec3(k * 0.145, 0.21, 0.),
                    0.042,
                    0.011,
                    GOLD,
                    3.,
                    5,
                );
            }
        }
    }
    m.post(pose(0., 0.57, 0.), 0.74, 0.325, 0.233, robe, 0., 10);
    m.post(pose(0., 0.81, 0.), 0.116, 0.296, 0.274, GOLD, 3., 10);
    m.post(pose(0., 1.19, 0.), 0.27, 0.298, 0.231, RED, 0., 10);
    m.post(pose(0., 1.39, 0.), 0.281, 0.248, 0.218, RED, 0., 12);
    m.rod(
        pose(0., 1.67, 0.),
        pose(0., 1.775, -0.13),
        0.219,
        0.014,
        RED,
        0.,
        12,
    );
    m.gem(pose(0., 1.55, 0.174), 0.15, SHADOW, 0.);
    let cape = |i: usize, j: usize| {
        let u = i as f32 / 5. - 1.;
        let v = j as f32 / 9.;
        pose(
            u * (0.262 + 0.171 * v) + 0.091 * v * (t * 3. + v).sin(),
            1.34 - v * (0.91 + 0.056 * (u * 5.).cos()),
            -0.202 - v * (0.24 + 0.38 * move_by)
                + (0.038 + 0.049 * v) * (u * 8. + t * 4. + v * 3.).sin(),
        )
    };
    for i in 0..10 {
        for j in 0..9 {
            let gold =
                j == 8 || i == 0 || i == 9 || ((i as i32 - 4).abs() + (j as i32 - 3).abs() == 2);
            m.quad(
                cape(i, j),
                cape(i + 1, j),
                cape(i + 1, j + 1),
                cape(i, j + 1),
                if gold { GOLD } else { RED },
                if gold { 3. } else { 11. },
            );
        }
    }
    m
}
#[path = "garden.rs"]
mod garden;
pub use garden::Garden;
