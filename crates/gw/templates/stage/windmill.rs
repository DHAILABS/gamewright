//! A Meshwright kit with a separately animated group. See harbor_mill.py and API.md.
use anyhow::{Context, Result};
use glam::{Vec3, vec3};
use gw_audio::{Bus, Clip, Mixer, Output, RATE};
use serde_json::{Value, json};
use std::f32::consts::TAU;
use winit::keyboard::KeyCode::Space;
use world_viewer::{
    desktop::{self, Game, Input, Quality, architecture::Mesh},
    landscape::{
        Batch, Landscape, Rig,
        assembly::{Assembly, Motion, Order},
    },
    lens::{Indirect, Lens, Water},
    lights::Light,
    post::{Bloom, Occlusion, Settings, Tonemap},
    renderer::Renderer,
};

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Mill {
    tick: u64,
    angle: u32,
    gust: bool,
}
struct View {
    stage: Landscape,
    models: [Batch; 2],
    parts: Assembly,
    sails: usize,
    bells: Vec<Clip>,
    live: Option<Output>,
    last_beat: Option<u64>,
    offline: Mixer,
}

fn scenery(r: &Renderer, stage: &mut Landscape) -> Batch {
    let mut m = Mesh::default();
    let rock = [0.14, 0.19, 0.29];
    let moss = [0.28, 0.5, 0.21];
    let timber = [0.29, 0.12, 0.055];
    for (x, z, radius) in [
        (0., 0., 3.),
        (-9., -6., 3.5),
        (6., -10., 4.),
        (-3., -17., 4.5),
    ] {
        let p = vec3(x, 0., z);
        m.turn(
            p,
            16,
            &[(radius, -1.2), (radius, -0.34), (radius - 0.18, -0.12)],
            rock,
        );
        m.turn(
            p,
            16,
            &[(radius - 0.18, -0.12), (radius - 0.3, 0.), (0., 0.)],
            moss,
        );
        for (dx, dz, h) in [
            (-1.85, -0.55, 1.7),
            (-1.38, -1.38, 2.5),
            (1.7, -1.08, 2.1),
            (2.24, -0.64, 1.2),
        ] {
            let tree = p + vec3(dx, 0., dz);
            m.turn(tree, 7, &[(0.1, 0.), (0.075, 0.6)], timber);
            m.turn(
                tree,
                8,
                &[
                    (0.29 * h, 0.3),
                    (0.09 * h, 0.64 * h),
                    (0.22 * h, 0.5 * h),
                    (0., h),
                ],
                [0.025, 0.24, 0.18],
            );
        }
    }
    for i in 0..4 {
        m.block(
            vec3(0., 0., 1.22 + i as f32 * 0.35),
            vec3(0.92, 0.1, 0.29),
            [0.6, 0.41, 0.28],
        );
    }
    for i in 0..42 {
        let a = i as f32 * 2.4;
        let p = vec3(a.sin(), 0., a.cos()) * (1.27 + (i % 7) as f32 * 0.21);
        if p.z < 0. || p.x.abs() < 0.76 {
            continue;
        }
        let h = 0.13 + (i % 3) as f32 * 0.036;
        m.block(
            p + Vec3::Y * h * 0.5,
            vec3(0.025, h, 0.025),
            [0.08, 0.27, 0.09],
        );
        let petals = if i % 2 == 0 {
            [1.4, 0.15, 0.04]
        } else {
            [1.5, 0.92, 0.09]
        };
        m.turn(
            p,
            6,
            &[(0.025, h - 0.05), (0.07, h), (0., h + 0.04)],
            petals,
        );
    }
    for i in 0..13 {
        m.block(
            vec3(0., 0., 2.56 + i as f32 * 0.23),
            vec3(1.36, 0.1, 0.21),
            timber,
        );
    }
    for x in [-0.61, 0.61] {
        for z in [2.8, 4., 5.2] {
            let base = vec3(x, 0., z);
            m.turn(base, 8, &[(0.095, -1.), (0.095, 0.31), (0., 0.31)], timber);
            m.turn(
                base,
                8,
                &[(0.07, 0.31), (0.07, 0.45), (0., 0.45)],
                [6., 1.8, 0.23],
            );
            stage.lights.push(Light::point(
                base + Vec3::Y * 0.43,
                1.2,
                vec3(2.8, 1., 0.21),
            ));
        }
    }
    m.batch(r)
}

// Little stereo chimes, synthesized once. Both mixers use these same clips.
fn bell(hz: f32, pan: f32) -> Result<Clip> {
    let mut pcm = Vec::new();
    for sample in 0..RATE * 2 {
        let t = sample as f32 / RATE as f32;
        let a = t * TAU * hz;
        let wave = a.sin() + 0.32 * (2.01 * a).sin() + 0.12 * (3.98 * a).sin();
        let v = 9000. * wave * (t * 160.).min(1.) * (-3.8 * t).exp();
        for gain in [1. - pan, 1. + pan] {
            pcm.extend_from_slice(&((v * gain) as i16).to_le_bytes());
        }
    }
    Ok(Clip::pcm(pcm)?)
}

impl Game for Mill {
    world_viewer::checkpoint!();
    const NAME: &'static str = "__NAME__";
    type View = View;
    fn start() -> Result<Self> {
        Ok(Self::default())
    }
    fn tick(&mut self, input: &Input) -> Result<()> {
        if input.controls.select().is_some() || input.controls.pressed_key(Space) {
            self.gust = !self.gust;
        }
        self.angle = (self.angle + if self.gust { 2 } else { 1 }) % 360;
        self.tick += 1;
        Ok(())
    }
    fn debug(&self) -> Value {
        json!({"rotor_degrees":self.angle,"beat":self.tick.saturating_sub(1)/30,"editable":["/angle","/gust"]})
    }
    fn edit(&mut self, path: &str, v: Value) -> Result<()> {
        match path {
            "/angle" => {
                self.angle = v.as_u64().filter(|&n| n < 360).context("expected 0..359")? as u32
            }
            "/gust" => self.gust = v.as_bool().context("expected bool")?,
            _ => anyhow::bail!("unknown property"),
        }
        Ok(())
    }
    fn on_seek(&self, v: &mut View, _: &mut Renderer) -> Result<()> {
        if let Some(out) = &v.live {
            *out.mixer() = Mixer::default();
        }
        v.last_beat = Some(self.tick.saturating_sub(1) / 30);
        Ok(())
    }
    fn observe(&self) -> Value {
        json!({"tick":self.tick,"gust":self.gust,"angle":self.angle})
    }
    fn load(r: &mut Renderer, quality: Quality) -> Result<View> {
        let high = quality == Quality::High;
        r.enable_post(Settings {
            tonemap: Tonemap::Aces,
            exposure: 0.95,
            vignette: 0.24,
            bloom: high.then(|| Bloom {
                strength: 0.19,
                ..Default::default()
            }),
            ..Default::default()
        });
        r.set_grade(Some(
            "fn gw_grade(c:vec3f,uv:vec2f)->vec3f {
            return c * vec3f(1.04,1.,0.96) + vec3f(0.,0.008,0.025)*(1.-c.r);
        }",
        ))
        .map_err(anyhow::Error::msg)?;
        r.set_occlusion(high.then(Occlusion::default));
        let maps = desktop::maps()?;
        let layers = maps.each_ref().map(|row| row.each_ref().map(Vec::as_slice));
        // No terrain. The islands and dock are models too.
        let paint = "rgb * mix(vec3f(0.78,0.86,1.),vec3f(1.),smoothstep(-0.6,0.25,p.y))";
        let mut stage = Landscape::with_albedo(r, &[], &[], &layers, high, true, Some(paint))
            .map_err(anyhow::Error::msg)?;
        stage.shadow_softness = if high { 2. } else { 0. };
        stage.palette.zenith = vec3(0.065, 0.31, 0.72);
        stage.palette.horizon = vec3(0.85, 0.64, 0.52);
        stage.palette.model_sun = vec3(1.7, 1.25, 0.86);
        stage.palette.haze.near = 4.;
        stage.palette.haze.far = 32.;
        stage.key_direction = vec3(-0.7, 0.68, 0.45).normalize();
        stage.lens = Some(Lens {
            water: Some(Water {
                level: -0.46,
                planar: high,
                ripples: 0.016,
                reflection: 0.76,
                ..Default::default()
            }),
            indirect: high.then(Indirect::default),
            ..Default::default()
        });
        let (parts, mut mill) = Assembly::grouped(
            r,
            include_bytes!("../harbor_mill.glb"),
            &["Tower", "Sails"],
            Order::Height,
            0.,
            Motion::default(),
        )?;
        let sails = parts
            .parts()
            .iter()
            .position(|p| p.name() == "Sails")
            .context("missing Sails")?;
        mill.place(r, &[[0., 0., 0., 1., 0.]]);
        let models = [mill, scenery(r, &mut stage)];
        let bells = [
            293.66, 440., 587.33, 659.25, 880., 739.99, 587.33, 440., 329.63, 493.88, 440., 293.66,
        ]
        .into_iter()
        .enumerate()
        .map(|(i, hz)| bell(hz, if i % 2 == 0 { -0.24 } else { 0.24 }))
        .collect::<Result<_>>()?;
        Ok(View {
            stage,
            models,
            parts,
            sails,
            bells,
            offline: Mixer::default(),
            live: if r.is_live() {
                Output::open(Self::NAME).ok()
            } else {
                None
            },
            last_beat: None,
        })
    }
    fn draw(&self, v: &mut View, r: &mut Renderer, target: Option<&wgpu::Texture>) -> Result<()> {
        // Absolute pose, so seeking or skipping a picture never accumulates drift.
        v.parts.parts_mut()[v.sails].rotate(Vec3::Z, -(self.angle as f32).to_radians())?;
        v.parts.sample(r, &mut v.models[0], 1.)?;
        let t = self.tick as f32 / 60.;
        if let Some(water) = v.stage.lens.as_mut().and_then(|l| l.water.as_mut()) {
            water.seconds = t;
        }
        let beat = self.tick.saturating_sub(1) / 30;
        if let Some(output) = &v.live
            && v.last_beat != Some(beat)
        {
            output
                .mixer()
                .play(Bus::Effects, &v.bells[beat as usize % v.bells.len()], 0.8);
            v.last_beat = Some(beat);
        }
        let yaw = 0.52 * (0.44 * t).cos();
        let rig = Rig::perspective(
            vec3(yaw.sin() * 12., 4.2, yaw.cos() * 12.),
            vec3(0., 2.28, 0.),
            0.68,
        )?;
        v.stage
            .draw(r, target, Vec3::ZERO, rig.camera(&v.models), |_| {});
        Ok(())
    }
    fn capture_audio(&mut self, v: &mut View, stereo: &mut [[i16; 2]]) -> Result<()> {
        if self.tick % 30 == 1 {
            let note = self.tick as usize / 30 % v.bells.len();
            v.offline.play(Bus::Effects, &v.bells[note], 0.8);
        }
        v.offline.render(stereo);
        Ok(())
    }
}
fn main() -> Result<()> {
    // Shows "Made with Gamewright" for 2.4 seconds. Delete this line to open straight away.
    world_viewer::opening_page();
    desktop::play::<Mill>()
}
