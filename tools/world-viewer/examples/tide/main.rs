//! The Tide Vault. A playable example using the same solids for sight and movement.
mod details;
mod play;
mod scenery;
use anyhow::Result;
use glam::{Affine3A, Quat, Vec3, vec2, vec3};
use gw_assets::blockout::{Level, Plan};
use play::Run;
use winit::keyboard::KeyCode::*;
use world_viewer::{
    atmosphere::Sky,
    desktop::{
        self, Demo, Input, Quality,
        architecture::{Mesh, stage},
    },
    landscape::{Batch, Camera, Landscape, Sight},
    lens::{Lens, ScreenReflection},
    lights::Light,
    post::Occlusion,
    renderer::Renderer,
    vfx::Effect,
};

fn level() -> Result<Level> {
    let plan: Plan = serde_json::from_str(include_str!("vault.json"))?;
    plan.build().map_err(anyhow::Error::msg)
}

struct Vault {
    game: Run,
    land: Landscape,
    batches: Vec<Batch>,
    lights: usize,
    yaw: f32,
    pitch: f32,
    pickup: Effect,
    idle: Effect,
    next_dust: f32,
}

impl Demo for Vault {
    const NAME: &'static str = "Gamewright  /  The Tide Vault";
    fn load(r: &mut Renderer, q: Quality) -> Result<Self> {
        let level = level()?;
        let game = Run::new(&level)?;
        let mut land = stage(r, q)?;
        Sky::at(30., 42., 16.5, 14.).apply(&mut land);
        land.palette = land
            .palette
            .with_fill(vec3(0.18, 0.26, 0.36), vec3(0.035, 0.06, 0.078))
            .with_sun(vec3(1.5, 1.04, 0.61));
        land.palette.haze.near = 9.;
        land.palette.haze.far = 55.;
        if q == Quality::High {
            r.set_occlusion(Some(Occlusion {
                strength: 1.1,
                ..Default::default()
            }));
            land.lens = Some(Lens {
                reflection: Some(ScreenReflection {
                    center: Vec3::ZERO,
                    half_size: vec3(6., 0.06, 14.),
                    normal: Some(Vec3::Y),
                    strength: 0.57,
                    reach: 13.,
                    roughness: 0.19,
                }),
                ..Default::default()
            });
        }
        // Collect at arm's length. Keep the next arch visible through the burst.
        let pickup = Effect::preset("nova")?.tuned(|recipe, advanced| {
            use world_viewer::vfx::Shape;
            advanced.decals.clear();
            advanced.debris = None;
            recipe.layers.retain(|layer| layer.shape != Shape::Mist);
            for layer in &mut recipe.layers {
                layer.life *= 0.65;
                layer.light *= 0.35;
                layer.size = layer.size.map(|size| size * 0.46);
                layer.burst = layer.burst.min(110);
                layer.radial *= 0.64;
                for sample in &mut layer.color {
                    sample.w *= 0.6;
                }
            }
        })?;
        let idle = Effect::preset("stardust")?.tuned(|r, _| {
            r.fields[0].blocks = 6;
            r.fields[0].radius = 0.016;
        })?;
        for fx in [&pickup, &idle] {
            land.prepare_effect(r, fx);
        }
        let mut stone = Mesh::default();
        let mut glow = Mesh::default();
        scenery::decorate(
            &mut stone.0,
            &mut glow.0,
            &level.markers,
            |p, range, color| land.lights.push(Light::point(p, range, color)),
        );
        let door = Mesh(scenery::door()).batch(r);
        let model = gw_assets::rigid::import_painted(include_bytes!("wheel.glb"))
            .map_err(anyhow::Error::msg)?;
        let wheel = Batch::painted(r, &model)?;
        let batches = vec![
            stone.batch(r),
            door,
            wheel,
            details::illuminate(glow, r)?,
            details::marble(r, level.mesh, level.uv)?,
        ];
        let lights = land.lights.len();
        Ok(Self {
            game,
            land,
            batches,
            lights,
            yaw: 0.,
            pitch: 0.,
            pickup,
            idle,
            next_dust: 0.,
        })
    }
    fn trace_detail(&self) -> serde_json::Value {
        serde_json::json!({"position":self.game.position,"collected":self.game.taken.iter().filter(|&&x|x).count(),
            "gate":self.game.open,"escaped":self.game.won})
    }
    fn frame(
        &mut self,
        r: &mut Renderer,
        input: &Input,
        target: Option<&wgpu::Texture>,
    ) -> Result<()> {
        let (t, dt) = (input.time, input.dt.min(0.1));
        let g = &mut self.game;
        if input.down(KeyR) {
            g.reset();
            self.yaw = 0.;
            self.pitch = 0.;
        }
        let old = g.taken.clone();
        let forward = if input.scripted {
            g.watch(t, input.dt, &mut self.yaw)
        } else {
            self.yaw += input.axis(ArrowRight, ArrowLeft) * dt * 1.85;
            self.pitch = (self.pitch + input.axis(ArrowUp, ArrowDown) * dt).clamp(-1.38, 1.38);
            g.walk(
                vec2(input.axis(KeyD, KeyA), input.axis(KeyS, KeyW)),
                self.yaw,
                self.pitch,
                input.down(ShiftLeft),
                dt,
            )
        };
        let s = &mut self.land;
        s.lights.truncate(self.lights);
        let mut poses = vec![];
        for (i, &p) in g.wheels.iter().enumerate() {
            if g.taken[i] {
                if !old[i] {
                    s.vfx.play(&self.pickup, p, p, 23 + i as u32);
                }
                continue;
            }
            let q = t + i as f32 * 0.7;
            let centre = p + Vec3::Y * (0.078 * (2. * q).sin());
            let spin = Quat::from_rotation_y(0.36 * q.sin()) * Quat::from_rotation_z(q * 0.43);
            poses.push(Affine3A::from_rotation_translation(spin, centre));
            s.lights
                .push(Light::point(centre, 4.7, vec3(0.15, 4.5, 5.4)));
            if t >= self.next_dust {
                s.vfx
                    .play(&self.idle, centre, centre, (t * 100.) as u32 + i as u32);
            }
        }
        if t >= self.next_dust {
            self.next_dust = t + 2.6;
        }
        self.batches[1].place(r, &[[g.gate.x, 4.6 * g.open, g.gate.y, 1., 0.]]);
        if g.open > 0. {
            let position = vec3(g.exit.x, 1.65, g.exit.y - 1.93);
            poses.push(Affine3A::from_scale_rotation_translation(
                Vec3::splat(g.open * 1.5),
                Quat::from_rotation_z(-0.68 * t),
                position,
            ));
        }
        self.batches[2].place_affine(r, &poses);
        s.advance(dt);
        let sight = Sight {
            eye: g.eye(),
            forward,
        };
        s.draw(
            r,
            target,
            sight.eye,
            Camera::Walk {
                sight,
                models: &self.batches,
            },
            |o| {
                if !input.scripted {
                    details::hud(o, g);
                }
            },
        );
        Ok(())
    }
}

fn main() -> Result<()> {
    desktop::run::<Vault>()
}
