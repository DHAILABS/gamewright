//! Lantern Run rules: a pure fixed-tick simulation with no engine, window or GPU types.
//! Units are arena units, origin top-left, X right and Y down. One `step` is one tick.
use crate::level::Level;
use std::rc::Rc;

pub const HZ: u32 = 60;
pub const PLAYER_SIZE: f64 = 10.;
pub const PLAYER_STEP: f64 = 1.5;
pub const DASH_STEP: f64 = 4.5;
pub const DASH_TICKS: u32 = 10;
pub const DASH_COOLDOWN: u32 = 45;
/// The brief fixes this factor at four decimals, so it is not `FRAC_1_SQRT_2`.
#[allow(clippy::approx_constant)]
pub const DIAGONAL: f64 = 0.7071;
/// The player lights a lantern, and a warden douses one, within this distance on both axes.
pub const LANTERN_REACH: f64 = 5.;
pub const WARDEN_SIZE: f64 = 10.;

/// Axis-aligned rectangle held by its centre, so overlap tests need no conversion.
/// Level files write it as `[x, y, w, h]` with `x, y` the top-left corner.
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(from = "[f64; 4]")]
pub struct Rect {
    pub centre: [f64; 2],
    pub size: [f64; 2],
}
impl From<[f64; 4]> for Rect {
    fn from([x, y, w, h]: [f64; 4]) -> Self {
        Self::corner(x, y, w, h)
    }
}
impl Rect {
    pub const fn corner(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self {
            centre: [x + w / 2., y + h / 2.],
            size: [w, h],
        }
    }
    pub const fn square(centre: [f64; 2], size: f64) -> Self {
        Self {
            centre,
            size: [size, size],
        }
    }
    pub fn top_left(&self) -> [f64; 2] {
        [0, 1].map(|i| self.centre[i] - self.size[i] / 2.)
    }
    /// Strict on both axes: rectangles that only touch do not overlap.
    pub fn overlaps(&self, other: &Rect) -> bool {
        (0..2)
            .all(|i| (self.centre[i] - other.centre[i]).abs() < (self.size[i] + other.size[i]) / 2.)
    }
    fn inside(&self, arena: [f64; 2]) -> bool {
        (0..2).all(|i| {
            self.centre[i] - self.size[i] / 2. >= 0.
                && self.centre[i] + self.size[i] / 2. <= arena[i]
        })
    }
}
fn within_reach(a: [f64; 2], b: [f64; 2]) -> bool {
    (0..2).all(|i| (a[i] - b[i]).abs() <= LANTERN_REACH)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Playing,
    Won,
    Lost,
}
impl State {
    pub fn name(self) -> &'static str {
        match self {
            State::Playing => "playing",
            State::Won => "won",
            State::Lost => "lost",
        }
    }
}

/// Keys held during one tick. Opposite directions cancel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Keys {
    pub left: bool,
    pub right: bool,
    pub up: bool,
    pub down: bool,
    pub dash: bool,
}
impl Keys {
    pub fn union(self, other: Keys) -> Keys {
        Keys {
            left: self.left || other.left,
            right: self.right || other.right,
            up: self.up || other.up,
            down: self.down || other.down,
            dash: self.dash || other.dash,
        }
    }
    fn axes(self) -> [f64; 2] {
        let axis = |plus: bool, minus: bool| f64::from(i8::from(plus) - i8::from(minus));
        [axis(self.right, self.left), axis(self.down, self.up)]
    }
}

/// A warden on its patrol between the level's `a` and `b`.
#[derive(Clone, Debug, PartialEq)]
pub struct Warden {
    pub at: [f64; 2],
    /// Heading for `b` when true, for `a` when false.
    pub outbound: bool,
}
/// A dash needs a fresh press of the key and an expired cooldown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dash {
    /// Ticks of the current dash still to run.
    pub ticks: u32,
    pub cooldown: u32,
    /// Whether the key was held on the previous tick.
    held: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct World {
    pub level: Rc<Level>,
    pub player: [f64; 2],
    /// In level order, like `lit`.
    pub wardens: Vec<Warden>,
    pub lit: Vec<bool>,
    pub lives: u32,
    pub dash: Dash,
    pub state: State,
    /// Ticks simulated while the state was `Playing`.
    pub time: u64,
}
impl World {
    pub fn new(level: Rc<Level>) -> Self {
        Self {
            player: level.start,
            wardens: level
                .wardens
                .iter()
                .map(|patrol| Warden {
                    at: patrol.a,
                    outbound: true,
                })
                .collect(),
            lit: vec![false; level.lanterns.len()],
            lives: level.lives,
            dash: Dash::default(),
            state: State::Playing,
            time: 0,
            level,
        }
    }
    pub fn lit_count(&self) -> usize {
        self.lit.iter().filter(|lit| **lit).count()
    }
    /// Open only while every lantern is lit, so it closes again when one is doused.
    pub fn gate_open(&self) -> bool {
        self.lit.iter().all(|lit| *lit)
    }
    pub fn dash_ready(&self) -> bool {
        self.dash.cooldown == 0
    }
    pub fn player_rect(&self) -> Rect {
        Rect::square(self.player, PLAYER_SIZE)
    }

    /// Advance one tick. Nothing moves once the game is won or lost.
    pub fn step(&mut self, keys: Keys) {
        if self.state != State::Playing {
            return;
        }
        self.time += 1;
        let step = self.dash_step(keys.dash);
        self.move_player(keys, step);
        self.move_wardens();
        let level = &self.level;
        for (lit, lantern) in self.lit.iter_mut().zip(&level.lanterns) {
            if within_reach(self.player, *lantern) {
                *lit = true;
            }
            if self.wardens.iter().any(|w| within_reach(w.at, *lantern)) {
                *lit = false;
            }
        }
        let body = self.player_rect();
        let caught = |w: &Warden| body.overlaps(&Rect::square(w.at, WARDEN_SIZE));
        if self.wardens.iter().any(caught) {
            self.lives = self.lives.saturating_sub(1);
            self.player = level.start;
            self.dash.ticks = 0;
            if self.lives == 0 {
                self.state = State::Lost;
                return;
            }
        }
        if self.gate_open() && self.player_rect().overlaps(&level.gate) {
            self.state = State::Won;
        }
    }

    /// Run the cooldown, start a dash on a fresh press, and return this tick's step.
    fn dash_step(&mut self, held: bool) -> f64 {
        let dash = &mut self.dash;
        dash.cooldown = dash.cooldown.saturating_sub(1);
        if held && !dash.held && dash.cooldown == 0 {
            dash.ticks = DASH_TICKS;
            dash.cooldown = DASH_COOLDOWN;
        }
        dash.held = held;
        if dash.ticks > 0 {
            dash.ticks -= 1;
            DASH_STEP
        } else {
            PLAYER_STEP
        }
    }
    /// May the player square stand with its centre here?
    fn free(&self, centre: [f64; 2]) -> bool {
        let body = Rect::square(centre, PLAYER_SIZE);
        body.inside(self.level.arena)
            && !self.level.walls.iter().any(|wall| body.overlaps(wall))
            && (self.gate_open() || !body.overlaps(&self.level.gate))
    }
    /// X first, then Y from the new X. A blocked axis does not move at all.
    fn move_player(&mut self, keys: Keys, step: f64) {
        let [dx, dy] = keys.axes();
        let step = if dx != 0. && dy != 0. {
            step * DIAGONAL
        } else {
            step
        };
        let x = [self.player[0] + dx * step, self.player[1]];
        if self.free(x) {
            self.player = x;
        }
        let y = [self.player[0], self.player[1] + dy * step];
        if self.free(y) {
            self.player = y;
        }
    }
    /// Each axis closes on the target by the warden's speed and stops on it instead of
    /// passing. Standing on the target, the warden turns for the other end.
    fn move_wardens(&mut self) {
        for (warden, patrol) in self.wardens.iter_mut().zip(&self.level.wardens) {
            let goal = if warden.outbound { patrol.b } else { patrol.a };
            for (at, goal) in warden.at.iter_mut().zip(goal) {
                let gap = goal - *at;
                if gap.abs() <= patrol.speed {
                    *at = goal;
                } else {
                    *at += patrol.speed.copysign(gap);
                }
            }
            if warden.at == goal {
                warden.outbound = !warden.outbound;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const STILL: Keys = Keys {
        left: false,
        right: false,
        up: false,
        down: false,
        dash: false,
    };
    const RIGHT: Keys = Keys {
        right: true,
        ..STILL
    };
    const DASH: Keys = Keys {
        dash: true,
        ..STILL
    };
    fn world() -> World {
        World::new(Rc::new(Level::default_for_tests()))
    }
    /// An open arena with the given lanterns and wardens. The player starts at (50, 50).
    fn open(lanterns: serde_json::Value, wardens: serde_json::Value) -> World {
        let level = json!({"arena": [320, 180], "start": [50, 50], "lives": 3,
            "lanterns": lanterns, "wardens": wardens, "gate": [300, 150, 10, 10]});
        World::new(Rc::new(serde_json::from_value(level).unwrap()))
    }
    fn run(world: &mut World, keys: Keys, ticks: u32) {
        for _ in 0..ticks {
            world.step(keys);
        }
    }
    #[test]
    fn touching_rectangles_do_not_overlap() {
        let wall = Rect::corner(100., 0., 10., 110.);
        assert!(!Rect::square([95., 50.], 10.).overlaps(&wall));
        assert!(Rect::square([95.5, 50.], 10.).overlaps(&wall));
        assert!(!Rect::square([105., 115.], 10.).overlaps(&wall));
    }
    #[test]
    fn a_blocked_axis_does_not_move_at_all() {
        let mut world = world();
        run(&mut world, RIGHT, 60);
        // 50 steps reach x = 95, touching the wall at x = 100. The next would overlap.
        assert_eq!(world.player, [95., 90.]);
        let slide = Keys {
            down: true,
            ..RIGHT
        };
        run(&mut world, slide, 10);
        assert_eq!(world.player[0], 95.);
        assert!((world.player[1] - (90. + 10. * 1.06065)).abs() < 1e-9);
    }
    #[test]
    fn opposite_keys_cancel_and_the_arena_holds_the_player() {
        let mut world = world();
        let all = Keys {
            left: true,
            right: true,
            up: true,
            down: true,
            dash: false,
        };
        run(&mut world, all, 5);
        assert_eq!(world.player, [20., 90.]);
        let left = Keys {
            left: true,
            ..STILL
        };
        run(&mut world, left, 30);
        assert_eq!(world.player, [5., 90.]);
    }
    #[test]
    fn warden_stops_on_each_end_and_turns() {
        let mut world = world();
        run(&mut world, STILL, 100);
        assert_eq!(world.wardens[0].at, [250., 120.]);
        run(&mut world, STILL, 1);
        assert_eq!(world.wardens[0].at, [250., 119.]);
        run(&mut world, STILL, 99);
        assert_eq!(world.wardens[0].at, [250., 20.]);
        run(&mut world, STILL, 1);
        assert_eq!(world.wardens[0].at, [250., 21.]);
    }
    #[test]
    fn a_warden_moves_its_speed_along_each_axis() {
        let patrol = json!([{"a": [100, 100], "b": [107, 102], "speed": 3.0}]);
        let mut world = open(json!([]), patrol);
        let mut seen = vec![];
        for _ in 0..6 {
            world.step(STILL);
            seen.push(world.wardens[0].at);
        }
        // Y arrives first and waits. The turn comes once both axes stand on the target.
        let expected = [[103., 102.], [106., 102.], [107., 102.]];
        assert_eq!(seen[..3], expected);
        assert_eq!(seen[3..], [[104., 100.], [101., 100.], [100., 100.]]);
    }
    #[test]
    fn caught_three_times_is_lost_and_time_stops() {
        let mut world = world();
        world.player = [250., 60.];
        run(&mut world, STILL, 31);
        assert_eq!((world.lives, world.player), (2, [20., 90.]));
        world.player = world.wardens[0].at;
        world.step(STILL);
        world.player = world.wardens[0].at;
        world.step(STILL);
        assert_eq!((world.lives, world.state, world.time), (0, State::Lost, 33));
        let frozen = world.clone();
        run(&mut world, RIGHT, 10);
        assert_eq!(world, frozen);
    }
    #[test]
    fn any_warden_catches_and_one_tick_costs_one_life() {
        let twins = json!([{"a": [50, 50], "b": [50, 50]}, {"a": [52, 50], "b": [52, 50]}]);
        let mut world = open(json!([]), twins);
        world.player = [100., 50.];
        world.step(STILL);
        assert_eq!(world.lives, 3);
        world.player = [58., 50.];
        world.step(STILL);
        // Back on the start, which both wardens cover, so the next tick costs another life.
        assert_eq!((world.lives, world.player), (2, [50., 50.]));
        world.step(STILL);
        assert_eq!(world.lives, 1);
    }
    #[test]
    fn the_gate_blocks_until_every_lantern_is_lit() {
        let mut world = world();
        world.player = [290., 25.];
        run(&mut world, RIGHT, 10);
        // Closed: the step to x = 296 would overlap the gate, so the square stays short of it.
        assert_eq!((world.player, world.state), ([294.5, 25.], State::Playing));
        world.lit = vec![true; 4];
        world.step(RIGHT);
        assert_eq!((world.player, world.state), ([296., 25.], State::Won));
    }
    #[test]
    fn a_lantern_lights_within_reach_on_both_axes() {
        let mut world = world();
        world.player = [53.5, 35.];
        world.step(STILL);
        assert_eq!(world.lit_count(), 0);
        world.step(RIGHT);
        assert_eq!(world.lit, [true, false, false, false]);
    }
    #[test]
    fn a_warden_douses_lanterns_in_reach_and_the_gate_closes_again() {
        // The warden walks from x = 80 toward the lantern at x = 100, one unit per tick.
        let patrol = json!([{"a": [80, 120], "b": [100, 120], "speed": 1.0}]);
        let mut world = open(json!([[100, 120], [50, 50]]), patrol);
        world.lit[0] = true;
        world.step(STILL);
        assert_eq!(
            (world.lit.clone(), world.gate_open()),
            (vec![true, true], true)
        );
        run(&mut world, STILL, 13);
        assert_eq!(world.wardens[0].at, [94., 120.]);
        assert!(world.gate_open());
        world.step(STILL);
        assert_eq!(
            (world.lit.clone(), world.gate_open()),
            (vec![false, true], false)
        );
    }
    #[test]
    fn dousing_beats_lighting_in_the_same_tick() {
        // The lantern sits between the player and a standing warden, in reach of both.
        let mut world = open(json!([[55, 65]]), json!([{"a": [55, 70], "b": [55, 70]}]));
        world.player = [55., 60.];
        world.step(STILL);
        assert_eq!((world.lit.clone(), world.lives), (vec![false], 3));
        let mut alone = open(json!([[55, 65]]), json!([]));
        alone.player = [55., 60.];
        alone.step(STILL);
        assert_eq!(alone.lit, [true]);
    }
    #[test]
    fn a_dash_runs_ten_fast_ticks_and_needs_a_fresh_press_after_the_cooldown() {
        let mut world = open(json!([]), json!([]));
        let dash_right = Keys {
            dash: true,
            ..RIGHT
        };
        world.step(dash_right);
        assert_eq!((world.player, world.dash_ready()), ([54.5, 50.], false));
        // The dash keeps going with the key released, and holding it does not restart it.
        run(&mut world, RIGHT, 9);
        assert_eq!(world.player, [95., 50.]);
        run(&mut world, dash_right, 35);
        assert_eq!((world.player, world.dash_ready()), ([147.5, 50.], false));
        world.step(dash_right);
        assert_eq!((world.player, world.dash_ready()), ([149., 50.], true));
        // Ready, but the key has been down since before: release and press again.
        world.step(dash_right);
        assert_eq!(world.player, [150.5, 50.]);
        world.step(RIGHT);
        world.step(dash_right);
        assert_eq!((world.player, world.dash_ready()), ([156.5, 50.], false));
    }
    #[test]
    fn a_dash_is_slowed_on_diagonals_and_can_stop_short_of_a_wall() {
        let mut world = world();
        world.player = [92., 90.];
        world.step(Keys {
            dash: true,
            ..RIGHT
        });
        // 96.5 would overlap the wall at x = 100, so the dash tick is spent standing still.
        assert_eq!((world.player, world.dash.ticks), ([92., 90.], 9));
        world.step(Keys {
            left: true,
            up: true,
            ..STILL
        });
        let diagonal = 4.5 * DIAGONAL;
        assert!((world.player[0] - (92. - diagonal)).abs() < 1e-9);
        assert!((world.player[1] - (90. - diagonal)).abs() < 1e-9);
    }
    #[test]
    fn being_caught_ends_the_dash_but_not_the_cooldown() {
        let mut world = open(json!([]), json!([{"a": [100, 50], "b": [100, 50]}]));
        world.player = [80., 50.];
        world.step(DASH);
        world.step(RIGHT);
        world.step(RIGHT);
        // 84.5 and 89 are still clear of the warden. The next dash tick reaches 93.5.
        world.step(RIGHT);
        assert_eq!((world.lives, world.player), (2, [50., 50.]));
        assert_eq!((world.dash.ticks, world.dash.cooldown), (0, 42));
        world.step(RIGHT);
        assert_eq!(world.player, [51.5, 50.]);
    }
}
