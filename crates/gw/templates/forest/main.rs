//! The Hollow Bell. Input, verification and recording share one simulation.
mod game;
mod grove;
mod sound;
use anyhow::{Result, ensure};
use game::{Command, Game};
use glam::Vec2;
use grove::View;
use gw_cases::Scenario;
use serde_json::json;
use std::{fs, path::Path};
use winit::keyboard::KeyCode::*;
use world_viewer::{
    desktop::{self, Demo, Input, Quality},
    renderer::Renderer,
};

fn route(bytes: &[u8]) -> Result<Scenario> {
    let s: Scenario = serde_json::from_slice(bytes)?;
    s.validate().map_err(anyhow::Error::msg)?;
    Ok(s)
}
fn scripted(s: &Scenario, tick: u64) -> Command {
    let mut start = 0;
    for f in &s.frames {
        let end = start + u64::from(f.ticks);
        if tick < end {
            return Command {
                movement: f.stick.into(),
                cast: tick == start && (f.accept || f.click.is_some()),
                ..Default::default()
            };
        }
        start = end;
    }
    Command::default()
}
fn check(s: Scenario, out: Option<&Path>) -> Result<()> {
    let mut game = Game::new()?;
    let mut render = if let Some(dir) = out {
        fs::create_dir_all(dir)?;
        let mut r = Renderer::headless()?;
        // Software adapters need smaller render targets and a single sample.
        let low = r.info.device_type == wgpu::DeviceType::Cpu;
        let (width, height, quality) = if low {
            (640, 400, Quality::Low)
        } else {
            (1280, 800, Quality::High)
        };
        eprintln!(
            "{} {:?} {:?} {width}x{height}",
            r.info.name, r.info.backend, r.info.device_type
        );
        r.resize_frame(width, height);
        let scene = View::load(&mut r, quality)?;
        eprintln!("Scene loaded");
        Some((r, scene, dir))
    } else {
        None
    };
    let mut frames = vec![];
    let mut tick = 0;
    for (i, f) in s.frames.iter().enumerate() {
        for _ in 0..f.ticks {
            game.step(scripted(&s, tick))?;
            tick += 1;
            if let Some((_, view, _)) = &mut render {
                view.tick(&mut game)?;
            }
        }
        let state = game.state();
        if let Some((r, view, dir)) = &mut render {
            view.draw(&mut game, r, None, 0., 0., true)?;
            r.readback()?.save(dir.join(format!("{i:02}.png")))?;
            eprintln!("Saved frame {i} at tick {tick}");
        }
        frames.push(json!({"tick":tick,"state":state}));
        for (path, expected) in &f.expect {
            let actual = state.pointer(path);
            if actual != Some(expected) {
                println!(
                    "{}",
                    json!({"passed":false,"frames":frames,"tick":tick,"path":path,"expected":expected,"actual":actual})
                );
                anyhow::bail!("tick {tick} at {path} expected {expected}, got {actual:?}")
            }
        }
    }
    println!("{}", json!({"passed":true,"frames":frames}));
    Ok(())
}
struct Forest {
    game: Game,
    sound: Option<sound::Score>,
    view: View,
    route: Scenario,
    yaw: f32,
    pitch: f32,
    time: f64,
    held: [bool; 3],
    queued: [bool; 3],
}
impl Demo for Forest {
    const NAME: &'static str = "The Hollow Bell";
    fn load(r: &mut Renderer, q: Quality) -> Result<Self> {
        Ok(Self {
            game: Game::new()?,
            sound: None,
            view: View::load(r, q)?,
            route: route(include_bytes!("../route.json"))?,
            yaw: 0.,
            pitch: 0.,
            time: 0.,
            held: [false; 3],
            queued: [false; 3],
        })
    }
    fn trace_detail(&self) -> serde_json::Value {
        self.game.state()
    }
    fn frame(
        &mut self,
        r: &mut Renderer,
        input: &Input,
        target: Option<&wgpu::Texture>,
    ) -> Result<()> {
        if !input.scripted && target.is_some() && self.sound.is_none() {
            self.sound = Some(sound::Score::live()?);
        }
        let keys = [input.down(KeyE), input.down(Space), input.down(KeyR)];
        for (i, k) in keys.iter().enumerate() {
            self.queued[i] |= *k && !self.held[i];
        }
        self.queued[0] |= input.controls.select().is_some();
        self.held = keys;
        if self.queued[2] {
            self.game = Game::new()?;
            self.view.reset()?;
            self.queued = [false; 3];
            self.time = 0.;
            self.yaw = 0.;
            self.pitch = 0.;
            r.reset_history();
        }
        self.yaw += input.axis(ArrowRight, ArrowLeft) * input.dt * 1.8;
        self.pitch = (self.pitch + input.axis(ArrowUp, ArrowDown) * input.dt).clamp(-0.28, 0.34);
        if input.scripted {
            self.time = (input.time as f64 * 60.).round();
        } else {
            self.time += input.dt as f64 * 60.;
        }
        while self.game.ticks < self.time.floor() as u64 {
            let command = if input.scripted {
                scripted(&self.route, self.game.ticks)
            } else {
                Command {
                    movement: Vec2::from_angle(self.yaw)
                        .rotate(Vec2::new(input.axis(KeyD, KeyA), input.axis(KeyS, KeyW))),
                    jump: self.queued[1],
                    cast: self.queued[0],
                    element: if input.down(Digit1) {
                        Some(1)
                    } else if input.down(Digit2) {
                        Some(2)
                    } else {
                        None
                    },
                }
            };
            self.queued = [false; 3];
            let before = self.game.ticks;
            let prev = self.game.cast;
            self.game.step(command)?;
            if let Some(score) = &self.sound {
                score.tick(&self.game, prev);
            }
            if self.game.ticks <= before {
                self.time = 0.;
                self.view.reset()?;
                r.reset_history();
            }
            self.view.tick(&mut self.game)?;
        }
        self.view.draw(
            &mut self.game,
            r,
            target,
            self.yaw,
            self.pitch,
            !input.scripted,
        )
    }
}
fn main() -> Result<()> {
    // Shows "Made with Gamewright" for 2.4 seconds. Delete this line to open straight away.
    world_viewer::opening_page();
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|a| a == "--score") {
        ensure!(args.len() == 2, "expected --score file.wav");
        return sound::Score::export(
            &route(include_bytes!("../route.json"))?,
            Path::new(&args[1]),
        );
    }
    if args.first().is_some_and(|a| a == "--check") {
        ensure!(
            (2..=3).contains(&args.len()),
            "expected --check ROUTE.json [FRAMES_DIR]"
        );
        check(route(&fs::read(&args[1])?)?, args.get(2).map(Path::new))
    } else {
        desktop::run::<Forest>()
    }
}
#[test]
fn reaches_dawn() -> Result<()> {
    check(route(include_bytes!("../route.json"))?, None)
}
