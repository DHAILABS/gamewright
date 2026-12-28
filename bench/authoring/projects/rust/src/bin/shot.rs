//! `shot SCRIPT.json OUT.png [LEVEL.json]` – run a script headless and save a
//! picture of the game after the last observed tick.

use lantern_run::level::Level;
use lantern_run::render::{draw, Frame};
use lantern_run::script::{Runner, Script};
use std::process::ExitCode;

fn run(args: &[String]) -> Result<(), String> {
    let (script_path, out_path, level_path) = match args {
        [script, out] => (script, out, None),
        [script, out, level] => (script, out, Some(level.as_str())),
        _ => return Err("usage: shot SCRIPT.json OUT.png [LEVEL.json]".into()),
    };
    let script = Script::load(script_path)?;
    let level = Level::load(level_path)?;
    let mut runner = Runner::new(&script, &level);
    runner.run_to(script.final_tick());
    let mut frame = Frame::new(&level);
    draw(&runner.game, &mut frame);
    frame.save_png(out_path)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("shot: {message}");
            ExitCode::FAILURE
        }
    }
}
