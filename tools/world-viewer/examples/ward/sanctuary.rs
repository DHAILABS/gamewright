use super::battle::*;
use glam::{Quat, Vec3, vec3};
use std::f32::consts::{PI, TAU};
use world_viewer::{
    desktop::{Quality, architecture::Mesh},
    landscape::{Batch, Landscape},
    lights::Light,
    palette::{Fill, Origin},
    post::{Bloom, Occlusion, Settings, Tonemap},
    renderer::Renderer,
};
fn noise(i: i32) -> f32 {
    ((i as f32 * 81.135).sin() * 1234.567).fract().abs()
}
fn dir(a: f32) -> Vec3 {
    vec3(a.sin(), 0., a.cos())
}
const STONE: [f32; 3] = [0.152, 0.174, 0.219];
const GILT: [f32; 3] = [0.88, 0.44, 0.088];
const BLUE: [f32; 3] = [0.07, 0.085, 0.14];
pub fn build(r: &mut Renderer, q: Quality) -> anyhow::Result<(Landscape, Batch)> {
    let high = q == Quality::High;
    r.enable_post(Settings {
        exposure: 0.84,
        tonemap: Tonemap::Aces,
        vignette: 0.48,
        bloom: high.then_some(Bloom {
            strength: 0.21,
            ..Default::default()
        }),
        ..Default::default()
    });
    if high {
        r.set_occlusion(Some(Occlusion {
            strength: 0.67,
            ..Default::default()
        }));
    }
    let mut vertices = vec![];
    let mut indices = vec![];
    const N: u32 = 104;
    for z in 0..=N {
        for x in 0..=N {
            let i = z * (N + 1) + x;
            let p = at(x as f32 * 0.5 - 26., z as f32 * 0.5 - 26.);
            let radius = p.with_y(0.).length();
            let layer = if radius < 2.8 || (radius > 10.5 && radius < 11.5) {
                1.
            } else if radius + noise(i as i32) * 2. > 13. {
                2.
            } else {
                0.
            };
            vertices.push([p.x, p.y, p.z, 0.56, 0.64, 0.74, layer, p.x, p.z]);
            if x < N && z < N {
                indices.extend([i, i + N + 1, i + 1, i + 1, i + N + 1, i + N + 2]);
            }
        }
    }
    macro_rules! maps {
        ($n:literal) => {
            [
                include_bytes!(concat!("../../../../examples/ground/", $n, "_albedo.jpg"))
                    .as_slice(),
                include_bytes!(concat!("../../../../examples/ground/", $n, "_normal.jpg"))
                    .as_slice(),
                include_bytes!(concat!("../../../../examples/ground/", $n, "_arm.jpg"))
                    .as_slice(),
            ]
        };
    }
    let mut land = Landscape::try_configured(
        r,
        &vertices,
        &indices,
        &[
            maps!("rough_cobble"),
            maps!("rock"),
            maps!("grass"),
            maps!("rock"),
            maps!("rock"),
            maps!("rock"),
        ],
        high,
        true,
    )
    .map_err(anyhow::Error::msg)?;
    land.cutaway = false;
    land.physical_ground = true;
    land.tile_tints[0] = vec3(0.78, 0.86, 1.);
    land.tile_tints[1] = vec3(0.61, 0.71, 0.94);
    land.puddles = 0.18;
    land.shadow_softness = if high { 1.55 } else { 0. };
    land.key_direction = vec3(-0.55, 0.42, -0.76).normalize();
    let p = &mut land.palette;
    p.model_fill = Fill {
        above: vec3(0.34, 0.49, 0.78),
        below: vec3(0.109, 0.12, 0.19),
    };
    p.ground_fill = Fill::even(vec3(0.29, 0.39, 0.59));
    p.model_sun = vec3(1.8, 1.64, 1.32);
    p.ground_sun = vec3(1.08, 0.94, 0.81);
    p.horizon = vec3(0.095, 0.21, 0.39);
    p.zenith = vec3(0.008, 0.019, 0.079);
    p.haze.origin = Origin::Camera;
    p.haze.near = 3.;
    p.haze.far = 39.;
    p.air = vec3(0.15, 0.24, 0.51);
    p.cloud_density = 0.001;
    land.atmosphere
        .set(world_viewer::atmosphere::Sample {
            cloud: 0.38,
            ..Default::default()
        })
        .unwrap();
    let mut m = Mesh::default();
    // Ruined double arcade. Each bay keeps its keystone and carved intrados.
    for i in 0..20 {
        let a = i as f32 * TAU / 20.;
        let d = dir(a);
        let pos = d * 14.;
        let h = if i % 5 == 0 {
            11.
        } else {
            6.4 + noise(i) * 1.9
        };
        m.turn(
            pos,
            10,
            &[
                (1.02, 0.),
                (1.02, 1.63),
                (0.77, 1.79),
                (0.63, 2.31),
                (0.54, h),
                (0.84, h + 0.29),
                (0., h + 0.29),
            ],
            STONE,
        );
        for (y, radius) in [(1.68, 0.95), (2.24, 0.69), (5.44, 0.65), (h, 0.75)] {
            m.turn(
                pos,
                10,
                &[(radius, y), (radius, y + 0.11), (radius - 0.12, y + 0.18)],
                GILT,
            );
        }
        for k in 0..8 {
            m.turn(
                pos + dir(k as f32 * PI / 4.) * 0.53,
                5,
                &[(0.118, 2.2), (0.082, h)],
                BLUE,
            );
        }
        m.turn(
            pos,
            8,
            &[(0.65, h + 0.22), (0.25, h + 1.12), (0., h + 2.85)],
            BLUE,
        );
        m.turn(pos, 6, &[(0.22, h + 1.26), (0., h + 3.2)], GILT);
        let turn = Quat::from_rotation_y(a + PI / 20.);
        for j in 0..15 {
            if i % 7 == 4 && (4..13).contains(&j) {
                continue;
            }
            let angle = (j as f32 + 0.5) * PI / 15.;
            let arc = vec3(angle.cos(), angle.sin(), 0.);
            for (radius, height, depth, c) in [
                (2.165, 0.66, 1.0, STONE),
                (1.83, 0.062, 1.11, GILT),
                (2.55, 0.19, 1.16, BLUE),
            ] {
                let jsize = if j == 7 { 1.32 } else { 1. };
                m.oriented(
                    turn * (vec3(0., 5.08, 13.83) + arc * radius),
                    vec3(height * jsize, radius * 0.211, depth * jsize),
                    turn * Quat::from_rotation_z(angle),
                    c,
                );
            }
        }
        let fire = d * 12.;
        let base = at(fire.x, fire.z);
        m.turn(
            base,
            8,
            &[
                (0.51, -0.26),
                (0.5, 0.24),
                (0.23, 0.42),
                (0.176, 1.31),
                (0.54, 1.52),
                (0., 1.54),
            ],
            BLUE,
        );
        m.turn(
            base,
            8,
            &[(0.36, 1.43), (0.58, 1.56), (0.58, 1.64), (0., 1.64)],
            GILT,
        );
        m.turn(
            base,
            7,
            &[(0.36, 1.63), (0.16, 1.95), (0., 2.23)],
            [13., 2.7, 0.23],
        );
        land.lights.push(Light::point(
            base + Vec3::Y * 2.03,
            6.,
            vec3(9., 2.08, 0.32),
        ));
    }
    for i in 0..124 {
        let pos = dir(i as f32 * 2.4) * (19. + noise(i) * 17.);
        let h = 3. + noise(i + 71) * 10.;
        m.turn(
            pos,
            6,
            &[(2.4, -2.), (1.6, h * 0.66), (1., h), (0., h + 5.)],
            BLUE,
        );
    }
    for j in 0..5 {
        let radius = [2.71, 2.83, 10.7, 11.09, 11.2][j];
        for i in 0..192 {
            let a = i as f32 * TAU / 192.;
            let p = dir(a) * radius;
            let frame = gw_scene::stance::contact(p, dir(a), 0.12, floor).unwrap();
            let q = Quat::from_mat3a(&frame.matrix3);
            m.oriented(
                frame.translation.into(),
                vec3(
                    radius * 0.033,
                    0.045,
                    if j == 2 && i % 4 == 0 { 0.32 } else { 0.046 },
                ),
                q,
                GILT,
            );
        }
    }
    for i in 0..1600 {
        let pos = dir(i as f32 * 1.56) * (11.6 + noise(i) * 7.);
        let p = at(pos.x, pos.z);
        let h = noise(i + 17);
        m.oriented(
            p,
            vec3(0.36, 0.24, 0.48) * h,
            Quat::from_rotation_y(i as f32) * Quat::from_rotation_x(h),
            STONE,
        );
        for j in 0..4 {
            m.oriented(
                p + vec3(0., h * 0.16, 0.),
                vec3(0.062, h * 0.57, 0.037),
                Quat::from_rotation_y(j as f32 * 1.57) * Quat::from_rotation_x(0.63),
                [0.11, 0.22, 0.16],
            );
        }
    }
    Ok((land, m.batch(r)))
}
