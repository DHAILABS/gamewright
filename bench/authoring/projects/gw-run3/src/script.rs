//! Input scripts: `{"inputs": [{"from": 1, "to": 12, "keys": ["right"]}], "observe": [0, 12]}`.
//! Ticks count from 1 and tick 0 is the starting state. Keys are `left`, `right`,
//! `up`, `down` and `dash`.
use crate::level::Level;
use crate::rules::{Keys, State, World};
use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Script {
    inputs: Vec<Span>,
    pub observe: Vec<u64>,
}
/// Keys held during ticks `from` to `to` inclusive.
#[derive(Deserialize)]
struct Span {
    from: u64,
    to: u64,
    #[serde(default)]
    keys: Vec<String>,
}

impl Script {
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        serde_json::from_slice(&text).with_context(|| format!("parsing {}", path.display()))
    }
    /// Every key held during this tick. Overlapping entries add up.
    pub fn keys(&self, tick: u64) -> Keys {
        let mut keys = Keys::default();
        for span in &self.inputs {
            if (span.from..=span.to).contains(&tick) {
                for key in &span.keys {
                    match key.as_str() {
                        "left" => keys.left = true,
                        "right" => keys.right = true,
                        "up" => keys.up = true,
                        "down" => keys.down = true,
                        "dash" => keys.dash = true,
                        _ => {}
                    }
                }
            }
        }
        keys
    }
    /// The last observed tick, or the end of the inputs when nothing is observed.
    pub fn last_tick(&self) -> u64 {
        let inputs_end = || self.inputs.iter().map(|span| span.to).max().unwrap_or(0);
        self.observe.last().copied().unwrap_or_else(inputs_end)
    }
    /// One observation per observed tick, in the order the script lists them.
    pub fn observations(&self, level: &Level) -> Value {
        let mut replay = Replay::new(self, level);
        let seen: Vec<Value> = self
            .observe
            .iter()
            .map(|&tick| observation(tick, replay.seek(tick)))
            .collect();
        json!({ "observations": seen })
    }
    /// The world after this many ticks.
    pub fn world_at(&self, level: &Level, tick: u64) -> World {
        Replay::new(self, level).seek(tick).clone()
    }
}

pub fn observation(tick: u64, world: &World) -> Value {
    json!({
        "tick": tick,
        "player": world.player,
        "wardens": world.wardens.iter().map(|warden| warden.at).collect::<Vec<_>>(),
        "lanterns": world.lit,
        "lit": world.lit_count(),
        "lives": world.lives,
        "state": world.state.name(),
        "time": world.time,
        "dash_ready": world.dash_ready(),
    })
}

/// A script being played, without a window.
struct Replay<'a> {
    script: &'a Script,
    level: &'a Level,
    world: World,
    tick: u64,
}
impl<'a> Replay<'a> {
    fn new(script: &'a Script, level: &'a Level) -> Self {
        Self {
            script,
            level,
            world: World::new(level.clone()),
            tick: 0,
        }
    }
    /// Advance to a tick. Going back replays from the start.
    fn seek(&mut self, tick: u64) -> &World {
        if tick < self.tick {
            *self = Self::new(self.script, self.level);
        }
        // A finished game no longer changes, so the remaining ticks need no simulation.
        while self.tick < tick && self.world.state == State::Playing {
            self.tick += 1;
            self.world.tick(self.script.keys(self.tick));
        }
        self.tick = tick;
        &self.world
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn script(text: &str) -> Script {
        serde_json::from_str(text).unwrap()
    }
    /// The comparison the brief states: positions within 0.6, the rest exact.
    /// Only the fields `want` has are compared.
    fn assert_matches(got: &Value, want: &str) {
        let want: Value = serde_json::from_str(want).unwrap();
        let (got, want) = (
            got["observations"].as_array().unwrap(),
            want["observations"].as_array().unwrap(),
        );
        assert_eq!(got.len(), want.len());
        let near = |g: &Value, w: &Value| {
            (0..2).all(|i| (g[i].as_f64().unwrap() - w[i].as_f64().unwrap()).abs() <= 0.6)
        };
        for (g, w) in got.iter().zip(want) {
            for (key, value) in w.as_object().unwrap() {
                let same = match key.as_str() {
                    "player" => near(&g[key], value),
                    "warden" => near(&g["wardens"][0], value),
                    "wardens" => {
                        let (g, w) = (g[key].as_array().unwrap(), value.as_array().unwrap());
                        g.len() == w.len() && g.iter().zip(w).all(|(g, w)| near(g, w))
                    }
                    _ => g[key] == *value,
                };
                assert!(same, "{key} at tick {}: {g} / {w}", w["tick"]);
            }
        }
    }

    #[test]
    fn worked_examples() {
        let first = script(include_str!("../example1/script.json"));
        assert_matches(
            &first.observations(&Level::standard()),
            include_str!("../example1/expected.json"),
        );
        let second = script(include_str!("../example2/script.json"));
        assert_matches(
            &second.observations(&Level::standard()),
            include_str!("../example2/expected-default-level.json"),
        );
        assert_matches(
            &second.observations(&Level::sample()),
            include_str!("../example2/expected-sample-level.json"),
        );
    }

    /// A full route worked out by hand: all four lanterns, a wait for the warden, the gate.
    const WINNING: &str = r#"{"inputs": [
        {"from": 1, "to": 27, "keys": ["right"]},
        {"from": 28, "to": 64, "keys": ["up"]},
        {"from": 65, "to": 141, "keys": ["down"]},
        {"from": 142, "to": 201, "keys": ["right"]},
        {"from": 202, "to": 218, "keys": ["right"]},
        {"from": 219, "to": 291, "keys": ["up"]},
        {"from": 292, "to": 305, "keys": ["left"]},
        {"from": 306, "to": 355, "keys": ["right"]},
        {"from": 426, "to": 448, "keys": ["right"]},
        {"from": 449, "to": 518, "keys": ["down"]},
        {"from": 519, "to": 535, "keys": ["right"]},
        {"from": 536, "to": 603, "keys": ["up"]},
        {"from": 604, "to": 700, "keys": ["right"]}],
        "observe": [0, 64, 201, 305, 448, 518, 606, 607, 700]}"#;

    #[test]
    fn a_hand_planned_route_wins() {
        let got = script(WINNING).observations(&Level::standard());
        let want = r#"{"observations": [
            {"tick": 0, "player": [20, 90], "wardens": [[250, 20]], "lanterns": [false, false, false, false], "lit": 0, "lives": 3, "state": "playing", "time": 0, "dash_ready": true},
            {"tick": 64, "player": [60.5, 34.5], "wardens": [[250, 84]], "lanterns": [true, false, false, false], "lit": 1, "lives": 3, "state": "playing", "time": 64},
            {"tick": 201, "player": [150.5, 150], "wardens": [[250, 21]], "lanterns": [true, true, false, false], "lit": 2, "lives": 3, "state": "playing", "time": 201},
            {"tick": 305, "player": [155, 40.5], "wardens": [[250, 115]], "lanterns": [true, true, true, false], "lit": 3, "lives": 3, "state": "playing", "time": 305},
            {"tick": 448, "player": [264.5, 40.5], "wardens": [[250, 68]], "lit": 3, "lives": 3, "state": "playing", "time": 448},
            {"tick": 518, "player": [264.5, 145.5], "wardens": [[250, 102]], "lanterns": [true, true, true, true], "lit": 4, "lives": 3, "state": "playing", "time": 518},
            {"tick": 606, "player": [294.5, 43.5], "wardens": [[250, 26]], "lit": 4, "lives": 3, "state": "playing", "time": 606},
            {"tick": 607, "player": [296, 43.5], "wardens": [[250, 27]], "lit": 4, "lives": 3, "state": "won", "time": 607},
            {"tick": 700, "player": [296, 43.5], "wardens": [[250, 27]], "lit": 4, "lives": 3, "state": "won", "time": 607, "dash_ready": true}
        ]}"#;
        assert_matches(&got, want);
    }

    #[test]
    fn crossing_the_patrol_without_waiting_costs_a_life() {
        let hasty = WINNING.replace(
            r#""to": 355, "keys": ["right"]"#,
            r#""to": 380, "keys": ["right"]"#,
        );
        let (s, level) = (script(&hasty), Level::standard());
        let before = s.world_at(&level, 369);
        assert_eq!((before.lives, before.player), (3, [251., 40.5]));
        let after = s.world_at(&level, 370);
        assert_eq!(
            (after.lives, after.player, after.lit_count()),
            (2, [20., 90.], 3)
        );
    }

    #[test]
    fn overlapping_entries_hold_all_their_keys_and_observations_keep_their_order() {
        let s = script(
            r#"{"inputs": [{"from": 1, "to": 4, "keys": ["right"]}, {"from": 3, "to": 6, "keys": ["down", "left", "dash"]}],
                "observe": [6, 2, 2, 4]}"#,
        );
        let right = Keys {
            right: true,
            ..Keys::default()
        };
        assert_eq!(s.keys(2), right);
        assert_eq!(
            s.keys(4),
            Keys {
                left: true,
                down: true,
                dash: true,
                ..right
            }
        );
        assert_eq!(s.keys(7), Keys::default());
        let seen = s.observations(&Level::standard());
        let seen = seen["observations"].as_array().unwrap();
        let ticks: Vec<_> = seen.iter().map(|o| o["tick"].as_u64().unwrap()).collect();
        assert_eq!(ticks, [6, 2, 2, 4]);
        assert_eq!(seen[1]["player"], json!([23., 90.]));
        assert_eq!(seen[3]["player"], json!([23., 99.]));
        assert_eq!(s.last_tick(), 4);
        assert_eq!(
            script(r#"{"inputs": [{"from": 1, "to": 9, "keys": []}]}"#).last_tick(),
            9
        );
    }
}
