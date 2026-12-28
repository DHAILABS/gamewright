//! Input scripts for `./check` and `./shot`: held keys per tick range and ticks to observe.
use crate::{
    level::Level,
    sim::{Keys, State, World},
};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{path::Path, rc::Rc};

#[derive(Deserialize)]
pub struct Script {
    #[serde(default)]
    inputs: Vec<Hold>,
    #[serde(default)]
    observe: Vec<u64>,
}
/// Keys held during ticks `from` to `to` inclusive. Ticks are numbered from 1.
#[derive(Deserialize)]
struct Hold {
    from: u64,
    to: u64,
    #[serde(default)]
    keys: Vec<String>,
}
impl Hold {
    /// Names other than the four directions and `dash` are ignored.
    fn keys(&self) -> Keys {
        let held = |name: &str| self.keys.iter().any(|key| key == name);
        Keys {
            left: held("left"),
            right: held("right"),
            up: held("up"),
            down: held("down"),
            dash: held("dash"),
        }
    }
}

/// What can be observed of a game, shared by `./check` and the engine's scenario checks.
#[derive(Serialize, Debug, PartialEq)]
pub struct Observation {
    pub player: [f64; 2],
    /// Warden centres in level order.
    pub wardens: Vec<[f64; 2]>,
    /// Whether each lantern is lit, in level order.
    pub lanterns: Vec<bool>,
    pub lit: usize,
    pub lives: u32,
    pub state: &'static str,
    pub time: u64,
    pub dash_ready: bool,
}
impl Observation {
    pub fn of(world: &World) -> Self {
        Self {
            player: world.player,
            wardens: world.wardens.iter().map(|warden| warden.at).collect(),
            lanterns: world.lit.clone(),
            lit: world.lit_count(),
            lives: world.lives,
            state: world.state.name(),
            time: world.time,
            dash_ready: world.dash_ready(),
        }
    }
}
/// The state after `tick` ticks of a script, in the shape `./check` writes.
#[derive(Serialize, Debug, PartialEq)]
pub struct Row {
    pub tick: u64,
    #[serde(flatten)]
    pub seen: Observation,
}
#[derive(Serialize)]
pub struct Report {
    pub observations: Vec<Row>,
}

/// A game being driven through a script, tick by tick.
struct Run {
    holds: Vec<(u64, u64, Keys)>,
    world: World,
    tick: u64,
}
impl Run {
    fn new(script: &Script, level: &Rc<Level>) -> Self {
        Self {
            holds: script
                .inputs
                .iter()
                .map(|hold| (hold.from, hold.to, hold.keys()))
                .collect(),
            world: World::new(level.clone()),
            tick: 0,
        }
    }
    /// Simulate up to `tick`. A finished game no longer changes, so skip ahead.
    fn advance(&mut self, tick: u64) {
        while self.tick < tick && self.world.state == State::Playing {
            self.tick += 1;
            let keys = self
                .holds
                .iter()
                .filter(|(from, to, _)| (*from..=*to).contains(&self.tick))
                .fold(Keys::default(), |held, (_, _, keys)| held.union(*keys));
            self.world.step(keys);
        }
        self.tick = self.tick.max(tick);
    }
}

impl Script {
    pub fn load(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        serde_json::from_slice(&bytes).with_context(|| format!("parsing {}", path.display()))
    }
    /// One observation per entry of `observe`, in the order listed.
    pub fn observations(&self, level: &Rc<Level>) -> Vec<Row> {
        let mut order: Vec<usize> = (0..self.observe.len()).collect();
        order.sort_by_key(|&i| self.observe[i]);
        let mut run = Run::new(self, level);
        let mut rows: Vec<Option<Row>> = self.observe.iter().map(|_| None).collect();
        for i in order {
            let tick = self.observe[i];
            run.advance(tick);
            let seen = Observation::of(&run.world);
            rows[i] = Some(Row { tick, seen });
        }
        rows.into_iter().flatten().collect()
    }
    /// The game after the last observed tick. With nothing to observe, after the last input.
    pub fn last(&self, level: &Rc<Level>) -> World {
        let end = self
            .observe
            .iter()
            .copied()
            .max()
            .or_else(|| self.inputs.iter().map(|hold| hold.to).max())
            .unwrap_or(0);
        let mut run = Run::new(self, level);
        run.advance(end);
        run.world
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    fn script(value: Value) -> Script {
        serde_json::from_value(value).unwrap()
    }
    fn default_level() -> Rc<Level> {
        Rc::new(Level::default_for_tests())
    }
    /// Every number in nested arrays, in order.
    fn numbers(value: &Value) -> Vec<f64> {
        match value {
            Value::Array(items) => items.iter().flat_map(numbers).collect(),
            other => vec![other.as_f64().unwrap()],
        }
    }
    /// Compare with an expected file: positions to a hair, everything else exactly.
    fn assert_matches(script: &str, level: &str, expected: &str) {
        let level = Rc::new(serde_json::from_str(level).unwrap());
        let rows = serde_json::from_str::<Script>(script)
            .unwrap()
            .observations(&level);
        let got = serde_json::to_value(Report { observations: rows }).unwrap();
        let want: Value = serde_json::from_str(expected).unwrap();
        let (got, want) = (&got["observations"], &want["observations"]);
        assert_eq!(
            got.as_array().unwrap().len(),
            want.as_array().unwrap().len()
        );
        for (got, want) in got.as_array().unwrap().iter().zip(want.as_array().unwrap()) {
            let tick = &want["tick"];
            for (key, value) in want.as_object().unwrap() {
                if key == "player" || key == "wardens" {
                    let (a, b) = (numbers(&got[key]), numbers(value));
                    assert_eq!(a.len(), b.len(), "{key} at tick {tick}");
                    for (a, b) in a.iter().zip(&b) {
                        assert!((a - b).abs() < 1e-9, "{key} at tick {tick}: {a} is not {b}");
                    }
                } else {
                    assert_eq!(&got[key], value, "{key} at tick {tick}");
                }
            }
            assert_eq!(
                got.as_object().unwrap().len(),
                want.as_object().unwrap().len()
            );
        }
    }
    #[test]
    fn worked_examples() {
        let script = include_str!("../example2/script.json");
        assert_matches(
            script,
            include_str!("../level.json"),
            include_str!("../example2/expected-default-level.json"),
        );
        assert_matches(
            script,
            include_str!("../example2/sample-level.json"),
            include_str!("../example2/expected-sample-level.json"),
        );
        assert_eq!(
            include_str!("../level.json"),
            include_str!("../example2/level.json"),
            "level.json is the default level"
        );
    }
    /// The first example predates wardens as a list, so only its shared fields are compared.
    #[test]
    fn first_worked_example() {
        let rows = serde_json::from_str::<Script>(include_str!("../example1/script.json"))
            .unwrap()
            .observations(&default_level());
        let want: Value = serde_json::from_str(include_str!("../example1/expected.json")).unwrap();
        let want = want["observations"].as_array().unwrap();
        assert_eq!(rows.len(), want.len());
        for (row, want) in rows.iter().zip(want) {
            let close = |a: [f64; 2], b: &Value| {
                (0..2).all(|i| (a[i] - b[i].as_f64().unwrap()).abs() < 1e-9)
            };
            assert!(close(row.seen.player, &want["player"]), "{row:?}");
            assert!(close(row.seen.wardens[0], &want["warden"]), "{row:?}");
            let rest = json!([
                row.tick,
                row.seen.lit,
                row.seen.lives,
                row.seen.state,
                row.seen.time
            ]);
            let keys = ["tick", "lit", "lives", "state", "time"];
            assert_eq!(rest, json!(keys.map(|key| &want[key])), "{row:?}");
        }
    }
    #[test]
    fn overlapping_inputs_hold_all_their_keys() {
        let s = script(json!({"inputs": [
            {"from": 1, "to": 4, "keys": ["right"]},
            {"from": 3, "to": 6, "keys": ["down", "left"]}
        ], "observe": [2, 4, 6]}));
        let rows = s.observations(&default_level());
        assert_eq!(rows[0].seen.player, [23., 90.]);
        // Ticks 3 and 4 hold left and right together, so only down moves.
        assert_eq!(rows[1].seen.player, [23., 93.]);
        let diagonal = 1.06065;
        assert!((rows[2].seen.player[0] - (23. - 2. * diagonal)).abs() < 1e-9);
        assert!((rows[2].seen.player[1] - (93. + 2. * diagonal)).abs() < 1e-9);
        assert_eq!(s.last(&default_level()).time, 6);
    }
    #[test]
    fn a_dash_held_across_two_entries_is_one_press() {
        let s = script(json!({"inputs": [
            {"from": 1, "to": 30, "keys": ["dash"]},
            {"from": 31, "to": 60, "keys": ["dash", "down"]}
        ], "observe": [45, 46, 60]}));
        let rows = s.observations(&default_level());
        let seen: Vec<_> = rows
            .iter()
            .map(|r| (r.seen.player[1], r.seen.dash_ready))
            .collect();
        // The dash ran out standing still; the cooldown ends at tick 46 with the key still down.
        assert_eq!(seen, [(112.5, false), (114., true), (135., true)]);
    }
    #[test]
    fn observations_keep_their_listed_order_and_a_finished_game_stays_put() {
        let s = script(json!({"observe": [5, 0, 5]}));
        let rows = s.observations(&default_level());
        let ticks: Vec<u64> = rows.iter().map(|o| o.tick).collect();
        assert_eq!(ticks, [5, 0, 5]);
        let idle = script(json!({"inputs": [{"from": 1, "to": 9, "keys": []}]}));
        assert_eq!(idle.last(&default_level()).time, 9);
    }
}
