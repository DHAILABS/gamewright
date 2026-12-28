use crate::host::*;
use anyhow::{ensure, Result};
use serde::Deserialize;
use winit::keyboard::{ModifiersState, NamedKey, NativeKey};

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action { Down, Up, Press }

#[derive(Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Input {
    Key { key: KeyCode, action: Action },
    Mouse { button: MouseButton, action: Action },
    Move { x: f64, y: f64 },
    Relative { dx: f64, dy: f64 },
    Wheel { x: f32, y: f32 },
    Text { text: String },
    Ime { text: String },
    Wait { ms: u64 },
}

impl Input {
    pub fn validate(&self, size: PhysicalSize<u32>) -> Result<()> {
        match self {
            Self::Move { x, y } => {
                let inside = |v: f64, limit: u32| v >= 0. && v < if limit == 0 { 65536. } else { limit as f64 };
                ensure!(inside(*x, size.width) && inside(*y, size.height), "position outside window");
            }
            Self::Relative { dx: x, dy: y } =>
                ensure!(x.abs() <= 1e6 && y.abs() <= 1e6, "invalid mouse coordinates"),
            Self::Wheel { x, y } =>
                ensure!(x.abs() <= 1e5 && y.abs() <= 1e5, "invalid wheel delta"),
            Self::Text { text } | Self::Ime { text } =>
                ensure!(!text.is_empty() && text.len() <= 4096, "expected 1..4096 bytes of text"),
            Self::Wait { ms } => ensure!((1..=86400000).contains(ms), "invalid wait"),
            _ => {}
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Control { Key(KeyCode), Mouse(MouseButton) }

#[derive(Default)]
pub struct Held {
    // True for controls acquired by the current script.
    down: Vec<(Control, bool)>,
}

impl Held {
    // Native focus transitions may synthesize releases for our controls.
    pub fn allow(&self, event: &WindowEvent) -> bool {
        match event {
            WindowEvent::Focused(false) => self.down.is_empty(),
            WindowEvent::KeyboardInput { event, .. } =>
                !self.down.iter().any(|(c, _)| matches!(c, Control::Key(k) if event.physical_key == *k)),
            WindowEvent::MouseInput { button, .. } =>
                !self.down.iter().any(|(c, _)| *c == Control::Mouse(*button)),
            WindowEvent::ModifiersChanged(_) => self.modifiers().is_empty(),
            _ => true,
        }
    }

    fn modifiers(&self) -> ModifiersState {
        use KeyCode::*;
        let mut mods = ModifiersState::empty();
        for (control, _) in &self.down {
            if let Control::Key(code) = control {
                mods |= match code {
                    ShiftLeft | ShiftRight => ModifiersState::SHIFT,
                    ControlLeft | ControlRight => ModifiersState::CONTROL,
                    AltLeft | AltRight => ModifiersState::ALT,
                    SuperLeft | SuperRight => ModifiersState::SUPER,
                    _ => continue,
                };
            }
        }
        mods
    }

    pub fn send(&mut self, input: &Input, script: bool, events: &mut Vec<Event>) {
        let device_id = DeviceId::dummy();
        let event = match *input {
            Input::Key { key, action } => return self.act(Control::Key(key), action, script, events),
            Input::Mouse { button, action } => return self.act(Control::Mouse(button), action, script, events),
            Input::Move { x, y } => WindowEvent::CursorMoved {
                device_id, position: PhysicalPosition::new(x, y),
            },
            Input::Relative { dx, dy } => {
                events.push(Event::Device(DeviceEvent::MouseMotion { delta: (dx, dy) }));
                return;
            }
            Input::Wheel { x, y } => WindowEvent::MouseWheel {
                device_id, delta: MouseScrollDelta::LineDelta(x, y), phase: TouchPhase::Moved,
            },
            Input::Ime { ref text } => WindowEvent::Ime(Ime::Commit(text.clone())),
            Input::Text { ref text } => {
                // One commit for key.text consumers, without invoking letter shortcuts.
                for state in [ElementState::Pressed, ElementState::Released] {
                    events.push(key_event(KeyCode::Convert, Key::Character(text.as_str().into()),
                        Some(text.as_str().into()), state, false));
                }
                return;
            }
            Input::Wait { .. } => unreachable!("wait belongs to scheduler"),
        };
        events.push(Event::Window(event));
    }

    pub fn release(&mut self, scripts_only: bool, events: &mut Vec<Event>) {
        while let Some(&(control, _)) = self.down.iter().rev().find(|(_, s)| !scripts_only || *s) {
            self.act(control, Action::Up, false, events);
        }
    }

    fn act(&mut self, control: Control, action: Action, script: bool, events: &mut Vec<Event>) {
        let before = self.modifiers();
        let held = self.down.iter().position(|(c, _)| *c == control);
        let state = match action {
            Action::Up => {
                if let Some(i) = held { self.down.remove(i); }
                ElementState::Released
            }
            Action::Down | Action::Press => {
                if held.is_none() { self.down.push((control, script)); }
                ElementState::Pressed
            }
        };
        events.push(match control {
            Control::Mouse(button) => Event::Window(WindowEvent::MouseInput {
                device_id: DeviceId::dummy(), state, button,
            }),
            Control::Key(code) => {
                let (logical, text) = logical(code, before.shift_key());
                key_event(code, logical, text, state, state.is_pressed() && held.is_some())
            }
        });
        let after = self.modifiers();
        if after != before {
            events.push(Event::Window(WindowEvent::ModifiersChanged(after.into())));
        }
        if matches!(action, Action::Press) && held.is_none() {
            self.act(control, Action::Up, script, events);
        }
    }
}

fn key_event(code: KeyCode, logical_key: Key, text: Option<SmolStr>, state: ElementState, repeat: bool) -> Event {
    use KeyCode::*;
    let location = match code {
        ShiftLeft | ControlLeft | AltLeft | SuperLeft => KeyLocation::Left,
        ShiftRight | ControlRight | AltRight | SuperRight => KeyLocation::Right,
        _ if format!("{code:?}").starts_with("Numpad") => KeyLocation::Numpad,
        _ => KeyLocation::Standard,
    };
    Event::Window(WindowEvent::KeyboardInput {
        device_id: DeviceId::dummy(), is_synthetic: false,
        event: KeyEvent {
            physical_key: PhysicalKey::Code(code), logical_key, location, state, repeat,
            text: if state.is_pressed() { text } else { None },
        },
    })
}

fn logical(code: KeyCode, shift: bool) -> (Key, Option<SmolStr>) {
    use KeyCode::*;
    let name = format!("{code:?}");
    let pair = match code {
        Space => Some((" ", " ")), Minus => Some(("-", "_")), Equal => Some(("=", "+")),
        Comma => Some((",", "<")), Period => Some((".", ">")), Slash => Some(("/", "?")),
        Quote => Some(("'", "\"")), Backquote => Some(("`", "~")), Semicolon => Some((";", ":")),
        BracketLeft => Some(("[", "{")), BracketRight => Some(("]", "}")), Backslash => Some(("\\", "|")),
        _ => None,
    };
    let character: Option<SmolStr> = if let Some((plain, upper)) = pair {
        Some(if shift { upper } else { plain }.into())
    } else if let Some(letter) = name.strip_prefix("Key").filter(|s| s.len() == 1) {
        Some(if shift { letter.into() } else { letter.to_ascii_lowercase().into() })
    } else if let Some(n) = name.strip_prefix("Digit").and_then(|s| s.parse::<usize>().ok()) {
        Some(if shift { &")!@#$%^&*("[n..=n] } else { &name[5..] }.into())
    } else {
        name.strip_prefix("Numpad").filter(|s| s.len() == 1).map(Into::into)
    };
    if let Some(s) = character { return (Key::Character(s.clone()), Some(s)); }
    let named = match code {
        Enter | NumpadEnter => return (Key::Named(NamedKey::Enter), Some("\r".into())),
        Tab => return (Key::Named(NamedKey::Tab), Some("\t".into())),
        ShiftLeft | ShiftRight => NamedKey::Shift,
        ControlLeft | ControlRight => NamedKey::Control,
        AltLeft | AltRight => NamedKey::Alt,
        SuperLeft | SuperRight => NamedKey::Super,
        _ => match serde_json::from_value(serde_json::Value::String(name)) {
            Ok(named) => named,
            Err(_) => return (Key::Unidentified(NativeKey::Unidentified), None),
        },
    };
    (Key::Named(named), None)
}
