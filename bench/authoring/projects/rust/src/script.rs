//! Input scripts (`SCRIPT.json`) and the observations they produce.

use crate::game::{Game, Input};
use crate::level::{list, Level};
use serde_json::{json, Value};

/// Keys held during ticks `from..=to` (ticks are numbered from 1).
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub from: u64,
    pub to: u64,
    pub keys: Input,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Script {
    pub inputs: Vec<Span>,
    /// Tick numbers to observe, in rising order. Tick 0 is the starting state.
    pub observe: Vec<u64>,
}

impl Script {
    pub fn load(path: &str) -> Result<Script, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))?;
        Script::parse(&text).map_err(|e| format!("{path}: {e}"))
    }

    pub fn parse(text: &str) -> Result<Script, String> {
        let root: Value = serde_json::from_str(text).map_err(|e| format!("invalid JSON: {e}"))?;
        let mut script = Script::default();
        for entry in list(&root, "inputs")? {
            let mut keys = Input::default();
            for key in list(entry, "keys")? {
                match key.as_str() {
                    Some("left") => keys.left = true,
                    Some("right") => keys.right = true,
                    Some("up") => keys.up = true,
                    Some("down") => keys.down = true,
                    Some("dash") => keys.dash = true,
                    _ => {} // unknown keys are not bound to anything
                }
            }
            let from = tick_number(&entry["from"]).ok_or("input entry needs a tick number `from`")?;
            let to = tick_number(&entry["to"]).ok_or("input entry needs a tick number `to`")?;
            script.inputs.push(Span { from, to, keys });
        }
        for tick in list(&root, "observe")? {
            script.observe.push(tick_number(tick).ok_or("`observe` must hold tick numbers")?);
        }
        Ok(script)
    }

    /// Union of all keys held during `tick`.
    pub fn input_at(&self, tick: u64) -> Input {
        let mut held = Input::default();
        for span in self.inputs.iter().filter(|s| s.from <= tick && tick <= s.to) {
            held.left |= span.keys.left;
            held.right |= span.keys.right;
            held.up |= span.keys.up;
            held.down |= span.keys.down;
            held.dash |= span.keys.dash;
        }
        held
    }

    /// The tick whose state `./shot` draws: the last observed one, or, when nothing
    /// is observed, the tick at which the last input ends.
    pub fn final_tick(&self) -> u64 {
        match self.observe.iter().max() {
            Some(&tick) => tick,
            None => self.inputs.iter().map(|s| s.to).max().unwrap_or(0),
        }
    }
}

/// Accepts `12` as well as `12.0`.
fn tick_number(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_f64().filter(|f| *f >= 0.0 && f.fract() == 0.0).map(|f| f as u64))
}

/// Feeds a script to a game one tick at a time.
pub struct Runner<'a> {
    pub script: &'a Script,
    pub game: Game,
    /// Ticks run so far, counting those after the game ended.
    pub tick: u64,
}

impl<'a> Runner<'a> {
    pub fn new(script: &'a Script, level: &Level) -> Runner<'a> {
        Runner { script, game: Game::new(level.clone()), tick: 0 }
    }

    /// Run forward until `tick` ticks have passed. Never runs backward.
    pub fn run_to(&mut self, tick: u64) {
        while self.tick < tick {
            self.tick += 1;
            self.game.tick(self.script.input_at(self.tick));
        }
    }
}

pub fn observation(tick: u64, game: &Game) -> Value {
    json!({
        "tick": tick,
        "player": [game.player.x, game.player.y],
        "wardens": game.wardens.iter().map(|w| [w.pos.x, w.pos.y]).collect::<Vec<_>>(),
        "lanterns": game.lit,
        "lit": game.lit_count(),
        "lives": game.lives,
        "state": game.state.name(),
        "time": game.time,
        "dash_ready": game.dash_ready(),
    })
}

/// Run the whole script on `level` and collect one observation per observed tick.
pub fn observe(script: &Script, level: &Level) -> Value {
    let mut runner = Runner::new(script, level);
    let mut observations = Vec::new();
    for &tick in &script.observe {
        // An out-of-order entry is answered from a fresh run rather than wrongly.
        if tick < runner.tick {
            runner = Runner::new(script, level);
        }
        runner.run_to(tick);
        observations.push(observation(tick, &runner.game));
    }
    json!({ "observations": observations })
}
