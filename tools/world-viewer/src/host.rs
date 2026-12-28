//! The shared input boundary for window systems and local automation.
//! Keep winit's constructible types intact, including the raw mouse event.
pub use winit::{
    dpi::{PhysicalPosition, PhysicalSize},
    event::{DeviceEvent, DeviceId, ElementState, Ime, Modifiers, MouseButton, MouseScrollDelta,
            Touch, TouchPhase},
    keyboard::{Key, KeyCode, KeyLocation, PhysicalKey, SmolStr},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyEvent {
    pub physical_key: PhysicalKey,
    pub logical_key: Key,
    pub text: Option<SmolStr>,
    pub location: KeyLocation,
    pub state: ElementState,
    pub repeat: bool,
}

impl From<winit::event::KeyEvent> for KeyEvent {
    fn from(k: winit::event::KeyEvent) -> Self {
        Self {
            physical_key: k.physical_key,
            logical_key: k.logical_key,
            text: k.text,
            location: k.location,
            state: k.state,
            repeat: k.repeat,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum WindowEvent {
    KeyboardInput { device_id: DeviceId, event: KeyEvent, is_synthetic: bool },
    ModifiersChanged(Modifiers),
    Ime(Ime),
    CursorMoved { device_id: DeviceId, position: PhysicalPosition<f64> },
    CursorEntered { device_id: DeviceId },
    CursorLeft { device_id: DeviceId },
    MouseInput { device_id: DeviceId, state: ElementState, button: MouseButton },
    MouseWheel { device_id: DeviceId, delta: MouseScrollDelta, phase: TouchPhase },
    Touch(Touch),
    Focused(bool),
    Occluded(bool),
    Resized(PhysicalSize<u32>),
    CloseRequested,
    RedrawRequested,
    Other,
}

impl From<winit::event::WindowEvent> for WindowEvent {
    fn from(event: winit::event::WindowEvent) -> Self {
        use winit::event::WindowEvent as W;
        match event {
            W::KeyboardInput { device_id, event, is_synthetic } =>
                Self::KeyboardInput { device_id, event: event.into(), is_synthetic },
            W::ModifiersChanged(m) => Self::ModifiersChanged(m),
            W::Ime(i) => Self::Ime(i),
            W::CursorMoved { device_id, position } => Self::CursorMoved { device_id, position },
            W::CursorEntered { device_id } => Self::CursorEntered { device_id },
            W::CursorLeft { device_id } => Self::CursorLeft { device_id },
            W::MouseInput { device_id, state, button } => Self::MouseInput { device_id, state, button },
            W::MouseWheel { device_id, delta, phase } => Self::MouseWheel { device_id, delta, phase },
            W::Touch(t) => Self::Touch(t),
            W::Focused(f) => Self::Focused(f),
            W::Occluded(o) => Self::Occluded(o),
            W::Resized(s) => Self::Resized(s),
            W::CloseRequested => Self::CloseRequested,
            W::RedrawRequested => Self::RedrawRequested,
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Window(WindowEvent),
    Device(DeviceEvent),
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::event::WindowEvent as W;

    #[test]
    fn host_conversion_preserves_player_input() {
        let device_id = DeviceId::dummy();
        let position = PhysicalPosition::new(25.25, 13.5);
        let state = ElementState::Released;
        let button = MouseButton::Back;
        let phase = TouchPhase::Moved;
        let delta = MouseScrollDelta::PixelDelta(position);
        let ime = Ime::Preedit("Å".into(), Some((0, 2)));
        let size = PhysicalSize::new(854, 480);
        for (raw, expected) in [
            (W::CursorMoved { device_id, position }, WindowEvent::CursorMoved { device_id, position }),
            (W::MouseInput { device_id, state, button }, WindowEvent::MouseInput { device_id, state, button }),
            (W::MouseWheel { device_id, delta, phase }, WindowEvent::MouseWheel { device_id, delta, phase }),
            (W::Ime(ime.clone()), WindowEvent::Ime(ime)),
            (W::Focused(false), WindowEvent::Focused(false)),
            (W::Resized(size), WindowEvent::Resized(size)),
            (W::RedrawRequested, WindowEvent::RedrawRequested),
            (W::CloseRequested, WindowEvent::CloseRequested),
        ] {
            assert_eq!(WindowEvent::from(raw), expected);
        }
        let raw = winit::event::DeviceEvent::MouseMotion { delta: (0.5, -7.) };
        assert_eq!(Event::Device(raw), Event::Device(DeviceEvent::MouseMotion { delta: (0.5, -7.) }));
    }
}
