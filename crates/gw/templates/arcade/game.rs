//! A small independent game. Edit the layout or rules here and replay route.json.
use anyhow::{Result, ensure};
use glam::{Vec2, vec2};
use serde_json::{Value, json};
use std::path::Path;
use winit::keyboard::KeyCode;
use world_viewer::{
    arcade::{self, Action, Game, Input, scenario::Scenario},
    controller::Command,
    overlay::Overlay,
};
mod art;
const HZ: u32 = 60;
const NODES: [Vec2; 5] = [
    vec2(158., 381.),
    vec2(328., 195.),
    vec2(573., 367.),
    vec2(763., 169.),
    vec2(846., 427.),
];
const SPEED: f32 = 240.;

struct Flight {
    position: Vec2,
    heading: Vec2,
    destination: Option<Vec2>,
    linked: usize,
    tick: u32,
}
impl Default for Flight {
    fn default() -> Self {
        Self {
            position: NODES[0],
            heading: (NODES[1] - NODES[0]).normalize(),
            destination: None,
            linked: 0,
            tick: 0,
        }
    }
}
impl Flight {
    fn observation(&self) -> Value {
        json!({"linked":self.linked,"complete":self.linked+1==NODES.len(),"position":[self.position.x.round() as i32,self.position.y.round() as i32],"ticks":self.tick})
    }
}
impl Game for Flight {
    fn images(&self) -> Vec<image::RgbaImage> {
        vec![]
    }
    fn action(&mut self, a: Action) {
        match a {
            Action::Button(Command::Accept) | Action::Key(KeyCode::KeyR | KeyCode::Enter) => {
                *self = Self::default()
            }
            Action::Click(winit::event::MouseButton::Left, p) => self.destination = Some(p),
            _ => (),
        }
    }
    fn step(&mut self, input: &Input) {
        let Some(&goal) = NODES.get(self.linked + 1) else {
            return;
        };
        self.tick += 1;
        let speed = SPEED / HZ as f32;
        let axis = input.direction();
        let delta = if axis != Vec2::ZERO {
            self.destination = None;
            axis * speed
        } else if let Some(target) = self.destination {
            let d = target - self.position;
            if d.length() <= speed {
                self.destination = None;
            }
            d.clamp_length_max(speed)
        } else {
            Vec2::ZERO
        };
        if let Some(direction) = delta.try_normalize() {
            self.heading = direction;
        }
        self.position = (self.position + delta).clamp(vec2(26., 108.), vec2(982., 525.));
        if self.position.distance(goal) <= 16. {
            self.position = goal;
            self.linked += 1;
            self.destination = None;
        }
    }
    fn draw(&self, ui: &mut Overlay) {
        art::draw(self, ui);
    }
}

fn main() -> Result<()> {
    // Shows "Made with Gamewright" for 2.4 seconds. Delete this line to open straight away.
    world_viewer::opening_page();
    if let Err(e) = world_viewer::diagnostics::install_from_env(
        env!("CARGO_BIN_NAME"),
        env!("CARGO_PKG_VERSION"),
    ) {
        eprintln!("panic reporting unavailable {e}");
    }
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.is_empty() {
        return arcade::run("__NAME__", HZ, Flight::default());
    }
    let [cmd, file, tail @ ..] = args.as_slice() else {
        anyhow::bail!("usage: --check SCENARIO.json [image-directory] or --shot OUT.png [WIDTH HEIGHT]")
    };
    if cmd == "--shot" {
        let size = match tail {
            [] => [1008, 630],
            [width, height] => [width.parse()?, height.parse()?],
            _ => anyhow::bail!("expected --shot OUT.png [WIDTH HEIGHT]"),
        };
        arcade::frame(&Flight::default(), size)?.save(file)?;
        return Ok(());
    }
    if cmd == "--record" && tail.is_empty() {
        return arcade::tape::record(
            "__NAME__",
            HZ,
            Flight::default(),
            Flight::observation,
            Path::new(file),
        );
    }
    if cmd == "--replay" && tail.len() <= 1 {
        let report = arcade::tape::Tape::load(Path::new(file))?.verify(
            "__NAME__",
            HZ,
            Flight::default(),
            Flight::observation,
            tail.first().map(Path::new),
        )?;
        println!("{report}");
        ensure!(report["passed"] == true, "recording diverged");
        return Ok(());
    }
    ensure!(
        cmd == "--check" && tail.len() <= 1,
        "expected --check SCENARIO.json [image-directory]"
    );
    let scenario: Scenario = serde_json::from_slice(&std::fs::read(file)?)?;
    let report = scenario.run(
        Flight::default(),
        Flight::observation,
        tail.first().map(Path::new),
    )?;
    println!("{report}");
    ensure!(report["passed"] == true, "scenario failed");
    Ok(())
}
#[test]
fn complete_route() {
    let case: Scenario = serde_json::from_str(include_str!("../route.json")).unwrap();
    let report = case
        .run(Flight::default(), Flight::observation, None)
        .unwrap();
    assert_eq!(report["passed"], true, "{report}");
    assert_eq!(
        report["frames"].as_array().unwrap().last().unwrap()["state"]["complete"],
        true
    );
}
