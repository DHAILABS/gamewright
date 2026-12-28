//! One ordered stream feeds native input, automation and fixed-tick playback.
use super::*;
use crate::renderer::{DESIGN_SIZE, design_pointer};
use glam::{Vec2, vec2};
pub use gw_cases::{Button, DeviceEvent as Event, Phase};
use std::collections::HashMap;
use winit::event::{MouseButton, MouseScrollDelta, TouchPhase};

#[derive(Default, Clone, Debug)]
pub struct Controls {
    /// Design pixels. Values outside the board can occur during a captured drag.
    pub pointer: Option<Vec2>,
    pub wheel: Vec2,
    pub motion: Vec2,
    /// Raw device delta, separate from cursor motion in design pixels.
    pub raw_motion: Vec2,
    outside: bool,
    steps: HashMap<Button, (Vec2, Vec2)>,
    buttons: HashMap<Button, Vec2>,
    pressed: HashMap<Button, Vec2>,
    released: HashMap<Button, Vec2>,
    pressed_keys: HashSet<KeyCode>,
    released_keys: HashSet<KeyCode>,
    events: Vec<Event>,
    fingers: HashMap<u64, (Vec2, Vec2)>,
    primary: Option<u64>,
    touch_taps: Vec<Vec2>,
    pub cancelled: bool,
    pub stick: Vec2,
    pub accept: bool,
}
pub fn inside(p: Vec2) -> bool {
    p.min_element() >= 0. && p.cmplt(DESIGN_SIZE).all()
}
impl Controls {
    pub fn events(&self) -> &[Event] {
        &self.events
    }
    pub fn held(&self, b: Button) -> bool {
        self.buttons.contains_key(&b)
    }
    pub fn pressed(&self, b: Button) -> Option<Vec2> {
        self.pressed.get(&b).copied()
    }
    pub fn released(&self, b: Button) -> Option<Vec2> {
        self.released.get(&b).copied()
    }
    pub fn drag(&self, b: Button) -> Option<(Vec2, Vec2)> {
        Some((*self.buttons.get(&b)?, self.pointer?))
    }
    /// Movement while this button was held this tick, including the release tick.
    /// The endpoints omit motion before the press and after release.
    pub fn drag_step(&self, b: Button) -> Option<(Vec2, Vec2)> {
        self.steps.get(&b).copied()
    }
    pub fn finger(&self, id: u64) -> Option<(Vec2, Vec2)> {
        self.fingers.get(&id).copied()
    }
    /// First left press or completed single-finger tap within the board.
    pub fn select(&self) -> Option<Vec2> {
        self.pressed(Button::Left)
            .or_else(|| self.touch_taps.first().copied())
            .filter(|p| inside(*p))
    }
    pub fn hover(&self) -> Option<Vec2> {
        self.pointer.filter(|p| !self.outside && inside(*p))
    }
    pub fn pressed_key(&self, k: KeyCode) -> bool {
        self.pressed_keys.contains(&k)
    }
    pub fn released_key(&self, k: KeyCode) -> bool {
        self.released_keys.contains(&k)
    }
    fn clear_edges(&mut self) {
        self.steps.clear();
        self.pressed.clear();
        self.released.clear();
        self.touch_taps.clear();
        self.pressed_keys.clear();
        self.released_keys.clear();
        self.events.clear();
        self.wheel = Vec2::ZERO;
        self.motion = Vec2::ZERO;
        self.raw_motion = Vec2::ZERO;
        self.cancelled = false;
        self.accept = false;
        self.stick = Vec2::ZERO;
    }
}
impl Input {
    /// Consume transitions once per presented frame or simulation tick.
    pub fn finish_tick(&mut self) {
        self.controls.clear_edges();
        self.edits.clear();
    }
    pub fn feed(&mut self, event: Event) -> Result<()> {
        anyhow::ensure!(event.valid(), "invalid device event");
        let c = &mut self.controls;
        match &event {
            Event::Key { code, down } => {
                let key: KeyCode = serde_json::from_value(serde_json::Value::String(code.clone()))?;
                if *down {
                    if !self.keys.insert(key) {
                        return Ok(());
                    }
                    c.pressed_keys.insert(key);
                } else {
                    if !self.keys.remove(&key) {
                        return Ok(());
                    }
                    c.released_keys.insert(key);
                }
            }
            Event::Pointer { at } => {
                let p = Vec2::from(*at);
                if let Some(old) = c.pointer {
                    c.motion += p - old;
                    for b in c.buttons.keys() {
                        c.steps.entry(*b).or_insert((old, p)).1 = p;
                    }
                }
                c.outside = false;
                c.pointer = Some(p)
            }
            Event::Leave => {
                c.outside = true;
                if c.buttons.is_empty() {
                    c.pointer = None
                }
            }
            Event::Button { button, down } => {
                if *down {
                    if let Some(p) = c.hover()
                        && !c.held(*button)
                    {
                        c.steps.remove(button);
                        c.buttons.insert(*button, p);
                        c.pressed.entry(*button).or_insert(p);
                    }
                } else if let Some(start) = c.buttons.remove(button) {
                    c.released.insert(*button, c.pointer.unwrap_or(start));
                    if c.outside && c.buttons.is_empty() {
                        c.pointer = None;
                    }
                }
            }
            Event::Wheel { lines } => c.wheel += Vec2::from(*lines),
            Event::Touch {
                id,
                phase,
                at,
                pressure,
            } => {
                let p = Vec2::from(*at);
                self.touches.update(
                    *id,
                    match phase {
                        Phase::Start => TouchPhase::Started,
                        Phase::Move => TouchPhase::Moved,
                        Phase::End => TouchPhase::Ended,
                        Phase::Cancel => TouchPhase::Cancelled,
                    },
                    p / DESIGN_SIZE,
                    pressure.map(|v| winit::event::Force::Normalized(v as f64)),
                );
                match phase {
                    Phase::Start => {
                        if c.fingers.len() < 32 {
                            c.primary = if c.fingers.is_empty() && inside(p) {
                                Some(*id)
                            } else {
                                None
                            };
                            c.fingers.insert(*id, (p, p));
                        }
                    }
                    Phase::Move => {
                        if let Some((start, old)) = c.fingers.get_mut(id) {
                            if c.primary == Some(*id) && p.distance(*start) > 9. {
                                c.primary = None
                            }
                            *old = p;
                        }
                    }
                    Phase::End | Phase::Cancel => {
                        if let Some((start, _)) = c.fingers.remove(id)
                            && c.primary == Some(*id)
                        {
                            if *phase == Phase::End && start.distance(p) <= 9. && inside(p) {
                                c.touch_taps.push(p)
                            }
                            c.primary = None;
                        }
                    }
                }
            }
            Event::Cancel => {
                self.touches.clear();
                c.released_keys.extend(self.keys.drain());
                for (button, start) in c.buttons.drain() {
                    c.released.insert(button, c.pointer.unwrap_or(start));
                }
                c.steps.clear();
                c.pressed.clear();
                c.pressed_keys.clear();
                c.touch_taps.clear();
                c.fingers.clear();
                c.primary = None;
                c.pointer = None;
                c.cancelled = true;
                c.wheel = Vec2::ZERO;
                c.motion = Vec2::ZERO;
                c.raw_motion = Vec2::ZERO;
            }
        }
        c.events.push(event);
        Ok(())
    }
    pub fn key(&mut self, key: KeyCode, down: bool) -> Result<()> {
        if self.keys.contains(&key) == down {
            return Ok(());
        }
        if let serde_json::Value::String(code) = serde_json::to_value(key)? {
            self.feed(Event::Key { code, down })?
        }
        Ok(())
    }
    pub(super) fn device(
        &mut self,
        event: &WindowEvent,
        size: winit::dpi::PhysicalSize<u32>,
    ) -> Result<()> {
        let action = match event {
            WindowEvent::CursorMoved { position, .. } => Event::Pointer {
                at: design_pointer(size, *position).to_array(),
            },
            WindowEvent::CursorLeft { .. } => Event::Leave,
            WindowEvent::MouseInput { state, button, .. } => Event::Button {
                button: match button {
                    MouseButton::Left => Button::Left,
                    MouseButton::Middle => Button::Middle,
                    MouseButton::Right => Button::Right,
                    MouseButton::Forward => Button::Forward,
                    MouseButton::Back => Button::Back,
                    MouseButton::Other(n) => Button::Other(*n),
                },
                down: state.is_pressed(),
            },
            WindowEvent::MouseWheel { delta, .. } => Event::Wheel {
                lines: match delta {
                    MouseScrollDelta::LineDelta(x, y) => [*x, *y],
                    MouseScrollDelta::PixelDelta(p) => {
                        (vec2(p.x as f32, p.y as f32) / 40.).to_array()
                    }
                },
            },
            WindowEvent::Touch(t) => Event::Touch {
                id: t.id,
                at: design_pointer(size, t.location).to_array(),
                phase: match t.phase {
                    TouchPhase::Started => Phase::Start,
                    TouchPhase::Moved => Phase::Move,
                    TouchPhase::Ended => Phase::End,
                    TouchPhase::Cancelled => Phase::Cancel,
                },
                pressure: t.force.map(|f| (f.normalized() as f32).clamp(0., 1.)),
            },
            WindowEvent::Focused(false) => Event::Cancel,
            _ => return Ok(()),
        };
        self.feed(action)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::{
        dpi::{PhysicalPosition, PhysicalSize},
        event::{DeviceId, ElementState},
    };

    #[test]
    fn letterbox_press_drag_and_release_in_one_tick() -> Result<()> {
        let mut input = Input::replay(0., 1. / 60.);
        let size = PhysicalSize::new(3440, 1440);
        let device_id = DeviceId::dummy();
        let moved = |x| WindowEvent::CursorMoved {
            device_id,
            position: PhysicalPosition::new(x, 720.),
        };
        let button = |state| WindowEvent::MouseInput {
            device_id,
            state,
            button: MouseButton::Right,
        };
        input.device(&moved(100.), size)?;
        input.device(&button(ElementState::Pressed), size)?;
        assert!(!input.controls.held(Button::Right));
        input.device(&button(ElementState::Released), size)?;
        input.device(&moved(1720.), size)?;
        input.device(&button(ElementState::Pressed), size)?;
        input.device(&moved(1800.), size)?;
        input.device(&WindowEvent::CursorLeft { device_id }, size)?;
        assert_eq!(input.controls.hover(), None);
        input.device(&button(ElementState::Released), size)?;
        assert!(input.controls.pointer.is_none());
        input.device(&moved(2000.), size)?;
        let c = &input.controls;
        let (from, to) = c.drag_step(Button::Right).unwrap();
        assert!(from.distance(DESIGN_SIZE * 0.5) < 0.001);
        assert!((to.x - from.x - 35.).abs() < 0.001);
        assert_eq!(c.pressed(Button::Right), Some(from));
        assert_eq!(c.released(Button::Right), Some(to));
        assert!(!c.held(Button::Right));
        input.finish_tick();
        assert!(input.controls.drag_step(Button::Right).is_none());
        Ok(())
    }
    #[test]
    fn focus_loss_and_keyboard_repeat() -> Result<()> {
        let mut input = Input::replay(0., 1. / 60.);
        input.key(KeyCode::KeyA, true)?;
        input.key(KeyCode::KeyA, true)?;
        assert_eq!(input.controls.events().len(), 1);
        input.feed(Event::Pointer { at: [100., 100.] })?;
        input.feed(Event::Button {
            button: Button::Left,
            down: true,
        })?;
        input.feed(Event::Wheel { lines: [1., 1.] })?;
        input.feed(Event::Wheel { lines: [-1., 2.] })?;
        assert_eq!(input.controls.wheel, vec2(0., 3.));
        input.finish_tick();
        assert!(input.down(KeyCode::KeyA));
        assert!(!input.controls.pressed_key(KeyCode::KeyA));
        assert!(input.controls.held(Button::Left));
        input.device(&WindowEvent::Focused(false), PhysicalSize::new(800, 1200))?;
        assert!(input.controls.cancelled && input.controls.released_key(KeyCode::KeyA));
        assert!(input.controls.released(Button::Left).is_some());
        assert!(!input.down(KeyCode::KeyA) && !input.controls.held(Button::Left));
        assert_eq!(input.controls.select(), None);
        Ok(())
    }

    #[test]
    fn single_taps_exclude_swipes_cancel_and_multitouch() -> Result<()> {
        let mut input = Input::replay(0., 1. / 60.);
        let finger = |id, phase, x| Event::Touch {
            id,
            phase,
            at: [x, 315.],
            pressure: Some(0.7),
        };
        input.feed(finger(8, Phase::Start, 504.))?;
        assert_eq!(input.touches.iter().next().unwrap().at, Vec2::splat(0.5));
        input.feed(finger(8, Phase::Move, 530.))?;
        input.finish_tick();
        input.feed(finger(8, Phase::End, 504.))?;
        input.feed(finger(2, Phase::Start, 504.))?;
        input.feed(finger(3, Phase::Start, 504.))?;
        input.feed(finger(2, Phase::End, 505.))?;
        input.feed(finger(3, Phase::Cancel, 505.))?;
        assert!(input.touches.iter().next().is_none());
        assert_eq!(input.controls.select(), None);
        input.feed(finger(9, Phase::Start, 504.))?;
        input.feed(finger(9, Phase::End, 510.))?;
        assert_eq!(input.controls.select(), Some(vec2(510., 315.)));
        Ok(())
    }
}

impl Controls {
    pub(super) fn held_bytes(&self) -> usize {
        self.fingers.len() * 32 + self.buttons.len() * 16
    }
}
