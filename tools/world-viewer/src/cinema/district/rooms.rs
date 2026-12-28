//! Dynamic irradiance and roughness-aware, box-projected reflection probes.
//! Solid world components supply cheap indoor visibility proxies.
use super::*;
use crate::landscape::bake::{BakeScene, Lighting, Triangle};
use glam::Vec2;
#[derive(Deserialize, Serialize, Clone, Copy)]
#[serde(deny_unknown_fields)]
pub struct Room {
    pub center: Vec3,
    pub half_size: Vec3,
}
pub struct Rooms {
    rooms: Vec<Room>,
    level: Option<BakeScene>,
    geometry: Vec<Triangle>,
    diffuse: ProbeVolume,
    next: usize,
    captures: Vec<[[f32; 4]; 65]>,
}
impl Rooms {
    pub(super) fn clear(&mut self) -> Result<()> {
        *self = Self::new(self.rooms.clone())?;
        Ok(())
    }
    pub fn new(rooms: Vec<Room>) -> Result<Self> {
        ensure!(
            rooms
                .iter()
                .all(|v| v.half_size.is_finite() && v.half_size.min_element() > 0.),
            "invalid room bounds"
        );
        let points = rooms
            .iter()
            .map(|room| (room.center, room.half_size.length()))
            .collect::<Vec<_>>();
        let diffuse = ProbeVolume::new(&points)?;
        Ok(Self {
            level: None,
            geometry: vec![],
            next: 0,
            captures: vec![[[0.; 4]; 65]; rooms.len()],
            rooms,
            diffuse,
        })
    }
    pub fn update(
        &mut self,
        graph: &Graph<Components>,
        f: &mut Frame,
        packet: &mut Packet,
        budget: usize,
        bounces: u8,
        blend: f32,
    ) -> Result<()> {
        ensure!(
            packet.stage.len() == STAGE && bounces <= 4 && (0.0..=1.).contains(&blend),
            "invalid room update"
        );
        let mut triangles = vec![];
        for (_, n, c) in graph.active() {
            let Some(size) = c.solid else { continue };
            let color = |key: &str, fallback: Vec3| -> Result<Vec3> {
                match c.data.get(key) {
                    Some(v) => Ok(serde_json::from_value(v.clone())?),
                    None => Ok(fallback),
                }
            };
            let albedo = color("albedo", Vec3::splat(0.43))?;
            let emission = color("emission", Vec3::ZERO)?;
            let t = n.world();
            let corner = |i: usize| {
                let sign = |n: usize| if i & n == 0 { -0.5 } else { 0.5 };
                t.point(size * Vec3::new(sign(1), sign(2), sign(4)))
            };
            for [a, b, c, d] in [
                [0, 4, 6, 2],
                [1, 3, 7, 5],
                [0, 1, 5, 4],
                [2, 6, 7, 3],
                [0, 2, 3, 1],
                [4, 5, 7, 6],
            ] {
                for ids in [[a, b, c], [a, c, d]] {
                    triangles.push(Triangle {
                        vertices: ids.map(corner),
                        albedo,
                        emission,
                    });
                }
            }
        }
        if triangles.is_empty() {
            self.level = None;
            self.geometry.clear();
            packet.stage[0][3] = 0.;
            f.environment.probes.fill(Irradiance::default());
            self.captures.fill([[0.; 4]; 65]);
            return Ok(());
        }
        if self.geometry.len() != triangles.len() {
            self.level = Some(BakeScene::new(triangles.clone()).map_err(anyhow::Error::msg)?);
        } else {
            let changed = triangles
                .iter()
                .enumerate()
                .filter_map(|(i, &tri)| {
                    let old = self.geometry[i];
                    (old.vertices != tri.vertices
                        || old.emission != tri.emission
                        || old.albedo != tri.albedo)
                        .then_some((i, tri))
                })
                .collect::<Vec<_>>();
            if !changed.is_empty() {
                self.level
                    .as_mut()
                    .unwrap()
                    .refit(&changed)
                    .map_err(anyhow::Error::msg)?;
            }
        }
        self.geometry = triangles;
        let level = self.level.as_ref().unwrap();
        let e = f.environment;
        let light = Lighting {
            sunlight: e.sunlight,
            sky: e.sky,
            toward_sun: e.toward_sun.try_normalize().context("invalid sun")?,
            bounces,
        };
        self.diffuse.update(level, f, budget, bounces, blend)?;
        self.diffuse.apply(&mut f.environment);
        for _ in 0..budget.min(self.rooms.len()) {
            let id = self.next;
            self.next = (id + 1) % self.rooms.len();
            let room = self.rooms[id];
            let pixels = &mut self.captures[id];
            let alpha = if pixels[0][3] > 0. { blend } else { 1. };
            pixels[0] = room.half_size.extend(1.).to_array();
            for i in 0..64 {
                let mut rgb = Vec3::ZERO;
                for j in 0..4 {
                    let uv = (Vec2::new((i % 8) as f32, (i / 8) as f32)
                        + Vec2::new(0.25 + 0.5 * (j % 2) as f32, 0.25 + 0.5 * (j / 2) as f32))
                        * 0.25
                        - Vec2::ONE;
                    let mut d = uv.extend(1. - uv.abs().element_sum());
                    if d.z < 0. {
                        d.x = (1. - uv.y.abs()) * uv.x.signum();
                        d.y = (1. - uv.x.abs()) * uv.y.signum();
                    }
                    rgb += level.trace_lit(
                        room.center,
                        d.normalize(),
                        light,
                        (i * 4 + j + 1) as u32,
                        &f.lamps,
                    ) * 0.25;
                }
                ensure!(rgb.is_finite(), "invalid capture");
                pixels[1 + i] = Vec4::from(pixels[1 + i])
                    .lerp(rgb.extend(1.), alpha)
                    .to_array();
            }
        }
        packet.stage[0][3] = self.rooms.len() as f32;
        for (i, capture) in self.captures.iter().enumerate() {
            packet.stage[145 + i * 65..210 + i * 65].copy_from_slice(capture);
        }
        Ok(())
    }
}
