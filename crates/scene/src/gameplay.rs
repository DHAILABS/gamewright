//! Deterministic behaviour components. Signals raised in a callback run next tick.
pub mod abilities;
use crate::world::{ObjectId, World};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, time::Duration};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Target {
    pub id: ObjectId,
    pub path: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Signal<S> {
    pub target: Option<Target>,
    pub value: S,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Event<'a, S> {
    Ready,
    Enabled,
    Disabled,
    Removed,
    Signal(&'a S),
    Timer { key: String, count: u128 },
    Tick(Duration),
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Timer {
    left: Duration,
    repeat: Option<Duration>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Slot<B> {
    owner: Target,
    key: String,
    component: B,
    active: bool,
    ready: bool,
    timers: BTreeMap<String, Timer>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Runtime<B, S> {
    slots: Vec<Slot<B>>,
    pending: Vec<Signal<S>>,
}
impl<B, S> Default for Runtime<B, S> {
    fn default() -> Self {
        Self {
            slots: vec![],
            pending: vec![],
        }
    }
}
pub struct Context<'a, S> {
    pub owner: &'a Target,
    timers: &'a mut BTreeMap<String, Timer>,
    pending: &'a mut Vec<Signal<S>>,
}
impl<S> Context<'_, S> {
    pub fn send(&mut self, target: Option<Target>, value: S) {
        self.pending.push(Signal { target, value })
    }
    pub fn start(&mut self, key: &str, delay: Duration, repeat: bool) -> Result<(), String> {
        if delay.is_zero() || key.is_empty() {
            return Err("expected a positive delay and timer key".into());
        }
        self.timers.insert(
            key.into(),
            Timer {
                left: delay,
                repeat: repeat.then_some(delay),
            },
        );
        Ok(())
    }
    pub fn cancel(&mut self, key: &str) -> bool {
        self.timers.remove(key).is_some()
    }
}
pub trait Behaviour<S, O> {
    fn react(&mut self, event: Event<'_, S>, cx: &mut Context<'_, S>, out: &mut O);
}
impl<B, S> Runtime<B, S> {
    /// Check a restored runtime against its staged scene before activation.
    pub fn validate<T>(&self, world: &World<T>) -> Result<(), String> {
        let mut keys = std::collections::BTreeSet::new();
        for slot in &self.slots {
            let owner = &slot.owner;
            if world.resolve(owner.id).and_then(|h| world.get(h, &owner.path)).is_none()
                || slot.key.is_empty()
                || !keys.insert((owner.id, &owner.path, &slot.key))
                || (slot.active && !slot.ready)
                || slot.timers.iter().any(|(key, t)| key.is_empty() || t.left.is_zero()
                    || t.repeat.is_some_and(|period| period < t.left))
            {
                return Err(format!("invalid saved behaviour {}", slot.key));
            }
        }
        Ok(())
    }
    pub fn attach<T>(
        &mut self,
        world: &World<T>,
        owner: Target,
        key: &str,
        component: B,
    ) -> Result<(), String> {
        if key.is_empty()
            || self.get(&owner, key).is_some()
            || world
                .resolve(owner.id)
                .and_then(|h| world.get(h, &owner.path))
                .is_none()
        {
            return Err("invalid target or duplicate component".into());
        }
        self.slots.push(Slot {
            owner,
            key: key.into(),
            component,
            active: false,
            ready: false,
            timers: BTreeMap::new(),
        });
        Ok(())
    }
    pub fn get(&self, owner: &Target, key: &str) -> Option<&B> {
        self.slots
            .iter()
            .find(|s| s.owner == *owner && s.key == key)
            .map(|s| &s.component)
    }
    pub fn send(&mut self, target: Option<Target>, value: S) {
        self.pending.push(Signal { target, value })
    }
    /// Evaluate against a consistent hierarchy. Games apply output commands after dispatch.
    pub fn step<T, O>(&mut self, world: &World<T>, dt: Duration, out: &mut O)
    where
        B: Behaviour<S, O>,
    {
        let incoming = std::mem::take(&mut self.pending);
        self.slots.retain_mut(|slot| {
            let node = world
                .resolve(slot.owner.id)
                .and_then(|h| world.get(h, &slot.owner.path));
            let mut cx = Context {
                owner: &slot.owner,
                timers: &mut slot.timers,
                pending: &mut self.pending,
            };
            let active = node.is_some_and(|n| n.active());
            if !active && slot.active {
                slot.component.react(Event::Disabled, &mut cx, out);
            }
            if node.is_none() {
                slot.component.react(Event::Removed, &mut cx, out);
                return false;
            }
            let was = std::mem::replace(&mut slot.active, active);
            if !active {
                return true;
            }
            if !slot.ready {
                slot.ready = true;
                slot.component.react(Event::Ready, &mut cx, out);
            }
            if !was {
                slot.component.react(Event::Enabled, &mut cx, out);
            }
            for sig in &incoming {
                if sig.target.as_ref().is_none_or(|t| t == &slot.owner) {
                    slot.component
                        .react(Event::Signal(&sig.value), &mut cx, out);
                }
            }
            let mut due = vec![];
            cx.timers.retain(|key, t| {
                if dt < t.left {
                    t.left -= dt;
                    return true;
                }
                let elapsed = (dt - t.left).as_nanos();
                if let Some(period) = t.repeat.filter(|v| !v.is_zero()) {
                    let ns = period.as_nanos();
                    let rem = ns - elapsed % ns;
                    t.left =
                        Duration::new((rem / 1_000_000_000) as u64, (rem % 1_000_000_000) as u32);
                    due.push((key.clone(), 1 + elapsed / ns));
                    true
                } else {
                    due.push((key.clone(), 1));
                    false
                }
            });
            for (key, count) in due {
                slot.component
                    .react(Event::Timer { key, count }, &mut cx, out)
            }
            slot.component.react(Event::Tick(dt), &mut cx, out);
            true
        });
    }
}
/// Reusable one-shot or repeating signal source. Reacts only to its own timer.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Pulse<S> {
    pub period: Duration,
    pub repeat: bool,
    pub signal: S,
    pub target: Option<Target>,
}
impl<S: Clone, O> Behaviour<S, O> for Pulse<S> {
    fn react(&mut self, e: Event<'_, S>, cx: &mut Context<'_, S>, _: &mut O) {
        match e {
            Event::Ready => {
                let _ = cx.start("pulse", self.period, self.repeat);
            }
            Event::Timer { .. } => cx.send(self.target.clone(), self.signal.clone()),
            _ => {}
        }
    }
}
