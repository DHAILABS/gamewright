//! Reusable hand-built kits. Y up. Scenery faces the road along +Z.
use glam::{Quat, Vec3, vec3};
use std::f32::consts::{PI, TAU};
pub use world_viewer::desktop::architecture::BRASS;
use world_viewer::desktop::architecture::{Colour, Mesh};
pub const WOOD: Colour = [0.17, 0.063, 0.036];
pub const ROCK: Colour = [0.24, 0.29, 0.34];
pub const DARK: Colour = [0.037, 0.075, 0.105];
pub const TEAL: Colour = [0.016, 0.42, 0.43];
pub const SUN: Colour = [3.2, 1.42, 0.26];
pub const CYAN: Colour = [0.16, 1.83, 2.54];
pub const RED: Colour = [0.68, 0.082, 0.025];

pub fn beam(m: &mut Mesh, a: Vec3, b: Vec3, w: f32, c: Colour) {
    m.oriented(
        (a + b) * 0.5,
        vec3(w, a.distance(b), w),
        Quat::from_rotation_arc(Vec3::Y, (b - a).normalize()),
        c,
    )
}
pub fn ring(m: &mut Mesh, p: Vec3, r: f32, w: f32, col: Colour) {
    let point = |i: u32| {
        let a = i as f32 * TAU / 24.;
        p + vec3(a.cos(), a.sin(), 0.) * r
    };
    for i in 0..24 {
        beam(m, point(i), point(i + 1), w, col)
    }
}
pub fn house(wall: Colour, tile: Colour) -> Mesh {
    let mut m = Mesh::default();
    m.block(vec3(0., 1.42, 0.), vec3(6., 3.5, 5.), wall);
    m.block(vec3(0., 0.22, 0.), vec3(6.2, 0.5, 5.2), ROCK);
    for i in 0..7 {
        let h = i as f32 * 0.32;
        m.block(
            vec3(0., 3.17 + h, 0.),
            vec3(6.1 - 0.85 * i as f32, 0.34, 4.95),
            wall,
        );
    }
    for side in [-1., 1.] {
        let x = side * 1.72;
        m.oriented(
            vec3(x, 4.04, 0.),
            vec3(4.43, 0.27, 6.4),
            Quat::from_rotation_z(-side * 0.66),
            tile,
        );
        for i in 1..8 {
            let a = i as f32 * 0.45;
            m.oriented(
                vec3(side * a, 5.54 - a * 0.78, 0.),
                vec3(0.1, 0.09, 6.44),
                Quat::from_rotation_z(-side * 0.66),
                WOOD,
            );
        }
        beam(
            &mut m,
            vec3(side * 3.52, 2.73, 3.21),
            vec3(0., 5.54, 3.21),
            0.23,
            WOOD,
        );
        for z in [-2.5, 2.5] {
            m.block(vec3(side * 2.88, 1.56, z), vec3(0.22, 3.26, 0.27), WOOD);
            for h in [0.8, 3.0] {
                m.block(vec3(0., h, z), vec3(6.06, 0.2, 0.21), WOOD);
            }
        }
        for z in [-1.32, 1.32] {
            m.block(vec3(side * 3.01, 1.8, z), vec3(0.14, 1.44, 1.19), WOOD);
            m.block(vec3(side * 3.08, 1.8, z), vec3(0.06, 1.16, 0.89), SUN);
            m.block(vec3(side * 3.13, 1.8, z), vec3(0.09, 1.18, 0.08), WOOD);
            m.block(vec3(side * 3.14, 1.8, z), vec3(0.09, 0.08, 1.25), WOOD);
        }
        m.block(vec3(x, 1.83, 2.6), vec3(1.32, 1.37, 0.22), WOOD);
        m.block(vec3(x, 1.83, 2.74), vec3(1., 1.07, 0.1), SUN);
        m.block(vec3(x, 1.83, 2.84), vec3(0.08, 1.12, 0.1), WOOD);
        m.block(vec3(x, 1.83, 2.85), vec3(1.1, 0.08, 0.1), WOOD);
        m.block(vec3(x, 1.08, 2.83), vec3(1.48, 0.25, 0.4), tile);
        for col in [-0.4, 0., 0.4] {
            m.turn(
                vec3(x + col, 1.22, 2.82),
                6,
                &[(0.16, 0.), (0.18, 0.22), (0., 0.33)],
                TEAL,
            )
        }
    }
    m.block(vec3(0., 1.18, 2.59), vec3(1.32, 2.38, 0.18), WOOD);
    m.block(vec3(0., 1.2, 2.71), vec3(1., 2.24, 0.1), TEAL);
    m.block(vec3(0.38, 1.12, 2.82), Vec3::splat(0.13), BRASS);
    m.block(vec3(-1.75, 4.61, -1.26), vec3(0.71, 2.84, 0.74), ROCK);
    m.block(vec3(-1.75, 6.06, -1.26), vec3(0.9, 0.25, 0.94), WOOD);
    m.oriented(
        vec3(0., 4., 2.51),
        vec3(0.68, 0.68, 0.16),
        Quat::from_rotation_z(PI * 0.25),
        SUN,
    );
    m
}
pub fn lantern() -> Mesh {
    let mut m = Mesh::default();
    m.turn(
        Vec3::ZERO,
        6,
        &[
            (0.31, -0.16),
            (0.31, 0.24),
            (0.13, 0.37),
            (0.09, 1.94),
            (0.29, 2.),
        ],
        WOOD,
    );
    m.turn(
        Vec3::ZERO,
        6,
        &[(0.24, 2.), (0.33, 2.43), (0.16, 2.65)],
        SUN,
    );
    m.turn(
        Vec3::ZERO,
        6,
        &[(0.46, 2.57), (0.18, 2.77), (0.04, 3.02)],
        BRASS,
    );
    m
}
pub fn gate() -> Mesh {
    let mut m = Mesh::default();
    for d in [-1., 1.] {
        let p = vec3(d * 3.58, 0., 0.);
        m.turn(
            p,
            8,
            &[
                (0.9, -0.6),
                (0.88, 0.55),
                (0.57, 0.78),
                (0.45, 4.52),
                (0.82, 4.88),
                (0.82, 5.26),
            ],
            ROCK,
        );
        for y in [0.65, 3.42, 4.5, 5.06] {
            m.turn(p, 8, &[(0.68, y), (0.68, y + 0.13)], BRASS)
        }
        m.turn(p, 8, &[(0.68, 5.26), (0.03, 6.87)], TEAL);
        m.block(p + vec3(0., 2.3, 0.53), vec3(0.34, 1.65, 0.12), CYAN);
    }
    let mut prev = vec3(3.42, 3.36, 0.);
    for i in 1..=19 {
        let t = i as f32 * PI / 19.;
        let q = vec3(3.42 * t.cos(), 3.36 + 2.35 * t.sin(), 0.);
        beam(
            &mut m,
            prev,
            q,
            0.67,
            if i % 2 == 0 { ROCK } else { [0.18, 0.23, 0.29] },
        );
        prev = q;
    }
    ring(&mut m, vec3(0., 5.8, 0.59), 0.68, 0.115, BRASS);
    m.oriented(
        vec3(0., 5.8, 0.64),
        Vec3::splat(0.56),
        Quat::from_rotation_z(PI * 0.25),
        SUN,
    );
    m
}
pub fn bunting() -> Mesh {
    let mut m = Mesh::default();
    let f = |i: i32| {
        let x = i as f32 * 0.62;
        vec3(x, 4.64 + x * x * 0.038, 0.)
    };
    for i in -10..10 {
        let p = f(i);
        beam(&mut m, p, f(i + 1), 0.046, WOOD);
        m.oriented(
            p - Vec3::Y * 0.36,
            vec3(0.38, 0.48, 0.045),
            Quat::from_rotation_z(0.72),
            [RED, BRASS, TEAL][(i + 10) as usize % 3],
        );
    }
    m
}
pub fn vault() -> Mesh {
    let mut m = Mesh::default();
    m.block(vec3(0., 9., 0.), vec3(20., 0.8, 20.06), DARK);
    for d in [-1., 1.] {
        m.block(vec3(9. * d, 4., 0.), vec3(0.85, 10., 20.06), ROCK);
        for z in [-6., 4.] {
            let p = vec3(6.9 * d, 0., z);
            m.turn(
                p,
                8,
                &[
                    (1.5, -0.2),
                    (1.5, 0.55),
                    (0.88, 1.22),
                    (0.68, 6.5),
                    (1.88, 8.73),
                ],
                ROCK,
            );
            for h in [1., 6.5, 7.73] {
                m.turn(p, 8, &[(1.14, h), (1.14, h + 0.13)], BRASS)
            }
            for i in 0..5 {
                m.block(
                    p + vec3(-d * 0.9, 2.3 + i as f32 * 0.69, 0.),
                    vec3(0.2, 0.37, 0.3),
                    CYAN,
                );
            }
            beam(&mut m, p + vec3(0., 5.8, 0.), vec3(0., 8.8, z), 0.62, BRASS);
        }
    }
    m
}
pub fn traveler(cloak: Colour) -> Mesh {
    let mut m = Mesh::default();
    m.turn(
        Vec3::ZERO,
        10,
        &[
            (0.32, 0.65),
            (0.4, 0.67),
            (0.24, 1.21),
            (0.31, 1.37),
            (0.08, 1.46),
        ],
        cloak,
    );
    m.turn(Vec3::ZERO, 10, &[(0.4, 0.67), (0.386, 0.73)], BRASS);
    m.turn(
        Vec3::ZERO,
        12,
        &[(0.16, 1.34), (0.24, 1.48), (0.245, 1.69), (0.06, 1.82)],
        [0.55, 0.27, 0.16],
    );
    for d in [-1., 1.] {
        m.block(
            vec3(d * 0.087, 1.58, -0.225),
            vec3(0.046, 0.074, 0.044),
            DARK,
        )
    }
    m.turn(
        Vec3::ZERO,
        12,
        &[(0.25, 1.63), (0.253, 1.79), (0., 1.83)],
        WOOD,
    );
    m.turn(
        Vec3::ZERO,
        12,
        &[(0.28, 1.34), (0.31, 1.44), (0.18, 1.47)],
        TEAL,
    );
    m.turn(
        Vec3::ZERO,
        14,
        &[
            (0.03, 1.69),
            (0.49, 1.706),
            (0.5, 1.755),
            (0.28, 1.81),
            (0.13, 2.02),
            (0., 2.05),
        ],
        DARK,
    );
    m.turn(Vec3::ZERO, 14, &[(0.31, 1.79), (0.28, 1.835)], BRASS);
    m.block(vec3(0., 1.1, 0.266), vec3(0.41, 0.41, 0.21), WOOD);
    m.block(
        vec3(0., 1.18, 0.38),
        vec3(0.45, 0.22, 0.055),
        [0.5, 0.24, 0.057],
    );
    m.oriented(
        vec3(0., 1.08, 0.412),
        Vec3::splat(0.089),
        Quat::from_rotation_z(0.76),
        SUN,
    );
    m
}
