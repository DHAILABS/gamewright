//! Bake a navigation mesh from a level description and answer route questions.
//! Everything goes out as JSON. `--image FILE.png` adds a picture from above.
use gw_scene::{
    Pose,
    navmesh::{Area, Navmesh, Path, Settings, Soup},
};
use glam::{Vec2, Vec3};
use serde::Deserialize;
use serde_json::json;
use std::{error::Error, fs, time::Instant};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
#[derive(Deserialize)]
struct Corners {
    min: Vec3,
    max: Vec3,
}
#[derive(Deserialize)]
struct Ramp {
    low: Vec3,
    high: Vec3,
    /// "x" or "z": the direction the surface rises in.
    along: String,
}
#[derive(Deserialize)]
struct Wall {
    center: Vec2,
    #[serde(default)]
    yaw_deg: f32,
    size: Vec2,
    y: [f32; 2],
}
#[derive(Deserialize)]
struct Route {
    from: Vec3,
    to: Vec3,
    #[serde(default)]
    closed: Vec<u8>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Level {
    #[serde(default)]
    settings: Settings,
    #[serde(default)]
    floors: Vec<Corners>,
    #[serde(default)]
    blocks: Vec<Corners>,
    #[serde(default)]
    ramps: Vec<Ramp>,
    #[serde(default)]
    walls: Vec<Wall>,
    #[serde(default)]
    triangles: Vec<[Vec3; 3]>,
    #[serde(default)]
    areas: Vec<Area>,
    /// Keep only floor connected to these points.
    #[serde(default)]
    seeds: Vec<Vec3>,
    #[serde(default)]
    routes: Vec<Route>,
}

fn soup(level: &Level) -> Result<Soup> {
    let mut soup = Soup {
        triangles: level.triangles.clone(),
        areas: level.areas.clone(),
        seeds: level.seeds.clone(),
        ..Default::default()
    };
    for f in &level.floors {
        soup.floor(f.min, f.max)
    }
    for b in &level.blocks {
        soup.block(b.min, b.max)
    }
    for r in &level.ramps {
        match r.along.as_str() {
            "x" | "z" => soup.ramp(r.low, r.high, r.along == "x"),
            other => return Err(format!("ramp along must be x or z, not {other}").into()),
        }
    }
    for w in &level.walls {
        let pose = Pose {
            xz: w.center,
            yaw_deg: w.yaw_deg,
        };
        soup.wall(pose.rectangle(Vec2::ZERO, w.size), w.y)
    }
    Ok(soup)
}

/// Floor rectangles from above, higher floors lighter, each route a line.
fn picture(mesh: &Navmesh, routes: &[Option<Path>], out: &str) -> Result<[u32; 2]> {
    let polygons = mesh.polygons();
    let (mut low, mut high) = (Vec2::MAX, Vec2::MIN);
    let (mut bottom, mut top) = (f32::MAX, f32::MIN);
    for p in polygons {
        (low, high) = (low.min(p.min), high.max(p.max));
        (bottom, top) = (bottom.min(p.y[0]), top.max(p.y[1]));
    }
    if polygons.is_empty() {
        return Err("no floor to draw".into());
    }
    let margin = 1.;
    let span = high - low + Vec2::splat(margin * 2.);
    let scale = (1600. / span.max_element()).clamp(2., 40.);
    let (w, h) = ((span.x * scale).ceil() as usize, (span.y * scale).ceil() as usize);
    let mut pixels = [18, 20, 24, 255].repeat(w * h);
    let at = |p: Vec2| (p - low + Vec2::splat(margin)) * scale;
    let mut order: Vec<usize> = (0..polygons.len()).collect();
    order.sort_by(|a, b| polygons[*a].y[0].total_cmp(&polygons[*b].y[0]));
    for index in order {
        let p = &polygons[index];
        let height = ((p.y[0] + p.y[1]) * 0.5 - bottom) / (top - bottom).max(0.5);
        // A doorway area is drawn warm so it stands out from plain floor.
        let base = if p.area == 0 { [52., 84., 108.] } else { [150., 96., 40.] };
        let tint = 1. + (index * 37 % 7) as f32 * 0.035;
        let color = base.map(|c: f32| ((c * (0.75 + height * 1.1) * tint).min(255.)) as u8);
        let (a, b) = (at(p.min), at(p.max));
        for y in a.y as usize..(b.y as usize).min(h) {
            for x in a.x as usize..(b.x as usize).min(w) {
                let edge = x == a.x as usize || y == a.y as usize;
                let shade = if edge { [color[0] / 2, color[1] / 2, color[2] / 2] } else { color };
                pixels[(y * w + x) * 4..][..3].copy_from_slice(&shade);
            }
        }
    }
    let mut dot = |c: Vec2, radius: f32, color: [u8; 3]| {
        let r = radius.ceil() as i32;
        for dy in -r..=r {
            for dx in -r..=r {
                let (x, y) = (c.x as i32 + dx, c.y as i32 + dy);
                if (dx * dx + dy * dy) as f32 <= radius * radius && x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h {
                    pixels[(y as usize * w + x as usize) * 4..][..3].copy_from_slice(&color);
                }
            }
        }
    };
    let colors = [[255, 214, 92], [120, 230, 160], [255, 130, 150], [150, 190, 255]];
    for (i, path) in routes.iter().enumerate() {
        let Some(path) = path else { continue };
        let color = colors[i % colors.len()];
        for pair in path.points.windows(2) {
            let (a, b) = (at(Vec2::new(pair[0].x, pair[0].z)), at(Vec2::new(pair[1].x, pair[1].z)));
            let steps = a.distance(b).ceil().max(1.) as usize;
            for s in 0..=steps {
                dot(a.lerp(b, s as f32 / steps as f32), 1.4, color);
            }
        }
        for p in &path.points {
            dot(at(Vec2::new(p.x, p.z)), 3.5, color);
        }
        let end = path.points[path.points.len() - 1];
        dot(at(Vec2::new(end.x, end.z)), 6., [255, 255, 255]);
    }
    let mut png = vec![];
    {
        let mut encoder = png::Encoder::new(&mut png, w as u32, h as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&pixels)?;
        writer.finish()?;
    }
    fs::write(out, png)?;
    Ok([w as u32, h as u32])
}

pub fn command(args: &[String]) -> Result<()> {
    let (file, image) = match args {
        [file] => (file, None),
        [file, flag, image] if flag == "--image" => (file, Some(image)),
        _ => return Err("expected navmesh LEVEL.json [--image OUT.png]".into()),
    };
    let level: Level = serde_json::from_slice(&fs::read(file)?)?;
    let soup = soup(&level)?;
    let started = Instant::now();
    let mesh = Navmesh::bake(&soup, &level.settings).map_err(|e| format!("bake failed: {e:?}"))?;
    let bake_ms = started.elapsed().as_secs_f64() * 1000.;
    let mut found = vec![];
    let mut routes = vec![];
    for r in &level.routes {
        let started = Instant::now();
        let answer = mesh.path(r.from, r.to, &r.closed);
        let ms = started.elapsed().as_secs_f64() * 1000.;
        routes.push(match &answer {
            Ok(p) => json!({"ok":true,"length":p.length,"points":p.points,"rectangles":p.polygons,"ms":ms}),
            Err(e) => json!({"ok":false,"reason":format!("{e:?}"),"ms":ms}),
        });
        found.push(answer.ok());
    }
    let size = match image {
        Some(out) => Some(picture(&mesh, &found, out)?),
        None => None,
    };
    println!(
        "{}",
        json!({"version":1,"triangles":soup.triangles.len(),"bake_ms":bake_ms,"settings":mesh.settings,
               "floor_cells":mesh.floor_cells(),"rectangles":mesh.polygons().len(),"pieces":mesh.pieces(),
               "routes":routes,"image":image,"image_size":size})
    );
    Ok(())
}
