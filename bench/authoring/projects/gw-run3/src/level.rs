//! A level file: the arena and what stands in it.
//!
//! ```json
//! {"arena": [320, 180], "start": [20, 90], "lives": 3,
//!  "walls": [[100, 0, 10, 110]], "lanterns": [[60, 30]],
//!  "wardens": [{"a": [250, 20], "b": [250, 120], "speed": 1.0}],
//!  "gate": [300, 10, 14, 30]}
//! ```
use anyhow::{Context, Result};
use serde::Deserialize;
use std::path::Path;

pub type Point = [f64; 2];
/// `[x, y, w, h]` with `x, y` the top-left corner.
pub type Rect = [f64; 4];

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Level {
    pub arena: Point,
    pub start: Point,
    pub lives: u32,
    #[serde(default)]
    pub walls: Vec<Rect>,
    #[serde(default)]
    pub lanterns: Vec<Point>,
    #[serde(default)]
    pub wardens: Vec<Patrol>,
    pub gate: Rect,
}
/// A warden starts at `a` heading for `b` and turns round on each end.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Patrol {
    pub a: Point,
    pub b: Point,
    /// Units per tick along each axis.
    pub speed: f64,
}

impl Level {
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        serde_json::from_slice(&text).with_context(|| format!("parsing {}", path.display()))
    }
    /// The level the project ships as `level.json`.
    #[cfg(test)]
    pub fn standard() -> Self {
        serde_json::from_str(include_str!("../level.json")).unwrap()
    }
    /// A second level with two wardens, one of which crosses a lantern.
    #[cfg(test)]
    pub fn sample() -> Self {
        serde_json::from_str(include_str!("../example2/sample-level.json")).unwrap()
    }
}
