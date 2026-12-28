//! Normalized surface contacts. Keep independent start positions for virtual sticks.
use glam::Vec2;
use winit::event::{Force, TouchPhase};
#[derive(Clone, Copy, Debug)]
pub struct Contact {
    pub id: u64,
    pub start: Vec2,
    pub at: Vec2,
    pub pressure: Option<f32>,
    pub altitude: Option<f32>,
}
#[derive(Default, Clone)]
pub struct Touches(Vec<Contact>);
impl Touches {
    pub fn iter(&self) -> impl Iterator<Item = &Contact> {
        self.0.iter()
    }
    pub fn clear(&mut self) {
        self.0.clear()
    }
    pub fn update(&mut self, id: u64, phase: TouchPhase, at: Vec2, force: Option<Force>) {
        if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) {
            self.0.retain(|c| c.id != id);
            return;
        }
        if !at.is_finite() {
            return;
        }
        let at = at.clamp(Vec2::ZERO, Vec2::ONE);
        let pressure = force
            .map(|f| f.normalized() as f32)
            .filter(|f| f.is_finite())
            .map(|f| f.clamp(0., 1.));
        let altitude = match force {
            Some(Force::Calibrated {
                altitude_angle: Some(a),
                ..
            }) if a.is_finite() => Some(a as f32),
            _ => None,
        };
        let c = Contact {
            id,
            start: at,
            at,
            pressure,
            altitude,
        };
        if let Some(old) = self.0.iter_mut().find(|c| c.id == id) {
            let start = if phase == TouchPhase::Moved {
                old.start
            } else {
                at
            };
            *old = Contact { start, ..c }
        } else if phase == TouchPhase::Started && self.0.len() < 32 {
            self.0.push(c)
        }
    }
}
#[test]
fn pen_and_finger_cancel_independently() {
    let mut t = Touches::default();
    t.update(1, TouchPhase::Started, Vec2::ZERO, None);
    t.update(
        2,
        TouchPhase::Started,
        Vec2::ONE,
        Some(Force::Calibrated {
            force: 3.,
            max_possible_force: 4.,
            altitude_angle: Some(std::f64::consts::FRAC_PI_2),
        }),
    );
    t.update(1, TouchPhase::Cancelled, Vec2::NAN, None);
    assert_eq!(t.iter().next().unwrap().pressure, Some(0.75));
    t.clear();
    assert_eq!(t.iter().count(), 0)
}
