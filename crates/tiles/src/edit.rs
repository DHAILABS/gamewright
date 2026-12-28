//! Reversible, bounded edits. A brush can touch a cell more than once.
//! The validator sees the entire candidate, including linked spawn changes.
use super::*;
use std::collections::{BTreeMap, VecDeque};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change<T> {
    pub cell: UVec2,
    pub before: T,
    pub after: T,
}
pub struct Editor<T> {
    map: Map<T>,
    undo: VecDeque<Vec<Change<T>>>,
    redo: Vec<Vec<Change<T>>>,
    budget: usize,
    used: usize,
}
impl<T: Clone + Eq> Editor<T> {
    pub fn new(map: Map<T>, max_cells: usize) -> Self {
        Self {
            map,
            undo: VecDeque::new(),
            redo: vec![],
            budget: max_cells,
            used: 0,
        }
    }
    pub fn map(&self) -> &Map<T> {
        &self.map
    }
    pub fn latest(&self) -> Option<&[Change<T>]> {
        self.undo.back().map(Vec::as_slice)
    }
    pub fn counts(&self) -> (usize, usize) {
        (self.undo.len(), self.redo.len())
    }
    /// Last assignment wins. A rejected or empty edit keeps redo history.
    pub fn paint<R>(
        &mut self,
        cells: impl IntoIterator<Item = (UVec2, T)>,
        validate: impl FnOnce(&Map<T>) -> Result<R, String>,
    ) -> Result<R, String> {
        let mut patch = BTreeMap::new();
        for (cell, after) in cells {
            let index = self
                .map
                .index(cell)
                .ok_or_else(|| format!("outside map at {cell}"))?;
            if after == self.map.cells[index] {
                patch.remove(&index);
            } else {
                patch.insert(
                    index,
                    Change {
                        cell,
                        before: self.map.cells[index].clone(),
                        after,
                    },
                );
                if patch.len() > self.budget {
                    return Err("stroke exceeds history budget".into());
                }
            }
        }
        if patch.is_empty() {
            return validate(&self.map);
        }
        let changes = patch.into_values().collect::<Vec<_>>();
        for c in &changes {
            self.map.set(c.cell, c.after.clone());
        }
        let result = match validate(&self.map) {
            Ok(value) => value,
            Err(reason) => {
                for c in &changes {
                    self.map.set(c.cell, c.before.clone());
                }
                return Err(reason);
            }
        };
        self.redo.clear();
        while self.used > self.budget - changes.len() {
            self.used -= self.undo.pop_front().unwrap().len();
        }
        self.used += changes.len();
        self.undo.push_back(changes);
        Ok(result)
    }
    pub fn undo(&mut self) -> bool {
        let Some(changes) = self.undo.pop_back() else {
            return false;
        };
        self.used -= changes.len();
        for c in &changes {
            self.map.set(c.cell, c.before.clone());
        }
        self.redo.push(changes);
        true
    }
    pub fn redo(&mut self) -> bool {
        let Some(changes) = self.redo.pop() else {
            return false;
        };
        self.used += changes.len();
        for c in &changes {
            self.map.set(c.cell, c.after.clone());
        }
        self.undo.push_back(changes);
        true
    }
}
impl Map<char> {
    pub fn text(&self) -> String {
        let mut out = String::with_capacity(self.cells.len() + self.size.y as usize);
        for row in self.cells.chunks_exact(self.size.x as usize) {
            out.extend(row);
            out.push('\n');
        }
        out
    }
}
#[test]
fn group_rollback_history_and_branching() {
    use glam::uvec2;
    let mut e = Editor::new(Map::parse("é.a\nbcd", |_, v| Some(v)).unwrap(), 3);
    let (a, b, c) = (uvec2(0, 0), uvec2(1, 0), uvec2(2, 0));
    let accept = |_: &Map<char>| Ok(());
    e.paint([(a, '?'), (a, 'x'), (b, '#')], accept).unwrap();
    assert_eq!(e.latest().unwrap().len(), 2);
    assert_eq!(e.map().text(), "x#a\nbcd\n");
    assert!(e.undo());
    assert_eq!(e.map().text(), "é.a\nbcd\n");
    assert!(e.paint([(a, '!'), (uvec2(3, 1), '!')], accept).is_err());
    assert!(
        e.paint([(b, 'x'), (a, 'x')], |m| {
            assert_eq!(m.text(), "xxa\nbcd\n");
            Err::<(), _>("blocked".into())
        })
        .is_err()
    );
    assert_eq!(e.map().text(), "é.a\nbcd\n");
    e.paint([(a, 'x'), (a, 'é')], accept).unwrap();
    assert_eq!(e.counts(), (0, 1));
    assert!(e.redo());
    e.paint([(c, 'x'), (a, '!')], accept).unwrap();
    assert_eq!(e.counts(), (1, 0));
    assert!(e.undo());
    assert_eq!(e.map().text(), "x#a\nbcd\n");
    assert!(!e.undo());
    e.paint([(c, '?')], accept).unwrap();
    assert!(!e.redo());
}

impl<T: Clone + Eq> Map<T> {
    /// Emit one row-major change per cell. A resize needs a new map.
    pub fn diff(&self, other: &Self) -> Result<Vec<Change<T>>, String> {
        if self.size != other.size {
            return Err("map dimensions changed".into());
        }
        let mut changed = vec![];
        let w = self.size.x;
        for (i, (a, b)) in self.cells.iter().zip(&other.cells).enumerate() {
            if a != b {
                changed.push(Change {
                    cell: UVec2::new(i as u32 % w, i as u32 / w),
                    before: a.clone(),
                    after: b.clone(),
                });
            }
        }
        Ok(changed)
    }
}
impl<T: Clone + Eq> Editor<T> {
    /// Compare each prior value before applying the whole patch. Unrelated
    /// local edits survive. A duplicate cell is ambiguous and is rejected.
    pub fn apply<R>(
        &mut self,
        patch: &[Change<T>],
        validate: impl FnOnce(&Map<T>) -> Result<R, String>,
    ) -> Result<R, String> {
        let mut visited = std::collections::BTreeSet::new();
        for c in patch {
            if !visited.insert(c.cell.to_array()) {
                return Err(format!("duplicate cell {}", c.cell));
            }
            if self.map.get(c.cell) != Some(&c.before) {
                return Err(format!("stale or missing cell {}", c.cell));
            }
        }
        self.paint(patch.iter().map(|c| (c.cell, c.after.clone())), validate)
    }
}
#[test]
fn patch_requires_prior_values_and_keeps_independent_edits() {
    let grid = |s| Map::parse(s, |_, v| Some(v)).unwrap();
    let changes = grid("abc").diff(&grid("βb!")).unwrap();
    let mut editor = Editor::new(grid("azc"), 3);
    let accept = |_: &Map<char>| Ok(());
    let repeated = vec![changes[0].clone(); 2];
    assert!(editor.apply(&repeated, accept).is_err());
    editor.apply(&changes, accept).unwrap();
    assert_eq!(editor.map().text(), "βz!\n");
    assert!(editor.apply(&changes, accept).is_err());
    assert!(editor.undo());
    assert_eq!(editor.map().text(), "azc\n");
    assert!(grid("a").diff(&grid("ab")).is_err());
}
