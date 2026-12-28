//! Empty stage with ground picking and camera controls. See API.md.
use anyhow::Result;
use glam::{Vec3, vec2, vec3};
use serde_json::{Value, json};
use winit::keyboard::KeyCode::*;
use world_viewer::{
    desktop::{
        self, Button, Game, Input, Quality,
        architecture::{Ground, stage_on},
    },
    landscape::{Landscape, Rig},
    renderer::{DESIGN_SIZE, Renderer},
};
#[derive(serde::Serialize, serde::Deserialize)]
struct Scene {
    camera: Rig,
    mark: Option<Vec3>,
    ticks: u64,
}
impl Game for Scene {
    world_viewer::checkpoint!();
    const NAME: &'static str = "__NAME__";
    type View = Landscape;
    fn start() -> Result<Self> {
        Ok(Self {
            camera: __VIEW__,
            mark: None,
            ticks: 0,
        })
    }
    fn tick(&mut self, input: &Input) -> Result<()> {
        let c = &input.controls;
        self.ticks += 1;
        if let Some(p) = c.select() {
            self.mark = self.camera.pick(p, 0.);
        }
        if c.wheel.y != 0. {
            self.camera.zoom_at(
                c.hover().unwrap_or(DESIGN_SIZE * 0.5),
                0.,
                1.12_f32.powf(c.wheel.y),
            );
        }
        if let Some((from, to)) = c.drag_step(Button::Right) {
            self.camera.drag(from, to, 0.);
        }
        self.camera
            .orbit(input.axis(KeyE, KeyQ) * input.dt * 1.6, 0.);
        let axis = c.stick + vec2(input.axis(KeyD, KeyA), input.axis(KeyS, KeyW));
        let right = self.camera.view().row(0).truncate();
        self.camera.pan(
            (right * axis.x + right.cross(Vec3::Y) * axis.y).clamp_length_max(1.) * 4. * input.dt,
        );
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
               "position": (self.camera.target()*1000.).round().as_ivec3().to_array()})
    }
    fn load(r: &mut Renderer, quality: Quality) -> Result<Self::View> {
        stage_on(r, quality, Ground::Stone)
    }
    fn draw(
        &self,
        stage: &mut Self::View,
        r: &mut Renderer,
        target: Option<&wgpu::Texture>,
    ) -> Result<()> {
        stage.draw(
            r,
            target,
            self.camera.target(),
            self.camera.camera(&[]),
            |ui| {
                if let Some(p) = self.mark {
                    ui.world_ring(p, 0.45, 2., [1., 0.76, 0.2], 1.);
                }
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
