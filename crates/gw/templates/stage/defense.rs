//! Beacon Pass. A complete two-wave defense game using the fixed-step public API.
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
    overlay::{Align, Anchor, TextStyle, srgb},
    renderer::{DESIGN_SIZE, Renderer},
};

const PADS: [Vec3; 4] = [
    vec3(-4.6, 0., 0.),
    vec3(-0.9, 0., 0.25),
    vec3(1.4, 0., -3.3),
    vec3(4.7, 0., 0.),
];
const ROAD: [Vec3; 6] = [
    vec3(-8., 0., 1.5),
    vec3(-3., 0., 1.5),
    vec3(-3., 0., -1.5),
    vec3(3., 0., -1.5),
    vec3(3., 0., 1.5),
    vec3(8., 0., 1.5),
];
const START: Vec2 = vec2(816., 562.);
fn position(mut travel: f32) -> Vec3 {
    for pair in ROAD.windows(2) {
        let length = pair[0].distance(pair[1]);
        if travel <= length {
            return pair[0].lerp(pair[1], travel / length);
        }
        travel -= length;
    }
    ROAD[5]
}
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Tower {
    rank: u32,
    wait: u32,
    heading: f32,
    flash: Option<Vec3>,
}
#[derive(serde::Serialize, serde::Deserialize)]
struct Raider {
    distance: f32,
    hp: i32,
}
#[derive(serde::Serialize, serde::Deserialize)]
struct Pass {
    rig: Rig,
    towers: [Tower; 4],
    foes: Vec<Raider>,
    coins: u32,
    life: u32,
    wave: u32,
    spawning: u32,
    delay: u32,
    kills: u32,
    aim: Option<usize>,
    point: Option<Vec2>,
    time: u32,
}
impl Pass {
    fn ready(&self) -> bool {
        self.spawning == 0 && self.foes.is_empty()
    }
    fn won(&self) -> bool {
        self.wave == 2 && self.ready() && self.life > 0
    }
    fn hp(&self) -> i32 {
        if self.wave == 1 { 70 } else { 144 }
    }
    fn click(&mut self, p: Vec2) {
        if self.life == 0 || self.won() {
            return;
        }
        if p.cmpge(START).all() && p.cmplt(START + vec2(168., 48.)).all() {
            if self.ready() && self.wave < 2 {
                self.wave += 1;
                self.spawning = if self.wave == 1 { 6 } else { 10 };
                self.delay = 0;
            }
            return;
        }
        if p.y < 68. || p.y > 551. {
            return;
        }
        if let Some(hit) = self.rig.pick(p, 0.) {
            // Test the model as well as its footing. A cannon can project far
            // from the pad underneath it when seen from an oblique angle.
            self.aim = self
                .rig
                .ray(p)
                .and_then(|ray| {
                    PADS.iter()
                        .enumerate()
                        .filter(|(i, _)| self.towers[*i].rank > 0)
                        .filter_map(|(i, pad)| {
                            ray.bounds(*pad - vec3(0.5, 0., 0.5), *pad + vec3(0.5, 1.98, 0.5))
                                .map(|d| (i, d))
                        })
                        .min_by(|a, b| a.1.total_cmp(&b.1))
                        .map(|(i, _)| i)
                })
                .or_else(|| PADS.iter().position(|pad| pad.distance(hit) < 0.98));
            if let Some(i) = self.aim {
                let t = &mut self.towers[i];
                let cost = if t.rank == 0 { 40 } else { 30 };
                if t.rank < 2 && self.coins >= cost {
                    self.coins -= cost;
                    t.rank += 1;
                }
            }
        }
    }
}
impl Game for Pass {
    type View = (Landscape, Vec<Batch>, bool);
    world_viewer::checkpoint!();
    const NAME: &'static str = "Beacon Pass";
    fn start() -> Result<Self> {
        Ok(Self {
            rig: Rig::isometric(Vec3::ZERO, 16.)?,
            towers: Default::default(),
            foes: vec![],
            coins: 90,
            life: 3,
            wave: 0,
            spawning: 0,
            delay: 0,
            kills: 0,
            aim: None,
            point: None,
            time: 0,
        })
    }
    fn tick(&mut self, input: &Input) -> Result<()> {
        let c = &input.controls;
        if c.pressed_key(KeyR) {
            *self = Self::start()?;
            return Ok(());
        }
        if c.pressed_key(Home) {
            self.rig = Rig::isometric(Vec3::ZERO, 16.)?;
        }
        self.time += 1;
        self.point = c.hover();
        if let Some((from, p)) = c.drag_step(Button::Right) {
            self.rig.drag(from, p, 0.);
        }
        if c.wheel.y != 0. {
            let factor = 1.12_f32.powf(c.wheel.y);
            if let world_viewer::landscape::Lens::Orthographic { height } = self.rig.lens() {
                self.rig.zoom_at(
                    self.point.unwrap_or(DESIGN_SIZE / 2.),
                    0.,
                    height / (height / factor).clamp(9., 23.),
                );
            }
        }
        if let Some(p) = c.select() {
            self.click(p);
        }
        if c.pressed_key(Space) || c.accept {
            self.click(START + vec2(80., 22.));
        }
        if self.life == 0 || self.won() {
            return Ok(());
        }
        if self.spawning > 0 {
            if self.delay == 0 {
                self.foes.push(Raider {
                    distance: 0.,
                    hp: self.hp(),
                });
                self.spawning -= 1;
                self.delay = if self.wave == 1 { 55 } else { 36 };
            }
            self.delay -= 1;
        }
        for f in &mut self.foes {
            f.distance += if self.wave == 1 { 0.042 } else { 0.056 };
        }
        for (t, p) in self.towers.iter_mut().zip(PADS) {
            if t.rank == 0 {
                continue;
            }
            t.wait = t.wait.saturating_sub(1);
            if t.wait < 17 {
                t.flash = None;
            }
            // Frontmost living target in range. Overkill earns no second reward.
            if let Some(f) = self
                .foes
                .iter_mut()
                .find(|f| f.hp > 0 && position(f.distance).distance(p) < 3.55)
            {
                let q = position(f.distance);
                let d = q - p;
                t.heading = d.x.atan2(d.z);
                if t.wait == 0 {
                    f.hp -= if t.rank == 2 { 44 } else { 24 };
                    t.wait = 22;
                    t.flash = Some(q);
                }
            }
        }
        self.foes.retain(|f| {
            if f.hp <= 0 {
                self.kills += 1;
                self.coins += 10;
                false
            } else if f.distance >= 22. {
                self.life = self.life.saturating_sub(1);
                false
            } else {
                true
            }
        });
        Ok(())
    }
    fn diagnostics(v: &mut Self::View, enabled: bool) {
        v.2 = enabled;
    }
    fn debug(&self) -> Value {
        json!({"editable":["/coins","/life"],"raiders":self.foes.iter().map(|f|json!({"at":position(f.distance),"hp":f.hp})).collect::<Vec<_>>(),"towers":self.towers,"pads":PADS,"camera":self.rig})
    }
    fn pick(&self, at: [f32; 2]) -> Value {
        json!({"ground":self.rig.pick(at.into(),0.)})
    }
    fn edit(&mut self, path: &str, value: Value) -> Result<()> {
        let n: u32 = serde_json::from_value(value)?;
        match path {
            "/coins" if n <= 1000000 => self.coins = n,
            "/life" if n <= 3 => self.life = n,
            _ => anyhow::bail!("expected /coins (0..1000000) or /life (0..3)"),
        }
        Ok(())
    }
    fn observe(&self) -> Value {
        json!({"tick":self.time,"coins":self.coins,"life":self.life,"wave":self.wave,"ready":self.ready(),
            "kills":self.kills,"towers":self.towers.each_ref().map(|t|t.rank),"won":self.won()})
    }
    fn load(r: &mut Renderer, q: Quality) -> Result<Self::View> {
        let mut stage = stage_on(r, q, Ground::Grass)?;
        stage.palette.haze.near = 52.;
        stage.palette.haze.far = 76.;
        let mut land = Mesh::default();
        let rock = srgb(0x414e52);
        let brass = srgb(0xe6a34c);
        let slate = srgb(0x203547);
        // Occupied road tiles own just the exposed edges, including corners.
        let mut tiles = std::collections::BTreeSet::new();
        for i in 0..=44 {
            let p = position(i as f32 * 0.5) * 2.;
            for x in -1..=1 {
                for z in -1..=1 {
                    tiles.insert((p.x as i32 + x, p.z as i32 + z));
                }
            }
        }
        for &(x, z) in &tiles {
            let p = vec3(x as f32, 0., z as f32) * 0.5;
            let color = srgb(
                [0xba9161, 0xc79b69, 0xc49b6d][(x * 7 + z * 11 + x * z).rem_euclid(3) as usize],
            );
            land.block(p, vec3(0.496, 0.12, 0.496), color);
            for (dx, dz) in [(0, 1), (0, -1), (1, 0), (-1, 0)] {
                if !tiles.contains(&(x + dx, z + dz)) {
                    let edge = p + vec3(dx as f32, 0., dz as f32) * 0.23;
                    land.block(
                        edge,
                        if dx == 0 {
                            vec3(0.498, 0.19, 0.11)
                        } else {
                            vec3(0.11, 0.19, 0.498)
                        },
                        rock,
                    );
                }
            }
        }
        for p in PADS {
            land.turn(
                p,
                16,
                &[(0.93, 0.), (0.92, 0.12), (0.83, 0.24), (0., 0.24)],
                slate,
            );
            land.turn(
                p,
                16,
                &[(0.8, 0.24), (0.8, 0.29), (0.68, 0.29), (0.68, 0.24)],
                brass,
            );
        }
        for p in [ROAD[0], ROAD[5]] {
            for side in [-1., 1.] {
                let foot = p + Vec3::Z * side;
                land.turn(
                    foot,
                    8,
                    &[
                        (0.42, 0.),
                        (0.39, 0.4),
                        (0.31, 0.5),
                        (0.28, 1.6),
                        (0.4, 1.7),
                        (0.4, 1.85),
                        (0., 1.85),
                    ],
                    rock,
                );
                land.turn(foot, 8, &[(0.32, 1.85), (0., 2.35)], brass);
                land.block(
                    foot + Vec3::Y * 1.55,
                    Vec3::splat(0.36),
                    if p.x < 0. {
                        [4., 0.15, 0.04]
                    } else {
                        [0.05, 2., 2.]
                    },
                );
            }
        }
        let mut pine = Batch::vegetation(r, include_bytes!("../pine.glb"))?;
        let mut grove = vec![];
        for i in 0..315 {
            let noise = |k: f32| ((i as f32 * k).sin() * 5213.).rem_euclid(1.);
            let x = noise(7.21) * 34. - 17.;
            let z = noise(1.43) * 34. - 17.;
            if x.abs() < 9.6 && z.abs() < 5.3 {
                continue;
            }
            // Keep the foreground clear of the playable road.
            let scale = if x + z > 4. { 0.075 } else { 0.17 };
            grove.push([x, 0., z, scale * (1. + noise(13.2)), noise(2.1) * 6.]);
            if i % 3 == 0 {
                let h = 0.16 + noise(4.8) * 0.42;
                land.turn(
                    vec3(x + 0.35, 0., z - 0.47),
                    6,
                    &[(0.43, 0.), (0.31, h * 0.65), (0., h)],
                    rock,
                );
            }
        }
        pine.place(r, &grove);
        let mut base = Mesh::default();
        base.turn(
            Vec3::ZERO,
            12,
            &[
                (0.64, 0.25),
                (0.62, 0.55),
                (0.48, 0.68),
                (0.41, 1.28),
                (0.58, 1.39),
                (0.58, 1.57),
                (0., 1.58),
            ],
            rock,
        );
        base.turn(
            Vec3::ZERO,
            12,
            &[(0.52, 0.77), (0.52, 0.91), (0.45, 0.91)],
            brass,
        );
        let mut cannon = Mesh::default();
        cannon.block(Vec3::Y * 1.69, vec3(0.66, 0.45, 0.78), slate);
        cannon.block(vec3(0., 1.74, 0.59), vec3(0.25, 0.25, 1.), brass);
        cannon.block(
            vec3(0., 1.74, 1.04),
            vec3(0.28, 0.28, 0.13),
            [0.16, 1.65, 2.],
        );
        let mut mob = Mesh::default();
        mob.turn(
            Vec3::ZERO,
            7,
            &[(0., 0.11), (0.38, 0.31), (0.34, 0.68), (0., 0.94)],
            srgb(0xab383b),
        );
        mob.turn(
            Vec3::ZERO,
            7,
            &[(0.38, 0.37), (0.4, 0.46), (0.35, 0.5)],
            [3., 0.58, 0.1],
        );
        Ok((
            stage,
            vec![
                land.batch(r),
                pine,
                base.batch(r),
                cannon.batch(r),
                mob.batch(r),
            ],
            false,
        ))
    }
    fn draw(
        &self,
        (s, m, debug): &mut Self::View,
        r: &mut Renderer,
        target: Option<&wgpu::Texture>,
    ) -> Result<()> {
        let towers: Vec<_> = self
            .towers
            .iter()
            .zip(PADS)
            .filter(|(t, _)| t.rank > 0)
            .map(|(t, p)| [p.x, 0., p.z, 1., t.heading])
            .collect();
        m[2].place(r, &towers);
        m[3].place(r, &towers);
        let raiders: Vec<_> = self
            .foes
            .iter()
            .map(|f| {
                let p = position(f.distance);
                [p.x, 0., p.z, 1., self.time as f32 * 0.04]
            })
            .collect();
        m[4].place(r, &raiders);
        s.draw(r, target, self.rig.target(), self.rig.camera(m), |ui| {
            if *debug {
                for f in &self.foes {
                    ui.world_ring(position(f.distance), 0.35, 2., srgb(0xff4488), 0.95);
                }
                for (pad, t) in PADS.into_iter().zip(&self.towers) {
                    if t.rank > 0 {
                        ui.world_ring(pad, 3.55, 2., srgb(0xffdc33), 0.95);
                    }
                }
            }
            let cream = srgb(0xffedca);
            let amber = srgb(0xffba55);
            let teal = srgb(0x63eff1);
            let ink = srgb(0x10232e);
            let mid = TextStyle {
                align: Align::Center,
                anchor: Anchor::Middle,
                ..Default::default()
            };
            for (i, (t, p)) in self.towers.iter().zip(PADS).enumerate() {
                if self.aim == Some(i) {
                    ui.world_ring(p, 3.55, 1.5, teal, 0.61);
                }
                if let Some(at) = ui.visible(p + Vec3::Y * 0.30) {
                    if t.rank == 0 {
                        ui.label_at(at, "+", &BODY, cream, mid);
                    } else if t.rank == 2 {
                        ui.diamond(at + vec2(0., -76.), 5., teal);
                    }
                }
                if let Some(q) = t.flash {
                    let a = p + vec3(t.heading.sin() * 1.04, 1.74, t.heading.cos() * 1.04);
                    ui.line(
                        ui.project(a),
                        ui.project(q + Vec3::Y * 0.55),
                        2.,
                        teal,
                        0.94,
                    );
                }
            }
            for f in &self.foes {
                let a = ui.project(position(f.distance) + Vec3::Y * 1.18) - vec2(13., 0.);
                ui.rect(a, vec2(26., 4.), ink, 1.);
                ui.rect(a, vec2(26. * f.hp as f32 / self.hp() as f32, 4.), amber, 1.);
            }
            ui.rect(Vec2::ZERO, vec2(1008., 64.), ink, 0.96);
            ui.rect(vec2(0., 62.), vec2(1008., 2.), amber, 0.96);
            ui.label_top_left(vec2(24., 20.), "B E A C O N    P A S S", &BODY, cream);
            ui.label_top_left(
                vec2(449., 20.),
                &format!(
                    "WAVE   {} / 2         GOLD   {}         GATES   {}         KILLS   {}",
                    self.wave, self.coins, self.life, self.kills
                ),
                &BODY,
                amber,
            );
            ui.rect(vec2(0., 550.), vec2(1008., 80.), ink, 0.94);
            let hint = if self.life == 0 {
                "Gate breached. Press R to try again."
            } else if self.won() {
                "Pass secured. Press R to play again."
            } else {
                "Select + to build (40 gold). Select a tower to upgrade (30)."
            };
            ui.label_top_left(vec2(24., 566.), hint, &BODY, cream);
            ui.label_top_left(
                vec2(24., 593.),
                "Wheel to zoom    /    Right drag to pan    /    Home to recenter",
                &BODY,
                teal,
            );
            ui.rect(
                START,
                vec2(168., 48.),
                if self.ready() { amber } else { teal },
                1.,
            );
            ui.label_at(
                START + vec2(84., 24.),
                if self.won() {
                    "VICTORY"
                } else if self.life == 0 {
                    "DEFEAT"
                } else if self.ready() {
                    "SEND WAVE"
                } else {
                    "DEFENDING"
                },
                &BODY,
                ink,
                mid,
            );
        });
        Ok(())
    }
}
fn main() -> Result<()> {
    // Shows "Made with Gamewright" for 2.4 seconds. Delete this line to open straight away.
    world_viewer::opening_page();
    desktop::play::<Pass>()
}
