//! Analytic vertical motion for a terrain walker. The host supplies floor
//! and optional headroom after horizontal collision. All values are metres.
#[derive(Clone, Copy, Debug, Default)]
pub struct Jump {
    arc: Option<(f64, f64)>,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Vertical {
    pub lift: f32,
    pub velocity: f32,
    pub launched: bool,
    pub bumped: bool,
    pub landed: bool,
}
impl Jump {
    pub fn airborne(&self) -> bool {
        self.arc.is_some()
    }
    pub fn reset(&mut self) {
        self.arc = None
    }
    /// A body that rises rises no further and falls from where it is.
    pub fn sink(&mut self) {
        if let Some((_, v)) = &mut self.arc {
            *v = v.min(0.)
        }
    }
    /// Be in a jump over floor 0 that began `seconds` ago with `impulse`.
    pub fn take_up(&mut self, impulse: f32, gravity: f32, seconds: f32) {
        let [v, g, t] = [impulse, gravity, seconds].map(f64::from);
        let height = t * (v - 0.5 * g * t);
        self.arc = (t >= 0. && height > 0.).then_some((height, v - g * t));
    }
    /// The launch impulse is edge-triggered. Requests made in flight expire.
    /// The ceiling is the highest allowed feet elevation, in the floor frame.
    pub fn advance(
        &mut self,
        dt: f32,
        gravity: f32,
        floor: f32,
        ceiling: Option<f32>,
        impulse: f32,
    ) -> Result<Vertical, &'static str> {
        if !dt.is_finite()
            || dt < 0.
            || !floor.is_finite()
            || !gravity.is_finite()
            || gravity <= 0.
            || !impulse.is_finite()
            || impulse < 0.
            || ceiling.is_some_and(|v| !v.is_finite())
        {
            return Err("invalid vertical movement");
        }
        let bottom = f64::from(floor);
        let limit = ceiling.map_or(f64::INFINITY, |v| f64::from(v.max(floor)));
        let g = f64::from(gravity);
        let mut time = f64::from(dt);
        let mut step = Vertical::default();
        let (mut y, mut v) = if let Some(arc) = self.arc {
            arc
        } else {
            if impulse == 0. || limit <= bottom {
                return Ok(step);
            }
            step.launched = true;
            (bottom, f64::from(impulse))
        };
        // Solve the first ceiling crossing, even when both endpoints are below it.
        if y > limit {
            y = limit;
            v = v.min(0.);
            step.bumped = true;
        } else if v > 0. {
            let clearance = limit - y;
            let discriminant = v * v - 2. * g * clearance;
            if discriminant >= 0. {
                let contact = 2. * clearance / (v + discriminant.sqrt());
                if contact <= time {
                    time -= contact;
                    y = limit;
                    v = 0.;
                    step.bumped = true;
                }
            }
        }
        let next = y + time * (v - 0.5 * g * time);
        let speed = v - g * time;
        if next < bottom || (next == bottom && speed <= 0.) {
            self.reset();
            step.landed = true;
        } else {
            step.lift = (next - bottom) as f32;
            step.velocity = speed as f32;
            if !step.lift.is_finite() || !step.velocity.is_finite() {
                return Err("vertical movement overflow");
            }
            self.arc = Some((next, speed));
        }
        Ok(step)
    }
}
#[test]
fn jump_is_rate_independent_and_cannot_chain_in_air() {
    for hz in [30, 60, 144] {
        let mut jump = Jump::default();
        let mut events = [0; 2];
        for i in 0..2 * hz {
            let state = jump
                .advance(
                    1. / hz as f32,
                    9.8,
                    3.,
                    None,
                    if i == 0 || i == hz / 2 { 5. } else { 0. },
                )
                .unwrap();
            if i + 1 == hz / 2 {
                assert!((state.lift - 1.275).abs() < 0.0001)
            }
            events[0] += u32::from(state.launched);
            events[1] += u32::from(state.landed);
        }
        assert_eq!(events, [1, 1]);
        assert!(!jump.airborne());
    }
}
#[test]
fn ceiling_sweep_and_floor_changes() {
    let mut jump = Jump::default();
    let f = jump.advance(1., 10., 0., Some(0.8), 5.).unwrap();
    assert!(f.launched && f.bumped && f.landed);
    assert!(!jump.advance(0.1, 10., 1., Some(0.), 5.).unwrap().launched);
    jump.advance(0.1, 10., 1., None, 5.).unwrap();
    assert!(jump.advance(f32::NAN, 10., 1., None, 0.).is_err());
    let downhill = jump.advance(0.1, 10., 0., None, 0.).unwrap();
    assert!((downhill.lift - 1.8).abs() < 0.0001);
    assert!(jump.advance(0.1, 10., 3., None, 0.).unwrap().landed);
    jump.advance(0., 10., 1., None, 5.).unwrap();
    jump.reset();
    assert!(!jump.airborne())
}
