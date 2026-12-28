//! Catch the star. Hold Backspace to rewind a miss, then move with A and D.
use anyhow::Result;
use glam::{Vec3, vec2, vec3};
use serde_json::{Value, json};
use std::{collections::BTreeMap, time::Duration};
use winit::keyboard::KeyCode::{KeyA, KeyD};
use world_viewer::{
    desktop::{
        self, Input, Quality,
        architecture::{Ground, Mesh, stage_on},
    },
    landscape::{Landscape, Rig},
    overlay::{Overlay, srgb},
    renderer::Renderer,
    vfx::Effect,
    world::{
        Assets,
        gameplay::{
            Rules, Runtime, Sim,
            audio::{Clip, RATE},
        },
        timeline::Timeline,
    },
};

#[derive(serde::Serialize, serde::Deserialize)]
struct Vault {
    strikes: u32,
    chimes: u32,
    speed: f32,
    aim: Option<f32>,
}

impl Rules for Vault {
    const NAME: &'static str = "Resonance";
    const SCENE: &'static str = include_str!("../vault.json");
    fn camera() -> Result<Rig> {
        Rig::perspective(vec3(3., 4.7, 10.), vec3(0., 2.2, 0.), 0.82)
    }
    fn clips() -> Result<BTreeMap<String, Timeline>> {
        Ok(BTreeMap::from([(
            "room".into(),
            Timeline::parse(include_str!("../seal.json"))?,
        )]))
    }
    fn start(_: &mut Sim) -> Result<Self> {
        Ok(Self {
            strikes: 0,
            chimes: 0,
            speed: 6.,
            aim: None,
        })
    }
    fn before(&mut self, s: &mut Sim, i: &Input) -> Result<()> {
        if self.strikes != 0 {
            return Ok(());
        }
        let mut t = s.at("room/plate")?;
        if let Some(p) = i.controls.select().and_then(|p| s.camera.pick(p, 0.56)) {
            self.aim = Some(p.x);
        }
        let step = i.dt * self.speed;
        let axis = (i.axis(KeyD, KeyA) + i.controls.stick.x).clamp(-1., 1.);
        if axis != 0. {
            self.aim = None;
        }
        t.position.x += self
            .aim
            .map_or(axis * step, |x| (x - t.position.x).clamp(-step, step));
        t.position.x = t.position.x.clamp(-4., 4.);
        s.world.set_local(s.handle("room")?, "plate", t)
    }
    fn after(&mut self, s: &mut Sim) -> Result<()> {
        if self.strikes == 0
            && s.contacts
                .iter()
                .any(|e| e.entered && e.pair.bodies == ["room/plate", "room/star"])
        {
            self.strikes += 1;
            s.signal("room", "strike", Duration::ZERO)?;
            let p = s.at("room/star")?.position;
            s.cue(p, p + Vec3::Y, Some("impact"), Some("hit"), 77)?;
        }
        if s.markers.iter().any(|m| m.event == "chime") {
            self.chimes += 1;
            let p = vec3(0., 1., -2.);
            s.cue(p, p + Vec3::Y, Some("open"), Some("bell"), 42)?;
        }
        Ok(())
    }
    fn diagnostics(&self, _: &Sim) -> Value {
        json!({"editable":["/speed"],"speed":self.speed})
    }
    fn edit(&mut self, _: &mut Sim, p: &str, v: Value) -> Result<()> {
        let speed: f32 = serde_json::from_value(v)?;
        anyhow::ensure!(
            p == "/speed" && (0.5..=20.).contains(&speed),
            "expected /speed from 0.5 through 20"
        );
        self.speed = speed;
        Ok(())
    }
    fn observe(&self, s: &Sim) -> Value {
        let state = s.players["room"].state();
        let y = s.at("room/star").unwrap().position.y;
        json!({"tick":s.tick,"caught":self.strikes>0,"won":state=="open","missed":y<0.,
            "x":s.at("room/plate").unwrap().position.x,"height":y,"state":state,
            "strikes":self.strikes,"chimes":self.chimes})
    }
    fn hud(&self, s: &Sim, ui: &mut Overlay) {
        let msg = if self.chimes > 0 {
            "Seal lifted"
        } else if self.strikes > 0 {
            "Resonance"
        } else if s.at("room/star").unwrap().position.y < 0. {
            "Missed     Hold Backspace to rewind"
        } else {
            "Catch the star     A / D or click"
        };
        ui.rect(vec2(28., 26.), vec2(404., 52.), srgb(0x101b25), 0.87);
        ui.text(vec2(44., 57.), msg, srgb(0xffdb96));
    }
    fn load(r: &mut Renderer, q: Quality) -> Result<(Landscape, Assets)> {
        let stage = stage_on(r, q, Ground::Stone)?;
        let mut a = Assets::default();
        let mut m = Mesh::default();
        let brass = [0.82, 0.44, 0.11];
        let jade = [0.02, 0.33, 0.31];
        m.block(Vec3::ZERO, vec3(2., 0.4, 1.8), jade);
        for z in [-0.86, 0.86] {
            m.block(vec3(0., 0.19, z), vec3(2., 0.04, 0.08), brass);
        }
        a.meshes.insert("plate".into(), m.batch(r));
        let mut m = Mesh::default();
        m.turn(
            Vec3::ZERO,
            20,
            &[
                (0.01, -0.32),
                (0.25, -0.19),
                (0.32, 0.),
                (0.25, 0.19),
                (0.01, 0.32),
            ],
            [3., 1.15, 0.18],
        );
        a.meshes.insert("core".into(), m.batch(r));
        let mut m = Mesh::default();
        for x in [-2., 2.] {
            m.block(vec3(x, 1.95, 0.), vec3(0.48, 3.9, 0.68), jade);
            for y in [0.29, 0.45, 3.22, 3.38] {
                m.block(vec3(x, y, 0.), vec3(0.56, 0.09, 0.73), brass);
            }
        }
        m.block(vec3(0., 3.7, 0.), vec3(4.8, 0.55, 0.8), jade);
        a.meshes.insert("arch".into(), m.batch(r));
        let mut m = Mesh::default();
        m.block(Vec3::ZERO, vec3(3.5, 3.2, 0.18), [0.08, 0.13, 0.16]);
        for i in -5..=5 {
            m.block(
                vec3(i as f32 * 0.32, 0., 0.11),
                vec3(0.035, 3.2, 0.04),
                brass,
            );
        }
        a.meshes.insert("seal".into(), m.batch(r));
        a.effects.insert("impact".into(), Effect::eruption());
        a.effects.insert("open".into(), Effect::ward());
        for (key, hz) in [("hit", 330.), ("bell", 660.)] {
            let mut pcm = vec![];
            for i in 0..RATE {
                let t = i as f32 / RATE as f32;
                let v = (14000. * (t * hz * std::f32::consts::TAU).sin() * (-5. * t).exp()) as i16;
                for _ in 0..2 {
                    pcm.extend(v.to_le_bytes());
                }
            }
            a.sounds.insert(key.into(), Clip::pcm(pcm)?);
        }
        Ok((stage, a))
    }
}
fn main() -> Result<()> {
    // Shows "Made with Gamewright" for 2.4 seconds. Delete this line to open straight away.
    world_viewer::opening_page();
    desktop::play::<Runtime<Vault>>()
}
