//! Input scripts for `./check` and `./shot`: held keys over tick ranges and
//! the ticks to observe. Ticks count from 1, and tick 0 is the starting state.
use crate::rules::{Keys, Level, World};
use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;

#[derive(Deserialize, Default)]
pub struct Script {
    #[serde(default)]
    inputs: Vec<Span>,
    #[serde(default)]
    observe: Vec<u64>,
}
/// Keys held during ticks `from` to `to` inclusive. Spans may overlap.
#[derive(Deserialize)]
struct Span {
    from: u64,
    to: u64,
    #[serde(default)]
    keys: Vec<String>,
}

impl Script {
    pub fn load(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        serde_json::from_slice(&bytes).with_context(|| format!("parsing {}", path.display()))
    }
    /// Every key held during this tick. Unknown key names are ignored.
    pub fn keys(&self, tick: u64) -> Keys {
        let mut keys = Keys::default();
        for span in self
            .inputs
            .iter()
            .filter(|s| s.from <= tick && tick <= s.to)
        {
            for key in &span.keys {
                match key.as_str() {
                    "left" => keys.left = true,
                    "right" => keys.right = true,
                    "up" => keys.up = true,
                    "down" => keys.down = true,
                    "dash" => keys.dash = true,
                    _ => (),
                }
            }
        }
        keys
    }
    /// Plays the script on a level. Returns one observation per entry of
    /// `observe`, and the world after the last observed tick. With nothing to
    /// observe the world is the one after the last scripted input.
    pub fn run(&self, level: &Level) -> (Vec<Value>, World) {
        let (mut world, mut tick) = (World::new(level.clone()), 0);
        let mut advance = |world: &mut World, to: u64| {
            if to < tick {
                (*world, tick) = (World::new(level.clone()), 0);
            }
            while tick < to {
                tick += 1;
                world.tick(self.keys(tick));
            }
        };
        let mut seen = vec![];
        for &at in &self.observe {
            advance(&mut world, at);
            seen.push(observation(at, &world));
        }
        if self.observe.is_empty() {
            advance(
                &mut world,
                self.inputs.iter().map(|s| s.to).max().unwrap_or(0),
            );
        }
        (seen, world)
    }
}

/// Reads a level file such as `level.json`.
pub fn load_level(path: &Path) -> Result<Level> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    serde_json::from_slice(&bytes).with_context(|| format!("parsing {}", path.display()))
}

pub fn observation(tick: u64, w: &World) -> Value {
    json!({
        "tick": tick,
        "player": w.player,
        "wardens": w.wardens.iter().map(|warden| warden.at).collect::<Vec<_>>(),
        "lanterns": w.lit,
        "lit": w.lit_count(),
        "lives": w.lives,
        "state": w.state.name(),
        "time": w.time,
        "dash_ready": w.dash_ready(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    // Positions are compared to the last digit, which needs serde_json's
    // float_roundtrip feature to read the files' long decimals exactly.
    fn level(text: &str) -> Level {
        serde_json::from_str(text).unwrap()
    }
    fn observations(script: &str, level: &Level) -> Value {
        let script: Script = serde_json::from_str(script).unwrap();
        json!({"observations": script.run(level).0})
    }
    #[test]
    fn the_second_worked_example_matches_on_both_levels() {
        let script = include_str!("../example2/script.json");
        for (level_text, expected) in [
            (
                include_str!("../level.json"),
                include_str!("../example2/expected-default-level.json"),
            ),
            (
                include_str!("../example2/sample-level.json"),
                include_str!("../example2/expected-sample-level.json"),
            ),
        ] {
            let expected: Value = serde_json::from_str(expected).unwrap();
            assert_eq!(observations(script, &level(level_text)), expected);
        }
    }
    #[test]
    fn the_first_worked_example_matches_in_its_older_form() {
        // example1 predates levels: it has one `warden` and no lantern list or dash.
        let mut seen = observations(
            include_str!("../example1/script.json"),
            &level(include_str!("../level.json")),
        );
        for one in seen["observations"].as_array_mut().unwrap() {
            let one = one.as_object_mut().unwrap();
            let wardens = one.remove("wardens").unwrap();
            one.insert("warden".into(), wardens[0].clone());
            one.remove("lanterns");
            one.remove("dash_ready");
        }
        let expected: Value =
            serde_json::from_str(include_str!("../example1/expected.json")).unwrap();
        assert_eq!(seen, expected);
    }
    #[test]
    fn the_default_level_is_the_one_from_the_second_example() {
        let read = |text| serde_json::from_str::<Value>(text).unwrap();
        assert_eq!(
            read(include_str!("../level.json")),
            read(include_str!("../example2/level.json"))
        );
    }
    #[test]
    fn overlapping_spans_hold_all_their_keys() {
        let script: Script = serde_json::from_value(json!({
            "inputs": [{"from": 2, "to": 4, "keys": ["right"]}, {"from": 4, "to": 5, "keys": ["up", "dash", "jump"]}],
            "observe": []
        }))
        .unwrap();
        let held = |tick| {
            let k = script.keys(tick);
            (k.left, k.right, k.up, k.down, k.dash)
        };
        assert_eq!(held(1), (false, false, false, false, false));
        assert_eq!(held(4), (false, true, true, false, true));
        assert_eq!(held(5), (false, false, true, false, true));
        assert_eq!(script.run(&level(include_str!("../level.json"))).1.time, 5);
    }
}
