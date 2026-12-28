use super::{art::*, game::*};
use anyhow::{Error, Result, ensure};
use glam::{Vec3, vec3};
use gw_assets::{queue::UploadBudget, travel::Travel};
use std::{
    f32::consts::PI,
    time::{Duration, Instant},
};
use world_viewer::{
    desktop::architecture::Mesh,
    landscape::{Batch, Landscape, Scatter, water_layer},
    renderer::Renderer,
};

const N: usize = 15;
const WIDTH: usize = 33;
const ROWS: usize = 41;
const POOL: usize = 4800;
const X: [f32; WIDTH] = [
    -104., -68., -48., -36., -27., -21., -16., -12., -9., -7., -5., -4., -3., -2.6, -2., -1., 0.,
    1., 2., 2.6, 3., 4., 5., 7., 9., 12., 16., 21., 27., 36., 48., 68., 104.,
];
#[derive(Default)]
pub struct Page {
    terrain: Vec<[f32; 9]>,
    props: [Vec<[f32; 5]>; N],
    grass: Vec<[f32; 8]>,
}
fn ground(m: f32, x: f32) -> f32 {
    let ridge = (x.abs() - if m < 156. || m > 1510. { 11. } else { 4. }).max(0.);
    let a = (m * 0.084 + x * 0.11).sin() * 0.32 + (m * 0.263 - x * 0.16).cos() * 0.17;
    let steep = if (870.0..1440.).contains(&m) {
        if x > 0. { -0.65 } else { 1.2 }
    } else {
        0.48
    };
    hill(m) + ridge * (steep + a) - 0.018
}
fn page(key: i32) -> Result<(usize, Page), String> {
    let mut out = Page::default();
    let mut seed = (key as u32).wrapping_mul(97287).wrapping_add(920174);
    let mut rand = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / 16777216.
    };
    out.terrain.reserve_exact(WIDTH * ROWS);
    for row in 0..ROWS {
        let m = (40 * key + row as i32) as f32;
        for x in X {
            let water = (608.0..=672.).contains(&m) && x.abs() < 26.;
            let tile = if water {
                water_layer(1.7)
            } else if m >= 1510. {
                4.
            } else if x.abs() < 2.6 {
                if m < 155. { 2. } else { 5. }
            } else if (950.0..1430.).contains(&m) {
                4.
            } else {
                0.
            };
            let y = if water { -0.01 } else { ground(m, x) };
            let x = middle(m) + x;
            out.terrain.push([x, y, -m, 0.96, 0.94, 0.94, tile, x, -m]);
        }
        if row == 40 {
            continue;
        }
        let mut add =
            |idx: usize, p: Vec3, s: f32, yaw: f32| out.props[idx].push([p.x, p.y, p.z, s, yaw]);
        if m < 155. {
            if row % 10 == 0 {
                for side in [-1., 1.] {
                    add(
                        if rand() > 0.55 { 0 } else { 1 },
                        point(m, side * 7.6),
                        0.86 + rand() * 0.33,
                        side * PI * 0.5,
                    );
                }
            }
            if row == 6 || row == 26 {
                add(5, point(m, 0.), 1., 0.)
            }
        }
        if (170.0..425.).contains(&m) {
            for x in [-0.71, 0.71] {
                add(12, point(m, x), 1., 0.)
            }
            add(13, point(m, 0.), 1., 0.);
        }
        if (1060.0..1110.).contains(&m) {
            for x in [-0.64, 0.64] {
                add(14, point(m, x), 1., 0.)
            }
            for f in [0., 0.5] {
                add(13, point(m + f, 0.) + Vec3::Y * 0.08, 0.73, 0.)
            }
        }
        if m >= 1510. && row % 20 == 0 {
            add(6, point(m, 0.), 1., 0.)
        }
        if row % 10 == 3 && !(606.0..674.).contains(&m) {
            for side in [-1., 1.] {
                if m < 165. || m > 1460. || row == 13 {
                    add(
                        2,
                        point(m, side * 3.32),
                        if m >= 1500. { 1.35 } else { 0.86 },
                        0.,
                    );
                }
            }
        }
        if row == 35 && (800.0..=1510.).contains(&m) {
            add(3, point(m, 0.), 1., 0.)
        }
        if m > 1510. {
            continue;
        }
        for side in [-1., 1.] {
            if row % 4 == 0 {
                for layer in 0..3 {
                    let x =
                        side * (if m < 155. { 14. } else { 6.5 } + layer as f32 * 7. + rand() * 5.);
                    let mut p = point(m, x);
                    p.y = ground(m, x) - 0.32;
                    if !(601.0..680.).contains(&m)
                        && m < 1180.
                        && (layer > 0 || m > 400. || rand() > 0.36)
                    {
                        let idx = if layer == 0 && m > 400. && rand() < 0.22 {
                            4
                        } else if (165.0..420.).contains(&m) {
                            7
                        } else {
                            8
                        };
                        add(idx, p, 0.57 + rand() * 0.63, rand() * 6.28);
                    }
                    if layer == 1 && m > 700. && rand() > 0.44 {
                        add(9, p - Vec3::Y * 2., 1. + rand() * 1.55, rand() * 6.)
                    }
                }
            }
            if row % 20 == 0 {
                let x = side * (64. + rand() * 15.);
                let mut p = point(m, x);
                p.y = hill(m) - 17.;
                add(10, p, 0.93 + rand() * 0.64, rand() * 6.);
            }
            if !(602.0..679.).contains(&m) {
                for _ in 0..9 {
                    let x = side * (2.18 + rand().powi(2) * 7.);
                    let y = m + rand();
                    let p = point(y, x);
                    let scale = 0.43 + rand() * 0.94;
                    let tint = 0.57 + rand() * 0.63;
                    out.grass.push([
                        p.x,
                        ground(y, x) - 0.02,
                        p.z,
                        scale,
                        rand() * 6.28,
                        tint,
                        tint,
                        0.84,
                    ]);
                }
                if row % 4 == 0 && m > 155. {
                    add(11, point(m, side * 3.), rand() * 0.45 + 0.25, rand() * 6.)
                }
            }
        }
    }
    let bytes = std::mem::size_of::<Page>()
        + out.props.iter().map(|s| s.capacity() * 20).sum::<usize>()
        + out.terrain.capacity() * 36
        + out.grass.capacity() * 32;
    Ok((bytes, out))
}
pub struct Pages {
    pub stream: Travel<Page>,
    indices: Vec<u32>,
}
impl Pages {
    pub fn build(r: &Renderer, s: &mut Landscape, models: &mut Vec<Batch>) -> Result<Self> {
        let mut apple = Mesh::default();
        apple.turn(Vec3::ZERO, 7, &[(0.42, -0.3), (0.2, 3.72)], WOOD);
        for i in 0..6 {
            let a = i as f32 * 1.47;
            apple.turn(
                vec3(a.cos(), 3.6 + a.cos(), a.sin()),
                7,
                &[(1., -1.7), (1.92, 0.), (1.3, 1.3), (0., 2.04)],
                [[0.66, 0.25, 0.022], [0.98, 0.49, 0.04], [0.34, 0.1, 0.018]][i % 3],
            );
        }
        let mut fir = Mesh::default();
        fir.turn(Vec3::ZERO, 6, &[(0.32, -0.43), (0.2, 7.)], WOOD);
        for i in 0..4 {
            let y = 1.6 + i as f32 * 2.05;
            let rad = 2.86 - i as f32 * 0.45;
            fir.turn(
                Vec3::ZERO,
                7,
                &[(0., y - 0.2), (rad, y), (0.31, y + 3.8), (0., y + 4.6)],
                [
                    [0.024, 0.108, 0.086],
                    [0.036, 0.192, 0.118],
                    [0.061, 0.26, 0.131],
                    [0.115, 0.35, 0.167],
                ][i],
            );
        }
        let mut peak = Mesh::default();
        peak.turn(
            Vec3::ZERO,
            7,
            &[(29., -30.), (23., 8.), (10., 29.), (0., 42.)],
            [0.23, 0.35, 0.43],
        );
        peak.turn(
            Vec3::ZERO,
            7,
            &[(11.4, 27.9), (0., 42.5)],
            [0.87, 0.94, 0.99],
        );
        let mut cliff = Mesh::default();
        cliff.turn(
            Vec3::ZERO,
            7,
            &[(3., -1.), (2.4, 2.), (1.8, 6.), (0., 7.)],
            ROCK,
        );
        let mut stone = Mesh::default();
        stone.turn(
            Vec3::ZERO,
            10,
            &[(0.67, -0.36), (0.95, 0.25), (0.58, 0.77), (0., 0.92)],
            ROCK,
        );
        let mut rail = Mesh::default();
        rail.block(vec3(0., 0.035, 0.), vec3(0.087, 0.085, 1.03), BRASS);
        let mut step = Mesh::default();
        step.block(Vec3::ZERO, vec3(2.16, 0.12, 0.25), WOOD);
        let mut rung = Mesh::default();
        beam(
            &mut rung,
            vec3(0., 0.1, 0.),
            vec3(0., 0.95, -1.01),
            0.12,
            BRASS,
        );
        let kits = [
            house([0.95, 0.63, 0.32], RED),
            house([0.69, 0.8, 0.73], DARK),
            lantern(),
            gate(),
            Mesh::default(),
            bunting(),
            vault(),
            apple,
            fir,
            cliff,
            peak,
            stone,
            rail,
            step,
            rung,
        ];
        for (i, m) in kits.into_iter().enumerate() {
            let batch = if i == 4 {
                Batch::vegetation(
                    r,
                    include_bytes!("../../../crates/gw/templates/forest/spruce.glb"),
                )?
                .with_stand_in(
                    Batch::vegetation(
                        r,
                        include_bytes!("../../../crates/gw/templates/forest/far.glb"),
                    )?,
                    1060.,
                )
                .fade_pixels(100.)
            } else if [0, 1, 2, 3, 7, 8].contains(&i) {
                Batch::auto_lod(r, &m.0, 7, 210.)
                    .map_err(Error::msg)?
                    .fade_pixels(38.)
            } else {
                Batch::new(r, &m.0)
            };
            models.push(batch.named(format!("road/kit/{i}")));
        }
        let mut near = Mesh::default();
        let mut far = Mesh::default();
        for (x, z) in [(-0.15, 0.), (0.15, -0.08), (0., 0.13)] {
            beam(
                &mut near,
                vec3(x * 0.6, 0., z),
                vec3(x, 0.36, z * 1.7),
                0.06,
                [0.21, 0.38, 0.05],
            );
        }
        near.turn(
            vec3(0., 0.39, 0.21),
            5,
            &[(0.04, 0.), (0.1, 0.13), (0., 0.16)],
            [0.99, 0.63, 0.079],
        );
        far.0.extend([
            [-0.21, 0., 0., 0.09, 0.27, 0.023],
            [0.07, 0.56, 0., 0.49, 0.59, 0.06],
            [0.19, 0., 0., 0.09, 0.26, 0.05],
        ]);
        s.scatter = Some(Scatter::new(r, [&near.0, &far.0], POOL, 16., 52.).map_err(Error::msg)?);
        let mut indices = vec![];
        for p in 0..6 {
            for j in 0..ROWS - 1 {
                for i in 0..WIDTH - 1 {
                    let a = ((p * ROWS + j) * WIDTH + i) as u32;
                    let b = a + WIDTH as u32;
                    indices.extend([a, a + 1, b, a + 1, b + 1, b]);
                }
            }
        }
        Ok(Self {
            stream: Travel::new(40., 2, 3, 2 * 1024 * 1024, page).map_err(Error::msg)?,
            indices,
        })
    }
    pub fn sync(
        &mut self,
        r: &Renderer,
        s: &mut Landscape,
        models: &mut [Batch],
        m: f32,
        back: bool,
    ) -> Result<()> {
        let start = Instant::now();
        loop {
            let changed = self
                .stream
                .advance(
                    m as f64,
                    if back { -1. } else { 1. },
                    &mut UploadBudget::new(2),
                )
                .map_err(Error::msg)?;
            if changed {
                let mut verts = Vec::with_capacity(6 * WIDTH * ROWS);
                let mut blades = vec![];
                let mut props: [Vec<_>; N] = Default::default();
                for (_, p) in self.stream.pages() {
                    verts.extend_from_slice(&p.terrain);
                    blades.extend_from_slice(&p.grass);
                    for (dst, src) in props.iter_mut().zip(&p.props) {
                        dst.extend_from_slice(src)
                    }
                }
                for (b, items) in models.iter_mut().zip(props) {
                    b.place(r, &items)
                }
                s.scatter
                    .as_mut()
                    .unwrap()
                    .replace(r, &blades)
                    .map_err(Error::msg)?;
                s.replace(r, &verts, &self.indices);
            }
            if self
                .stream
                .center()
                .is_some_and(|i| (i - (m / 40.).floor() as i32).abs() <= 1)
            {
                return Ok(());
            }
            ensure!(
                start.elapsed() < Duration::from_secs(5),
                "terrain publication timed out"
            );
            std::thread::yield_now();
        }
    }
}
#[test]
fn borders_and_cost() {
    for i in -2..50 {
        let (cost, a) = page(i).unwrap();
        let (_, b) = page(i + 1).unwrap();
        assert!(cost <= 2 * 1024 * 1024 / 13);
        assert_eq!(a.terrain[(ROWS - 1) * WIDTH..], b.terrain[..WIDTH]);
        assert!(a.grass.len() * 6 <= POOL)
    }
}
