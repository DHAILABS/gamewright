//! Group a whole running scene at one tick boundary for gamewright::save.
use super::{
    Components, Snapshot, World,
    timeline::{Bookmark, Player, Timeline},
};
use anyhow::{Context, Result};
use gw_scene::gameplay::Runtime;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub struct Session<B, S, G, P> {
    pub world: World,
    pub behaviours: Runtime<B, S>,
    pub players: BTreeMap<String, Player>,
    pub game: G,
    pub physics: P,
}
/// Game and physics remain typed so the game can choose a solver and inventory.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Save<B, S, G, P> {
    pub scene: Snapshot<Components>,
    pub behaviours: Runtime<B, S>,
    pub players: BTreeMap<String, Bookmark>,
    pub game: G,
    pub physics: P,
}
impl<B: Clone, S: Clone, G: Clone, P> Session<B, S, G, P> {
    pub fn capture<Q>(&self, snapshot: impl FnOnce(&P) -> Result<Q>) -> Result<Save<B, S, G, Q>> {
        let players = self
            .players
            .iter()
            .map(|(name, p)| Ok((name.clone(), p.bookmark(&self.world)?)))
            .collect::<Result<_>>()?;
        Ok(Save {
            scene: self.world.graph().snapshot(),
            players,
            behaviours: self.behaviours.clone(),
            game: self.game.clone(),
            physics: snapshot(&self.physics)?,
        })
    }
}
impl<B, S, G, Q> Save<B, S, G, Q> {
    /// Use a fresh world and local assets. Return the whole replacement only
    /// after validating behaviour targets, animation bindings and game data.
    pub fn stage<P>(
        self,
        mut world: World,
        timelines: &BTreeMap<String, Timeline>,
        restore: impl FnOnce(Q, &G, &World) -> Result<P>,
    ) -> Result<Session<B, S, G, P>> {
        world.restore(self.scene)?;
        self.behaviours
            .validate(world.graph())
            .map_err(anyhow::Error::msg)?;
        let mut players = BTreeMap::new();
        for (name, bookmark) in self.players {
            let timeline = timelines
                .get(&name)
                .with_context(|| format!("missing timeline {name}"))?;
            players.insert(name, timeline.resume(&mut world, bookmark)?);
        }
        let physics = restore(self.physics, &self.game, &world)?;
        Ok(Session {
            world,
            players,
            behaviours: self.behaviours,
            game: self.game,
            physics,
        })
    }
}
