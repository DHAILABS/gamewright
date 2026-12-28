//! Lantern Run. `play [LEVEL.json]` opens the window; `check SCRIPT.json OUT.json
//! [LEVEL.json]` and `shot SCRIPT.json OUT.png [LEVEL.json]` replay an input
//! script without one. The level defaults to `level.json` in the project root.
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use winit::keyboard::KeyCode;
use world_viewer::{
    arcade::{self, Action, Game, Input},
    overlay::Overlay,
};
mod level;
mod rules;
mod script;
mod view;
use level::Level;
use rules::{Keys, World};
use script::Script;

/// Pixels per unit in `shot`. The default arena comes out as 640 × 360.
const SHOT_SCALE: f64 = 2.;

struct LanternRun(World);
impl LanternRun {
    /// The offscreen picture `shot` saves.
    fn picture(&self) -> Result<image::RgbaImage> {
        let size = self
            .0
            .level
            .arena
            .map(|side| (side * SHOT_SCALE).round() as u32);
        arcade::frame(self, size)
    }
}
impl Game for LanternRun {
    fn images(&self) -> Vec<image::RgbaImage> {
        vec![]
    }
    fn action(&mut self, action: Action) {
        if let Action::Key(KeyCode::KeyR) = action {
            self.0 = World::new(self.0.level.clone());
        }
    }
    fn step(&mut self, input: &Input) {
        use KeyCode::*;
        let held = |keys: [KeyCode; 2]| keys.iter().any(|key| input.held(*key));
        self.0.tick(Keys {
            left: held([ArrowLeft, KeyA]),
            right: held([ArrowRight, KeyD]),
            up: held([ArrowUp, KeyW]),
            down: held([ArrowDown, KeyS]),
            dash: input.held(Space),
        });
    }
    fn draw(&self, ui: &mut Overlay) {
        view::draw(&self.0, ui);
    }
}

/// The level named on the command line, or else `level.json` in the project
/// root: the wrapper scripts say where that is, and a bare binary uses the
/// folder it was built in.
fn level(named: &[&str]) -> Result<Level> {
    let path = match named {
        [path] => PathBuf::from(path),
        _ => match std::env::var_os("LANTERN_RUN_LEVEL") {
            Some(path) => PathBuf::from(path),
            None => Path::new(env!("CARGO_MANIFEST_DIR")).join("level.json"),
        },
    };
    Level::load(&path)
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["play", named @ ..] if named.len() <= 1 => arcade::run(
            "Lantern Run",
            rules::HZ,
            LanternRun(World::new(level(named)?)),
        ),
        ["check", script, out, named @ ..] if named.len() <= 1 => {
            let seen = Script::load(Path::new(script))?.observations(&level(named)?);
            std::fs::write(out, serde_json::to_string(&seen)?)
                .with_context(|| format!("writing {out}"))
        }
        ["shot", script, out, named @ ..] if named.len() <= 1 => {
            let script = Script::load(Path::new(script))?;
            let game = LanternRun(script.world_at(&level(named)?, script.last_tick()));
            image::DynamicImage::from(game.picture()?)
                .into_rgb8()
                .save_with_format(out, image::ImageFormat::Png)
                .with_context(|| format!("writing {out}"))
        }
        _ => bail!(
            "usage: lantern-run play [LEVEL.json] | check SCRIPT.json OUT.json [LEVEL.json] | shot SCRIPT.json OUT.png [LEVEL.json]"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use view::*;

    fn shot(world: World) -> impl Fn(u32, u32) -> u32 {
        let picture = LanternRun(world).picture().unwrap();
        assert_eq!(picture.dimensions(), (640, 360));
        move |x, y| {
            let [r, g, b, _] = picture.get_pixel(x, y).0.map(u32::from);
            r << 16 | g << 8 | b
        }
    }

    /// Needs a GPU or a software Vulkan driver, but no display server.
    #[test]
    fn the_shot_has_the_exact_colours_at_two_pixels_per_unit() {
        let at = shot(World {
            player: [48.6065, 100.6065],
            lit: vec![true, false, true, false],
            ..World::new(Level::standard())
        });
        assert_eq!(at(0, 0), BACKGROUND);
        assert_eq!(at(639, 359), BACKGROUND);
        for (x, y) in [
            (200, 0),
            (219, 219),
            (400, 140),
            (419, 359),
            (280, 170),
            (339, 189),
        ] {
            assert_eq!(at(x, y), WALL, "wall corner at {x}, {y}");
        }
        for (x, y) in [
            (199, 100),
            (220, 100),
            (210, 220),
            (410, 139),
            (279, 180),
            (300, 190),
        ] {
            assert_eq!(at(x, y), BACKGROUND, "beside a wall at {x}, {y}");
        }
        assert_eq!(
            (at(600, 20), at(627, 79), at(628, 79)),
            (GATE_CLOSED, GATE_CLOSED, BACKGROUND)
        );
        assert_eq!(
            (at(116, 56), at(123, 63), at(124, 63)),
            (LANTERN_LIT, LANTERN_LIT, BACKGROUND)
        );
        assert_eq!((at(300, 300), at(300, 80)), (LANTERN_DARK, LANTERN_LIT));
        assert_eq!(
            (at(490, 30), at(509, 49), at(510, 49)),
            (WARDEN, WARDEN, BACKGROUND)
        );
        // The player's left edge at 2 × (48.6065 − 5) = 87.2 snaps to pixel 87.
        assert_eq!(
            (at(86, 201), at(87, 201), at(106, 201), at(107, 201)),
            (BACKGROUND, PLAYER, PLAYER, BACKGROUND)
        );
        assert_eq!(
            (at(97, 190), at(97, 191), at(97, 210), at(97, 211)),
            (BACKGROUND, PLAYER, PLAYER, BACKGROUND)
        );
    }

    #[test]
    fn the_hud_stays_inside_the_bottom_left_120_by_8_units() {
        let palette = [BACKGROUND, WALL, GATE_OPEN, LANTERN_LIT, WARDEN, PLAYER];
        let mut level = Level::standard();
        level.lanterns = [level.lanterns.clone(), vec![[30., 30.]; 8]].concat();
        let world = World {
            lit: vec![true; 12],
            lives: 10,
            state: rules::State::Lost,
            time: 599_999,
            ..World::new(level)
        };
        assert_eq!(
            hud_text(&world),
            "LIT 12/12   LIVES 10   TIME 10000.0   LOST"
        );
        let at = shot(world);
        let mut written = 0;
        for (x, y) in (0..640).flat_map(|x| (0..360).map(move |y| (x, y))) {
            if !palette.contains(&at(x, y)) {
                assert!(x < 240 && y >= 344, "HUD pixel outside its box at {x}, {y}");
                written += 1;
            }
        }
        assert!(written > 300, "the HUD is missing");
        assert_eq!(at(614, 50), GATE_OPEN);
    }

    #[test]
    fn every_warden_and_lantern_of_a_level_is_drawn() {
        let mut world = World::new(Level::sample());
        world.lit[1] = true;
        let at = shot(world);
        assert_eq!((at(260, 120), at(460, 120)), (WARDEN, WARDEN));
        assert_eq!(
            (at(320, 120), at(200, 180), at(560, 300)),
            (LANTERN_DARK, LANTERN_LIT, LANTERN_DARK)
        );
        assert_eq!(
            (at(100, 200), at(450, 50), at(40, 320)),
            (WALL, WALL, GATE_CLOSED)
        );
        assert_eq!(at(320, 180), PLAYER);
    }

    #[test]
    fn the_picture_is_two_pixels_per_unit_of_the_level_s_arena() {
        let mut level = Level::standard();
        level.arena = [400., 200.];
        let picture = LanternRun(World::new(level)).picture().unwrap();
        assert_eq!(picture.dimensions(), (800, 400));
        assert_eq!(picture.get_pixel(790, 390).0, [0x14, 0x16, 0x1C, 0xFF]);
        assert_eq!(picture.get_pixel(210, 100).0, [0x5B, 0x6C, 0x7D, 0xFF]);
    }
}
