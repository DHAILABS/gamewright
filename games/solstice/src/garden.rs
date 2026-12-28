//! The second world. A causeway among floating, flowering islands.
use super::*;
use glam::Quat;
use gw_spatial::splat::Gaussian;

#[derive(Default)]
pub struct Garden {
    pub scenery: Mesh,
    pub blossoms: Vec<Gaussian>,
}
const BARK: Vec3 = vec3(0.117, 0.023, 0.036);
const LEAF: Vec3 = vec3(0.168, 0.345, 0.168);
const ROCK: Vec3 = vec3(0.18, 0.076, 0.17);

impl Garden {
    fn tree(&mut self, p: Vec3, size: f32, id: u32) {
        let sway = dir(id as f32 * 17.6);
        let trunk = p + (Vec3::Y * 1.53 + sway * 0.52) * size;
        let crown = trunk + (Vec3::Y * 1.24 - sway * 0.84) * size;
        let m = &mut self.scenery;
        m.rod(p, trunk, size * 0.35, size * 0.236, BARK, 22., 7);
        m.rod(trunk, crown, size * 0.25, size * 0.18, BARK, 22., 7);
        for j in 0..13 {
            let key = id * 4000 + j * 300;
            let outward = dir(hash(key + 1) * TAU);
            let joint = crown
                + (outward * (0.38 + hash(key + 3) * 0.9)
                    + Vec3::Y * (hash(key + 4) * 0.91 - 0.36))
                    * size;
            let tip = joint
                + (Vec3::Y * (0.44 + hash(key + 2) * 1.07) + outward * (0.5 + hash(key + 5)))
                    * size;
            m.rod(crown, joint, size * 0.128, size * 0.082, BARK, 22., 6);
            m.rod(joint, tip, size * 0.088, size * 0.017, BARK, 22., 5);
            let shade = hash(key + 21);
            for k in 0..142 {
                let seed = (key + k) * 9;
                let a = hash(seed + 3) * TAU;
                let r = hash(seed + 2).sqrt();
                let y = hash(seed + 4);
                let offset = dir(a) * r * (1.36 + 0.28 * hash(seed + 1))
                    + Vec3::Y * (y * 0.85 - 0.36 * r * r);
                let scale = size
                    * (if k < 20 {
                        0.25
                    } else {
                        0.034 + 0.083 * hash(seed + 5)
                    });
                let loc = tip + offset * size;
                let peach = vec3(1., 0.61, 0.46);
                let pink = vec3(1., 0.14, 0.29);
                let dark = vec3(0.338, 0.015, 0.086);
                let hue = dark
                    .lerp(pink, (y * 0.89 + shade * 0.35).min(1.))
                    .lerp(peach, y * y * hash(seed + 7));
                self.blossoms.push(Gaussian {
                    center: loc,
                    sigma: vec3(1.26, 0.54, 0.92) * scale,
                    rotation: Quat::from_rotation_y(a)
                        * Quat::from_rotation_z((hash(seed + 8) - 0.5) * 1.67),
                    rgb: hue,
                    opacity: if k < 20 { 0.67 } else { 0.96 },
                });
            }
        }
    }
    fn island(&mut self, p: Vec3, r: f32, id: u32) {
        let m = &mut self.scenery;
        m.post(p, -r * 1.8, r, r * 0.29, ROCK, 22., 13);
        m.post(p, 0.21, r * 1.02, r * 0.95, LEAF, 26., 13);
        for j in 0..17 {
            let key = id * 31 + j;
            let q = p + dir(j as f32 * TAU / 17.) * r * 0.84;
            let h = r * (0.31 + hash(key + 3) * 2.);
            m.post(
                q,
                -h,
                0.3 * r,
                0.18 * r,
                ROCK * (0.57 + hash(key) * 0.96),
                22.,
                5,
            );
            m.post(
                q,
                0.28,
                0.32 * r,
                0.25 * r,
                LEAF * (0.8 + hash(key + 2) * 0.61),
                26.,
                5,
            );
        }
        if id % 2 == 0 {
            let q = p - Vec3::Z * (r * 1.12);
            m.post(
                q + Vec3::Y * 0.25,
                -29.,
                r * 0.127,
                r * 0.18,
                vec3(0.13, 0.61, 0.91),
                25.,
                10,
            );
        }
    }
    pub fn new() -> Self {
        let mut g = Self::default();
        for i in 0..32 {
            let a = TAU * i as f32 / 32.;
            let p = vec3(0., hash(i + 7) * 18. - 5., 77.) + dir(a) * (31. + hash(i + 97) * 23.);
            if p.z < 52. {
                continue;
            }
            let r = 3. + hash(i * 83 + 1) * 5.;
            g.island(p, r, i);
            if i % 3 == 0 {
                g.scenery.pagoda(p + Vec3::Y * 0.22, 1.15, 3);
            }
        }
        for (i, (x, y, z, r)) in [
            (-7., -0.87, 54., 3.65),
            (8., -0.4, 59., 3.8),
            (-9., 1., 67., 4.),
            (8., -0.61, 72., 4.6),
            (-15., 2.1, 59., 5.6),
            (16., 3.3, 67., 4.7),
            (-7., 0.65, 82., 5.),
            (5., 1.6, 86., 4.52),
        ]
        .into_iter()
        .enumerate()
        {
            let p = vec3(x, y, z);
            g.island(p, r, i as u32 + 40);
            g.tree(
                p + Vec3::Y * 0.18,
                1.13 + hash(i as u32) * 0.56,
                i as u32 + 1,
            );
            if i < 4 {
                g.tree(p + vec3(-x.signum() * 1.7, 0.19, 1.8), 0.79, i as u32 + 11);
            }
        }
        g.island(vec3(0., 0.46, 81.), 7., 62);
        g.scenery.pagoda(vec3(0., 0.68, 81.), 1.19, 5);
        let m = &mut g.scenery;
        for i in 0..40 {
            let z = 49.4 + 0.8 * i as f32;
            let p = vec3(0., 0.55, z);
            m.block(
                p,
                vec3(5.95, 0.25, 0.77),
                vec3(0.56, 0.36, 0.29) * (0.8 + 0.21 * hash(i)),
                21.,
            );
            for sign in [-1., 1.] {
                let q = p + Vec3::X * sign * 2.78;
                m.block(q + Vec3::Y * 0.94, vec3(0.115, 0.17, 0.82), RED, 22.);
                m.block(q + Vec3::Y * 0.46, vec3(0.1, 0.09, 0.82), BARK, 22.);
                if i % 2 == 0 {
                    m.post(q, 1.17, 0.117, 0.105, RED, 22., 7);
                    m.gem(q + Vec3::Y * 1.27, 0.134, GOLD, 3.);
                }
                if i % 5 == 0 {
                    m.lantern(q + Vec3::Y * 0.03, 0.94);
                }
            }
        }
        m.arch(vec3(0., 0.68, 74.5), 3.14, 1.3);
        let center = gate().entry.w_axis.truncate();
        for j in 0..72 {
            let arc = |n| {
                let a = n as f32 * TAU / 72.;
                center + vec3(a.cos(), a.sin(), 0.) * 2.39
            };
            m.rod(
                arc(j),
                arc(j + 1),
                0.203,
                0.203,
                if j % 6 == 0 { GOLD } else { SHADOW },
                22.,
                7,
            );
        }
        for j in 0..1650 {
            let i = j * 6;
            let p = vec3(
                (hash(i + 1) - 0.5) * 34.,
                hash(i + 2) * 13.,
                49.8 + hash(i + 3) * 32.,
            );
            let a = dir(hash(i + 4) * TAU) * (0.033 + 0.06 * hash(i + 5));
            let b = Vec3::Y * 0.071 + a.cross(Vec3::Y) * 0.47;
            m.quad(p - a, p - b, p + a, p + b, vec3(1., 0.27, hash(i + 5)), 27.);
        }
        // Author in unfolded coordinates, place this world at the rotated exit.
        let map = gate().map();
        let turn = Quat::from_mat4(&map);
        for v in m.0.chunks_exact_mut(10) {
            let p = map.transform_point3(Vec3::from_slice(v));
            let n = turn * Vec3::from_slice(&v[3..]);
            v[..3].copy_from_slice(&p.to_array());
            v[3..6].copy_from_slice(&n.to_array());
        }
        for g in &mut g.blossoms {
            g.center = map.transform_point3(g.center);
            g.rotation = turn * g.rotation;
        }
        g
    }
}
