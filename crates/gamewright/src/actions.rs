//! Device-independent digital actions. Games provide their own typed controls,
//! actions and active context. Feed physical transitions before modal dispatch.
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge<A> {
    Pressed(A),
    Released(A),
}

/// Each context owns its controls. Several controls may drive the same action.
/// Switching contexts, rebinding a held control or losing focus releases actions.
/// System key repeats never count as a new press.
pub struct Actions<C, K, A> {
    context: C,
    bindings: BTreeMap<(C, K), A>,
    down: BTreeSet<K>,
    active: BTreeMap<A, usize>,
    edges: Vec<Edge<A>>,
}

impl<C: Ord + Copy, K: Ord + Copy, A: Ord + Copy> Actions<C, K, A> {
    pub fn new(context: C) -> Self {
        Self {
            context,
            bindings: BTreeMap::new(),
            down: BTreeSet::new(),
            active: BTreeMap::new(),
            edges: Vec::new(),
        }
    }
    pub fn bindings(&self) -> impl Iterator<Item = (C, K, A)> + '_ {
        self.bindings.iter().map(|(&(c, k), &a)| (c, k, a))
    }
    pub fn bind(&mut self, context: C, key: K, action: A) -> Option<A> {
        if self.bindings.get(&(context, key)) == Some(&action) {
            return Some(action);
        }
        let old = self.unbind(context, key);
        self.bindings.insert((context, key), action);
        old
    }
    pub fn unbind(&mut self, context: C, key: K) -> Option<A> {
        if context == self.context {
            self.release(key);
        }
        self.bindings.remove(&(context, key))
    }
    pub fn set_context(&mut self, context: C) {
        if self.context != context {
            self.clear();
            self.context = context;
        }
    }
    pub fn held(&self, action: A) -> bool {
        self.active.contains_key(&action)
    }
    pub fn axis(&self, negative: A, positive: A) -> f32 {
        (self.held(positive) as i8 - self.held(negative) as i8) as f32
    }
    pub fn press(&mut self, key: K, repeat: bool) {
        if repeat {
            return;
        }
        if let Some(&action) = self.bindings.get(&(self.context, key)) {
            if !self.down.insert(key) {
                return;
            }
            let count = self.active.entry(action).or_default();
            if *count == 0 {
                self.edges.push(Edge::Pressed(action))
            }
            *count += 1;
        }
    }
    pub fn release(&mut self, key: K) {
        if !self.down.remove(&key) {
            return;
        }
        let action = self.bindings[&(self.context, key)];
        let count = self
            .active
            .get_mut(&action)
            .expect("binding lost its action");
        *count -= 1;
        if *count == 0 {
            self.active.remove(&action);
            self.edges.push(Edge::Released(action));
        }
    }
    pub fn clear(&mut self) {
        self.edges
            .extend(self.active.keys().copied().map(Edge::Released));
        self.down.clear();
        self.active.clear();
    }
    /// Drain once per simulation tick. Short taps preserve both transitions.
    pub fn drain(&mut self) -> impl Iterator<Item = Edge<A>> + '_ {
        self.edges.drain(..)
    }
}

#[cfg(test)]
mod tests {
    use super::{Actions, Edge::*};
    #[test]
    fn modal_and_focus_never_restore_held_actions_from_repeat() {
        let mut a = Actions::new("walk");
        a.bind("walk", 'w', "forward");
        a.bind("menu", 'w', "up");
        a.press('w', false);
        a.press('w', true);
        a.set_context("menu");
        a.press('w', true);
        assert!(!a.held("up"));
        a.release('w');
        a.press('w', false);
        a.clear();
        a.set_context("walk");
        a.press('w', true);
        assert!(!a.held("forward"));
        assert_eq!(
            a.drain().collect::<Vec<_>>(),
            [
                Pressed("forward"),
                Released("forward"),
                Pressed("up"),
                Released("up")
            ]
        );
        assert_eq!(a.drain().count(), 0);
    }
    #[test]
    fn rebinding_one_of_two_devices_does_not_cancel_the_other() {
        let mut a = Actions::new(0);
        a.bind(0, "keyboard", "jump");
        a.bind(0, "pad", "jump");
        a.press("keyboard", false);
        a.press("pad", false);
        assert_eq!(a.bind(0, "keyboard", "duck"), Some("jump"));
        assert!(a.held("jump") && !a.held("duck"));
        a.release("pad");
        a.press("keyboard", false);
        a.unbind(0, "keyboard");
        assert_eq!(
            a.drain().collect::<Vec<_>>(),
            [
                Pressed("jump"),
                Released("jump"),
                Pressed("duck"),
                Released("duck")
            ]
        );
    }
    #[test]
    fn opposing_keys_and_taps_replay_in_order() {
        let mut a = Actions::new(0);
        a.bind(0, 1, "left");
        a.bind(0, 2, "right");
        a.press(1, false);
        assert_eq!(a.axis("left", "right"), -1.);
        a.press(2, false);
        assert_eq!(a.axis("left", "right"), 0.);
        a.release(1);
        assert_eq!(a.axis("left", "right"), 1.);
        a.release(2);
        assert_eq!(a.drain().count(), 4);
    }
}

/// Apply on action edges after remapping. Latches are scoped to an input context.
#[derive(Default)]
pub struct Toggles<A>(BTreeSet<A>);
impl<A: Ord + Copy> Toggles<A> {
    pub fn new() -> Self {
        Self(BTreeSet::new())
    }
    pub fn update(&mut self, edge: Edge<A>, toggle: bool) -> Option<Edge<A>> {
        match edge {
            Edge::Pressed(a) if toggle => Some(if self.0.remove(&a) {
                Edge::Released(a)
            } else {
                self.0.insert(a);
                edge
            }),
            Edge::Released(a) if toggle || self.0.contains(&a) => None,
            _ => Some(edge),
        }
    }
    pub fn clear(&mut self) -> impl Iterator<Item = Edge<A>> {
        std::mem::take(&mut self.0).into_iter().map(Edge::Released)
    }
}
#[test]
fn accessible_hold_is_released_on_context_exit() {
    let mut t = Toggles::new();
    assert_eq!(t.update(Edge::Pressed(3), true), Some(Edge::Pressed(3)));
    assert_eq!(t.update(Edge::Released(3), true), None);
    assert_eq!(t.clear().collect::<Vec<_>>(), [Edge::Released(3)]);
}
