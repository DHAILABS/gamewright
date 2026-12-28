//! Third-person orbit and character steering in radians. Games supply the
//! current camera, decide when UI owns input and apply the returned facing.
use glam::Vec2;
use std::sync::Arc;
use winit::{
    event::{MouseButton, MouseScrollDelta},
    window::{CursorGrabMode, Window},
};

/// The fastest the camera comes round behind a walking character by itself, in radians a second:
/// as fast as the turn keys. A half turn takes 1.8 s.
const FOLLOW: f32 = 1.75;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Orbit,
    Steer,
}
#[derive(Default)]
pub struct Look {
    mode: Option<Mode>,
    locked: Option<Arc<Window>>,
    last: Option<Vec2>,
    movement: f32,
}
impl Look {
    pub fn steering(&self) -> bool {
        self.mode == Some(Mode::Steer)
    }
    pub fn active(&self) -> bool {
        self.mode.is_some()
    }
    pub fn movement_yaw(&self, camera: f32) -> f32 {
        if self.mode == Some(Mode::Orbit) {
            self.movement
        } else {
            camera
        }
    }
    /// Move in the hero's frame (right, forward). Free orbit temporarily
    /// suspends camera follow without changing the walking direction.
    pub fn follow(&self, camera: &mut f32, facing: f32, input: Vec2, dt: f32) -> Vec2 {
        if input == Vec2::ZERO {
            return Vec2::ZERO;
        }
        if !self.active() {
            let delta = facing - *camera;
            let shortest = delta.sin().atan2(delta.cos());
            let dt = dt.max(0.);
            let step = shortest * (1. - (-dt * 14.).exp());
            *camera += step.clamp(-FOLLOW * dt, FOLLOW * dt);
        }
        Vec2::from_angle(-facing).rotate(input.clamp_length_max(1.))
    }
    pub fn cancel(&mut self) {
        self.mode = None;
        self.last = None;
        if let Some(window) = self.locked.take() {
            let _ = window.set_cursor_grab(CursorGrabMode::None);
            window.set_cursor_visible(true);
        }
    }
    pub fn press(
        &mut self,
        button: MouseButton,
        window: &Arc<Window>,
        cursor: Option<Vec2>,
        yaw: f32,
    ) {
        let mode = match button {
            MouseButton::Left => Mode::Orbit,
            MouseButton::Right => Mode::Steer,
            _ => return,
        };
        self.cancel();
        self.mode = Some(mode);
        self.movement = yaw;
        self.last = cursor;
        if window.set_cursor_grab(CursorGrabMode::Locked).is_ok() {
            window.set_cursor_visible(false);
            self.locked = Some(window.clone());
        }
    }
    pub fn release(&mut self, button: MouseButton) {
        if matches!(
            (self.mode, button),
            (Some(Mode::Orbit), MouseButton::Left) | (Some(Mode::Steer), MouseButton::Right)
        ) {
            self.cancel()
        }
    }
    /// Use relative motion on platforms that support pointer lock. Do not
    /// count the matching absolute cursor event a second time.
    pub fn raw(&self, delta: (f64, f64)) -> Option<Vec2> {
        self.locked
            .as_ref()
            .map(|_| Vec2::new(delta.0 as f32, delta.1 as f32))
    }
    pub fn cursor(&mut self, pos: Vec2) -> Option<Vec2> {
        if !self.active() || self.locked.is_some() {
            return None;
        }
        self.last.replace(pos).map(|old| pos - old)
    }
    pub fn left_window(&mut self) {
        if self.locked.is_none() {
            self.cancel()
        }
    }
    /// Positive X turns right. Return a new character heading only in steer mode.
    pub fn rotate(&self, delta: Vec2, yaw: &mut f32, pitch: &mut f32) -> Option<f32> {
        if !self.active() || !delta.is_finite() || delta == Vec2::ZERO {
            return None;
        }
        Self::apply_delta(delta, yaw, pitch);
        self.steering().then_some(*yaw)
    }
    fn apply_delta(delta: Vec2, yaw: &mut f32, pitch: &mut f32) {
        *yaw += delta.x * 0.005;
        *pitch = (*pitch - delta.y * 0.005).clamp(-1.35, 1.25);
    }
    pub fn wheel(delta: MouseScrollDelta) -> f32 {
        match delta {
            MouseScrollDelta::LineDelta(_, y) => y,
            MouseScrollDelta::PixelDelta(p) => p.y as f32 / 75.,
        }
    }
    /// Preserve a fine step near the shoulder and cover more distance far out.
    pub fn zoom(distance: f32, amount: f32, min: f32, max: f32) -> f32 {
        ((distance + 2.) * (-amount * 0.16).exp() - 2.).clamp(min, max)
    }
}
impl Drop for Look {
    fn drop(&mut self) {
        self.cancel()
    }
}
#[test]
fn orbit_steer_and_release() {
    let mut look = Look::default();
    let (mut yaw, mut pitch) = (0., 0.);
    look.mode = Some(Mode::Orbit);
    let drag = Vec2::new(100., -25.);
    assert_eq!(look.rotate(drag, &mut yaw, &mut pitch), None);
    assert_eq!((yaw, pitch), (0.5, 0.125));
    assert_eq!(look.movement_yaw(yaw), 0.);
    look.mode = Some(Mode::Steer);
    assert_eq!(look.rotate(drag, &mut yaw, &mut pitch), Some(1.));
    look.release(MouseButton::Left);
    assert!(look.steering());
    look.release(MouseButton::Right);
    assert!(!look.active());
    assert_eq!(look.rotate(drag, &mut yaw, &mut pitch), None);
    assert_eq!(yaw, 1.);
}
#[test]
fn zoom_is_reversible_and_bounded() {
    let close = Look::zoom(3.3, 1., 0., 11.);
    assert!(close < 3.3);
    assert!((Look::zoom(close, -1., 0., 11.) - 3.3).abs() < 0.001);
    assert_eq!(Look::zoom(5., 200., 0., 11.), 0.);
    assert_eq!(Look::zoom(5., -200., 0., 11.), 11.);
}

#[test]
fn walking_keeps_camera_behind_and_orbit_does_not_steer() {
    let mut look = Look::default();
    let mut yaw = 0.;
    for dir in [Vec2::X, -Vec2::X, Vec2::Y, -Vec2::Y, Vec2::ONE] {
        assert_eq!(look.follow(&mut yaw, 0., dir, 0.016), dir.normalize());
        assert_eq!(yaw, 0.);
    }
    look.mode = Some(Mode::Orbit);
    yaw = 3.1;
    let facing = -3.1;
    let travel = look.follow(&mut yaw, facing, Vec2::Y, 0.016);
    assert_eq!(yaw, 3.1);
    look.release(MouseButton::Left);
    look.follow(&mut yaw, facing, Vec2::ZERO, 0.1);
    assert_eq!(yaw, 3.1);
    for _ in 0..60 {
        assert_eq!(look.follow(&mut yaw, facing, Vec2::Y, 1. / 60.), travel);
        assert!(yaw > 3.1);
    }
    assert!((yaw - facing - std::f32::consts::TAU).abs() < 0.0001);
}

/// A character turned right about walks on: the camera comes round at the keys' own speed, and
/// slows down before it stands behind.
#[test]
fn a_character_turned_about_does_not_swing_the_camera() {
    let look = Look::default();
    for hz in [30, 60, 144] {
        let (mut yaw, dt) = (0., 1. / hz as f32);
        for n in 1..=hz * 2 + hz / 2 {
            let before: f32 = yaw;
            look.follow(&mut yaw, 3., Vec2::Y, dt);
            assert!((yaw - before).abs() <= FOLLOW * dt + 1e-6, "{hz} Hz, frame {n}");
        }
        assert!((yaw - 3.).abs() < 0.01, "{hz} Hz: still at {yaw}");
    }
}

/// Replay one complete orbit per 240 frames with a small vertical pan.
/// Only the camera changes. No player commands or cursor injection.
#[derive(Default)]
pub struct CameraSweep(u32);
impl CameraSweep {
    pub fn step(&mut self, yaw: &mut f32, pitch: &mut f32) {
        let angle = std::f32::consts::TAU / 240.;
        let a = self.0 as f32 * angle;
        let delta = Vec2::new(angle, 0.22 * ((a + angle).sin() - a.sin())) / 0.005;
        Look::apply_delta(delta, yaw, pitch);
        self.0 = (self.0 + 1) % 240;
    }
}
#[test]
fn repeatable_orbit() {
    let mut sweep = CameraSweep::default();
    let (mut yaw, mut pitch) = (0., -0.23);
    for _ in 0..240 {
        sweep.step(&mut yaw, &mut pitch);
    }
    assert!((yaw - std::f32::consts::TAU).abs() < 0.0001 && (pitch + 0.23).abs() < 0.0001);
}

/// Smooth zoom independently of collision. The requested arm still reaches
/// transitions (e.g. overhead view) while a wall pins the actual eye.
#[derive(Clone, Copy, Debug)]
pub struct SpringArm {
    requested: f32,
    distance: f32,
}
impl SpringArm {
    pub fn new(distance: f32) -> Self {
        let distance = distance.max(0.);
        Self {
            requested: distance,
            distance,
        }
    }
    pub fn distance(self) -> f32 {
        self.distance
    }
    /// The distance asked for so far. Longer than `distance` while something is in the way.
    pub fn requested(self) -> f32 {
        self.requested
    }
    /// An arm that something shortened gets its length back at `RECOVER`, however fast it zooms.
    pub fn advance(&mut self, target: f32, rate: f32, dt: f32, limit: impl FnOnce(f32) -> f32) {
        const RECOVER: f32 = 4.;
        let part = |rate: f32| 1. - (-rate.max(0.) * dt.max(0.)).exp();
        let held = self.requested - self.distance > 0.001;
        self.requested += (target.max(0.) - self.requested) * part(rate);
        let back = if held { part(RECOVER.min(rate)) } else { 1. };
        self.distance += (self.requested - self.distance) * back;
        self.distance = self
            .distance
            .min(limit(self.requested).max(0.))
            .min(self.requested);
    }
}

#[test]
fn wall_compresses_immediately_without_trapping_overhead_zoom() {
    for hz in [30, 60, 144] {
        let mut arm = SpringArm::new(3.3);
        let dt = 1. / hz as f32;
        arm.advance(3.3, 10., dt, |_| 0.5);
        assert_eq!(arm.distance(), 0.5);
        for _ in 0..hz {
            let last = arm.distance();
            arm.advance(18., 10., dt, |d| if d > 11. { d } else { 0.5 });
            assert!((0.0..=18. * 4. * dt).contains(&(arm.distance() - last)));
        }
        assert!(arm.distance() > 17.);
        for _ in 0..2 * hz {
            arm.advance(3.3, 10., dt, |d| d);
        }
        assert!((arm.distance() - 3.3).abs() < 0.001);
    }
}
