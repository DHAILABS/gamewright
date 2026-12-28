//! Reusable content and its bindings to individual world objects.
use crate::world::{Kind, Object};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    pub definitions: BTreeMap<String, Definition>,
    pub bindings: BTreeMap<String, String>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Definition {
    Item {
        name: String,
        description: String,
        category: String,
        rarity: String,
        value: u32,
        pickup: String,
        tint: [u8; 3],
    },
    Enemy {
        name: String,
        description: String,
        health: u16,
        damage: u16,
        drop: String,
        defeat: String,
        tint: [u8; 3],
    },
}

impl Catalog {
    pub fn is_empty(&self) -> bool {
        self.definitions.is_empty() && self.bindings.is_empty()
    }
    pub fn get(&self, object: &str) -> Option<&Definition> {
        self.definitions.get(self.bindings.get(object)?)
    }
    pub(crate) fn validate(&self, objects: &BTreeMap<String, Object>) -> Result<()> {
        for (id, def) in &self.definitions {
            ensure!(
                !id.is_empty() && !objects.contains_key(id) && id != "@spawn",
                "Invalid catalog ID {id}"
            );
            match def {
                Definition::Item { name, .. } => ensure!(!name.trim().is_empty(), "Name item {id}"),
                Definition::Enemy {
                    name, health, drop, ..
                } => {
                    ensure!(
                        !name.trim().is_empty() && *health > 0,
                        "Check name and health on {id}"
                    );
                    ensure!(
                        drop.is_empty()
                            || matches!(self.definitions.get(drop), Some(Definition::Item { .. })),
                        "Invalid item drop on {id}"
                    );
                }
            }
        }
        // Runtime objects also carry the resolved fields for rendering and legacy tools.
        for (object, id) in &self.bindings {
            let valid = match (objects.get(object), self.definitions.get(id)) {
                (Some(o), Some(Definition::Item { tint, pickup, .. })) => {
                    o.kind == Kind::Item && o.color == *tint && o.line == *pickup
                }
                (
                    Some(o),
                    Some(Definition::Enemy {
                        tint,
                        defeat,
                        health,
                        ..
                    }),
                ) => {
                    o.kind == Kind::Foe && o.color == *tint && o.line == *defeat && o.hp == *health
                }
                _ => false,
            };
            ensure!(
                valid,
                "Check catalog binding {object} to {id} and its resolved fields"
            );
        }
        Ok(())
    }

    /// Each completed pickup or enemy awards its item once per placement.
    pub fn inventory<'a>(&'a self, completed: &BTreeSet<String>) -> BTreeMap<&'a str, usize> {
        let mut counts = BTreeMap::new();
        for key in completed {
            let item = match self.get(key) {
                Some(Definition::Item { .. }) => self.bindings[key].as_str(),
                Some(Definition::Enemy { drop, .. }) if !drop.is_empty() => drop,
                _ => continue,
            };
            *counts.entry(item).or_default() += 1;
        }
        counts
    }
}
