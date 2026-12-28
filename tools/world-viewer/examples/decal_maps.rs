//! Write an original brass compass rose and its four decal textures without a GPU.
//! See docs/VFX.md for a preview command.
use anyhow::Result;
use glam::vec3;
use image::{Rgba, RgbaImage};
use serde_json::json;
use std::{f32::consts::TAU, fs, path::PathBuf};

const SIDE: u32 = 1024;
const STEP: f32 = 2. / SIDE as f32;

struct Inlay {
    color: [u8; 3],
    finish: [u8; 3],
    emission: [u8; 3],
    height: f32,
}

fn dial(x: f32, y: f32) -> Inlay {
    let r = x.hypot(y);
    let a = y.atan2(x);
    // Fold the circle into repeating sectors to lay out the points and graduations.
    let sector = |n: f32| {
        let step = TAU / n;
        let angle = a - (a / step).round() * step;
        (r * angle.cos(), r * angle.sin())
    };
    let (u, v) = sector(8.);
    let (tick, edge) = sector(96.);
    let tip = if (4. * a).cos() > 0. { 0.765 } else { 0.58 };
    let ray = (1. - u / tip) * 0.123 - v.abs();
    let ring = |at: f32, half: f32| (half - (r - at).abs()).max(0.);
    let line = ring(0.885, 0.022)
        .max(ring(0.79, 0.01))
        .max(ring(0.61, 0.006))
        .max(ring(0.46, 0.005))
        .max(ring(0.17, 0.014));
    let jewel = (u - 0.838).hypot(v);
    let tick_start = if sector(24.).1.abs() < 0.008 {
        0.803
    } else {
        0.829
    };
    let tick_mark = tick > tick_start && tick < 0.864 && edge.abs() < 0.005;
    let wave = (r - 0.515 - 0.06 * (a * 16.).cos()).abs();
    let noise = (x * 411. + (y * 118.).cos()).sin() * (y * 248. + (x * 217.).sin()).cos();
    let mut piece = Inlay {
        color: [16, 47, 58],
        finish: [202, 89, 26],
        emission: [0; 3],
        height: 0.,
    };
    if line > 0. || ray > 0. || tick_mark || jewel < 0.042 {
        let bright = ray <= 0. || v >= 0.;
        piece.color = if bright {
            [248, 183, 87]
        } else {
            [180, 96, 36]
        };
        piece.finish = [250, (96. + noise * 35.) as u8, 182];
        piece.height = 0.009 + line * 0.74 + ray.max(0.) * 0.32;
    }
    if ray < 0. && (wave < 0.005 || ring(0.68, 0.003) > 0.) {
        piece.color = [177, 127, 67];
        piece.finish = [243, 146, 139];
        piece.height = 0.006;
    }
    if r < 0.15 || jewel < 0.027 || (ray > 0. && v.abs() < 0.006 && u < tip - 0.085 && u > 0.21) {
        let facet = (a * 8.).cos() * 0.5 + 0.5;
        let power = if r < 0.15 {
            0.24 + 0.76 * (1. - r / 0.15) + 0.18 * facet
        } else {
            0.85
        };
        piece.color = [23, 123, 140];
        piece.finish = [255, 38, 11];
        piece.emission = [
            (68. * power) as u8,
            (235. * power) as u8,
            (255. * power) as u8,
        ];
        piece.height = if r < 0.15 {
            0.02 + (0.15 - u) * 0.55
        } else {
            0.011
        };
    }
    piece
}
fn main() -> Result<()> {
    let dir = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| "compass".into());
    fs::create_dir_all(&dir)?;
    let [mut color, mut normal, mut orm, mut glow] =
        std::array::from_fn(|_| RgbaImage::new(SIDE, SIDE));
    let mut heights = vec![0.; (SIDE * SIDE) as usize];
    for j in 0..SIDE {
        for i in 0..SIDE {
            let x = (i as f32 + 0.5) * STEP - 1.;
            let y = (j as f32 + 0.5) * STEP - 1.;
            let p = dial(x, y);
            let alpha = (255. * ((0.912 - x.hypot(y)) / STEP).clamp(0., 1.)) as u8;
            let pixel = |[r, g, b]: [u8; 3], a| Rgba([r, g, b, a]);
            color.put_pixel(i, j, pixel(p.color, alpha));
            orm.put_pixel(i, j, pixel(p.finish, 255));
            glow.put_pixel(i, j, pixel(p.emission, 255));
            heights[(j * SIDE + i) as usize] = p.height;
        }
    }
    // Rows run downwards, while tangent-space green points upwards.
    let height = |i, j| heights[(j * SIDE + i) as usize];
    for j in 0..SIDE {
        for i in 0..SIDE {
            let x = height(i.saturating_sub(1), j) - height((i + 1).min(SIDE - 1), j);
            let y = height(i, (j + 1).min(SIDE - 1)) - height(i, j.saturating_sub(1));
            let [r, g, b] = vec3(x, y, 2. * STEP)
                .normalize()
                .to_array()
                .map(|c| (128. + 127. * c).round() as u8);
            normal.put_pixel(i, j, Rgba([r, g, b, 255]));
        }
    }
    for (name, map) in [
        ("face", color),
        ("normal", normal),
        ("orm", orm),
        ("glow", glow),
    ] {
        map.save(dir.join(format!("{name}.png")))?;
    }
    let mut decal = json!({"pattern":{"image":"face"},"radius":1.3,"life":0});
    for name in ["flat", "compass"] {
        if name == "compass" {
            decal["material"] = json!({"normal_map":"normal","orm_map":"orm","emission_map":"glow","emission":[1.1,2.7,3.6]});
        }
        let recipe = json!({"advanced":{"decals":[decal]}});
        fs::write(
            dir.join(format!("{name}.json")),
            serde_json::to_string_pretty(&recipe)?,
        )?;
    }
    Ok(())
}
