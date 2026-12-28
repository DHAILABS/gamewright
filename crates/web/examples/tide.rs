use gw_assets::blockout::{Level, Plan};
#[path = "../../../tools/world-viewer/examples/tide/play.rs"]
mod play;
#[path = "../../../tools/world-viewer/examples/tide/scenery.rs"]
mod scenery;
fn level() -> anyhow::Result<Level> {
    let plan: Plan = serde_json::from_str(include_str!(
        "../../../tools/world-viewer/examples/tide/vault.json"
    ))?;
    plan.build().map_err(anyhow::Error::msg)
}

use glam::{Mat4, Quat, Vec3, vec3};
use gw_web::{Frame, Game, Input, Light, Mesh, Scene, Surface};
pub struct Tide {
    run: play::Run,
    stone: Mesh,
    trim: Mesh,
    glow: Mesh,
    wheel: Mesh,
    glass: Mesh,
    door: Mesh,
    lights: Vec<Light>,
    yaw: f32,
    pitch: f32,
}

impl Game for Tide {
    const TITLE: &'static str = "The Tide Vault";
    const FINISH: &'static str = "Vault restored";
    const REPLAY: bool = true;
    fn load(scene: &mut Scene) -> Result<Self, String> {
        let level = level().map_err(|e| e.to_string())?;
        let run = play::Run::new(&level).map_err(|e| e.to_string())?;
        let (mut trim, mut glow, mut lights) = (vec![], vec![], vec![]);
        scenery::decorate(&mut trim, &mut glow, &level.markers, |at, range, color| {
            lights.push(Light { at, range, color })
        });
        let model = gw_assets::rigid::import_painted(include_bytes!(
            "../../../tools/world-viewer/examples/tide/wheel.glb"
        ))?;
        let (mut glass, mut metal) = (vec![], vec![]);
        for (range, index) in &model.sections {
            let emission = index
                .map(|i| Vec3::from(model.materials[i as usize].glow_color))
                .unwrap_or_default();
            let source = &model.mesh[range.start as usize..range.end as usize];
            if emission.max_element() > 0.5 {
                glass.extend(
                    source
                        .iter()
                        .map(|v| [v[0], v[1], v[2], emission.x, emission.y, emission.z]),
                );
            } else {
                metal.extend_from_slice(source);
            }
        }
        Ok(Self {
            run,
            lights,
            yaw: 0.,
            pitch: 0.,
            stone: scene.mesh(&level.mesh, Surface::Stone)?,
            trim: scene.mesh(&trim, Surface::Matte)?,
            glow: scene.mesh(&glow, Surface::Glow)?,
            door: scene.mesh(&scenery::door(), Surface::Metal)?,
            wheel: scene.mesh(&metal, Surface::Metal)?,
            glass: scene.mesh(&glass, Surface::Glow)?,
        })
    }
    fn update(&mut self, input: Input, f: &mut Frame) {
        let t = input.time;
        let g = &mut self.run;
        if input.restart {
            g.reset();
            self.yaw = 0.;
            self.pitch = 0.;
        }
        let old = g.taken.clone();
        f.forward = if input.replay {
            g.watch(t, input.dt, &mut self.yaw)
        } else {
            self.yaw += input.look.x;
            self.pitch = (self.pitch + input.look.y).clamp(-1.38, 1.38);
            g.walk(
                input.motion,
                self.yaw,
                self.pitch,
                input.sprint,
                input.dt.min(0.1),
            )
        };
        f.eye = g.eye();
        f.fov = 62.0f32.to_radians();
        f.mirror = Some(0.);
        f.draw(self.stone, Mat4::IDENTITY);
        f.draw(self.trim, Mat4::IDENTITY);
        f.draw(self.glow, Mat4::IDENTITY);
        f.draw(
            self.door,
            Mat4::from_translation(vec3(g.gate.x, g.open * 4.6, g.gate.y)),
        );
        f.lights.extend_from_slice(&self.lights);
        for (i, &point) in g.wheels.iter().enumerate() {
            if g.taken[i] {
                if !old[i] {
                    f.bursts.push(point);
                }
                continue;
            }
            let q = t + i as f32 * 0.7;
            let at = point + Vec3::Y * (0.078 * (2. * q).sin());
            let spin = Quat::from_rotation_y(0.36 * q.sin()) * Quat::from_rotation_z(q * 0.43);
            let pose = Mat4::from_rotation_translation(spin, at);
            f.draw(self.wheel, pose);
            f.draw(self.glass, pose);
            f.motes.push(at);
            f.lights.push(Light {
                at,
                range: 4.7,
                color: vec3(0.15, 4.5, 5.4),
            });
        }
        if g.open > 0. {
            let at = vec3(g.exit.x, 1.65, g.exit.y - 1.93);
            let pose = Mat4::from_scale_rotation_translation(
                Vec3::splat(g.open * 1.5),
                Quat::from_rotation_z(-t * 0.68),
                at,
            );
            f.draw(self.wheel, pose);
            f.draw(self.glass, pose);
            f.motes.push(at);
        }
        f.progress = g.taken.clone();
        f.task = if g.open > 0. {
            "Walk through the gate"
        } else {
            "Gather the astrolabes"
        }
        .into();
        f.complete = g.won;
        f.detail = serde_json::json!({"position":g.position,"gate":g.open,"collected":g.taken.iter().filter(|v|**v).count(),"escaped":g.won});
    }
}
gw_web::export!(Tide);

#[cfg(test)]
#[test]
fn export_walk_and_restart() {
    let mut p = gw_web::Player::<Tide>::new().unwrap();
    let mut pickups = 0;
    for tick in 0..=540 {
        let frame = p
            .tick(
                Input {
                    time: tick as f32 / 30.,
                    dt: 1. / 30.,
                    replay: true,
                    ..Input::default()
                },
                1.6,
            )
            .unwrap();
        if tick % 30 == 0 && tick < 540 {
            println!("GW_CHECK {}", frame.detail);
        }
        pickups += frame.bursts.len();
        assert_eq!(frame.complete, tick >= 446);
    }
    assert_eq!(pickups, 3);
    let reset = p
        .tick(
            Input {
                restart: true,
                ..Input::default()
            },
            1.,
        )
        .unwrap();
    assert!(!reset.complete && reset.progress == [false, false, false]);
}
