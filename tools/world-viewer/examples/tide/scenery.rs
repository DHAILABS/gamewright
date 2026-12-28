//! One set of architectural details and light sources for both renderers.
use glam::{Quat, Vec3, vec3};
use gw_assets::{blockout::Marker, primitive::Shapes, rigid::Mesh};
use std::f32::consts::{PI, TAU};
const BRASS: [f32; 3] = [0.91, 0.49, 0.14];
pub const INK: [f32; 3] = [0.035, 0.056, 0.078];
pub const TEAL: [f32; 3] = [0.05, 1.5, 1.8];
pub const AMBER: [f32; 3] = [3.4, 1.25, 0.32];

pub fn door() -> Mesh {
    let mut vertices = Mesh::new();
    let mut m = Shapes(&mut vertices);
    m.block(vec3(0., 2.25, 0.), vec3(3.5, 4.5, 0.33), INK);
    for j in -5..=5 {
        m.block(
            vec3(j as f32 * 0.32, 2.25, 0.17),
            vec3(0.038, 4.5, 0.05),
            BRASS,
        );
    }
    for k in 0..48 {
        let q = Quat::from_rotation_z(k as f32 * TAU / 48.);
        let p = vec3(0., 1.82, 0.244);
        for radius in [0.79, 1.17] {
            m.oriented(
                p + q * Vec3::X * radius,
                vec3(0.045, radius * 0.133, 0.054),
                q,
                BRASS,
            );
        }
        let len = if k % 6 == 0 { 0.72 } else { 0.19 };
        m.oriented(p + q * Vec3::X * 0.97, vec3(len, 0.04, 0.033), q, BRASS);
    }
    vertices
}
pub fn decorate(
    stone: &mut Mesh,
    glow: &mut Mesh,
    markers: &[Marker],
    mut light: impl FnMut(Vec3, f32, Vec3),
) {
    let mut stone = Shapes(stone);
    let mut glow = Shapes(glow);

    for item in markers {
        let p = Vec3::from(item.position);
        match item.kind.as_str() {
            "sconce" => {
                stone.turn(
                    p,
                    12,
                    &[(0., -0.65), (0.13, -0.31), (0.26, -0.21), (0.19, -0.17)],
                    BRASS,
                );
                glow.turn(
                    p,
                    12,
                    &[(0., -0.19), (0.17, -0.18), (0.135, 0.24), (0., 0.42)],
                    AMBER,
                );
                stone.turn(p, 12, &[(0.16, 0.2), (0.05, 0.42), (0., 0.57)], BRASS);
                for a in 0..6 {
                    let q = Quat::from_rotation_y(TAU * a as f32 / 6.);
                    stone.block(p + q * Vec3::Z * 0.155, vec3(0.025, 0.43, 0.025), INK);
                }
                light(p + Vec3::Z * 0.24, 5.5, vec3(6.3, 2.34, 0.52));
            }
            "arch" => {
                // Curved voussoirs line the stepped opening above head height.
                for j in 0..32 {
                    let q = Quat::from_rotation_z((j as f32 + 0.5) * PI / 32.);
                    let shade = 0.16 + ((j * 13) % 5) as f32 * 0.015;
                    stone.oriented(
                        p + Vec3::Y * 2.76 + q * Vec3::X * 1.926,
                        vec3(0.46, 0.213, 1.05 + (j % 2) as f32 * 0.012),
                        q,
                        [shade, shade * 1.2, shade * 1.4],
                    );
                }
                for sign in [-1., 1.] {
                    let centre = p + vec3(0., 2.76, sign * 0.54);
                    for side in [-1., 1.] {
                        let x = side * 1.93;
                        stone.block(centre + vec3(x, -1.38, 0.), vec3(0.37, 2.76, 0.24), INK);
                        stone.block(
                            centre + vec3(x, -1.38, 0.135 * sign),
                            vec3(0.055, 2.76, 0.04),
                            BRASS,
                        );
                        for y in [-2.64, -2.46, -0.19, 0.] {
                            stone.block(centre + vec3(x, y, 0.), vec3(0.54, 0.105, 0.38), BRASS);
                        }
                    }
                    for j in 0..32 {
                        let q = Quat::from_rotation_z((j as f32 + 0.5) * PI / 32.);
                        for (radius, width, h, color) in [
                            (1.815, 0.19, 0.25, INK),
                            (2.004, 0.055, 0.34, BRASS),
                            (1.726, 0.046, 0.31, BRASS),
                        ] {
                            stone.oriented(
                                centre + q * Vec3::X * radius,
                                vec3(width, radius * 0.101, h),
                                q,
                                color,
                            );
                        }
                        if j % 2 == 0 {
                            glow.oriented(
                                centre + q * Vec3::X * 1.86,
                                vec3(0.056, 0.056, 0.28),
                                q,
                                AMBER,
                            );
                        }
                    }
                }
            }
            "flute" => {
                for h in [0.86, 1., 4.27, 4.4] {
                    stone.block(p + Vec3::Y * h, vec3(1.086, 0.04, 1.086), BRASS);
                }
                for side in [-1., 1.] {
                    for offset in -2..=2 {
                        let shift = offset as f32 * 0.18;
                        stone.block(
                            p + vec3(shift, 2.65, side * 0.51),
                            vec3(0.06, 3.28, 0.07),
                            [0.21, 0.26, 0.3],
                        );
                        stone.block(
                            p + vec3(side * 0.51, 2.65, shift),
                            vec3(0.07, 3.28, 0.06),
                            [0.21, 0.26, 0.3],
                        );
                    }
                }
            }
            "window" => {
                light(
                    p.with_y(2.4) * vec3(0.87, 1., 1.),
                    4.25,
                    vec3(0.31, 1.55, 2.78),
                );
                for j in 0..9 {
                    let angle = Quat::from_rotation_x(if j % 2 == 0 { 0.68 } else { -0.68 });
                    stone.oriented(
                        p + vec3(0., 1.49 + (j / 2) as f32 * 0.51, 0.),
                        vec3(0.052, 0.051, 2.95),
                        angle,
                        BRASS,
                    );
                }
            }
            "inlay" => {
                for r in [0.72, 0.82, 1.21, 1.28] {
                    stone.turn(p, 72, &[(r + 0.022, 0.008), (r, 0.008)], BRASS);
                }
                for j in 0..48 {
                    let q = Quat::from_rotation_y(j as f32 * TAU / 48.);
                    let length = if j % 6 == 0 { 0.36 } else { 0.10 };
                    stone.oriented(p + q * Vec3::Z * 1., vec3(0.026, 0.015, length), q, BRASS);
                }
            }
            "exit" => {
                light(p + Vec3::Y * 1.95, 5.8, vec3(1.3, 1.65, 1.8));
                for j in 0..64 {
                    let q = Quat::from_rotation_z(j as f32 * TAU / 64.);
                    let centre = p + vec3(0., 1.65, -2.1);
                    glow.oriented(
                        centre + q * Vec3::X * 1.29,
                        vec3(0.047, 0.132, 0.032),
                        q,
                        TEAL,
                    );
                    stone.oriented(centre + q * Vec3::X * 1.5, vec3(0.3, 0.045, 0.08), q, BRASS);
                }
            }
            _ => {}
        }
    }
    for i in -3..=3 {
        stone.block(
            vec3(i as f32 * 2., 0.001, 0.),
            vec3(0.024, 0.004, 27.5),
            INK,
        );
    }
    for i in -6..=6 {
        stone.block(
            vec3(0., 0.001, i as f32 * 2.),
            vec3(11.5, 0.004, 0.026),
            INK,
        );
    }
    for x in [-1.56, -1.48, 1.48, 1.56] {
        stone.block(vec3(x, 0.003, 0.), vec3(0.022, 0.005, 27.4), BRASS);
    }
}
