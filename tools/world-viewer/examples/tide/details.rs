use super::scenery::{INK, TEAL};
use super::*;
use std::f32::consts::TAU;
use world_viewer::{
    overlay::Overlay,
    paint::{Look, Surface},
};
pub fn illuminate(glow: Mesh, r: &Renderer) -> Result<Batch> {
    let surface = Surface::new(
        r,
        &Look {
            unlit: true,
            ..Default::default()
        },
    );
    let n = glow.0.len();
    glow.batch(r)
        .paint(r, &vec![[0., 0.]; n], &[(0..n as u32, Some(surface))])
        .map_err(anyhow::Error::msg)
}

pub fn hud(o: &mut Overlay, g: &Run) {
    let width = o.layout().size.x;
    o.rect(vec2(15., 15.), vec2(266., 65.), INK, 0.86);
    o.text(vec2(26., 39.), "THE TIDE VAULT", [1., 0.79, 0.49]);
    for (i, &v) in g.taken.iter().enumerate() {
        o.diamond(
            vec2(218. + i as f32 * 21., 34.),
            7.,
            if v { TEAL } else { [0.28, 0.33, 0.4] },
        );
    }
    o.text(
        vec2(26., 65.),
        if g.won {
            "Vault restored"
        } else if g.open > 0. {
            "Walk through the gate"
        } else {
            "Gather three astrolabes"
        },
        [0.89, 0.94, 1.],
    );
    let hint = "WASD   Move      Arrows   Look      R   Reset";
    let size = o.text_width(&world_viewer::font::BODY, hint) + 24.;
    let left = width - 15. - size;
    if left > 296. {
        o.rect(vec2(left, 15.), vec2(size, 36.), INK, 0.86);
        o.text(vec2(left + 12., 39.), hint, [1., 0.91, 0.71]);
    }
}

/// Tileable veined stone, encoded once on load for all the grid surfaces.
pub fn marble(r: &Renderer, mesh: Vec<[f32; 6]>, uv: Vec<[f32; 2]>) -> Result<Batch> {
    use world_viewer::paint::{
        Wrap,
        dds::{Dds, Usage, cook},
    };
    fn noise(x: f32, y: f32, n: u32) -> f32 {
        let lattice = |u: u32, v: u32| {
            let mut h = ((u % n) + 131 * (v % n)).wrapping_mul(0x9e3779b9);
            h = (h ^ (h >> 16)).wrapping_mul(0x85ebca6b);
            (h ^ (h >> 13)) as f32 / u32::MAX as f32 - 0.5
        };
        let (x, y) = (x * n as f32, y * n as f32);
        let (u, v) = (x as u32, y as u32);
        let smooth = |t: f32| t * t * (3. - 2. * t);
        let (a, b) = (smooth(x.fract()), smooth(y.fract()));
        let row = |j| lattice(u, j) * (1. - a) + lattice(u + 1, j) * a;
        row(v) * (1. - b) + row(v + 1) * b
    }
    let tile = image::RgbaImage::from_fn(256, 256, |i, j| {
        let (x, y) = (i as f32 / 256., j as f32 / 256.);
        let turbulence = (2..=7)
            .map(|s| noise(x, y, 1 << s) / (s - 1) as f32)
            .sum::<f32>();
        let d = ((x + 2. * y) * TAU + 5.2 * turbulence).sin().abs();
        let grain = 28. * noise(x, y, 127);
        let value = (207. + 36. * turbulence + 35. * (-11. * d).exp() + grain) as u8;
        image::Rgba([value, value, value, 255])
    });
    let dds = cook(&tile, Usage::Colour)?;
    let map = Dds::parse(&dds)?.upload(r, [Wrap::Repeat; 2])?;
    let stone = Surface::new(
        r,
        &Look {
            base: Some(&map),
            metallic: 0.,
            roughness: 0.65,
            ..Default::default()
        },
    );
    Mesh(mesh)
        .batch(r)
        .paint(r, &uv, &[(0..uv.len() as u32, Some(stone))])
        .map_err(anyhow::Error::msg)
}
