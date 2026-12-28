//! The two examples share the original roof, cloth, traveller and lantern meshes.
#[allow(dead_code)]
#[path = "../../long-road/src/art.rs"]
mod kit;
use glam::{Affine3A as A, Quat, Vec3, vec3};
pub use kit::*;
use std::f32::consts::PI;
use world_viewer::{
    desktop::architecture::{Colour, Mesh},
    landscape::Batch,
    renderer::Renderer,
};
pub const HOUSE: usize = 0;
pub const HALL: usize = 2;
pub const STALL: usize = 3;
pub const TORCH: usize = 4;
pub const FLAG: usize = 5;
pub const TREE: usize = 6;
pub const BELL: usize = 9;
pub const ARCH: usize = 10;
pub const PLAYER: usize = 11;
pub const LEG: usize = 14;
pub const ARM: usize = 15;
pub const HORSE: usize = 16;
pub const HOOF: usize = 17;
pub const BARRIER: usize = 18;
pub const TOWER: usize = 19;
pub const MILL: usize = 20;
pub const PEAK: usize = 21;
pub const HALO: usize = 22;
pub const ROOF: usize = 23;
pub const STAG: usize = 24;
pub const BOAT: usize = 25;
pub const KINDS: usize = 34;
const CREAM: Colour = [0.98, 0.71, 0.4];
const WINE: Colour = [0.44, 0.026, 0.062];
const BAY: Colour = [0.35, 0.114, 0.048];
pub fn place(at: Vec3, angle: f32, scale: f32) -> A {
    A::from_scale_rotation_translation(Vec3::splat(scale), Quat::from_rotation_y(angle), at)
}
pub fn limb(a: Vec3, b: Vec3, width: f32) -> A {
    A::from_scale_rotation_translation(
        vec3(width, a.distance(b), width),
        Quat::from_rotation_arc(Vec3::Y, (b - a).normalize_or(Vec3::Y)),
        (a + b) * 0.5,
    )
}
fn block(size: Vec3, c: Colour) -> Mesh {
    let mut m = Mesh::default();
    m.block(Vec3::ZERO, size, c);
    m
}
fn horse() -> Mesh {
    let mut m = Mesh::default();
    m.block(vec3(0., 1.06, 0.), vec3(0.65, 0.65, 1.58), BAY);
    m.oriented(
        vec3(0., 1.46, -0.62),
        vec3(0.43, 1.03, 0.49),
        Quat::from_rotation_x(-0.47),
        BAY,
    );
    m.block(vec3(0., 1.88, -0.94), vec3(0.44, 0.44, 0.67), BAY);
    m.block(vec3(0., 1.76, -1.29), vec3(0.39, 0.28, 0.27), CREAM);
    m.block(vec3(0., 1.89, -1.14), vec3(0.47, 0.47, 0.07), WOOD);
    for d in [-1., 1.] {
        m.block(vec3(d * 0.15, 2.16, -0.76), vec3(0.11, 0.26, 0.11), BAY);
        m.block(vec3(d * 0.222, 1.93, -1.), vec3(0.035, 0.072, 0.079), DARK);
        m.block(vec3(d * 0.341, 1.19, 0.07), vec3(0.07, 0.55, 0.95), TEAL);
        m.block(vec3(d * 0.383, 1.07, 0.07), vec3(0.03, 0.09, 0.95), BRASS);
    }
    m.oriented(
        vec3(0., 1.67, -0.39),
        vec3(0.22, 0.86, 0.18),
        Quat::from_rotation_x(-0.5),
        WOOD,
    );
    m.oriented(
        vec3(0., 0.89, 0.92),
        vec3(0.16, 0.95, 0.17),
        Quat::from_rotation_x(-0.35),
        WOOD,
    );
    m.block(vec3(0., 1.39, 0.05), vec3(0.67, 0.15, 0.79), WOOD);
    m
}
fn stall() -> Mesh {
    let mut m = Mesh::default();
    for d in [-1., 1.] {
        for z in [-0.79, 0.79] {
            m.block(vec3(1.74 * d, 1.38, z), vec3(0.13, 2.76, 0.13), WOOD)
        }
    }
    m.block(vec3(0., 0.48, 0.41), vec3(3.76, 0.88, 1.13), BAY);
    for i in -4i32..=4 {
        let x = i as f32 * 0.465;
        let c = if i % 2 == 0 { WINE } else { CREAM };
        m.oriented(
            vec3(x, 2.82, 0.),
            vec3(0.47, 0.12, 2.68),
            Quat::from_rotation_x(0.16),
            c,
        );
        m.turn(
            vec3(x, 2.6, 1.34),
            6,
            &[(0.03, -0.38), (0.24, -0.22), (0.24, 0.05)],
            c,
        );
    }
    for i in -3..=3 {
        let x = i as f32 * 0.47;
        for j in 0..3 {
            m.turn(
                vec3(x, 1.02, 0.09 + j as f32 * 0.33),
                6,
                &[(0.09, -0.1), (0.18, 0.), (0.04, 0.2)],
                if i % 2 == 0 { [1., 0.45, 0.02] } else { RED },
            )
        }
    }
    m
}
fn hall() -> Mesh {
    let mut m = Mesh::default();
    m.block(Vec3::ZERO, vec3(11., 0.12, 11.), BAY);
    m.block(vec3(0., 0.075, 0.), vec3(3.2, 0.04, 10.6), WINE);
    for d in [-1., 1.] {
        m.block(vec3(5.3 * d, 2.59, 0.), vec3(0.25, 5.2, 10.8), CREAM);
        m.block(vec3(1.36 * d, 0.11, 0.), vec3(0.09, 0.025, 10.6), BRASS);
        for k in -2..=2 {
            let z = k as f32 * 2.38;
            m.block(vec3(5. * d, 2.66, z), vec3(0.32, 5.36, 0.28), WOOD);
            m.block(vec3(d * 4.46, 1., z), vec3(1., 2., 1.78), WOOD);
            for row in 0..4 {
                for i in 0..5 {
                    m.block(
                        vec3(
                            d * 3.91,
                            0.31 + row as f32 * 0.45,
                            z - 0.62 + i as f32 * 0.29,
                        ),
                        vec3(0.23, 0.36, 0.21),
                        [WINE, TEAL, BRASS, RED, DARK][(row + i) % 5],
                    )
                }
            }
        }
        for side in [-1., 1.] {
            m.block(
                vec3(3.62 * side, 2.6, 5.3 * d),
                vec3(3.45, 5.28, 0.23),
                CREAM,
            );
            m.block(
                vec3(1.94 * side, 2.6, 5.3 * d),
                vec3(0.34, 5.33, 0.46),
                WOOD,
            );
        }
        m.block(vec3(0., 4.57, d * 5.3), vec3(10.9, 1.46, 0.39), WOOD);
    }
    m
}
fn roof() -> Mesh {
    let mut m = Mesh::default();
    for d in [-1., 1.] {
        m.oriented(
            vec3(3.07 * d, 6.69, 0.),
            vec3(7.4, 0.33, 12.7),
            Quat::from_rotation_z(-d * 0.56),
            TEAL,
        );
        for z in [-6.24, 0., 6.24] {
            beam(
                &mut m,
                vec3(d * 6.2, 4.8, z),
                vec3(0., 8.75, z),
                0.19,
                BRASS,
            )
        }
    }
    m
}
fn tower() -> Mesh {
    let mut m = Mesh::default();
    m.turn(
        Vec3::ZERO,
        10,
        &[
            (2.6, -1.),
            (2.5, 0.5),
            (2., 0.8),
            (1.73, 8.4),
            (2.42, 8.8),
            (2.42, 9.6),
        ],
        ROCK,
    );
    m.turn(
        Vec3::ZERO,
        10,
        &[(2.92, 9.6), (1., 12.7), (0.15, 15.62)],
        TEAL,
    );
    m.turn(Vec3::ZERO, 10, &[(0.24, 15.56), (0., 16.66)], BRASS);
    for k in 0..8 {
        let a = k as f32 * PI / 4.;
        m.oriented(
            vec3(a.sin() * 1.76, 7., a.cos() * 1.76),
            vec3(0.51, 1.84, 0.38),
            Quat::from_rotation_y(a),
            SUN,
        )
    }
    m.block(vec3(1.2, 15.29, 0.), vec3(2.36, 0.84, 0.09), WINE);
    m
}
fn tree(i: usize) -> Mesh {
    let mut m = Mesh::default();
    m.turn(Vec3::ZERO, 6, &[(0.37, -0.55), (0.19, 4.2)], WOOD);
    if i == 2 {
        for j in 0..3 {
            let y = 2. + j as f32 * 1.7;
            m.turn(
                Vec3::ZERO,
                8,
                &[(0., y - 0.2), (2.34 - j as f32 * 0.41, y), (0., y + 4.1)],
                [
                    [0.026, 0.14, 0.101],
                    [0.045, 0.21, 0.136],
                    [0.088, 0.27, 0.18],
                ][j],
            );
        }
    } else {
        for j in 0..4 {
            let a = j as f32 * 1.63;
            m.turn(
                vec3(a.cos() * 0.96, 3.6 + j as f32 * 0.49, a.sin()),
                7,
                &[(0., -1.58), (1.67, -0.38), (1.42, 1.1), (0., 2.)],
                if i == 1 {
                    [0.99, 0.27 + j as f32 * 0.085, 0.035]
                } else {
                    [0.073 + j as f32 * 0.05, 0.27 + j as f32 * 0.06, 0.08]
                },
            )
        }
    }
    m
}
pub fn models(r: &Renderer) -> Vec<Batch> {
    let mut bell = Mesh::default();
    bell.turn(
        Vec3::ZERO,
        16,
        &[
            (0., 0.),
            (0.19, 0.14),
            (0.12, 0.28),
            (0.91, 0.35),
            (0.85, 0.51),
            (0.61, 0.69),
            (0.51, 1.38),
            (0.32, 1.67),
            (0., 1.82),
        ],
        BRASS,
    );
    let mut peak = Mesh::default();
    peak.turn(Vec3::ZERO, 8, &[(15., -3.), (10., 9.), (4.23, 18.)], ROCK);
    peak.turn(Vec3::ZERO, 8, &[(4.4, 17.88), (0., 24.)], [0.87, 0.91, 1.]);
    let mut mill = Mesh::default();
    for i in 0..4 {
        let a = i as f32 * PI / 2.;
        mill.oriented(
            vec3(a.sin() * 2.9, a.cos() * 2.9, 0.),
            vec3(0.77, 5.22, 0.19),
            Quat::from_rotation_z(-a),
            CREAM,
        )
    }
    let mut halo = Mesh::default();
    ring(&mut halo, Vec3::ZERO, 1., 0.052, SUN);
    let meshes = [
        house(CREAM, RED),
        house([0.73, 0.52, 0.31], TEAL),
        hall(),
        stall(),
        lantern(),
        bunting(),
        tree(0),
        tree(1),
        tree(2),
        bell,
        gate(),
        traveler(RED),
        traveler(TEAL),
        traveler(WINE),
        block(Vec3::ONE, DARK),
        block(Vec3::ONE, BAY),
        horse(),
        block(Vec3::ONE, WOOD),
        block(Vec3::ONE, [0.085, 0.46, 0.66]),
        tower(),
        mill,
        peak,
        halo,
        roof(),
        stag(),
        boat(),
        crate::siege::shrine(),
        crate::siege::vault(),
        crate::siege::furniture(),
        block(Vec3::ONE, SUN),
        block(Vec3::ONE, [2.85, 0.26, 0.03]),
        block(Vec3::ONE, [0.105, 0.058, 0.043]),
        block(Vec3::ONE, TEAL),
        block(Vec3::ONE, CREAM),
    ];
    assert_eq!(meshes.len(), KINDS);
    meshes.into_iter().map(|m| Batch::new(r, &m.0)).collect()
}

fn stag() -> Mesh {
    let mut m = Mesh::default();
    m.block(vec3(0., 1.03, 0.), vec3(0.57, 0.52, 1.35), BAY);
    m.oriented(
        vec3(0., 1.51, -0.6),
        vec3(0.34, 1.05, 0.36),
        Quat::from_rotation_x(-0.39),
        BAY,
    );
    m.block(vec3(0., 1.98, -0.92), vec3(0.4, 0.32, 0.69), BAY);
    m.block(vec3(0., 1.93, -1.28), vec3(0.27, 0.18, 0.22), DARK);
    m.block(vec3(0., 1.1, 0.72), vec3(0.22, 0.23, 0.15), CREAM);
    for d in [-1., 1.] {
        m.block(vec3(0.207 * d, 2.03, -0.96), Vec3::splat(0.093), DARK);
        beam(
            &mut m,
            vec3(0.11 * d, 2., -0.76),
            vec3(0.55 * d, 2.85, -0.65),
            0.069,
            CREAM,
        );
        for n in 0..3 {
            let k = n as f32;
            beam(
                &mut m,
                vec3((0.22 + 0.12 * k) * d, 2.22 + 0.23 * k, -0.73),
                vec3((0.5 + 0.14 * k) * d, 2.5 + 0.24 * k, -0.87),
                0.053,
                CREAM,
            )
        }
    }
    m
}
fn boat() -> Mesh {
    let mut m = Mesh::default();
    for j in -5..=5 {
        let x = j as f32;
        let w = 2.63 - 0.077 * x * x;
        m.block(vec3(x, 0.04 * x * x, 0.), vec3(1.08, 1.48, w * 2.), WOOD);
        m.block(
            vec3(x, 0.04 * x * x + 0.57, 0.),
            vec3(1.1, 0.18, w * 2. + 0.1),
            BRASS,
        );
    }
    m.block(vec3(0., 4.83, 0.), vec3(0.23, 9.46, 0.23), WOOD);
    for n in 0..7 {
        let x = n as f32 - 3.;
        m.block(
            vec3(x, 5.28, 0.26 + 0.086 * x * x),
            vec3(1.01, 5.63, 0.22),
            if n % 2 == 0 { WINE } else { CREAM },
        )
    }
    m.block(vec3(1.17, 9.08, 0.), vec3(2.36, 0.65, 0.13), TEAL);
    m
}
