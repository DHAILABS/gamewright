mod battle;
mod company;
mod magic;
mod pose;
mod sanctuary;
mod shots;
mod sound;
use anyhow::Result;
use battle::*;
use glam::Vec3;
use pose::Pose;
use world_viewer::{
    desktop::{self, Demo, Input, Quality},
    landscape::{Batch, Camera, Landscape},
    renderer::Renderer,
    vfx::{adaptive::Adaptive, score::Quality as Tier},
};
struct Ward {
    land: Landscape,
    models: Vec<Batch>,
    game: Battle,
    fx: magic::Magic,
    low: bool,
    reduced: bool,
    audio: Option<sound::Live>,
    tried_audio: bool,
    adaptive: Adaptive,
}
impl Demo for Ward {
    const NAME: &'static str = "Gamewright / The Last Ward";
    fn load(r: &mut Renderer, q: Quality) -> Result<Self> {
        let (mut land, hall) = sanctuary::build(r, q)?;
        let mut models = company::load(r);
        models.push(hall);
        let reduced = std::env::var_os("GW_REDUCED").is_some();
        land.access.reduced_motion = reduced;
        let low = q == Quality::Low;
        let mut fx = magic::Magic::new()?;
        fx.start(&mut land.vfx, low, reduced);
        Ok(Self {
            land,
            models,
            game: Battle::new(),
            fx,
            low,
            reduced,
            audio: None,
            tried_audio: false,
            adaptive: Adaptive::new(std::time::Duration::from_secs_f32(1. / 30.)),
        })
    }
    fn trace_detail(&self) -> serde_json::Value {
        let b = &self.game;
        let v = self.land.vfx.stats();
        serde_json::json!({
            "tick": b.tick, "hits": b.resolved, "launched": b.launched,
            "breaks": b.interrupted, "blocked": b.blocked, "heals": b.healed,
            "fallen": b.fallen, "casts": v.systems, "particles": v.alive,
            "peak": self.fx.peak.max(v.alive), "drops": v.dropped, "cue_drops": v.cue_drops,
            "refused": v.cue_refusals, "contacts": v.collisions
        })
    }
    fn frame(
        &mut self,
        r: &mut Renderer,
        input: &Input,
        target: Option<&wgpu::Texture>,
    ) -> Result<()> {
        if !input.scripted && !self.tried_audio {
            self.tried_audio = true;
            self.audio = sound::Live::open();
        }
        let t = input.time.rem_euclid(SECONDS as f32);
        if self.game.tick > (t * HZ as f32).round() as u32 {
            self.game = Battle::new();
            self.fx.start(&mut self.land.vfx, self.low, self.reduced);
        }
        // Live display intervals include CPU simulation, GPU work and presentation.
        // Offline traces keep a fixed tier so that timings remain comparable.
        if !input.scripted && !self.low && input.dt.is_finite() && input.dt > 0. {
            self.adaptive
                .observe(std::time::Duration::from_secs_f32(input.dt));
            let tier = self.adaptive.tier();
            self.land.vfx.quality(tier);
            self.land.vfx.detail = !self.reduced && tier != Tier::Low;
            r.set_occlusion(
                (tier == Tier::High).then_some(world_viewer::post::Occlusion {
                    strength: 0.67,
                    ..Default::default()
                }),
            );
        }
        while self.game.tick < (t * HZ as f32).round() as u32 {
            self.game.step();
            if let Some(audio) = &self.audio {
                audio.tick(&self.game, self.reduced);
            }
            self.fx.step(&mut self.land.vfx, &self.game);
            self.land.advance_over(1. / HZ as f32, Some(&floor));
        }
        let poses = std::array::from_fn(|i| Pose::sample(&self.game, i));
        company::dress(r, &mut self.models, &poses, t);
        let (sight, focus) = shots::shot(t, self.reduced);
        self.land.lens = (!self.low && self.adaptive.tier() == Tier::High && focus > 0.).then_some(
            world_viewer::lens::Lens {
                focus_metres: focus,
                blur_pixels: 5.4,
                ..Default::default()
            },
        );
        self.land.draw(
            r,
            target,
            Vec3::ZERO,
            Camera::Walk {
                sight,
                models: &self.models,
            },
            |_| {},
        );
        Ok(())
    }
}

fn main() -> Result<()> {
    if let Some(p) = std::env::var_os("GW_WARD_WAV") {
        return sound::export(p.as_ref(), std::env::var_os("GW_REDUCED").is_some());
    }
    if std::env::var_os("GW_WARD_RGBA").is_some() {
        use std::io::Write;
        let mut r = Renderer::headless()?;
        r.resize_frame(1600, 1000);
        let mut show = Ward::load(&mut r, Quality::High)?;
        let mut output = std::io::stdout().lock();
        for frame in 0..SECONDS * 30 {
            let input = Input::replay(frame as f32 / 30., 1. / 30.);
            show.frame(&mut r, &input, None)?;
            output.write_all(r.readback()?.as_raw())?;
            if frame % 120 == 0 {
                eprintln!("frame {frame} / {}", SECONDS * 30);
            }
        }
        eprintln!("{}", show.trace_detail());
        return Ok(());
    }
    desktop::run::<Ward>()
}
