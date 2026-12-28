//! Default six materials in desktop::maps are addressed by Ground.
//! Procedural scenery in metres. Local Y is up.
use super::{Input, Quality};
use crate::{
    landscape::{Batch, Landscape, Sight},
    post::{Bloom, Settings, Tonemap},
    renderer::Renderer,
};
use glam::{Affine3A, Quat, Vec3, vec3};
use gw_assets::primitive::Shapes;
pub type Colour = [f32; 3];
pub const BRASS: Colour = [0.91, 0.49, 0.14];
#[derive(Default)]
pub struct Mesh(pub Vec<[f32; 6]>);
impl Mesh {
    pub fn block(&mut self, p: Vec3, size: Vec3, c: Colour) {
        Shapes(&mut self.0).block(p, size, c)
    }
    pub fn oriented(&mut self, p: Vec3, size: Vec3, q: Quat, c: Colour) {
        Shapes(&mut self.0).oriented(p, size, q, c)
    }
    pub fn turn(&mut self, p: Vec3, n: u32, profile: &[(f32, f32)], c: Colour) {
        Shapes(&mut self.0).turn(p, n, profile, c)
    }
    pub fn batch(self, r: &Renderer) -> Batch {
        let mut b = Batch::new(r, &self.0);
        b.place_affine(r, &[Affine3A::IDENTITY]);
        b
    }
}
pub fn stage(r: &mut Renderer, q: Quality) -> anyhow::Result<Landscape> {
    stage_on(r, q, Ground::Stone)
}
pub fn stage_on(r: &mut Renderer, q: Quality, ground: Ground) -> anyhow::Result<Landscape> {
    let high = q == Quality::High;
    r.enable_post(Settings {
        tonemap: Tonemap::Aces,
        bloom: high.then(|| Bloom {
            strength: 0.16,
            ..Default::default()
        }),
        vignette: 0.32,
        exposure: 0.88,
        ..Default::default()
    });
    let maps = super::maps()?;
    let tiles = maps.each_ref().map(|row| row.each_ref().map(Vec::as_slice));
    let v = ground.floor(90., -0.015, [0.65, 0.66, 0.7]);
    let mut s = Landscape::try_configured(r, &v, &[0, 1, 2, 0, 2, 3], &tiles, false, true)
        .map_err(anyhow::Error::msg)?;
    s.physical_ground = true;
    s.shadow_softness = if high { 2. } else { 0. };
    s.palette.haze.near = 20.;
    s.palette.haze.far = 75.;
    s.draw_distance = 110.;
    Ok(s)
}
pub struct Walk {
    pub eye: Vec3,
    pub yaw: f32,
    pub pitch: f32,
}
impl Walk {
    pub fn walk(&mut self, input: &Input, allowed: impl Fn(Vec3) -> bool) -> Sight {
        use winit::keyboard::KeyCode::*;
        let dt = input.dt.min(0.1);
        self.yaw += input.axis(ArrowRight, ArrowLeft) * dt * 1.7;
        self.pitch = (self.pitch + input.axis(ArrowUp, ArrowDown) * dt).clamp(-1.45, 1.45);
        let q = Quat::from_rotation_y(-self.yaw);
        let step = q
            * vec3(input.axis(KeyD, KeyA), 0., input.axis(KeyS, KeyW)).normalize_or_zero()
            * dt
            * if input.down(ShiftLeft) { 6. } else { 3. };
        for delta in [Vec3::X * step.x, Vec3::Z * step.z] {
            if allowed(self.eye + delta) {
                self.eye += delta
            }
        }
        Sight {
            eye: self.eye,
            forward: q * Quat::from_rotation_x(self.pitch) * Vec3::NEG_Z,
        }
    }
}

/// Indices for the default procedural maps. Custom material sets can choose
/// other layer names and keep using the raw vertex format.
#[repr(u8)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Ground {
    Grass,
    Meadow,
    Sand,
    Moss,
    Stone,
    Earth,
}
impl Ground {
    pub const ALL: [Self; 6] = [
        Self::Grass,
        Self::Meadow,
        Self::Sand,
        Self::Moss,
        Self::Stone,
        Self::Earth,
    ];
    pub fn layer(self) -> f32 {
        self as u8 as f32
    }
    pub fn vertex(self, p: Vec3, tint: Colour) -> [f32; 9] {
        [
            p.x,
            p.y,
            p.z,
            tint[0],
            tint[1],
            tint[2],
            self.layer(),
            p.x,
            p.z,
        ]
    }
    pub fn floor(self, half: f32, y: f32, tint: Colour) -> [[f32; 9]; 4] {
        [(-half, -half), (-half, half), (half, half), (half, -half)]
            .map(|(x, z)| self.vertex(vec3(x, y, z), tint))
    }
}
