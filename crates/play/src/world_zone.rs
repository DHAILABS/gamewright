//! Portable game content. Motion, rendering, streaming and physics tuning belong
//! to the host world. Object IDs and prerequisites survive a round trip.
use crate::world::{Object, World};
use anyhow::{Result, ensure};
use glam::DVec2;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Zone {
    pub version: u32,
    pub title: String,
    pub spawn: DVec2,
    pub finish: String,
    #[serde(default, skip_serializing_if = "crate::catalog::Catalog::is_empty")]
    pub catalog: crate::catalog::Catalog,
    pub objects: BTreeMap<String, Object>,
}

impl World {
    pub fn zone(&self) -> Zone {
        Zone {
            version: 1,
            title: self.title.clone(),
            spawn: self.spawn,
            finish: self.finish.clone(),
            objects: self.objects.clone(),
            catalog: self.catalog.clone(),
        }
    }

    /// Compose a candidate, then use Game::load to validate it against assets,
    /// movement and saved state before swapping it into a running game.
    pub fn with_zone(mut self, zone: Zone) -> Result<Self> {
        ensure!(
            zone.version == 1,
            "Unsupported zone version {}",
            zone.version
        );
        self.title = zone.title;
        self.spawn = zone.spawn;
        self.finish = zone.finish;
        self.objects = zone.objects;
        self.catalog = zone.catalog;
        Ok(self)
    }
}
