//! Tick-driven hierarchical gameplay. Signals bubble from leaf to parent.
//! Effects refresh their duration on application and stack to a specified cap.
use super::{Behaviour, Context, Event, Target};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, time::Duration};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Status {
    pub name: String,
    pub duration: Duration,
    pub max_stacks: u16,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Ability {
    pub cost: u32,
    pub cooldown: Duration,
    pub blocked_by: Vec<String>,
    pub apply: Vec<Status>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Active {
    left: Duration,
    stacks: u16,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Actor {
    state: String,
    resource: u32,
    transitions: BTreeMap<String, BTreeMap<String, String>>,
    abilities: BTreeMap<String, Ability>,
    cooldowns: BTreeMap<String, Duration>,
    effects: BTreeMap<String, Active>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    Signal(String),
    Cast(String),
    Refill(u32),
    Dispel(String),
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Change {
    Leave(String),
    Enter(String),
    Cast(String),
    Rejected(String),
    Applied(String, u16),
    Expired(String),
}
fn valid(s: &str) -> bool {
    s.len() <= 512
        && s.split('/').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        })
}
impl Actor {
    pub fn new(initial: &str, resource: u32) -> Result<Self, &'static str> {
        if !valid(initial) {
            return Err("invalid initial state");
        }
        Ok(Self {
            state: initial.into(),
            resource,
            transitions: BTreeMap::new(),
            abilities: BTreeMap::new(),
            cooldowns: BTreeMap::new(),
            effects: BTreeMap::new(),
        })
    }
    pub fn on(&mut self, state: &str, event: &str, to: &str) -> Result<(), &'static str> {
        if !valid(state) || !valid(event) || !valid(to) {
            return Err("invalid transition");
        }
        let row = self.transitions.entry(state.into()).or_default();
        if row.contains_key(event) {
            return Err("duplicate transition");
        }
        row.insert(event.into(), to.into());
        Ok(())
    }
    pub fn teach(&mut self, name: &str, ability: Ability) -> Result<(), &'static str> {
        if !valid(name)
            || self.abilities.contains_key(name)
            || ability.blocked_by.iter().any(|s| !valid(s))
            || ability
                .apply
                .iter()
                .any(|s| !valid(&s.name) || s.max_stacks == 0 || s.duration.is_zero())
        {
            return Err("invalid or duplicate ability");
        }
        self.abilities.insert(name.to_owned(), ability);
        Ok(())
    }
    pub fn state(&self) -> &str {
        &self.state
    }
    pub fn resource(&self) -> u32 {
        self.resource
    }
    pub fn stacks(&self, name: &str) -> u16 {
        self.effects.get(name).map_or(0, |a| a.stacks)
    }
    pub fn cooldown(&self, name: &str) -> Duration {
        self.cooldowns.get(name).copied().unwrap_or_default()
    }
    fn signal(&mut self, event: &str, emit: &mut impl FnMut(Change)) {
        let mut source = self.state.as_str();
        let to = loop {
            if let Some(to) = self.transitions.get(source).and_then(|m| m.get(event)) {
                break to;
            }
            let Some((parent, _)) = source.rsplit_once('/') else {
                return;
            };
            source = parent;
        };
        let old: Vec<_> = self.state.split('/').collect();
        let new: Vec<_> = to.split('/').collect();
        let common = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        for i in (common..old.len()).rev() {
            emit(Change::Leave(old[..=i].join("/")));
        }
        for i in common..new.len() {
            emit(Change::Enter(new[..=i].join("/")));
        }
        self.state = to.clone();
    }
    pub fn apply(&mut self, cmd: &Command, mut emit: impl FnMut(Change)) {
        match cmd {
            Command::Signal(name) => self.signal(name, &mut emit),
            Command::Refill(n) => self.resource = self.resource.saturating_add(*n),
            Command::Dispel(name) => {
                if self.effects.remove(name).is_some() {
                    emit(Change::Expired(name.clone()));
                }
            }
            Command::Cast(name) => {
                let Some(a) = self.abilities.get(name).filter(|a| {
                    a.cost <= self.resource
                        && !self.cooldowns.contains_key(name)
                        && !a.blocked_by.iter().any(|k| self.effects.contains_key(k))
                }) else {
                    emit(Change::Rejected(name.clone()));
                    return;
                };
                self.resource -= a.cost;
                if !a.cooldown.is_zero() {
                    self.cooldowns.insert(name.clone(), a.cooldown);
                }
                emit(Change::Cast(name.clone()));
                for effect in &a.apply {
                    let stacks = self
                        .stacks(&effect.name)
                        .saturating_add(1)
                        .min(effect.max_stacks);
                    self.effects.insert(
                        effect.name.clone(),
                        Active {
                            left: effect.duration,
                            stacks,
                        },
                    );
                    emit(Change::Applied(effect.name.clone(), stacks));
                }
                self.signal(name, &mut emit);
            }
        }
    }
    pub fn advance(&mut self, dt: Duration, mut emit: impl FnMut(Change)) {
        self.cooldowns.retain(|_, v| {
            *v = v.saturating_sub(dt);
            !v.is_zero()
        });
        self.effects.retain(|name, a| {
            a.left = a.left.saturating_sub(dt);
            if a.left.is_zero() {
                emit(Change::Expired(name.clone()));
                false
            } else {
                true
            }
        });
    }
}
impl Behaviour<Command, Vec<(Target, Change)>> for Actor {
    fn react(
        &mut self,
        event: Event<'_, Command>,
        cx: &mut Context<'_, Command>,
        out: &mut Vec<(Target, Change)>,
    ) {
        let emit = |change| out.push((cx.owner.clone(), change));
        match event {
            Event::Signal(cmd) => self.apply(cmd, emit),
            Event::Tick(dt) => self.advance(dt, emit),
            _ => {}
        }
    }
}
