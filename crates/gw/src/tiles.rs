//! Reviewable text-map patches. Coordinates start at the upper left.
use gw_tiles::{Change, Editor, Map};
use serde::{Deserialize, Serialize};
use std::{error::Error, fs};
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Patch {
    version: u32,
    size: [u32; 2],
    changes: Vec<Cell>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Cell {
    cell: [u32; 2],
    before: char,
    after: char,
}
type Result<T> = std::result::Result<T, Box<dyn Error>>;
fn read(path: &str) -> Result<Map<char>> {
    Ok(
        Map::parse(&fs::read_to_string(path)?, |_, c| (c != '\r').then_some(c))
            .map_err(|e| format!("{path}: {e:?}"))?,
    )
}
pub fn command(args: &[String]) -> Result<()> {
    let usage = "expected tiles diff BEFORE AFTER or tiles apply|revert MAP PATCH.json";
    let [mode, source, other] = args else {
        return Err(usage.into());
    };
    let map = read(source)?;
    let size = map.size().to_array();
    match mode.as_str() {
        "diff" => {
            let changes = map
                .diff(&read(other)?)?
                .into_iter()
                .map(|c| Cell {
                    cell: c.cell.to_array(),
                    before: c.before,
                    after: c.after,
                })
                .collect();
            println!(
                "{}",
                serde_json::to_string_pretty(&Patch {
                    version: 1,
                    size,
                    changes
                })?
            );
        }
        "apply" | "revert" => {
            let patch: Patch = serde_json::from_slice(&fs::read(other)?)?;
            if patch.version != 1 || patch.size != size {
                return Err("incompatible tile patch".into());
            }
            let mut changes = Vec::with_capacity(patch.changes.len());
            for Cell {
                cell,
                mut before,
                mut after,
            } in patch.changes
            {
                if [before, after].iter().any(|c| matches!(c, '\n' | '\r')) {
                    return Err("line break in tile".into());
                }
                if mode == "revert" {
                    std::mem::swap(&mut before, &mut after)
                }
                changes.push(Change {
                    cell: cell.into(),
                    before,
                    after,
                })
            }
            let mut editor = Editor::new(map, changes.len());
            editor.apply(&changes, |_| Ok(()))?;
            print!("{}", editor.map().text());
        }
        _ => return Err(usage.into()),
    }
    Ok(())
}
