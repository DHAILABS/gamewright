//! Lantern Run on the gamewright arcade host. The rules are in `sim`, scripted runs in
//! `script` and the picture in `art`. This file joins them to the engine and the command line.
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    rc::Rc,
};
use winit::keyboard::KeyCode;
use world_viewer::{
    arcade::{self, Action, Game, Input, scenario::Scenario},
    controller::Command,
    landscape::Canvas,
    overlay::Overlay,
    renderer::Renderer,
};
mod art;
mod level;
mod script;
mod sim;
use art::View;
use level::Level;
use script::{Observation, Report, Script};
use sim::{HZ, Keys, World};

const TITLE: &str = "Lantern Run";
const USAGE: &str = "usage: lantern-run [play [LEVEL.json] | observe SCRIPT.json OUT.json [LEVEL.json] \
    | shot SCRIPT.json OUT.png [LEVEL.json] | --check SCENARIO.json [image-directory] \
    | --record TRACE.json | --replay TRACE.json [OUT.png]]";

struct Lantern {
    world: World,
    view: View,
    /// A press of the controller's accept button, held as the dash key for the next tick.
    tap: bool,
}
impl Lantern {
    /// A new game as the window shows it.
    fn window(level: &Rc<Level>) -> Self {
        Self {
            world: World::new(level.clone()),
            view: View::window(level.arena),
            tap: false,
        }
    }
    fn observation(&self) -> Value {
        serde_json::to_value(Observation::of(&self.world)).expect("plain data")
    }
}
/// Arrows or WASD, and Space to dash. A stick pushed past half way counts as the
/// direction key, which lets the engine's scenarios steer.
fn keys(input: &Input) -> Keys {
    use KeyCode::*;
    let held = |keys: [KeyCode; 2]| keys.iter().any(|key| input.held(*key));
    Keys {
        left: held([ArrowLeft, KeyA]) || input.stick.x < -0.5,
        right: held([ArrowRight, KeyD]) || input.stick.x > 0.5,
        up: held([ArrowUp, KeyW]) || input.stick.y < -0.5,
        down: held([ArrowDown, KeyS]) || input.stick.y > 0.5,
        dash: input.held(Space),
    }
}
impl Game for Lantern {
    fn images(&self) -> Vec<image::RgbaImage> {
        vec![]
    }
    fn action(&mut self, action: Action) {
        match action {
            Action::Key(KeyCode::KeyR) => {
                self.world = World::new(self.world.level.clone());
                self.tap = false;
            }
            Action::Button(Command::Accept) => self.tap = true,
            _ => (),
        }
    }
    fn step(&mut self, input: &Input) {
        let mut keys = keys(input);
        keys.dash |= std::mem::take(&mut self.tap);
        self.world.step(keys);
    }
    fn draw(&self, ui: &mut Overlay) {
        art::draw(&self.world, &self.view, ui);
    }
}

/// The level named on the command line, or else the project's `level.json`. The wrapper
/// scripts name the project root in `LANTERN_RUN_ROOT`; without it the working directory
/// stands in.
fn level(named: &[&str]) -> Result<Rc<Level>> {
    let path = match named.first() {
        Some(path) => PathBuf::from(path),
        None => std::env::var_os("LANTERN_RUN_ROOT")
            .map(PathBuf::from)
            .unwrap_or_default()
            .join("level.json"),
    };
    Ok(Rc::new(Level::load(&path)?))
}
/// `./check`: run a script without a window or GPU and write what it observed.
fn observe(script: &Path, out: &Path, level: &Rc<Level>) -> Result<()> {
    let report = Report {
        observations: Script::load(script)?.observations(level),
    };
    std::fs::write(out, serde_json::to_vec(&report)?)
        .with_context(|| format!("writing {}", out.display()))
}
/// `./shot`: draw the game after the script's last observed tick into an offscreen frame
/// of 2 pixels per unit, which is 640 × 360 for the usual arena.
fn shot(script: &Path, out: &Path, level: &Rc<Level>) -> Result<()> {
    let [width, height] = level
        .arena
        .map(|units| ((units * art::PIXELS_PER_UNIT).round() as u32).max(1));
    let game = Lantern {
        world: Script::load(script)?.last(level),
        view: View::fit(level.arena, width, height),
        tap: false,
    };
    let mut renderer = Renderer::headless()?;
    renderer.resize_frame(width, height);
    let mut canvas = Canvas::new(&renderer, &game.images(), true)?;
    canvas.draw(&renderer, None, |ui| game.draw(ui));
    let frame = image::DynamicImage::ImageRgba8(renderer.readback()?);
    frame
        .to_rgb8()
        .save(out)
        .with_context(|| format!("writing {}", out.display()))
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let window = || Ok::<_, anyhow::Error>(Lantern::window(&level(&[])?));
    match args.as_slice() {
        [] => arcade::run(TITLE, HZ, window()?),
        ["play", named @ ..] if named.len() <= 1 => {
            arcade::run(TITLE, HZ, Lantern::window(&level(named)?))
        }
        ["observe", script, out, named @ ..] if named.len() <= 1 => {
            observe(Path::new(script), Path::new(out), &level(named)?)
        }
        ["shot", script, out, named @ ..] if named.len() <= 1 => {
            shot(Path::new(script), Path::new(out), &level(named)?)
        }
        ["--record", file] => {
            arcade::tape::record(TITLE, HZ, window()?, Lantern::observation, Path::new(file))
        }
        ["--replay", file, tail @ ..] if tail.len() <= 1 => {
            let report = arcade::tape::Tape::load(Path::new(file))?.verify(
                TITLE,
                HZ,
                window()?,
                Lantern::observation,
                tail.first().map(Path::new),
            )?;
            println!("{report}");
            ensure!(report["passed"] == true, "recording diverged");
            Ok(())
        }
        ["--check", file, tail @ ..] if tail.len() <= 1 => {
            let scenario: Scenario = serde_json::from_slice(&std::fs::read(file)?)?;
            let report =
                scenario.run(window()?, Lantern::observation, tail.first().map(Path::new))?;
            println!("{report}");
            ensure!(report["passed"] == true, "scenario failed");
            Ok(())
        }
        _ => bail!(USAGE),
    }
}

#[test]
fn complete_route() {
    let case: Scenario = serde_json::from_str(include_str!("../route.json")).unwrap();
    let game = Lantern::window(&Rc::new(Level::default_for_tests()));
    let report = case.run(game, Lantern::observation, None).unwrap();
    assert_eq!(report["passed"], true, "{report}");
    let last = &report["frames"].as_array().unwrap().last().unwrap()["state"];
    assert_eq!(last["state"], "won");
}
