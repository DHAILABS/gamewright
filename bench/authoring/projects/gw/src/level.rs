//! A level as written in `level.json`: the arena and everything placed in it.
use crate::sim::Rect;
use anyhow::{Context, Result};
use serde::Deserialize;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Level {
    /// Width and height. Shots and the window scale to it.
    pub arena: [f64; 2],
    /// Player centre at the start and after being caught.
    pub start: [f64; 2],
    pub lives: u32,
    #[serde(default)]
    pub walls: Vec<Rect>,
    #[serde(default)]
    pub lanterns: Vec<[f64; 2]>,
    #[serde(default)]
    pub wardens: Vec<Patrol>,
    pub gate: Rect,
}
/// A warden starts on `a` heading for `b` and walks between them for ever.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Patrol {
    pub a: [f64; 2],
    pub b: [f64; 2],
    /// Units per tick along each axis.
    #[serde(default = "one")]
    pub speed: f64,
}
fn one() -> f64 {
    1.
}

impl Level {
    pub fn load(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        serde_json::from_slice(&bytes).with_context(|| format!("parsing {}", path.display()))
    }
    /// The project's `level.json`, built in so tests do not depend on the working directory.
    #[cfg(test)]
    pub fn default_for_tests() -> Self {
        serde_json::from_str(include_str!("../level.json")).unwrap()
    }
}
