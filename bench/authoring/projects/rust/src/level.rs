//! Levels: the arena and everything in it, loaded from a JSON file.

use crate::game::{Rect, Vec2};
use serde_json::Value;
use std::path::Path;

/// The level used when no file is named, looked up in the working directory
/// and then in the project root.
pub const DEFAULT_LEVEL_FILE: &str = "level.json";

/// A warden's beat: it starts at `a` heading for `b`.
#[derive(Clone, Debug, PartialEq)]
pub struct Patrol {
    pub a: Vec2,
    pub b: Vec2,
    /// Units per tick along each axis.
    pub speed: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Level {
    /// Arena width and height.
    pub arena: Vec2,
    pub start: Vec2,
    pub lives: u32,
    pub walls: Vec<Rect>,
    pub lanterns: Vec<Vec2>,
    pub wardens: Vec<Patrol>,
    pub gate: Rect,
}

impl Level {
    /// Load the level at `path`, or the default level when no path is given.
    pub fn load(path: Option<&str>) -> Result<Level, String> {
        let in_project = Path::new(env!("CARGO_MANIFEST_DIR")).join(DEFAULT_LEVEL_FILE);
        let path = match path {
            Some(path) => Path::new(path),
            None if Path::new(DEFAULT_LEVEL_FILE).exists() => Path::new(DEFAULT_LEVEL_FILE),
            None => &in_project,
        };
        let shown = path.display();
        let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read level {shown}: {e}"))?;
        Level::parse(&text).map_err(|e| format!("level {shown}: {e}"))
    }

    pub fn parse(text: &str) -> Result<Level, String> {
        let root: Value = serde_json::from_str(text).map_err(|e| format!("invalid JSON: {e}"))?;
        let [arena_w, arena_h] = numbers(&root["arena"], "arena")?;
        if !(arena_w > 0.0 && arena_h > 0.0 && arena_w <= 4096.0 && arena_h <= 4096.0) {
            return Err("`arena` must be a size between 0 and 4096 units".into());
        }
        let lives = match &root["lives"] {
            Value::Null => 3,
            v => v.as_f64().filter(|l| *l >= 0.0).ok_or("`lives` must be a number")? as u32,
        };
        let mut level = Level {
            arena: Vec2 { x: arena_w, y: arena_h },
            start: point(&root["start"], "start")?,
            lives,
            walls: Vec::new(),
            lanterns: Vec::new(),
            wardens: Vec::new(),
            gate: rect(&root["gate"], "gate")?,
        };
        for wall in list(&root, "walls")? {
            level.walls.push(rect(wall, "a wall")?);
        }
        for lantern in list(&root, "lanterns")? {
            level.lanterns.push(point(lantern, "a lantern")?);
        }
        for warden in list(&root, "wardens")? {
            let speed = match &warden["speed"] {
                Value::Null => 1.0,
                v => v.as_f64().filter(|s| *s >= 0.0).ok_or("a warden's `speed` must be a number")?,
            };
            let (a, b) = (point(&warden["a"], "a warden's `a`")?, point(&warden["b"], "a warden's `b`")?);
            level.wardens.push(Patrol { a, b, speed });
        }
        Ok(level)
    }
}

/// A missing or null field is an empty list.
pub(crate) fn list<'a>(parent: &'a Value, field: &str) -> Result<&'a [Value], String> {
    match &parent[field] {
        Value::Null => Ok(&[]),
        Value::Array(items) => Ok(items),
        _ => Err(format!("`{field}` must be a list")),
    }
}

fn numbers<const N: usize>(v: &Value, what: &str) -> Result<[f64; N], String> {
    let items = v.as_array().filter(|items| items.len() == N);
    let mut out = [0.0; N];
    for (slot, item) in out.iter_mut().zip(items.ok_or(format!("{what} must be a list of {N} numbers"))?) {
        *slot = item.as_f64().ok_or(format!("{what} must be a list of {N} numbers"))?;
    }
    Ok(out)
}

fn point(v: &Value, what: &str) -> Result<Vec2, String> {
    numbers(v, what).map(|[x, y]| Vec2 { x, y })
}

fn rect(v: &Value, what: &str) -> Result<Rect, String> {
    numbers(v, what).map(|[x, y, w, h]| Rect { x, y, w, h })
}
