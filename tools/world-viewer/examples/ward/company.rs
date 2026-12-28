//! Articulated enamel armour. Instances share one mesh per part per company.
use super::{battle::*, pose::*};
use glam::{Affine3A as A, Quat, Vec3, vec3};
use std::f32::consts::TAU;
use world_viewer::{
    desktop::architecture::{Colour, Mesh},
    landscape::Batch,
    renderer::Renderer,
};
const GOLD: Colour = [1.16, 0.60, 0.18];
const EDGE: Colour = [1.6, 1.1, 0.43];
const BLACK: Colour = [0.012, 0.014, 0.028];
const IRON: Colour = [0.07, 0.10, 0.15];
fn band(m: &mut Mesh, y: f32, r: f32, h: f32, c: Colour) {
    m.turn(
        Vec3::ZERO,
        10,
        &[
            (r * 0.85, y - h * 0.5),
            (r, y - h * 0.4),
            (r, y + h * 0.4),
            (r * 0.85, y + h * 0.5),
        ],
        c,
    );
}
fn wing(m: &mut Mesh, p: Vec3, d: Vec3, r: f32, c: Colour) {
    let start = m.0.len();
    m.turn(
        Vec3::ZERO,
        5,
        &[(0., 0.), (r, 0.12), (0.7 * r, 0.6), (0., 1.)],
        c,
    );
    let q = Quat::from_rotation_arc(Vec3::Y, d.normalize());
    for v in &mut m.0[start..] {
        let mut a = Vec3::from_slice(v);
        a.y *= d.length();
        a = p + q * a;
        v[..3].copy_from_slice(&a.to_array());
    }
}
fn ring(m: &mut Mesh, center: Vec3, r: f32, th: f32, c: Colour) {
    for j in 0..16 {
        let a = j as f32 * TAU / 16.;
        m.oriented(
            center + vec3(a.sin(), a.cos(), 0.) * r,
            vec3(0.405 * r, th, th),
            Quat::from_rotation_z(-a),
            c,
        );
    }
}
fn armour(team: usize) -> [Mesh; 11] {
    let cloth = if team == 0 {
        [0.025, 0.16, 0.41]
    } else {
        [0.57, 0.022, 0.045]
    };
    let plate = if team == 0 {
        [0.085, 0.22, 0.31]
    } else {
        [0.24, 0.064, 0.079]
    };
    let light = (tint(team) * 7.).to_array();
    let mut body = Mesh::default();
    body.turn(
        Vec3::ZERO,
        10,
        &[
            (0., -0.29),
            (0.28, -0.29),
            (0.17, 0.1),
            (0.24, 0.42),
            (0.21, 0.51),
            (0.11, 0.59),
            (0., 0.59),
        ],
        cloth,
    );
    for j in 0..3 {
        let y = 0.13 + j as f32 * 0.072;
        let r = 0.19 + j as f32 * 0.019;
        body.turn(Vec3::ZERO, 10, &[(r, y), (r - 0.015, y + 0.10)], IRON);
        band(&mut body, y, r + 0.005, 0.016, GOLD);
    }
    body.turn(
        Vec3::ZERO,
        10,
        &[(0.18, 0.24), (0.259, 0.418), (0.24, 0.49), (0.15, 0.56)],
        plate,
    );
    for (y, r, h, c) in [
        (0.06, 0.21, 0.10, BLACK),
        (0.055, 0.215, 0.028, GOLD),
        (-0.26, 0.28, 0.025, GOLD),
        (0.50, 0.252, 0.036, GOLD),
        (0.555, 0.211, 0.061, cloth),
    ] {
        band(&mut body, y, r, h, c);
    }
    for s in [-1., 1.] {
        for j in 0..3 {
            let p = vec3(0., 0.31 + j as f32 * 0.045, 0.236 + j as f32 * 0.007);
            wing(
                &mut body,
                p,
                vec3(0.22 * s, 0.14, -0.1),
                0.03,
                if j == 2 { EDGE } else { GOLD },
            );
        }
    }
    for (z, r, c) in [
        (0.256, 0.098, GOLD),
        (0.27, 0.066, BLACK),
        (0.282, 0.049, light),
    ] {
        body.oriented(
            vec3(0., 0.394, z),
            vec3(r, 1.28 * r, 0.025),
            Quat::from_rotation_z(0.78),
            c,
        );
    }
    let mut helm = Mesh::default();
    helm.turn(
        Vec3::ZERO,
        10,
        &[
            (0., -0.156),
            (0.129, -0.11),
            (0.158, 0.08),
            (0.134, 0.162),
            (0., 0.243),
        ],
        IRON,
    );
    band(&mut helm, 0.085, 0.166, 0.036, GOLD);
    helm.block(vec3(0., 0.004, 0.147), vec3(0.21, 0.065, 0.028), BLACK);
    for s in [-1., 1.] {
        let q = Quat::from_rotation_z(0.225 * s);
        helm.oriented(
            vec3(0.06 * s, 0.004, 0.17),
            vec3(0.079, 0.018, 0.014),
            q,
            light,
        );
        helm.oriented(
            vec3(0.069 * s, 0.052, 0.169),
            vec3(0.16, 0.04, 0.025),
            q,
            GOLD,
        );
        wing(
            &mut helm,
            vec3(0.119 * s, 0.035, 0.117),
            vec3(-0.05 * s, -0.202, 0.036),
            0.052,
            plate,
        );
        for j in 0..3 {
            let h = j as f32;
            wing(
                &mut helm,
                vec3(0.134 * s, 0.083 - h * 0.026, 0.081 - h * 0.064),
                vec3((0.098 + h * 0.022) * s, 0.265 - 0.057 * h, -0.19),
                0.039,
                if j == 0 { EDGE } else { GOLD },
            );
        }
    }
    wing(
        &mut helm,
        vec3(0., 0.04, 0.169),
        vec3(0., -0.183, 0.054),
        0.039,
        GOLD,
    );
    wing(
        &mut helm,
        vec3(0., 0.04, 0.17),
        vec3(0., 0.24, -0.115),
        0.039,
        EDGE,
    );
    let mut boot = Mesh::default();
    boot.block(vec3(0., 0.073, 0.045), vec3(0.17, 0.145, 0.307), BLACK);
    boot.block(vec3(0., 0.095, 0.162), vec3(0.176, 0.094, 0.12), IRON);
    boot.block(vec3(0., 0.142, 0.125), vec3(0.181, 0.02, 0.027), GOLD);
    let limb = |w: f32, c: Colour| {
        let mut m = Mesh::default();
        m.turn(
            Vec3::ZERO,
            7,
            &[
                (0., -0.055),
                (w, -0.02),
                (w, 0.28),
                (0.73 * w, 0.94),
                (0., 1.05),
            ],
            c,
        );
        band(&mut m, 0.25, w * 1.07, 0.082, GOLD);
        band(&mut m, 0.85, w * 0.85, 0.061, GOLD);
        m
    };
    let thigh = limb(0.118, BLACK);
    let shin = limb(0.102, IRON);
    let arm = limb(0.083, BLACK);
    let bracer = limb(0.093, plate);
    let mut mantle = Mesh::default();
    mantle.turn(
        Vec3::ZERO,
        8,
        &[(0., -0.135), (0.2, -0.089), (0.174, 0.077), (0., 0.172)],
        plate,
    );
    band(&mut mantle, -0.091, 0.207, 0.042, GOLD);
    band(&mut mantle, 0.052, 0.191, 0.018, EDGE);
    let mut glove = Mesh::default();
    glove.turn(
        Vec3::ZERO,
        7,
        &[(0., -0.113), (0.085, -0.056), (0.085, 0.053), (0., 0.097)],
        IRON,
    );
    for j in 0..3 {
        band(&mut glove, 0.017 + j as f32 * 0.022, 0.086, 0.011, GOLD);
    }
    let mut staff = Mesh::default();
    staff.turn(
        Vec3::ZERO,
        8,
        &[
            (0., -0.91),
            (0.031, -0.8),
            (0.027, 0.68),
            (0.063, 0.79),
            (0., 0.86),
        ],
        BLACK,
    );
    for y in [
        -0.81, -0.46, -0.42, -0.14, 0.14, 0.5, 0.56, 0.64, 0.69, 0.74,
    ] {
        band(&mut staff, y, 0.043, 0.045, GOLD);
    }
    let centre = Vec3::Y * TIP;
    ring(&mut staff, centre, 0.182, 0.028, GOLD);
    for s in [-1., 1.] {
        wing(
            &mut staff,
            Vec3::Y * 0.669,
            vec3(0.227 * s, 0.36, 0.),
            0.048,
            GOLD,
        );
        wing(
            &mut staff,
            vec3(0.192 * s, 0.945, 0.),
            vec3(-0.106 * s, 0.31, 0.),
            0.04,
            EDGE,
        );
    }
    staff.turn(centre, 5, &[(0., -0.16), (0.066, 0.), (0., 0.16)], light);
    let mut cape = Mesh::default();
    cape.block(vec3(0., -0.5, 0.), vec3(0.148, 1., 0.022), cloth);
    cape.block(vec3(0., -0.934, -0.001), vec3(0.15, 0.026, 0.026), GOLD);
    wing(
        &mut cape,
        vec3(0., -0.95, -0.015),
        vec3(0., 0.327, 0.),
        0.026,
        EDGE,
    );
    [
        body, helm, boot, thigh, shin, arm, bracer, mantle, glove, staff, cape,
    ]
}
pub fn load(r: &Renderer) -> Vec<Batch> {
    let mut meshes: Vec<_> = [0, 16]
        .into_iter()
        .flat_map(armour)
        .map(|m| m.batch(r))
        .collect();
    for i in [0, 16] {
        let mut m = Mesh::default();
        let p = vec3(0., 0.024, -0.214);
        ring(&mut m, p, 0.355, 0.018, GOLD);
        ring(&mut m, p, 0.40, 0.009, EDGE);
        for j in -4..=4 {
            let angle = j as f32 * 0.386;
            let d = vec3(angle.sin(), angle.cos(), 0.);
            let len = if j % 2 == 0 { 0.24 } else { 0.142 };
            wing(&mut m, p + d * 0.29, d * len, 0.032, GOLD);
            wing(
                &mut m,
                p + d * 0.38 + Vec3::Z * 0.017,
                d * (len - 0.095),
                0.014,
                (tint(i) * 2.).to_array(),
            );
        }
        meshes.push(m.batch(r));
    }
    meshes
}
fn link(a: Vec3, b: Vec3) -> A {
    A::from_scale_rotation_translation(
        vec3(1., a.distance(b), 1.),
        Quat::from_rotation_arc(Vec3::Y, (b - a).normalize()),
        a,
    )
}
pub fn dress(r: &Renderer, models: &mut [Batch], poses: &[Pose; COUNT], t: f32) {
    for team in [0, 1] {
        let mut parts: [Vec<A>; 11] = std::array::from_fn(|_| vec![]);
        for p in &poses[team * 16..team * 16 + 16] {
            parts[0].push(p.chest * A::from_scale(vec3(1., 1., 0.84)));
            parts[1].push(p.head);
            parts[2].extend(p.soles);
            for j in 0..2 {
                for (k, [a, b, c]) in [(3, p.legs[j]), (5, p.arms[j])] {
                    parts[k].push(link(a, b));
                    parts[k + 1].push(link(b, c));
                }
                parts[7].push(A::from_translation(p.arms[j][0]));
                parts[8].push(A::from_translation(p.arms[j][2]));
            }
            parts[9].push(p.staff);
            for j in -3..=3 {
                let x = j as f32;
                let wave = (t * 4.7 + x * 0.84 + p.chest.translation.x).sin();
                parts[10].push(
                    p.chest
                        * A::from_scale_rotation_translation(
                            vec3(
                                0.85,
                                (1.19 - 0.039 * x.abs() + 0.042 * wave) * (1. - 0.45 * p.fall),
                                1.,
                            ),
                            Quat::from_rotation_z(x * 0.063 + 0.11 + 0.051 * wave)
                                * Quat::from_rotation_x(0.26 + 0.15 * p.charge + 0.074 * wave),
                            vec3(x * 0.089, 0.51, -0.132 - 0.011 * x.cos()),
                        ),
                );
            }
        }
        models[22 + team].place_affine(r, &[poses[team * 16].head]);
        for (j, list) in parts.iter().enumerate() {
            models[team * 11 + j].place_affine(r, list);
        }
    }
}
