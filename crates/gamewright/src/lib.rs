//! A statically linked simulation. A recorded command is applied before
//! the tick it names. Equal-time commands retain their input order.
pub mod actions;
pub mod clock;
pub mod diagnostics;
pub mod playback;
pub mod save;
pub mod tuning;
use serde::{Deserialize, Serialize};

pub trait Game {
    type Command;
    type Event;
    type Observation;
    fn apply(&mut self, command: &Self::Command);
    fn step(&mut self, emit: &mut dyn FnMut(Self::Event));
    fn observe(&self) -> Self::Observation;
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input<C> {
    pub tick: u64,
    pub command: C,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Record<E> {
    pub tick: u64,
    pub event: E,
}

pub struct Run<'a, G: Game> {
    game: G,
    tick: u64,
    pending: &'a [Input<G::Command>],
}

impl<'a, G: Game> Run<'a, G> {
    pub fn new(game: G, inputs: &'a [Input<G::Command>]) -> Result<Self, &'static str> {
        if !inputs.is_sorted_by_key(|i| i.tick) || inputs.first().is_some_and(|i| i.tick == 0) {
            return Err("ticks must be positive and in ascending order");
        }
        Ok(Self {
            game,
            tick: 0,
            pending: inputs,
        })
    }

    pub fn advance(
        &mut self,
        through: u64,
        mut emit: impl FnMut(Record<G::Event>),
    ) -> Result<(), &'static str> {
        if through < self.tick {
            return Err("cannot go backwards. Replay from the initial state");
        }
        while self.tick < through {
            self.tick += 1;
            while let Some((input, rest)) = self.pending.split_first() {
                if input.tick != self.tick {
                    break;
                }
                self.game.apply(&input.command);
                self.pending = rest;
            }
            let tick = self.tick;
            self.game.step(&mut |event| emit(Record { tick, event }));
        }
        Ok(())
    }

    pub fn observe(&self) -> G::Observation {
        self.game.observe()
    }
}
pub mod loading;
pub mod script;
