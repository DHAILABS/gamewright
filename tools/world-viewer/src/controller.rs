//! Menu and analog input from a single Linux joystick. Poll only from the window thread.
//! The decoder is independent of the device so recordings can replay in tests.
use crate::panel::Navigate;
use glam::Vec2;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[derive(serde::Serialize,serde::Deserialize)]
pub enum Command {
    Move(Navigate),
    Accept,
    Back,
    /// An unmapped physical button. Profiles always take priority.
    Button(u8),
}

impl Command {
    /// Select an adjacent enabled tab after routing the physical profile.
    /// A single available tab must not be reactivated.
    pub fn tab(self, current: usize, enabled: &[bool], previous: u8, next: u8) -> Option<usize> {
        if current >= enabled.len() || previous == next {
            return None;
        }
        let forward = match self {
            Self::Move(Navigate::Next) => true,
            Self::Move(Navigate::Previous) => false,
            Self::Button(b) if b == next => true,
            Self::Button(b) if b == previous => false,
            _ => return None,
        };
        let n = enabled.len();
        (1..n)
            .map(|step| (current + if forward { step } else { n - step }) % n)
            .find(|&i| enabled[i])
    }
}
#[test]
fn tab_traversal_skips_disabled_and_respects_profiles() {
    let b = Bindings::default().remap(4, 20).unwrap();
    let left = b.route(Command::Button(20)).unwrap();
    assert_eq!(left.tab(0, &[true, true, false], 4, 5), Some(1));
    assert_eq!(
        Command::Button(5).tab(1, &[true, true, false], 4, 5),
        Some(0)
    );
    for tabs in [&[][..], &[true], &[true, false]] {
        assert_eq!(left.tab(0, tabs, 4, 5), None);
    }
    assert_eq!(Command::Accept.tab(0, &[true, true], 4, 5), None);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bindings {
    pub dead_zone_percent: u8,
    pub invert_look_y: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shortcuts: Option<[u8; 8]>,
    pub accept: u8,
    pub back: u8,
    pub movement: [u8; 2],
    pub look: [u8; 2],
    pub horizontal: [u8; 2],
    pub vertical: [u8; 2],
}
impl Default for Bindings {
    fn default() -> Self {
        Self {
            dead_zone_percent: 20,
            invert_look_y: false,
            shortcuts: None,
            accept: 0,
            back: 1,
            movement: [0, 1],
            look: [3, 4],
            horizontal: [0, 6],
            vertical: [1, 7],
        }
    }
}

impl Bindings {
    /// Physical numbers for accept, back and eight game-defined shortcuts.
    /// Legacy profiles may already use e.g. button 3 for accept. Move
    /// displaced shortcuts into vacant positions without changing that choice.
    pub fn slots(self) -> [u8; 10] {
        let mut slots = [self.accept, self.back, 2, 3, 4, 5, 6, 7, 8, 9];
        if let Some(aux) = self.shortcuts {
            slots[2..].copy_from_slice(&aux);
        } else {
            for i in 2..10 {
                if slots[..2].contains(&slots[i]) {
                    slots[i] = (0..=9).find(|n| !slots.contains(n)).unwrap();
                }
            }
        }
        slots
    }
    /// Return the updated profile. Occupied buttons exchange their actions.
    pub fn remap(mut self, slot: usize, physical: u8) -> Result<Self, &'static str> {
        let mut slots = self.slots();
        if slot >= slots.len() {
            return Err("unknown action slot");
        }
        if let Some(other) = slots.iter().position(|&b| b == physical) {
            slots.swap(slot, other)
        } else {
            slots[slot] = physical
        }
        self.accept = slots[0];
        self.back = slots[1];
        self.shortcuts = Some(slots[2..].try_into().unwrap());
        self.validate()
    }
    pub fn physical(self, cmd: Command) -> Option<u8> {
        match cmd {
            Command::Accept => Some(self.accept),
            Command::Back => Some(self.back),
            Command::Button(n) => Some(n),
            Command::Move(_) => None,
        }
    }
    /// Convert physical button edges for games that opt into action slots.
    pub fn route(self, cmd: Command) -> Option<Command> {
        match cmd {
            Command::Button(n) => match self.slots().iter().position(|&b| b == n)? {
                0 => Some(Command::Accept),
                1 => Some(Command::Back),
                i => Some(Command::Button(i as u8)),
            },
            other => Some(other),
        }
    }

    pub fn validate(self) -> Result<Self, &'static str> {
        if self.accept == self.back {
            return Err("accept and back require distinct buttons");
        }
        let slots = self.slots();
        if slots
            .iter()
            .enumerate()
            .any(|(i, n)| slots[..i].contains(n))
        {
            return Err("duplicate controller buttons");
        }
        let axes = [
            self.movement[0],
            self.movement[1],
            self.look[0],
            self.look[1],
        ];
        if axes.iter().enumerate().any(|(i, a)| axes[..i].contains(a))
            || self.horizontal.iter().any(|a| self.vertical.contains(a))
        {
            return Err("conflicting stick or menu axes");
        }
        if self.dead_zone_percent > 80 {
            return Err("dead zone exceeds 80 percent");
        }
        Ok(self)
    }
}
pub struct Decoder {
    pub bindings: Bindings,
    held: [i8; 256],
    axes: [i16; 256],
    blocked: [bool; 2],
    buttons: [bool; 256],
    direction: Option<(u8, Navigate)>,
    repeat_at: Option<Instant>,
}
impl Default for Decoder {
    fn default() -> Self {
        Self {
            bindings: Default::default(),
            held: [0; 256],
            axes: [0; 256],
            blocked: [false; 2],
            buttons: [false; 256],
            direction: None,
            repeat_at: None,
        }
    }
}
/// Radial dead zone preserves direction and rescales the remaining travel.
pub fn radial(raw: Vec2, dead_zone: f32) -> Vec2 {
    let length = raw.length();
    if !length.is_finite() || !(0.0..1.0).contains(&dead_zone) || length <= dead_zone {
        return Vec2::ZERO;
    }
    raw / length * ((length.min(1.) - dead_zone) / (1. - dead_zone))
}
impl Decoder {
    /// Whether the button of this action slot is down.
    pub fn held(&self, slot: usize) -> bool {
        self.bindings.slots().get(slot).is_some_and(|&b| self.buttons[usize::from(b)])
    }
    /// Preserve held buttons and latch sticks until neutral when remapping.
    pub fn configure(&mut self, bindings: Bindings) -> Result<(), &'static str> {
        self.bindings = bindings.validate()?;
        self.blocked = [true; 2];
        self.direction = None;
        self.repeat_at = None;
        for (latch, axis) in self.held.iter_mut().zip(self.axes) {
            *latch = if axis.unsigned_abs() >= 10000 {
                axis.signum() as i8
            } else {
                0
            };
        }
        Ok(())
    }
    /// XY, positive right and up. Inactive sticks require a neutral sample
    /// before control returns, including after a modal or focus change.
    pub fn sticks(&mut self, active: bool) -> [Vec2; 2] {
        std::array::from_fn(|i| {
            let [x, y] = [self.bindings.movement, self.bindings.look][i];
            let mut value = radial(
                Vec2::new(
                    self.axes[x as usize] as f32,
                    -(self.axes[y as usize] as f32),
                ) / 32767.,
                self.bindings.dead_zone_percent as f32 * 0.01,
            );
            if i == 1 && self.bindings.invert_look_y {
                value.y = -value.y;
            }
            if !active || value == Vec2::ZERO {
                self.blocked[i] = value != Vec2::ZERO;
            }
            if self.blocked[i] { Vec2::ZERO } else { value }
        })
    }
    /// Repeat only a dispatched navigation edge. A pause never catches
    /// up missed repeats, and a button or focus change cancels the hold.
    pub fn navigation(
        &mut self,
        edge: Option<Command>,
        active: bool,
        now: Instant,
    ) -> Option<Command> {
        if !active {
            self.repeat_at = None;
            return None;
        }
        if let Some(cmd) = edge {
            self.repeat_at = match cmd {
                Command::Move(dir) if self.direction.is_some_and(|(_, held)| held == dir) => {
                    Some(now + Duration::from_millis(390))
                }
                _ => None,
            };
            return Some(cmd);
        }
        if self.repeat_at.is_some_and(|at| now >= at) {
            self.repeat_at = Some(now + Duration::from_millis(105));
            return self.direction.map(|(_, dir)| Command::Move(dir));
        }
        None
    }
    /// A device reports its current positions on attachment. Record them
    /// without dispatching actions until the player moves the controls.
    pub fn event(&mut self, kind: u8, number: u8, value: i16) -> Option<Command> {
        use Navigate::*;
        let init = kind & 0x80 != 0;
        let idx = number as usize;
        let b = self.bindings;
        match kind & 0x7f {
            1 => {
                let pressed = value != 0;
                let was = std::mem::replace(&mut self.buttons[idx], pressed);
                if init || !pressed || was {
                    return None;
                }
                if number == b.accept {
                    Some(Command::Accept)
                } else if number == b.back {
                    Some(Command::Back)
                } else {
                    Some(Command::Button(number))
                }
            }
            2 => {
                self.axes[idx] = value;
                if init {
                    for (i, pair) in [b.movement, b.look].iter().enumerate() {
                        if pair.contains(&number) {
                            self.blocked[i] = true;
                        }
                    }
                }
                let h = b.horizontal.contains(&number);
                if !h && !b.vertical.contains(&number) {
                    return None;
                }
                let latch = &mut self.held[idx];
                let amount = value.unsigned_abs();
                if amount < 10000 {
                    *latch = 0;
                    if self.direction.is_some_and(|(axis, _)| axis == number) {
                        self.direction = None;
                        self.repeat_at = None;
                    }
                    return None;
                }
                let sign = value.signum() as i8;
                if amount < 20000 || sign == *latch {
                    return None;
                }
                *latch = sign;
                if init {
                    return None;
                }
                let direction = match (h, sign > 0) {
                    (true, true) => Right,
                    (true, false) => Left,
                    (false, true) => Down,
                    (false, false) => Up,
                };
                self.direction = Some((number, direction));
                self.repeat_at = None;
                Some(Command::Move(direction))
            }
            _ => None,
        }
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Directions {
    None,
    Pad,
    All,
}

#[derive(Default)]
pub struct Controller {
    pub decoder: Decoder,
    #[cfg(target_os = "linux")]
    device: Option<std::fs::File>,
    #[cfg(target_os = "linux")]
    probe: Option<Instant>,
}
impl Controller {
    pub fn poll_menu(&mut self, active: bool) -> (Option<Command>, Duration) {
        let (edge, delay) = self.poll(active);
        (self.decoder.navigation(edge, active, Instant::now()), delay)
    }
    /// Field input consumes sticks separately. Axis motion must not mask
    /// button edges delivered in the same device read.
    pub fn poll_buttons(&mut self, active: bool) -> (Option<Command>, Duration) {
        self.decoder.repeat_at = None;
        self.poll_filtered(active, Directions::None)
    }
    /// The direction pad moves focus while the sticks still walk and look.
    pub fn poll_field(&mut self, active: bool) -> (Option<Command>, Duration) {
        let b = self.decoder.bindings;
        if self.decoder.direction.is_some_and(|(axis, _)| b.movement.contains(&axis) || b.look.contains(&axis)) {
            self.decoder.repeat_at = None;
        }
        let (edge, delay) = self.poll_filtered(active, Directions::Pad);
        (self.decoder.navigation(edge, active, Instant::now()), delay)
    }
    pub fn poll(&mut self, active: bool) -> (Option<Command>, Duration) {
        self.poll_filtered(active, Directions::All)
    }
    /// Drain queued input even while inactive. Never forward an unfocused press.
    #[cfg(target_os = "linux")]
    fn poll_filtered(&mut self, active: bool, directions: Directions) -> (Option<Command>, Duration) {
        use std::os::unix::fs::OpenOptionsExt;
        let now = Instant::now();
        if self.device.is_none() && self.probe.is_none_or(|at| now >= at) {
            self.probe = Some(now + Duration::from_secs(1));
            self.device = (0..8).find_map(|i| {
                std::fs::OpenOptions::new()
                    .read(true)
                    .custom_flags(libc::O_NONBLOCK)
                    .open(format!("/dev/input/js{i}"))
                    .ok()
            });
        }
        let Some(device) = &mut self.device else {
            return (None, self.probe.unwrap().saturating_duration_since(now));
        };
        match drain(device, &mut self.decoder, active, directions) {
            Ok(cmd) => (cmd, Duration::from_millis(16)),
            Err(_) => {
                self.device = None;
                self.decoder = Decoder {
                    bindings: self.decoder.bindings,
                    ..Default::default()
                };
                (None, Duration::from_millis(200))
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    fn poll_filtered(&mut self, _: bool, _: Directions) -> (Option<Command>, Duration) {
        (None, Duration::from_secs(60))
    }
}
#[cfg(target_os = "linux")]
fn drain(
    input: &mut impl std::io::Read,
    decoder: &mut Decoder,
    active: bool,
    directions: Directions,
) -> std::io::Result<Option<Command>> {
    use std::io::ErrorKind;
    let mut result = None;
    for _ in 0..256 {
        let mut event = [0; 8];
        match input.read_exact(&mut event) {
            Ok(()) => {
                let cmd =
                    decoder.event(event[6], event[7], i16::from_ne_bytes([event[4], event[5]]));
                if directions == Directions::Pad && event[6] & 0x7f == 2 {
                    let b = decoder.bindings;
                    if b.movement.contains(&event[7]) || b.look.contains(&event[7]) {
                        // This axis can also drive menus. Never repeat it over the field.
                        if cmd.is_some() { decoder.repeat_at = None; }
                        continue;
                    }
                }
                if active && result.is_none()
                    && (directions != Directions::None || !matches!(cmd, Some(Command::Move(_))))
                {
                    result = cmd;
                }
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => break,
            Err(e) => return Err(e),
        }
    }
    Ok(result)
}
#[test]
fn no_phantom_presses_on_connect_or_stick_noise() {
    let mut d = Decoder::default();
    assert_eq!(d.event(0x81, 0, 1), None);
    assert_eq!(d.event(1, 0, 1), None);
    assert_eq!(d.event(1, 0, 0), None);
    assert_eq!(d.event(1, 0, 1), Some(Command::Accept));
    assert_eq!(d.event(2, 1, i16::MIN), Some(Command::Move(Navigate::Up)));
    assert_eq!(d.event(2, 1, -15000), None);
    assert_eq!(d.event(2, 1, -22000), None);
    assert_eq!(d.event(2, 1, 0), None);
    assert_eq!(d.event(2, 1, 22000), Some(Command::Move(Navigate::Down)));
    d.bindings.back = 5;
    assert_eq!(d.event(1, 5, 1), Some(Command::Back));
}
#[cfg(target_os = "linux")]
#[test]
fn unplug_and_unfocused_inputs_do_not_execute() {
    use std::io::Write;
    let (mut writer, mut reader) = std::os::unix::net::UnixStream::pair().unwrap();
    reader.set_nonblocking(true).unwrap();
    let mut d = Decoder::default();
    writer.write_all(&[0, 0, 0, 0, 1, 0, 1, 0]).unwrap();
    assert_eq!(drain(&mut reader, &mut d, false, Directions::All).unwrap(), None);
    assert_eq!(drain(&mut reader, &mut d, true, Directions::All).unwrap(), None);
    writer.write_all(&[0, 0, 0, 0, 1, 0, 1, 1]).unwrap();
    assert_eq!(
        drain(&mut reader, &mut d, true, Directions::All).unwrap(),
        Some(Command::Back)
    );
    // Stick and inventory button delivered in a single poll.
    let [lo, hi] = i16::MAX.to_ne_bytes();
    writer
        .write_all(&[0, 0, 0, 0, lo, hi, 2, 0, 0, 0, 0, 0, 1, 0, 1, 3])
        .unwrap();
    assert_eq!(
        drain(&mut reader, &mut d, true, Directions::None).unwrap(),
        Some(Command::Button(3))
    );
    assert_eq!(d.sticks(true)[0], Vec2::X);
    drop(writer);
    assert!(drain(&mut reader, &mut d, true, Directions::All).is_err());
}

#[test]
fn analog_dead_zone_diagonals_and_modal_release() {
    let mut d = Decoder::default();
    d.event(0x82, 1, i16::MIN);
    assert_eq!(d.sticks(true), [Vec2::ZERO; 2]);
    d.event(2, 1, 500);
    assert_eq!(d.sticks(true), [Vec2::ZERO; 2]);
    d.event(2, 1, -19660);
    assert!((d.sticks(true)[0].y - 0.5).abs() < 0.001);
    d.event(2, 0, i16::MAX);
    assert!((d.sticks(true)[0].length() - 1.).abs() < 0.001);
    d.sticks(false);
    assert_eq!(d.sticks(true)[0], Vec2::ZERO);
    d.event(2, 3, i16::MAX);
    assert_eq!(d.sticks(true), [Vec2::ZERO, Vec2::X]);
}

#[test]
fn profile_round_trip_and_held_control_suppression() {
    let mut d = Decoder::default();
    let mut b = d.bindings;
    std::mem::swap(&mut b.accept, &mut b.back);
    std::mem::swap(&mut b.movement, &mut b.look);
    b.invert_look_y = true;
    b.dead_zone_percent = 30;
    assert_eq!(d.event(1, 0, 1), Some(Command::Accept));
    d.event(2, 0, 32000);
    d.configure(serde_json::from_slice(&serde_json::to_vec(&b).unwrap()).unwrap())
        .unwrap();
    assert_eq!(d.sticks(true), [Vec2::ZERO; 2]);
    assert_eq!(d.event(1, 0, 1), None);
    d.event(1, 0, 0);
    assert_eq!(d.event(1, 0, 1), Some(Command::Back));
    d.event(2, 0, 0);
    d.sticks(true);
    d.event(2, 1, 32767);
    d.event(2, 3, 9000);
    assert_eq!(d.sticks(true), [Vec2::ZERO, Vec2::Y]);
    d.event(2, 3, 32767);
    assert_eq!(d.sticks(true)[0], Vec2::X);
    assert!(
        d.configure(Bindings {
            back: b.accept,
            ..b
        })
        .is_err()
    );
    assert_eq!(d.bindings, b);
    assert!(
        d.configure(Bindings {
            look: b.movement,
            ..b
        })
        .is_err()
    );
    assert!(
        d.configure(Bindings {
            dead_zone_percent: 81,
            ..b
        })
        .is_err()
    );
}

#[test]
fn hold_repeats_only_navigation_and_cancels_without_burst() {
    let mut d = Decoder::default();
    let now = Instant::now();
    let at = |ms| now + Duration::from_millis(ms);
    let down = Some(Command::Move(Navigate::Down));
    let edge = d.event(2, 7, 32000);
    assert_eq!(d.navigation(edge, true, now), down);
    assert_eq!(d.navigation(None, true, at(389)), None);
    assert_eq!(d.navigation(None, true, at(390)), down);
    assert_eq!(d.navigation(None, true, at(5000)), down);
    assert_eq!(d.navigation(None, true, at(5001)), None);
    assert_eq!(d.navigation(None, false, at(5100)), None);
    assert_eq!(d.navigation(None, true, at(5500)), None);
    let edge = d.event(2, 7, -32000);
    assert_eq!(
        d.navigation(edge, true, at(5600)),
        Some(Command::Move(Navigate::Up))
    );
    d.event(2, 7, 0);
    assert_eq!(d.navigation(None, true, at(6200)), None);
    for (button, action) in [
        (0, Command::Accept),
        (1, Command::Back),
        (3, Command::Button(3)),
    ] {
        let edge = d.event(1, button, 1);
        assert_eq!(d.navigation(edge, true, at(6500)), Some(action));
        assert_eq!(d.navigation(None, true, at(8000)), None);
        assert_eq!(d.event(1, button, 1), None);
    }
}

#[test]
fn remap_preserves_legacy_confirm_and_swaps_shortcuts() {
    let profile = Bindings {
        accept: 3,
        back: 9,
        ..Default::default()
    };
    let mut profile: Bindings =
        serde_json::from_str(&serde_json::to_string(&profile).unwrap()).unwrap();
    assert_eq!(profile.slots(), [3, 9, 2, 0, 4, 5, 6, 7, 8, 1]);
    profile = profile.remap(8, 3).unwrap().remap(6, 24).unwrap();
    assert_eq!(profile.slots(), [8, 9, 2, 0, 4, 5, 24, 7, 3, 1]);
    let mut d = Decoder::default();
    d.configure(profile).unwrap();
    for (i, n) in profile.slots().into_iter().enumerate() {
        let press = d.event(1, n, 1).unwrap();
        assert_eq!(profile.physical(press), Some(n));
        assert_eq!(
            profile.route(press),
            Some(match i {
                0 => Command::Accept,
                1 => Command::Back,
                _ => Command::Button(i as u8),
            })
        );
    }
    assert_eq!(profile.route(Command::Button(6)), None);
    assert!(profile.remap(10, 4).is_err());
    assert!(
        Bindings {
            shortcuts: Some([0; 8]),
            ..profile
        }
        .validate()
        .is_err()
    );
}
