//! Lantern Run. The rules are in `rules.rs`, the picture in `art.rs` and the
//! input-script runner in `script.rs`. This file joins them to the engine.
use anyhow::{Result, bail, ensure};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use winit::keyboard::KeyCode;
use world_viewer::{
    arcade::{self, Action, Game, Input, scenario::Scenario},
    overlay::Overlay,
};
mod art;
mod rules;
mod script;
use rules::{Keys, Level, World};
use script::Script;

const TITLE: &str = "Lantern Run";
/// Pixels per arena unit in a `shot` picture: 640 x 360 for a 320 x 180 arena.
const SHOT_SCALE: f64 = 2.;

impl Game for World {
    fn images(&self) -> Vec<image::RgbaImage> {
        vec![]
    }
    fn action(&mut self, action: Action) {
        if let Action::Key(KeyCode::KeyR) = action {
            *self = World::new(self.level.clone());
        }
    }
    fn step(&mut self, input: &Input) {
        use KeyCode::*;
        let held = |keys: [KeyCode; 2]| keys.iter().any(|k| input.held(*k));
        self.tick(Keys {
            left: held([ArrowLeft, KeyA]),
            right: held([ArrowRight, KeyD]),
            up: held([ArrowUp, KeyW]),
            down: held([ArrowDown, KeyS]),
            dash: input.held(Space),
        });
    }
    fn draw(&self, ui: &mut Overlay) {
        art::draw(self, ui);
    }
}

/// The level a command names, or else the default: the file LANTERN_LEVEL
/// names, which `./run` sets to the project's `level.json`, or else
/// `level.json` in the current directory.
fn level(named: Option<&str>) -> Result<Level> {
    let path = named
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("LANTERN_LEVEL").map(PathBuf::from))
        .unwrap_or_else(|| "level.json".into());
    script::load_level(&path)
}

/// What an engine scenario such as route.json can expect, by JSON Pointer.
fn observation(w: &World) -> Value {
    script::observation(w.time, w)
}

const USAGE: &str = "usage: lantern-run [play [LEVEL.json]]
           play in a window
       lantern-run check SCRIPT.json OUT.json [LEVEL.json]
           write observations
       lantern-run shot SCRIPT.json OUT.png [LEVEL.json] [WIDTH HEIGHT]
           write the final picture, at 2 pixels per unit unless a size is given
       lantern-run --check SCENARIO.json [DIR]
           replay an engine scenario on the default level";

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        [] | ["play"] => arcade::run(TITLE, rules::HZ, World::new(level(None)?)),
        ["play", named] => arcade::run(TITLE, rules::HZ, World::new(level(Some(named))?)),
        ["check", script, out, named @ ..] if named.len() <= 1 => {
            let level = level(named.first().copied())?;
            let (observations, _) = Script::load(Path::new(script))?.run(&level);
            std::fs::write(
                out,
                serde_json::to_string(&json!({"observations": observations}))?,
            )?;
            Ok(())
        }
        ["shot", script, out, rest @ ..] => {
            let (named, size) = match rest {
                [] => (None, None),
                [named] => (Some(*named), None),
                [width, height] => (None, Some([width.parse()?, height.parse()?])),
                [named, width, height] => (Some(*named), Some([width.parse()?, height.parse()?])),
                _ => bail!(USAGE),
            };
            let level = level(named)?;
            let size = size.unwrap_or(level.arena.map(|side| (side * SHOT_SCALE).round() as u32));
            let (_, world) = Script::load(Path::new(script))?.run(&level);
            let picture = arcade::frame(&world, size)?;
            picture.save_with_format(out, image::ImageFormat::Png)?;
            Ok(())
        }
        ["--check", scenario, tail @ ..] if tail.len() <= 1 => {
            let scenario: Scenario = serde_json::from_slice(&std::fs::read(scenario)?)?;
            let world = World::new(level(None)?);
            let report = scenario.run(world, observation, tail.first().map(Path::new))?;
            println!("{report}");
            ensure!(report["passed"] == true, "scenario failed");
            Ok(())
        }
        _ => bail!(USAGE),
    }
}

#[test]
fn the_manifest_route_passes() {
    let case: Scenario = serde_json::from_str(include_str!("../route.json")).unwrap();
    let world = World::new(serde_json::from_str(include_str!("../level.json")).unwrap());
    let report = case.run(world, observation, None).unwrap();
    assert_eq!(report["passed"], true, "{report}");
}
