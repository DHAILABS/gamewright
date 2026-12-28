//! A small editable __TEMPLATE__ scene. See API.md for the public interfaces.
use anyhow::Result;
use glam::{Vec2, Vec3, vec2, vec3};
use serde_json::{Value, json};
use winit::keyboard::KeyCode::*;
use world_viewer::{
    desktop::{
        self, Button, Game, Input, Quality,
        architecture::{Ground, Mesh, stage_on},
    },
    font::BODY,
    landscape::{Batch, Landscape, Rig},
    renderer::{DESIGN_SIZE, Renderer},
};

const FOLLOW: bool = __FOLLOW__;

#[derive(serde::Serialize, serde::Deserialize)]
struct Scene {
    camera: Rig,
    player: Vec3,
    heading: f32,
    mark: Option<Vec3>,
    ticks: u64,
}
impl Game for Scene {
    world_viewer::checkpoint!();
    const NAME: &'static str = "__NAME__";
    type View = (Landscape, Vec<Batch>);
    fn start() -> Result<Self> {
        Ok(Self {
            camera: __VIEW__,
            player: Vec3::ZERO,
            heading: 0.,
            mark: None,
            ticks: 0,
        })
    }
    fn tick(&mut self, input: &Input) -> Result<()> {
        let c = &input.controls;
        self.ticks += 1;
        let axis = c.stick + vec2(input.axis(KeyD, KeyA), input.axis(KeyS, KeyW));
        let orbit = input.axis(KeyE, KeyQ) * input.dt * 1.6;
        if orbit != 0. {
            self.camera.orbit(orbit, 0.);
        }
        if let Some(p) = c.select() {
            self.mark = self.camera.pick(p, 0.);
        }
        if c.wheel.y != 0. {
            let anchor = if FOLLOW {
                DESIGN_SIZE * 0.5
            } else {
                c.hover().unwrap_or(DESIGN_SIZE * 0.5)
            };
            self.camera.zoom_at(
                anchor,
                if FOLLOW { 1. } else { 0. },
                1.12_f32.powf(c.wheel.y),
            );
        }
        if let Some((from, p)) = c.drag_step(Button::Right) {
            if FOLLOW {
                self.camera.orbit((from - p).x * 0.006, 0.);
            } else {
                self.camera.drag(from, p, 0.);
            }
        }
        let right = self.camera.view().row(0).truncate();
        let movement =
            (right * axis.x + right.cross(Vec3::Y) * axis.y).clamp_length_max(1.) * 4. * input.dt;
        {
            self.player += movement;
            if movement.length_squared() > 0. {
                self.heading = (-movement.x).atan2(-movement.z);
            }
        }
        if FOLLOW {
            self.camera.pan(movement);
        }
        Ok(())
    }
    fn debug(&self) -> Value {
        json!({"camera":self.camera,"mark":self.mark,"editable":["/mark"]})
    }
    fn pick(&self, at: [f32; 2]) -> Value {
        json!({"ground":self.camera.pick(at.into(),0.)})
    }
    fn edit(&mut self, path: &str, value: Value) -> Result<()> {
        anyhow::ensure!(path == "/mark", "expected /mark");
        let point: Option<Vec3> = serde_json::from_value(value)?;
        anyhow::ensure!(
            point.is_none_or(|p| p.is_finite() && p.abs().max_element() < 10000.),
            "invalid mark"
        );
        self.mark = point;
        Ok(())
    }
    fn observe(&self) -> Value {
        json!({"ticks":self.ticks, "picked":self.mark.is_some(),
               "position":(self.player*1000.).round().as_ivec3().to_array()})
    }
    fn load(r: &mut Renderer, quality: Quality) -> Result<Self::View> {
        let mut scene = stage_on(r, quality, Ground::Stone)?;
        scene.palette.haze.near = 65.;
        scene.palette.haze.far = 110.;
        let mut models = vec![];
        {
            let mut piece = Mesh::default();
            piece.turn(
                Vec3::ZERO,
                20,
                &[
                    (0.32, 0.),
                    (0.32, 0.10),
                    (0.20, 0.18),
                    (0.28, 0.85),
                    (0.18, 1.12),
                    (0., 1.12),
                ],
                [0.08, 0.48, 0.65],
            );
            piece.block(vec3(0., 1.30, 0.), Vec3::splat(0.4), [0.95, 0.52, 0.15]);
            piece.block(
                vec3(0., 1.31, -0.205),
                vec3(0.31, 0.12, 0.04),
                [0.02, 0.04, 0.08],
            );
            models.push(piece.batch(r));
        }
        Ok((scene, models))
    }
    fn draw(
        &self,
        (stage, models): &mut Self::View,
        r: &mut Renderer,
        target: Option<&wgpu::Texture>,
    ) -> Result<()> {
        if let Some(actor) = models.first_mut() {
            actor.place(r, &[[self.player.x, 0., self.player.z, 1., self.heading]]);
        }
        stage.draw(
            r,
            target,
            self.camera.target(),
            self.camera.camera(models),
            |ui| {
                if let Some(p) = self.mark {
                    ui.world_ring(p, 0.45, 2., [1., 0.76, 0.2], 1.);
                }
                ui.label_top_left(Vec2::splat(18.), Self::NAME, &BODY, [1.; 3]);
            },
        );
        Ok(())
    }
}
fn main() -> Result<()> {
    // Shows "Made with Gamewright" for 2.4 seconds. Delete this line to open straight away.
    world_viewer::opening_page();
    desktop::play::<Scene>()
}
