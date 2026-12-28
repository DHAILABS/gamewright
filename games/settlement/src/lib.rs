//! A small logistics experiment. One tick is one simulated minute.
//! These example quantities are independent of any production save or game.
use gamewright::Game;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    SetCarriers { count: u16 },
    AddWood { units: u16 },
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    Delivered { units: u32 },
    Supplied,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Supplied,
    MissingStock,
    NoCarriers,
    Delivering,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Site {
    pub stock: u32,
    pub delivered: u32,
    pub needed: u32,
    pub carriers: u16,
    pub status: Status,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settlement {
    stock: u32,
    required: u32,
    carriers: u16,
    #[serde(skip)]
    delivered: u32,
}

impl Game for Settlement {
    type Command = Command;
    type Event = Event;
    type Observation = Site;

    fn apply(&mut self, command: &Command) {
        match *command {
            Command::SetCarriers { count } => self.carriers = count,
            Command::AddWood { units } => self.stock = self.stock.saturating_add(units.into()),
        }
    }

    fn step(&mut self, emit: &mut dyn FnMut(Event)) {
        let units = (self.required - self.delivered)
            .min(self.stock)
            .min(u32::from(self.carriers));
        if units == 0 {
            return;
        }
        self.stock -= units;
        self.delivered += units;
        emit(Event::Delivered { units });
        if self.delivered == self.required {
            emit(Event::Supplied);
        }
    }

    fn observe(&self) -> Site {
        let needed = self.required - self.delivered;
        let status = if needed == 0 {
            Status::Supplied
        } else if self.stock == 0 {
            Status::MissingStock
        } else if self.carriers == 0 {
            Status::NoCarriers
        } else {
            Status::Delivering
        };
        Site {
            stock: self.stock,
            delivered: self.delivered,
            needed,
            carriers: self.carriers,
            status,
        }
    }
}
