#[path = "../common/mod.rs"]
mod common;
use anyhow::{Context, Error, Result};
use common::{Demo, Input, Quality};
use glam::{DVec2, DVec3, Vec2, Vec3};
use gw_assets::{
    queue::UploadBudget,
    skin::{Clip, Skin},
};
use std::{
    path::Path,
    time::{Duration, Instant},
};
use winit::keyboard::KeyCode::*;
use world_viewer::{
    atmosphere::{Climate, Fall, Sample, Sky},
    landscape::{
        Animator, Batch, Camera, Landscape, Sight,
        terrain::{Profile, Road, TerrainStream},
    },
    lens::{Contact, Lens, Mist, Water},
    post::{Settings, Tonemap},
    renderer::Renderer,
};

fn asset(name: &str, suffix: &str) -> Result<Vec<u8>> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../captures/wilderness")
        .join(name)
        .join(format!("{name}{suffix}.glb"));
    std::fs::read(&path).with_context(|| {
        format!(
            "Build {} following examples/wilderness/README.md",
            path.display()
        )
    })
}
fn fox_at(t: f32) -> DVec2 {
    let z = 2. - (t * 1.4 % 26.);
    DVec2::new(3. + (-z).max(0.) as f64 * 4. / 30., z as f64)
}
fn shot_at(t: f32) -> DVec2 {
    if t < 4. {
        DVec2::new(-7. + 1.8 * t as f64, 23. - 3. * t as f64)
    } else if t < 8. {
        fox_at(t) + DVec2::new(-2.45, -2.4 + (t as f64 - 4.) * 0.82)
    } else {
        DVec2::new(-6., 8. - (t as f64 - 8.) * 5.)
    }
}
fn bed(p: DVec2) -> (f32, u8) {
    let (x, z) = (p.x, p.y);
    let bank = (x + 7. + (z * 0.075).sin() * 4.).abs();
    let outer = ((bank - 17.).max(0.) + (-z - 37.).max(0.) * 0.65).min(86.);
    let ridges = 0.36
        + 0.15 * (x * 0.092 + z * 0.07).sin()
        + 0.09 * (x * 0.13 - z * 0.045).cos()
        + 0.025 * (x * 0.31 + z * 0.18).sin();
    let fine = (0.17 * x).sin() * (0.26 * z).cos() * 0.7
        + 0.14 * (x * 0.81 + z * 0.54).sin()
        + 0.05 * (x * 1.6 - z * 2.3).cos();
    let y = ((bank - 4.3) * 0.46).clamp(-2., 2.) + outer * ridges + fine;
    (
        y as f32,
        if y < 0.45 {
            2
        } else if y > 19. {
            4
        } else if fine > 0.24 {
            1
        } else {
            0
        },
    )
}
fn profile() -> Profile {
    Profile {
        spacing: 0.65,
        talus: 0.62,
        cliff_slope: 0.86,
        cliff: 4,
        roads: vec![Road {
            path: vec![
                DVec3::new(5., 1.9, 36.),
                DVec3::new(3., 1.65, 0.),
                DVec3::new(7., 2.2, -30.),
                DVec3::new(0., 4., -48.),
            ],
            half_width: 1.1,
            shoulder: 1.4,
            material: 5,
        }],
    }
}
struct Wilderness {
    land: Landscape,
    stream: TerrainStream,
    terrain_ms: f64,
    forest_ms: f64,
    profile: Profile,
    models: Vec<Batch>,
    animator: Animator,
    clip: Clip,
    position: DVec2,
    yaw: f32,
    pitch: f32,
    high: bool,
    sky_hour: f32,
    weather: Fall,
    climate: Climate,
}
impl Wilderness {
    fn forest(&mut self, r: &Renderer) {
        let mut grass = vec![];
        let mut stones = vec![];
        let mut stands: [Vec<[f32; 5]>; 3] = Default::default();
        let origin = self.stream.origin();
        let spacing = if self.high { 6.2 } else { 8. };
        let cell = (origin / spacing).floor().as_ivec2();
        for z in cell.y - 25..=cell.y + 25 {
            for x in cell.x - 25..=cell.x + 25 {
                let mut seed = (x as u32).wrapping_mul(92771) ^ (z as u32).wrapping_mul(701693);
                let mut rand = || {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    (seed >> 8) as f64 / 16777216.
                };
                let p = DVec2::new(x as f64 + rand(), z as f64 + rand()) * spacing;
                let distance = p.distance(origin);
                if distance > 110. {
                    continue;
                }
                if distance < 74. {
                    for _ in 0..if self.high { 22 } else { 7 } {
                        let v = p + DVec2::new(rand() - 0.5, rand() - 0.5) * spacing;
                        let (y, material) = self.profile.sample(v, bed);
                        let q = self.stream.local(v);
                        let angle = rand() as f32 * std::f32::consts::TAU;
                        let scale = 0.4 + rand() as f32;
                        if material == 2 && y > -0.43 && rand() < 0.31 {
                            stones.push([q.x, y - 0.07, q.y, scale, angle]);
                        } else if material <= 1 && self.profile.roads[0].grade(v).is_none() {
                            grass.push([q.x, y - 0.06, q.y, scale, angle]);
                        }
                    }
                }
                // Reset so forest locations stay independent of foreground density.
                seed = (x as u32).wrapping_mul(92771) ^ (z as u32).wrapping_mul(701693);
                let mut rand = || {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    (seed >> 8) as f64 / 16777216.
                };
                rand();
                rand();
                let (h, m) = self.profile.sample(p, bed);
                if !(0.7..23.).contains(&h)
                    || m >= 4
                    || self.profile.roads[0].grade(p).is_some()
                    || rand() < 0.32
                    || (p.x.abs() < 6. && p.y.abs() < 13.)
                    || (p.y > 8. && p.y < 29. && (p.x + 4.).abs() < 6.)
                {
                    continue;
                }
                let q = self.stream.local(p);
                stands[(rand() * 3.) as usize].push([
                    q.x,
                    h - 0.22,
                    q.y,
                    0.48 + rand() as f32 * 0.68,
                    rand() as f32 * 6.28,
                ]);
            }
        }
        self.models[4].place(r, &grass);
        self.models[5].place(r, &stones);
        for (batch, poses) in self.models.iter_mut().zip(stands) {
            batch.place(r, &poses);
        }
    }
}
impl Demo for Wilderness {
    const NAME: &'static str = "Gamewright  /  The Wilderness";
    fn load(r: &mut Renderer, q: Quality) -> Result<Self> {
        let high = q == Quality::High;
        let mut models = vec![];
        let bytes = asset("copper", "")?;
        let mut skin = Skin::default();
        skin.append(&bytes, |_, c| c).map_err(Error::msg)?;
        let clip = Clip::load(&bytes, "trot", &skin).map_err(Error::msg)?;
        r.enable_post(Settings {
            tonemap: Tonemap::Aces,
            exposure: 1.12,
            vignette: 0.23,
            contrast: 1.04,
            ..Default::default()
        });
        for name in ["ridge_spruce", "basin_pine", "young_spruce"] {
            let tree = Batch::vegetation(
                r,
                &asset(
                    name,
                    if name == "ridge_spruce" {
                        "_lod2"
                    } else {
                        "_lod1"
                    },
                )?,
            )?;
            let far = Batch::vegetation(r, &asset(name, "_far")?)?;
            models.push(tree.with_stand_in(far, if high { 195. } else { 147. }));
        }
        let (animator, fox) = Animator::smooth(r, &skin);
        models.push(fox.paint_skin(r, &skin)?);
        let mut grass = vec![];
        let mut stones = vec![];
        for i in 0..11 {
            let a = i as f32 * 2.4;
            let dir = Vec3::new(a.sin(), 0., a.cos());
            let root = dir * (0.03 + 0.009 * i as f32);
            let edge = dir.cross(Vec3::Y) * 0.023;
            for p in [
                root - edge,
                root + edge,
                root + dir * 0.12 + Vec3::Y * (0.23 + 0.09 * a.cos()),
            ] {
                grass.push([
                    p.x,
                    p.y,
                    p.z,
                    0.072 + p.y * 0.47,
                    0.088 + p.y * 0.49,
                    0.012 + p.y * 0.13,
                ]);
            }
        }
        let stone = |i: usize| {
            let a = std::f32::consts::TAU * (i % 7) as f32 / 7.;
            Vec3::new(0.47 * a.sin(), 0.09 * (a * 3.).sin(), 0.35 * a.cos())
        };
        for i in 0..7 {
            for tip in [Vec3::new(-0.08, 0.32, 0.05), Vec3::NEG_Y * 0.25] {
                for p in [stone(i), stone(i + 1), tip] {
                    stones.push([p.x, p.y, p.z, 0.12, 0.114, 0.102]);
                }
            }
        }
        models.push(Batch::new(r, &grass));
        models.push(Batch::new(r, &stones));
        let bytes = common::maps()?;
        let tiles = bytes
            .each_ref()
            .map(|layer| layer.each_ref().map(Vec::as_slice));
        let mut land = Landscape::try_configured(r, &[[0.; 9]; 3], &[0, 1, 2], &tiles, false, true)
            .map_err(Error::msg)?;
        land.physical_ground = true;
        land.draw_distance = 240.;
        land.shadow_reach = if high { 68. } else { 24. };
        land.shadow_softness = if high { 2. } else { 0. };
        land.palette.air = Vec3::new(0.27, 0.39, 0.51);
        land.palette.fog_density = 0.038;
        land.palette.haze.near = 24.;
        land.palette.haze.far = 154.;
        land.palette.horizon = Vec3::new(0.46, 0.57, 0.63);
        land.palette.zenith = Vec3::new(0.09, 0.25, 0.48);
        land.palette = land
            .palette
            .with_sun(Vec3::new(1.82, 1.43, 1.02))
            .with_fill(Vec3::new(0.52, 0.61, 0.72), Vec3::new(0.23, 0.21, 0.17));
        let field = profile();
        // Feed the next shot between polls while leaving cores for the renderer.
        let workers = std::thread::available_parallelism()
            .map_or(3, |n| n.get().saturating_sub(2).clamp(1, 8));
        let stream = TerrainStream::new(32., vec![1, 2, 4, 6], 48 << 20, workers, move |p| {
            field.sample(p, bed)
        })
        .map_err(Error::msg)?;
        Ok(Self {
            land,
            stream,
            terrain_ms: 0.,
            forest_ms: 0.,
            profile: profile(),
            models,
            animator,
            clip,
            position: DVec2::new(3., 8.),
            yaw: -0.3,
            pitch: -0.12,
            high,
            sky_hour: 15.4,
            weather: Fall::Dry,
            climate: Default::default(),
        })
    }
    fn trace_detail(&self) -> serde_json::Value {
        serde_json::json!({"terrain_ms":self.terrain_ms, "forest_ms":self.forest_ms,
            "terrain_uploads":self.stream.uploads(), "resident_patch_bytes":self.stream.bytes()})
    }
    fn frame(
        &mut self,
        r: &mut Renderer,
        input: &Input,
        target: Option<&wgpu::Texture>,
    ) -> Result<()> {
        let t = input.time;
        if input.scripted && [4., 8.].iter().any(|cut| t >= *cut && t - input.dt < *cut) {
            r.reset_history();
        }
        let dt = input.dt;
        let fox = fox_at(t);
        let fox_h = self.profile.sample(fox, bed).0;
        let height;
        let mut aim = None;
        if input.scripted {
            let (h, look) = if t < 4. {
                (10. - t * 1.35, Vec3::new(-4., 2., -22.))
            } else if t < 8. {
                (
                    fox_h + 0.9,
                    Vec3::new(fox.x as f32, fox_h + 0.6, fox.y as f32),
                )
            } else {
                (1.5, Vec3::new(-5., 3., -32.))
            };
            self.position = shot_at(t);
            height = h;
            aim = Some(look);
            self.sky_hour = 14.8 + t * 0.19;
            if t >= 10. {
                self.weather = Fall::Rain;
            }
        } else {
            self.yaw += input.axis(ArrowRight, ArrowLeft) * dt * 1.6;
            self.pitch = (self.pitch + input.axis(ArrowUp, ArrowDown) * dt).clamp(-1.35, 1.35);
            let ahead = Vec2::new(self.yaw.sin(), -self.yaw.cos());
            self.position += ((ahead * input.axis(KeyW, KeyS)
                + ahead.perp() * input.axis(KeyD, KeyA))
            .normalize_or_zero()
                * dt
                * if input.down(ShiftLeft) { 11. } else { 3.7 })
            .as_dvec2();
            height = self.profile.sample(self.position, bed).0 + 1.58;
            self.sky_hour =
                (self.sky_hour + dt * (0.006 + input.axis(KeyE, KeyQ) * 2.)).rem_euclid(24.);
            for (key, kind) in [
                (Digit1, Fall::Dry),
                (Digit2, Fall::Rain),
                (Digit3, Fall::Snow),
            ] {
                if input.down(key) {
                    self.weather = kind;
                }
            }
        }
        let upcoming = input.scripted.then(|| {
            shot_at(if t < 4. {
                4.
            } else if t < 8. {
                8.
            } else {
                t + 2.
            })
        });
        let initial = self.stream.uploads();
        let start = Instant::now();
        loop {
            let ready = self
                .stream
                .poll_with_lookahead(
                    r,
                    &mut self.land,
                    self.position,
                    upcoming,
                    &mut UploadBudget::new(12),
                )
                .map_err(Error::msg)?;
            if ready || (!input.scripted && initial > 0) {
                break;
            }
            anyhow::ensure!(start.elapsed() < Duration::from_secs(30), "terrain timeout");
            std::thread::sleep(Duration::from_millis(1));
        }
        self.terrain_ms = start.elapsed().as_secs_f64() * 1000.;
        self.forest_ms = 0.;
        if self.stream.uploads() != initial {
            let forest = Instant::now();
            self.forest(r);
            self.forest_ms = forest.elapsed().as_secs_f64() * 1000.;
            r.reset_history();
        }
        let q = self.stream.local(self.position);
        let eye = Vec3::new(q.x, height, q.y);
        let forward = if let Some(at) = aim {
            (at - Vec3::new(self.position.x as f32, height, self.position.y as f32)).normalize()
        } else {
            Vec3::new(
                self.yaw.sin() * self.pitch.cos(),
                self.pitch.sin(),
                -self.yaw.cos() * self.pitch.cos(),
            )
        };
        let f = self.stream.local(fox);
        self.models[3].place(r, &[[f.x, fox_h, f.y, 1., 3.27]]);
        self.animator
            .update(r, &self.clip.sample(t % self.clip.duration()));
        let s = &mut self.land;
        Sky::at(52., 68., self.sky_hour, 13.).apply(s);
        let dry = self.weather == Fall::Dry;
        let sample = Sample {
            kind: self.weather,
            cloud: if dry { 0.36 } else { 0.68 },
            fog: if dry { 0.04 } else { 0.2 },
            rate_mm_h: if dry { 0. } else { 15. },
            wind: Vec2::new(3., 1.),
        };
        s.atmosphere.set(sample).map_err(Error::msg)?;
        self.climate
            .advance(
                sample,
                if self.weather == Fall::Snow { -4. } else { 9. },
                dt * 260.,
            )
            .map_err(Error::msg)?;
        if self.weather == Fall::Rain && (t + 0.45) % 7. < dt {
            self.climate.strike(0.65);
        }
        self.climate.apply(s);
        s.surface.frost_line = 0.;
        s.surface.mist = 0.006;
        s.surface.mist_level = 2.5;
        s.breeze.seconds = t;
        s.breeze.centre = eye;
        s.breeze.radius = 2.;
        s.breeze.push = 0.4;
        s.breeze.wind = sample.wind * if dry { 0.12 } else { 0.22 };
        let mut lens = Lens {
            water: Some(Water {
                seconds: t,
                reflection: if self.high { 0.83 } else { 0. },
                tint: Vec3::new(0.017, 0.096, 0.092),
                absorption: 0.83,
                foam_width: 0.07,
                ..Default::default()
            }),
            ..Default::default()
        };
        if self.high {
            lens.temporal = 0.68;
            lens.contact = Contact {
                direction: s.key_direction,
                reach: 0.55,
            };
            let centre = self.stream.local(DVec2::new(-6., -11.));
            lens.mist[0] = Mist {
                centre: Vec3::new(centre.x, 2., centre.y),
                radius: 12.,
                density: 0.023,
                radiance: Vec3::new(1.15, 0.88, 0.5),
                axis: s.key_direction,
                beam_radius: 2.5,
            };
        }
        s.lens = Some(lens);
        s.advance(dt);
        s.draw(
            r,
            target,
            eye,
            Camera::Walk {
                sight: Sight { eye, forward },
                models: &self.models,
            },
            |_| {},
        );
        Ok(())
    }
}
fn main() -> Result<()> {
    common::run::<Wilderness>()
}
