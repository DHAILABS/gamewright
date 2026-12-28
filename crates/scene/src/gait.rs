//! Distance-driven gait timing shared by procedural animation and step cues.
//! Pass displacement after collision resolution, in world metres.
mod air;
pub use air::{Jump, Vertical};
use glam::{Quat, Vec3};
use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug)]
pub struct Gait {
    pub cycle_m: f32,
    pub max_speed: f32,
    pub response: f32,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Stride {
    pub phase: f32,
    pub direction: Vec3,
    pub weight: f32,
    pub seconds: f32,
    pub contacts: u64,
}
impl Gait {
    /// Return the number of half-cycle crossings. Ignore vertical motion,
    /// teleports and invalid frames. Positive model yaw turns +X toward +Z.
    pub fn advance(self, state: &mut Stride, delta: Vec3, dt: f32, yaw: f32) -> u32 {
        self.advance_at(state, delta, dt, yaw, 0.)
    }
    /// Emit alternating contacts at the supplied phase in radians, and
    /// again every PI. Timing is independent of the pose blend and FPS.
    pub fn advance_at(
        self,
        state: &mut Stride,
        delta: Vec3,
        dt: f32,
        yaw: f32,
        contact: f32,
    ) -> u32 {
        if !contact.is_finite()
            || !dt.is_finite()
            || dt <= 0.
            || !yaw.is_finite()
            || !delta.is_finite()
            || !self.cycle_m.is_finite()
            || self.cycle_m <= 0.
            || !self.response.is_finite()
            || self.response <= 0.
            || !self.max_speed.is_finite()
            || self.max_speed <= 0.
        {
            return 0;
        }
        state.seconds += dt;
        let flat = delta.with_y(0.);
        let meters = flat.length();
        let walking = meters > 0.0001 && meters <= dt * self.max_speed + 0.001;
        let alpha = 1. - (-dt * self.response).exp();
        let mut count = 0;
        if walking {
            let local = Quat::from_rotation_y(yaw) * (flat / meters);
            state.direction = if state.weight < 0.05 {
                local
            } else {
                state.direction.lerp(local, alpha)
            };
            let next = state.phase + meters * TAU / self.cycle_m;
            let half = std::f32::consts::PI;
            let phase = contact.rem_euclid(half);
            let crossed = |a: f32| ((a - phase) / half).floor();
            count = (crossed(next) - crossed(state.phase)) as u32;
            state.phase = next % TAU;
            state.contacts = state.contacts.wrapping_add(u64::from(count));
        }
        state.weight += ((walking as u8 as f32) - state.weight) * alpha;
        count
    }
}
#[test]
fn contact_counts_follow_actual_travel() {
    let gait = Gait {
        cycle_m: 2.,
        max_speed: 4.,
        response: 17.,
    };
    for frames in [1, 30, 60, 144] {
        let mut state = Stride::default();
        let dt = 1. / frames as f32;
        for _ in 0..frames {
            gait.advance(&mut state, Vec3::X * 3.4 * dt, dt, 0.);
        }
        assert_eq!(state.contacts, 3);
        assert_eq!(gait.advance(&mut state, Vec3::Y, 0.1, 0.), 0);
        assert_eq!(gait.advance(&mut state, Vec3::X * 20., 0.1, 0.), 0);
        assert_eq!(state.contacts, 3);
        assert!(state.weight < 0.05);
    }
}

#[test]
fn heel_strikes_at_quarter_and_three_quarter_phase() {
    let gait = Gait {
        cycle_m: 2.,
        max_speed: 6.,
        response: 17.,
    };
    for hz in [30, 60, 144] {
        let mut state = Stride::default();
        for tick in 1..=hz * 10 {
            let dt = 1. / hz as f32;
            let d = tick as f32 * dt * 1.37;
            gait.advance_at(
                &mut state,
                Vec3::Z * dt * 1.37,
                dt,
                0.,
                std::f32::consts::FRAC_PI_2,
            );
            assert_eq!(state.contacts, (d + 0.5).floor() as u64, "{hz} {tick}");
        }
    }
    let mut s = Stride::default();
    let mut step = |d| gait.advance_at(&mut s, Vec3::Z * d, 1., 0., std::f32::consts::FRAC_PI_2);
    assert_eq!(step(0.5), 1);
    assert_eq!(step(0.), 0);
    assert_eq!(step(4.), 4);
}

#[path = "gait/matching.rs"]
pub mod matching;
pub mod rig;
