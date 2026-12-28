//! Interruptible interaction, resource leases and conversation state.
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
pub type Id = u32;
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Offer {
    pub to: Id,
    pub until: u64,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Prop {
    owner: Option<Id>,
    offer: Option<Offer>,
    pub at: Vec3,
    pub velocity: Vec3,
}
impl Prop {
    pub fn owner(&self) -> Option<Id> {
        self.owner
    }
    pub fn pending(&self) -> Option<Offer> {
        self.offer
    }
    pub fn pickup(&mut self, id: Id, hand: Vec3) -> bool {
        if self.owner.is_some() || !hand.is_finite() || hand.distance(self.at) > 0.035 {
            return false;
        }
        self.owner = Some(id);
        self.velocity = Vec3::ZERO;
        self.at = hand;
        true
    }
    pub fn offer(&mut self, from: Id, to: Id, until: u64) -> bool {
        if self.owner != Some(from) || self.offer.is_some() || from == to {
            return false;
        }
        self.offer = Some(Offer { to, until });
        true
    }
    pub fn cancel(&mut self, id: Id) {
        if self.owner == Some(id) || self.offer.is_some_and(|o| o.to == id) {
            self.offer = None;
        }
    }
    pub fn follow(&mut self, id: Id, hand: Vec3) -> bool {
        if self.owner != Some(id) || !hand.is_finite() {
            return false;
        }
        self.at = hand;
        true
    }
    pub fn take(&mut self, id: Id, hand: Vec3, now: u64) -> bool {
        if !hand.is_finite()
            || self.at.distance(hand) > 0.015
            || !self.offer.is_some_and(|o| o.to == id && o.until >= now)
        {
            return false;
        }
        self.owner = Some(id);
        self.offer = None;
        self.at = hand;
        true
    }
    pub fn release(&mut self, id: Id, velocity: Vec3) -> bool {
        if self.owner != Some(id) || !velocity.is_finite() {
            return false;
        }
        self.owner = None;
        self.offer = None;
        self.velocity = velocity;
        true
    }
    pub fn tick(&mut self, now: u64, dt: f32, floor: f32) {
        if self.offer.is_some_and(|o| o.until < now) {
            self.offer = None
        }
        if self.owner.is_some() || !(0.0..=0.1).contains(&dt) || !floor.is_finite() {
            return;
        }
        self.velocity.y -= 9.81 * dt;
        self.at += self.velocity * dt;
        if self.at.y <= floor {
            self.at.y = floor;
            self.velocity.y = if self.velocity.y < -0.8 {
                -self.velocity.y * 0.18
            } else {
                0.
            };
            self.velocity *= (-8. * dt).exp();
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Task {
    Work(Id),
    Listen(Id),
    Watch(Vec3),
    Rest,
    Seek(Id),
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mind {
    pub duty: Task,
    pub current: Task,
    pub until: u64,
    pub last_event: Option<(u64, Vec3)>,
    pub affinity: BTreeMap<Id, i16>,
    pub since: u64,
}
impl Mind {
    pub fn new(job: Task) -> Self {
        Self {
            duty: job,
            current: job,
            until: 0,
            last_event: None,
            affinity: BTreeMap::new(),
            since: 0,
        }
    }
    pub fn remember(&mut self, who: Id, change: i16) {
        let n = self.affinity.entry(who).or_default();
        *n = n.saturating_add(change).clamp(-100, 100);
    }
    pub fn interrupt(&mut self, now: u64, task: Task, ticks: u64) {
        self.current = task;
        self.until = now.saturating_add(ticks);
        self.since = now;
    }
    /// Repeated or out-of-order news cannot renew a distraction indefinitely.
    pub fn hear(&mut self, position: Vec3, event: Vec3, tick: u64, now: u64, radius: f32) -> bool {
        if now < tick
            || now - tick > 180
            || !position.is_finite()
            || !event.is_finite()
            || !radius.is_finite()
            || position.distance(event) > radius
            || self.last_event.is_some_and(|(at, _)| at >= tick)
        {
            return false;
        }
        self.last_event = Some((tick, event));
        self.interrupt(now, Task::Watch(event), 120);
        true
    }
}
/// Stable ID ordering resolves simultaneous claims. Work destinations are
/// exclusive. A blocked worker yields its station and retries after a delay.
#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Jobs {
    pub residents: BTreeMap<Id, Mind>,
    claims: BTreeMap<Id, Id>,
}
impl Jobs {
    pub fn holder(&self, station: Id) -> Option<Id> {
        self.claims.get(&station).copied()
    }
    pub fn step(&mut self, now: u64, mut accessible: impl FnMut(Id, Id) -> bool) {
        self.claims.retain(|&slot, who| {
            self.residents.get(who).is_some_and(|m| {
                m.current == Task::Work(slot) && m.duty == m.current && accessible(*who, slot)
            })
        });
        for (&id, m) in &mut self.residents {
            if now < m.until {
                continue;
            }
            let task = if let Task::Work(slot) = m.duty {
                if accessible(id, slot) && *self.claims.entry(slot).or_insert(id) == id {
                    m.duty
                } else if m.current == Task::Seek(slot) && now.saturating_sub(m.since) > 300 {
                    m.until = now.saturating_add(120);
                    Task::Rest
                } else {
                    Task::Seek(slot)
                }
            } else {
                m.duty
            };
            if task != m.current {
                m.since = now;
                m.current = task;
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Line {
    pub speaker: Id,
    pub voice: Id,
    pub duration: u32,
    pub next: [Option<Id>; 2],
}
#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Conversation {
    line: Option<Id>,
    elapsed: u32,
    pub generation: u64,
    waiting: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    Started(Id),
    Ended,
    Waiting,
    Playing,
}
impl Conversation {
    pub fn line(&self) -> Option<Id> {
        self.line
    }
    pub fn elapsed(&self) -> u32 {
        self.elapsed
    }
    pub fn waiting(&self) -> bool {
        self.waiting
    }
    pub fn start(&mut self, lines: &[Line], id: Id) -> Option<Change> {
        if lines.get(id as usize)?.duration == 0 {
            return None;
        }
        self.elapsed = 0;
        self.line = Some(id);
        self.waiting = false;
        self.generation = self.generation.wrapping_add(1);
        Some(Change::Started(id))
    }
    pub fn stop(&mut self) -> Change {
        self.line = None;
        self.elapsed = 0;
        self.waiting = false;
        self.generation = self.generation.wrapping_add(1);
        Change::Ended
    }
    /// Consume one tick at a time. Commands tagged with an expired generation
    /// are ignored after a skip or when a different conversation takes over.
    pub fn advance(&mut self, lines: &[Line], choice: Option<(u64, bool)>) -> Option<Change> {
        let l = lines.get(self.line? as usize)?;
        self.elapsed = self.elapsed.saturating_add(1).min(l.duration);
        if self.elapsed < l.duration {
            return Some(Change::Playing);
        }
        let branch = if l.next[1].is_some() {
            if let Some((_, answer)) = choice.filter(|(g, _)| *g == self.generation) {
                usize::from(answer)
            } else {
                self.waiting = true;
                return Some(Change::Waiting);
            }
        } else {
            0
        };
        match l.next[branch] {
            Some(id) => self.start(lines, id),
            None => Some(self.stop()),
        }
    }
}
