//! `check SCRIPT.json OUT.json [LEVEL.json]` – run a script headless and write
//! observations. Without a level file the default level is played.

use lantern_run::level::Level;
use lantern_run::script::{observe, Script};
use std::process::ExitCode;

fn run(args: &[String]) -> Result<(), String> {
    let (script_path, out_path, level_path) = match args {
        [script, out] => (script, out, None),
        [script, out, level] => (script, out, Some(level.as_str())),
        _ => return Err("usage: check SCRIPT.json OUT.json [LEVEL.json]".into()),
    };
    let script = Script::load(script_path)?;
    let level = Level::load(level_path)?;
    let text = serde_json::to_string_pretty(&observe(&script, &level)).map_err(|e| e.to_string())?;
    std::fs::write(out_path, text + "\n").map_err(|e| format!("cannot write {out_path}: {e}"))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("check: {message}");
            ExitCode::FAILURE
        }
    }
}
