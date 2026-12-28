//! Shot timings, rig transforms and lighting. Coordinates are in metres.
use super::runner::Game;
use glam::{Mat4, Vec3, vec3 as v};
use world_viewer::{
    cinema::{Frame, ProbeVolume},
    landscape::bake::{BakeScene, Triangle},
};
pub const SECONDS: f32 = 51.;
pub const FX: &str = include_str!("vesper.wgsl");
const CENTER: Vec3 = v(0., 1.86, 0.);
pub fn ramp(t: f32, from: f32, to: f32) -> f32 {
    let x = ((t - from) / (to - from)).clamp(0., 1.);
    x * x * (3. - 2. * x)
}
fn rotate(center: Vec3, rot: Mat4) -> Mat4 {
    Mat4::from_translation(center) * rot * Mat4::from_translation(-center)
}
fn door(t: f32) -> f32 {
    ramp(t, 1.3, 3.4)
}
pub fn walk(t: f32) -> f32 {
    ramp(t, 1.5, 2.24) * (1. - ramp(t, 6.23, 6.95))
}
pub fn mount(t: f32, p: Vec3) -> Mat4 {
    let angle = 0.255 + 0.245 * ramp(t, 35.55, 38.26);
    Mat4::from_translation(p + v(-0.81, 0., -8.23))
        * Mat4::from_rotation_y(angle * ramp(t, 5.3, 6.77))
}
fn pose(game: &Game, motion: &[f32], t: f32) -> ([Mat4; 96], Vec3) {
    let mut joints = game.pose(motion);
    let stand = mount(t, game.position);
    let local = stand * Mat4::from_translation(-game.position);
    for j in &mut joints[1..57] {
        *j = local * *j;
    }
    let pivot = joints[7].transform_point3(Vec3::from_slice(&motion[21..]));
    let look =
        ramp(t, 5.36, 7.51) * (0.58 - 0.24 * ramp(t, 30., 32.26) - 0.41 * ramp(t, 35.5, 38.22));
    let glance = rotate(
        pivot,
        Mat4::from_rotation_y(look - 0.101 * ramp(t, 33.36, 34.1))
            * Mat4::from_rotation_x(
                -0.064 * ramp(t, 7., 8.5) + 0.152 * ramp(t, 8., 9.)
                    - 0.152 * ramp(t, 9.62, 10.86)
                    - 0.07 * ramp(t, 33.45, 34.9),
            ),
    );
    for i in [7, 54, 55, 56] {
        joints[i] = glance * joints[i];
    }
    let head = rotate(
        CENTER - v(0., 0.117, 0.),
        Mat4::from_rotation_y(0.521 * ramp(t, 35.41, 38.1))
            * Mat4::from_rotation_x(
                -0.22 + 0.22 * ramp(t, 27.7, 31.4) - 0.122 * ramp(t, 35.15, 37.8),
            )
            * Mat4::from_rotation_z(0.076 * ramp(t, 37.4, 39.51)),
    );
    joints[59] = head;
    for side in 0..2 {
        let k = side as f32;
        let s = k * 2. - 1.;
        let arm = 1. - ramp(t, 10.7 + 1.65 * k, 13.68 + 1.35 * k);
        let shift = v(s * 0.461 * arm, 0.052 * arm, 0.);
        joints[66 + side] = Mat4::from_translation(shift);
        joints[68 + side] =
            Mat4::from_translation(shift + Vec3::X * s * 0.585 * ramp(t, 16.25, 17.7));
        let when = 13.71 + k * 1.33;
        let withdraw = 1. - ramp(t, when - 0.76, when) + ramp(t, when + 0.58, when + 1.49);
        joints[77 + side] = Mat4::from_translation(v(s * 0.444, 0.841, -0.167) * withdraw);
        let rib = 1. - ramp(t, 16.33 + k * 0.61, 18.37 + k * 0.59);
        joints[70 + side] = Mat4::from_translation(v(s * 0.196 * rib, -0.113 * rib, -0.154 * rib));
        let lens = 1. - ramp(t, 20.42 + k * 0.52, 22.82 + k * 0.51);
        let lift = 1. - ramp(t, 18.77, 20.66);
        let slide = v(s * 0.084 * lens, lift * 1.02, -0.377 * lens);
        let pull = ramp(t, 23.47, 24.42);
        let up = ramp(t, 24., 25.35);
        joints[62 + side] = head
            * Mat4::from_translation(slide)
            * rotate(
                CENTER + v(0.051 * s, 0., -0.118),
                Mat4::from_rotation_z(
                    s * (ramp(t, 29.16, 30.4) * 1.21 + 0.49 * ramp(t, 35.6, 36.2)),
                ),
            );
        joints[64 + side] = head * Mat4::from_translation(slide + v(0., 1.05 * up, -0.519 * pull));
        let face = 1. - ramp(t, 24.38 + 0.52 * k, 27.56 + 0.38 * k);
        let travel = Mat4::from_translation(v(s * 0.446 * face, 0., -0.153 * face));
        joints[60 + side] = head * travel;
        joints[72 + side] =
            head * travel * Mat4::from_translation(s * Vec3::X * 0.78 * ramp(t, 28.01, 29.56));
        joints[75 + side] = Mat4::from_translation(s * Vec3::X * 1.41 * door(t));
    }
    joints[74] = rotate(v(0., 1.635, 0.49), Mat4::from_rotation_z(t * 0.073));
    (joints, stand.transform_point3(Vec3::ZERO))
}
struct Shot {
    id: u32,
    eye: Vec3,
    aim: Vec3,
    fov: f32,
    aperture: f32,
}
fn shot(t: f32, nara: Vec3, face: Mat4) -> Shot {
    let a = |start: f32, end: f32| ((t - start) / (end - start)).clamp(0., 1.);
    let lens = |id, eye, aim, fov, aperture| Shot {
        id,
        eye,
        aim,
        fov,
        aperture,
    };
    if t < 5.8 {
        let u = a(0., 5.8);
        lens(
            1,
            nara + v(1.352 - 0.92 * u, 0.99 + 0.58 * u, -2.183 + 1.04 * u),
            v(-0.27 + 0.39 * u, 1.979 - 0.51 * u, nara.z + 3.14),
            49. - 11. * u,
            0.0022,
        )
    } else if t < 8.55 {
        let u = a(5.8, 8.55);
        lens(
            2,
            v(1.14 + 1.07 * u, 1.436 - 0.097 * u, -3.498 + 0.336 * u),
            v(1.471 + 0.457 * u, 1.374, -2.603),
            37. - 11. * u,
            0.021,
        )
    } else if t < 10.88 {
        let u = a(8.55, 10.88);
        lens(
            11,
            v(-1.163 + 0.48 * u, 1.55 + 0.042 * u, -0.097),
            v(-0.931 + 0.095 * u, 1.419, -1.09),
            43. - 4. * u,
            0.006,
        )
    } else if t < 12.6 {
        let u = a(10.88, 12.6);
        lens(
            3,
            v(-0.38 + 0.46 * u, 1.74 - 0.59 * u, -3.22 + 1.01 * u),
            v(0.08, 1.43 + 0.149 * u, 0.),
            45. - 5. * u,
            0.005,
        )
    } else if t < 16.07 {
        let u = a(12.6, 16.07);
        lens(
            4,
            v(-0.397 + 0.925 * u, 1.26 + 0.34 * u, -0.78 - 0.294 * u),
            v(-0.321 + 0.61 * ramp(t, 13.88, 15.), 1.401, -0.036),
            34.,
            0.012,
        )
    } else if t < 19.74 {
        let u = a(16.07, 19.74);
        lens(
            5,
            v(0.54 - 0.83 * u, 1.17 + 0.26 * u, -1.144 + 0.34 * u),
            v(0., 1.267 + 0.07 * u, -0.158),
            30.,
            0.014,
        )
    } else if t < 24.43 {
        let u = a(19.74, 24.43);
        let h = 1. - ramp(t, 20.42, 22.82);
        lens(
            6,
            v(-0.351 + 0.138 * u, 1.684 + 0.298 * u, -0.856 + 0.404 * u),
            v(-0.053 - 0.072 * h, 1.827, -0.151 - 0.308 * h),
            29. - 4. * u,
            0.013,
        )
    } else if t < 29.03 {
        let u = a(24.43, 29.03);
        lens(
            7,
            v(0.325 - 0.44 * u, 1.68 + 0.24 * u, -1.452 + 0.68 * u),
            v(0.0, 1.817, -0.08),
            34. - 6. * u,
            0.012,
        )
    } else if t < 32. {
        let u = a(29., 32.);
        let port = face.transform_point3(CENTER + v(-0.051, 0., -0.152));
        lens(
            8,
            port + v(-0.134 + 0.13 * u, 0.026 - 0.029 * u, -0.241 + 0.059 * u),
            port,
            23. + u * 9.,
            0.015,
        )
    } else if t < 35.27 {
        let u = a(32., 35.27);
        lens(
            9,
            nara + v(0.321 - 0.168 * u, 1.426 + 0.201 * u, 1.397 - 0.382 * u),
            nara + v(0.059, 1.47 + 0.136 * u, 0.116),
            33. - 8. * u,
            0.013,
        )
    } else {
        let u = a(35.27, 40.);
        lens(
            10,
            v(0.13 - 0.588 * u, 1.653 + 0.076 * u, -1.89 + 0.879 * u),
            face.transform_point3(CENTER + v(-0.02, -0.063, -0.08)),
            31. - 5. * u,
            0.009,
        )
    }
}

fn panel(x: f32) -> Triangle {
    Triangle {
        vertices: [
            v(x - 1.36, 0.03, -6.18),
            v(x + 1.36, 0.03, -6.18),
            v(x, 3.65, -6.18),
        ],
        albedo: Vec3::splat(0.22),
        emission: Vec3::ZERO,
    }
}
pub struct LightBank {
    room: BakeScene,
    volume: ProbeVolume,
}
impl LightBank {
    pub fn new() -> Self {
        let mut triangles = vec![panel(-0.67), panel(0.67)];
        for y in [0., 3.8] {
            let a = v(-3.4, y, -10.6);
            let b = v(3.4, y, -10.6);
            let c = v(3.4, y, 3.2);
            let d = v(-3.4, y, 3.2);
            for vertices in [[a, b, c], [a, c, d]] {
                triangles.push(Triangle {
                    vertices,
                    albedo: Vec3::splat(0.125),
                    emission: Vec3::ZERO,
                });
            }
        }
        for x in [-2.84, 2.84] {
            triangles.push(Triangle {
                vertices: [v(x, 0., -3.), v(x, 3.8, 2.3), v(x, 0., 2.3)],
                albedo: Vec3::splat(0.14),
                emission: v(0.014, 0.049, 0.079),
            });
        }
        Self {
            room: BakeScene::new(triangles).unwrap(),
            volume: ProbeVolume::new(&[
                (v(0., 1.4, -0.3), 2.6),
                (v(-0.83, 1.4, -2.38), 2.4),
                (v(0., 1.6, -7.21), 3.2),
            ])
            .unwrap(),
        }
    }
    pub fn frame(&mut self, game: &Game, m: &[f32], aspect: f32) -> (Frame, u32) {
        let clock = game.seconds();
        // Two inserts let the audience explore the shop before welding starts.
        let t = clock - (clock - 8.55).clamp(0., 7.5) - (clock - 18.38).clamp(0., 3.5);
        let (mut joints, nara) = pose(game, m, t);
        joints[79] = rotate(v(-1.572, 1.692, -3.766), Mat4::from_rotation_z(clock * 4.5));
        let flutter = 0.35
            + 0.21 * (clock * 4.28).sin()
            + 0.21
                * (1. + (clock * 22.3).sin())
                * ramp(clock, 10., 10.3)
                * (1. - ramp(clock, 11.32, 11.85));
        for i in 0..2 {
            joints[80 + i] = rotate(
                v(2.125, 1.631, -0.44),
                Mat4::from_rotation_y((1. - i as f32 * 2.) * flutter),
            );
        }
        let cut = if (8.55..12.9).contains(&clock) {
            let u = (clock - 8.55) / 4.35;
            Shot {
                id: 12,
                eye: v(1.632 + 0.697 * u, 1.847 - 0.278 * u, -1.537 + 0.466 * u),
                aim: v(2.18 - 0.052 * u, 1.507 + 0.162 * u, -0.399),
                fov: 40. - 12. * u,
                aperture: 0.010,
            }
        } else if (12.9..16.05).contains(&clock) {
            let u = (clock - 12.9) / 3.15;
            Shot {
                id: 13,
                eye: v(-1.311 + 0.117 * u, 1.315 - 0.057 * u, -0.18 - 0.049 * u),
                aim: v(-1.294, 1.249, -0.556),
                fov: 36. - 4. * u,
                aperture: 0.011,
            }
        } else if (18.38..21.88).contains(&clock) {
            let u = (clock - 18.38) / 3.5;
            Shot {
                id: 14,
                eye: v(1.435 - 0.78 * u, 0.751 + 0.82 * u, -2.016),
                aim: v(0.16, 1.023 + 0.403 * u, 0.),
                fov: 58. - 13. * u,
                aperture: 0.004,
            }
        } else {
            shot(t, nara, joints[59])
        };
        let mut f = Frame {
            time: clock,
            joints,
            actor: nara,
            view: Mat4::look_at_lh(cut.eye, cut.aim, Vec3::Y),
            rain: 0.16,
            ..Default::default()
        };
        f.set_lens(
            12. / (0.5 * cut.fov.to_radians()).tan(),
            24.,
            2.2,
            cut.eye.distance(cut.aim),
            aspect,
            [0.012, 44.],
        );
        f.aperture = cut.aperture;
        let e = &mut f.environment;
        e.sky = v(0.019, 0.107, 0.135);
        e.sunlight = v(0.002, 0.012, 0.016);
        e.toward_sun = v(-0.54, 1., 0.79).normalize();
        let origin = v(0., 1., -2.);
        f.light_view_projection = Mat4::orthographic_lh(-5., 5., -5., 5., 0.1, 17.)
            * Mat4::look_at_lh(origin + e.toward_sun * 3.29, origin, Vec3::X);
        e.contact_length =
            if cut.id == 7 || cut.id == 8 || cut.id == 9 || cut.id == 10 || cut.id == 11 {
                0.
            } else {
                0.115
            };
        e.exposure_ev = -0.94;
        e.bloom = 0.41;
        e.vignette = 0.75;
        e.shutter_seconds = 0.011;
        e.fog_density = 0.208;
        e.fog_falloff = 0.32;
        let alive = ramp(t, 29.47, 30.32)
            * (1. - 0.97 * ramp(t, 30.498, 30.54) + 0.97 * ramp(t, 30.579, 30.66));
        f.parameters = [0.94, 0.39, alive, t];
        let mut lamp = |i: usize, at: Vec3, radius: f32, rgb: Vec3, power: f32| {
            f.lamps[i] = [at.x, at.y, at.z, radius, rgb.x, rgb.y, rgb.z, power]
        };
        let blue = v(0.188, 0.94, 1.);
        let warm = v(1., 0.32, 0.078);
        lamp(0, v(-0.87, 2.64, -0.77), 0.4, blue, 0.82);
        lamp(1, v(1.22, 1.88, -0.43), 0.29, warm, 0.59);
        lamp(2, v(0.15, 2.13, 1.57), 0.87, blue, 2.69);
        lamp(3, v(-1.92, 2.79, -1.69), 0.32, blue, 0.87);
        lamp(4, v(1.78, 1.71, -2.97), 0.18, blue, 0.68);
        lamp(5, v(0.2, 2.86, -6.94), 0.55, warm, 1.21);
        lamp(6, v(-1.24, 1.26, -8.7), 0.22, v(1., 0.042, 0.014), 1.12);
        lamp(7, v(-1.61, 1.92, -0.91), 0.183, v(1., 0.435, 0.23), 0.522);
        lamp(8, v(-0.26, 1.859, -0.29), 0.085, warm, alive * 0.126);
        for (i, when) in [13.71, 15.04].into_iter().enumerate() {
            let dt = t - when;
            let weld = if (0.0..0.58).contains(&dt) {
                3.8 + 2.9 * (t * 164.).cos()
            } else {
                0.
            };
            lamp(
                9 + i,
                v(i as f32 * 0.606 - 0.303, 1.466, -0.133),
                0.118,
                v(0.34, 0.593, 1.),
                weld,
            );
        }
        lamp(
            11,
            v(-0.647, 1.275, -1.136),
            0.204,
            v(0.12, 0.76, 0.961),
            0.411,
        );
        lamp(
            12,
            v(-1.21, 2.111, -2.861),
            0.53,
            v(0.051, 0.644, 0.93),
            1.68,
        );
        lamp(13, v(-1.2, 1.924, -1.063), 0.23, v(0.92, 0.731, 0.48), 0.38);
        lamp(14, v(2.296, 1.804, -0.75), 0.093, v(1., 0.32, 0.048), 0.45);
        lamp(15, v(1.902, 2.2, -0.37), 0.147, blue, 0.59);
        let shift = 0.67 + door(t) * 1.41;
        self.room
            .refit(&[(0, panel(-shift)), (1, panel(shift))])
            .unwrap();
        self.volume.update(&self.room, &f, 3, 1, 1.).unwrap();
        self.volume.apply(&mut f.environment);
        (f, cut.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use world_viewer::{
        cinema::{History, Recipe},
        materialx::Quality,
    };

    #[test]
    fn effects_link_in_both_tiers_without_a_gpu() {
        let recipe = Recipe::parse(
            r#"{
            "graphs":{"wear":{"nodes":{"d":{"op":"image","type":"color3","file":"wear.png"}}}},
            "materials":{"steel":{"base":{"graph":"wear"}},"lens":{"medium":"glass"}},
            "slots":["steel","lens"],"particles":3360
        }"#,
            Path::new("."),
        )
        .unwrap();
        for tier in [Quality::Full, Quality::Economy] {
            let (_, report) = recipe.compile_with_effects(tier, FX).unwrap();
            assert_eq!(report.maps[0].0, "wear.png");
            assert!(
                recipe
                    .compile_with_effects(tier, "fn missing_hooks(){}")
                    .is_err()
            );
            recipe.compile(tier).unwrap();
        }
    }

    #[test]
    #[ignore = "run games/lowline2/workshop.py first"]
    fn route_cuts_and_attachment_points() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../captures/lowline2/motion.bin");
        let bytes = std::fs::read(path).unwrap();
        let motion: Vec<_> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| f32::from_le_bytes(*p))
            .collect();
        let mut game = Game::default();
        let mut bank = LightBank::new();
        let mut history = History::default();
        let mut shots = vec![];
        let mut welded = [false; 2];
        for tick in 0..(60. * SECONDS) as usize {
            if tick % 2 == 0 {
                let (f, id) = bank.frame(&game, &motion, 16. / 9.);
                let data = history.encode(&f, id, [1920, 1080]);
                assert!(data.iter().all(|x| x.is_finite()));
                let cut = shots.last() != Some(&id);
                assert_eq!(
                    data[gw_spatial::cinema::HISTORY_VALID],
                    if cut { 0. } else { 1. }
                );
                if cut {
                    shots.push(id);
                }
                let t = f.parameters[3];
                for side in 0..2 {
                    let j = &f.joints;
                    if f.lamps[9 + side][7] > 0. {
                        welded[side] = true;
                        assert_eq!(j[66 + side], Mat4::IDENTITY);
                    }
                    if t >= 19. {
                        assert_eq!(j[70 + side], Mat4::IDENTITY);
                    }
                    if t >= 23.4 {
                        let port = CENTER + v(if side == 0 { -0.051 } else { 0.051 }, 0., -0.118);
                        let delta =
                            j[62 + side].transform_point3(port) - j[59].transform_point3(port);
                        assert!(delta.length() < 0.00001);
                    }
                    if t >= 28. {
                        assert_eq!(j[60 + side], j[59]);
                    }
                }
            }
            game.step(0., walk(game.seconds()), 0., false, false);
        }
        assert_eq!(shots, [1, 2, 12, 13, 11, 14, 3, 4, 5, 6, 7, 8, 9, 10]);
        assert_eq!(welded, [true, true]);
        assert!((game.position.z - 6.75).abs() < 0.01);
    }
}
