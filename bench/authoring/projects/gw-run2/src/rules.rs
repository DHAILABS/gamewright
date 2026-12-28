//! Lantern Run's rules. Plain f64 arithmetic and no engine types, so the same
//! code runs in the window, in `./check` and in tests.
use serde::Deserialize;

/// `[x, y, w, h]` in arena units, with `x, y` the top-left corner.
pub type Rect = [f64; 4];
pub type Point = [f64; 2];

pub const HZ: u32 = 60;
/// Side of the player and warden squares.
pub const BODY: f64 = 10.;
pub const PLAYER_STEP: f64 = 1.5;
pub const DASH_STEP: f64 = 4.5;
/// Ticks a dash lasts, and ticks from its start until the next may start.
pub const DASH_TICKS: u32 = 10;
pub const DASH_COOLDOWN: u32 = 45;
/// The rules give this figure, not the exact root of one half.
#[allow(clippy::approx_constant)]
pub const DIAGONAL: f64 = 0.7071;
/// A lantern lights when the player centre is within this distance on both
/// axes, and goes dark when a warden centre is.
pub const REACH: f64 = 5.;

/// The layout a game is played on, as `level.json` gives it.
#[derive(Clone, Debug, Deserialize)]
pub struct Level {
    /// Width and height. The origin is the top-left corner and y grows downward.
    pub arena: Point,
    /// Where the player starts and returns to when caught.
    pub start: Point,
    pub lives: u32,
    #[serde(default)]
    pub walls: Vec<Rect>,
    #[serde(default)]
    pub lanterns: Vec<Point>,
    #[serde(default)]
    pub wardens: Vec<Patrol>,
    /// Closed unless every lantern is lit.
    pub gate: Rect,
}
/// A warden starts at `a` heading for `b` and walks between them for ever.
#[derive(Clone, Debug, Deserialize)]
pub struct Patrol {
    pub a: Point,
    pub b: Point,
    /// Units per tick along each axis.
    #[serde(default = "one")]
    pub speed: f64,
}
fn one() -> f64 {
    1.
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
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

/// The keys held during one tick.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Keys {
    pub left: bool,
    pub right: bool,
    pub up: bool,
    pub down: bool,
    pub dash: bool,
}

#[derive(Clone, Debug)]
pub struct Warden {
    /// Centre of the warden square.
    pub at: Point,
    /// True while it walks toward its patrol's `b`.
    pub outbound: bool,
}

#[derive(Clone, Debug)]
pub struct World {
    pub level: Level,
    /// Centre of the player square.
    pub player: Point,
    /// One per patrol of the level, in the same order.
    pub wardens: Vec<Warden>,
    /// One per lantern of the level, in the same order.
    pub lit: Vec<bool>,
    pub lives: u32,
    pub state: State,
    /// Ticks simulated while the state was `Playing`.
    pub time: u64,
    /// Ticks until a dash may start. A dash is ready at 0.
    pub cooldown: u32,
    /// Ticks left of the dash under way.
    pub dash_ticks: u32,
    /// Whether dash was held on the previous tick. A dash starts on a press.
    pub dash_held: bool,
}

/// The square of a player or warden centred on `c`, for drawing.
pub fn body(c: Point) -> Rect {
    [c[0] - BODY / 2., c[1] - BODY / 2., BODY, BODY]
}
/// A rectangle as its centre and its size. Overlap is decided on centres, so
/// a body's centre is used as it is and never rebuilt from a corner.
pub type Shape = (Point, Point);
pub fn shape(r: Rect) -> Shape {
    ([r[0] + r[2] / 2., r[1] + r[3] / 2.], [r[2], r[3]])
}
fn body_shape(c: Point) -> Shape {
    (c, [BODY, BODY])
}
/// True when, on both axes, the centres are strictly closer than half the
/// sum of the sizes. Rectangles that only touch do not overlap.
pub fn overlap(a: Shape, b: Shape) -> bool {
    (0..2).all(|i| (a.0[i] - b.0[i]).abs() < (a.1[i] + b.1[i]) / 2.)
}
/// True when the points are within `REACH` of each other on both axes.
fn near(a: Point, b: Point) -> bool {
    (0..2).all(|i| (a[i] - b[i]).abs() <= REACH)
}

impl World {
    pub fn new(level: Level) -> Self {
        Self {
            player: level.start,
            wardens: level
                .wardens
                .iter()
                .map(|p| Warden {
                    at: p.a,
                    outbound: true,
                })
                .collect(),
            lit: vec![false; level.lanterns.len()],
            lives: level.lives,
            state: State::Playing,
            time: 0,
            cooldown: 0,
            dash_ticks: 0,
            dash_held: false,
            level,
        }
    }
    pub fn lit_count(&self) -> usize {
        self.lit.iter().filter(|l| **l).count()
    }
    /// The gate is open only while every lantern is lit.
    pub fn gate_open(&self) -> bool {
        self.lit.iter().all(|l| *l)
    }
    pub fn dash_ready(&self) -> bool {
        self.cooldown == 0
    }
    /// May the player stand centred on `p`? Touching the arena edge is inside.
    fn free(&self, p: Point) -> bool {
        let half = BODY / 2.;
        let inside = (0..2).all(|i| p[i] - half >= 0. && p[i] + half <= self.level.arena[i]);
        let me = body_shape(p);
        inside
            && !self.level.walls.iter().any(|w| overlap(me, shape(*w)))
            && (self.gate_open() || !overlap(me, shape(self.level.gate)))
    }
    /// One fixed tick. Does nothing once the game is won or lost.
    pub fn tick(&mut self, keys: Keys) {
        if self.state != State::Playing {
            return;
        }
        self.time += 1;

        // 1. Cooldown and dash. A dash starts on a press, not while held.
        self.cooldown = self.cooldown.saturating_sub(1);
        if keys.dash && !self.dash_held && self.cooldown == 0 {
            self.dash_ticks = DASH_TICKS;
            self.cooldown = DASH_COOLDOWN;
        }
        self.dash_held = keys.dash;
        let mut step = PLAYER_STEP;
        if self.dash_ticks > 0 {
            self.dash_ticks -= 1;
            step = DASH_STEP;
        }

        // 2. Player: x first, then y from the new x. A blocked axis does not move.
        let axis = |plus: bool, minus: bool| f64::from(u8::from(plus)) - f64::from(u8::from(minus));
        let (dx, dy) = (axis(keys.right, keys.left), axis(keys.down, keys.up));
        if dx != 0. && dy != 0. {
            step *= DIAGONAL;
        }
        let x = [self.player[0] + dx * step, self.player[1]];
        if self.free(x) {
            self.player = x;
        }
        let y = [self.player[0], self.player[1] + dy * step];
        if self.free(y) {
            self.player = y;
        }

        // 3. Wardens: each axis toward the target, stopping on it, then turning round.
        for (warden, patrol) in self.wardens.iter_mut().zip(&self.level.wardens) {
            let goal = if warden.outbound { patrol.b } else { patrol.a };
            for (at, goal) in warden.at.iter_mut().zip(goal) {
                let left = goal - *at;
                if left.abs() <= patrol.speed {
                    *at = goal;
                } else {
                    *at += patrol.speed.copysign(left);
                }
            }
            if warden.at == goal {
                warden.outbound = !warden.outbound;
            }
        }

        // 4. Lanterns light near the player.
        for (lit, at) in self.lit.iter_mut().zip(&self.level.lanterns) {
            *lit |= near(self.player, *at);
        }

        // 5. Wardens douse the lanterns they stand near, closing the gate again.
        for (lit, at) in self.lit.iter_mut().zip(&self.level.lanterns) {
            *lit &= !self.wardens.iter().any(|w| near(w.at, *at));
        }

        // 6. Caught: one life however many wardens overlap. The cooldown stays.
        let me = body_shape(self.player);
        if self.wardens.iter().any(|w| overlap(me, body_shape(w.at))) {
            self.lives = self.lives.saturating_sub(1);
            self.player = self.level.start;
            self.dash_ticks = 0;
            if self.lives == 0 {
                self.state = State::Lost;
                return;
            }
        }

        // 7. Gate.
        if self.gate_open() && overlap(body_shape(self.player), shape(self.level.gate)) {
            self.state = State::Won;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const NONE: Keys = Keys {
        left: false,
        right: false,
        up: false,
        down: false,
        dash: false,
    };
    const RIGHT: Keys = Keys {
        right: true,
        ..NONE
    };
    const UP: Keys = Keys { up: true, ..NONE };
    const START: Point = [20., 90.];
    /// The default level with the player moved to `player`.
    fn world(player: Point) -> World {
        let level = serde_json::from_str(include_str!("../level.json")).unwrap();
        World {
            player,
            ..World::new(level)
        }
    }
    fn level(json: serde_json::Value) -> World {
        World::new(serde_json::from_value(json).unwrap())
    }
    fn run(w: &mut World, keys: Keys, ticks: u32) {
        for _ in 0..ticks {
            w.tick(keys);
        }
    }

    #[test]
    fn touching_is_not_overlapping() {
        let at = |x, y| shape([x, y, 10., 10.]);
        assert!(!overlap(at(0., 0.), at(10., 0.)));
        assert!(overlap(at(0.5, 0.), at(10., 9.5)));
        assert!(!overlap(at(0.5, 0.), at(10., 10.)));
        assert!(overlap(body_shape([5., 5.]), shape([9., 9., 30., 2.])));
    }
    #[test]
    fn a_wall_stops_the_player_where_the_next_step_would_overlap() {
        let mut w = world(START);
        run(&mut w, RIGHT, 200);
        // 95 touches the wall at x = 100, and 96.5 would overlap it.
        assert_eq!(w.player, [95., 90.]);
    }
    #[test]
    fn opposite_keys_cancel_and_the_arena_edge_holds() {
        let mut w = world(START);
        let both = Keys {
            left: true,
            right: true,
            ..NONE
        };
        run(&mut w, both, 10);
        assert_eq!(w.player, START);
        let up_left = Keys {
            left: true,
            up: true,
            ..NONE
        };
        run(&mut w, up_left, 500);
        // 15 units left in 1.06065 steps: 14 fit. Up runs into the top edge the same way.
        assert!((w.player[0] - (20. - 14. * 1.06065)).abs() < 1e-9);
        assert!(w.player[1] >= 5. && w.player[1] < 5. + 1.06065);
    }
    #[test]
    fn a_blocked_axis_does_not_stop_the_other() {
        let mut w = world([95., 90.]);
        let down_right = Keys {
            right: true,
            down: true,
            ..NONE
        };
        run(&mut w, down_right, 10);
        assert_eq!(w.player[0], 95.);
        assert!((w.player[1] - 100.6065).abs() < 1e-9);
    }
    #[test]
    fn a_warden_turns_on_its_target_without_waiting() {
        let mut w = world(START);
        run(&mut w, NONE, 100);
        assert_eq!(
            (w.wardens[0].at, w.wardens[0].outbound),
            ([250., 120.], false)
        );
        run(&mut w, NONE, 1);
        assert_eq!(w.wardens[0].at, [250., 119.]);
        run(&mut w, NONE, 99);
        assert_eq!(
            (w.wardens[0].at, w.wardens[0].outbound),
            ([250., 20.], true)
        );
    }
    #[test]
    fn a_warden_moves_its_speed_on_each_axis_and_stops_on_the_target() {
        let mut w = level(serde_json::json!({
            "arena": [100, 100], "start": [50, 90], "lives": 1, "gate": [0, 0, 5, 5],
            "wardens": [{"a": [10, 10], "b": [14, 30], "speed": 1.5}, {"a": [70, 70], "b": [60, 70]}]
        }));
        w.tick(NONE);
        assert_eq!(
            (w.wardens[0].at, w.wardens[1].at),
            ([11.5, 11.5], [69., 70.])
        );
        run(&mut w, NONE, 2);
        assert_eq!(w.wardens[0].at, [14., 14.5]);
        run(&mut w, NONE, 11);
        assert_eq!(
            (w.wardens[0].at, w.wardens[0].outbound),
            ([14., 30.], false)
        );
        w.tick(NONE);
        assert_eq!(w.wardens[0].at, [12.5, 28.5]);
    }
    #[test]
    fn a_lantern_lights_at_five_units_and_not_beyond() {
        let mut w = world([65., 36.5]);
        w.tick(UP);
        assert_eq!((w.player, w.lit_count()), ([65., 35.], 1));
        let mut w = world([65.5, 35.]);
        w.tick(NONE);
        assert_eq!(w.lit_count(), 0);
    }
    #[test]
    fn a_warden_douses_a_lantern_within_five_units_even_as_it_is_lit() {
        // The warden walks down x = 55 past the lantern at (60, 30).
        let mut w = level(serde_json::json!({
            "arena": [320, 180], "start": [70, 30], "lives": 3, "gate": [300, 10, 14, 30],
            "lanterns": [[60, 30], [200, 100]],
            "wardens": [{"a": [55, 10], "b": [55, 60], "speed": 1.0}]
        }));
        run(&mut w, NONE, 14);
        assert_eq!(
            (w.wardens[0].at, w.lit.clone()),
            ([55., 24.], vec![false, false])
        );
        w.player = [65., 30.];
        w.tick(NONE); // lit by the player and doused by the warden at y = 25 in one tick
        assert_eq!((w.lit.clone(), w.lives), (vec![false, false], 3));
        run(&mut w, NONE, 10);
        assert_eq!((w.wardens[0].at, w.lit[0]), ([55., 35.], false));
        w.tick(NONE); // the warden is 6 below the lantern now
        assert!(w.lit[0]);
    }
    #[test]
    fn the_gate_closes_again_when_a_lantern_goes_dark() {
        let mut w = level(serde_json::json!({
            "arena": [320, 180], "start": [280, 25], "lives": 3, "gate": [300, 10, 14, 30],
            "lanterns": [[100, 100]],
            "wardens": [{"a": [100, 80], "b": [100, 120], "speed": 1.0}]
        }));
        w.lit = vec![true];
        run(&mut w, RIGHT, 10);
        // Open so far: one more step right would walk in and win.
        assert_eq!(
            (w.player, w.gate_open(), w.state),
            ([295., 25.], true, State::Playing)
        );
        run(&mut w, NONE, 5);
        assert!(!w.gate_open());
        run(&mut w, RIGHT, 5);
        assert_eq!((w.player, w.state), ([295., 25.], State::Playing));
    }
    #[test]
    fn a_dash_runs_ten_ticks_at_triple_step_and_needs_a_fresh_press() {
        let dash = Keys {
            dash: true,
            ..RIGHT
        };
        let mut w = world([20., 150.]);
        w.tick(dash);
        assert_eq!(
            (w.player, w.dash_ready(), w.cooldown),
            ([24.5, 150.], false, 45)
        );
        run(&mut w, RIGHT, 9); // the dash goes on with the key released
        assert_eq!(w.player, [65., 150.]);
        w.tick(RIGHT);
        assert_eq!(w.player, [66.5, 150.]);
        run(&mut w, dash, 34); // pressed at cooldown 34 and held through to 0
        assert_eq!((w.cooldown, w.dash_ticks), (1, 0));
        run(&mut w, dash, 5);
        assert_eq!(
            (w.cooldown, w.dash_ticks, w.player[0]),
            (0, 0, 66.5 + 39. * 1.5)
        );
        w.tick(RIGHT);
        w.tick(dash); // released for a tick, so this is a press
        assert_eq!((w.cooldown, w.dash_ticks), (45, 9));
    }
    #[test]
    fn a_dash_stops_short_of_a_wall_and_is_scaled_on_diagonals() {
        let dash = Keys {
            dash: true,
            ..RIGHT
        };
        let mut w = world([88., 90.]);
        w.tick(dash); // 92.5 is free, 97 would overlap the wall at x = 100
        w.tick(dash);
        assert_eq!((w.player, w.dash_ticks), ([92.5, 90.], 8));
        let mut w = world([20., 150.]);
        w.tick(Keys { up: true, ..dash });
        assert_eq!(w.player, [20. + 4.5 * DIAGONAL, 150. - 4.5 * DIAGONAL]);
    }
    #[test]
    fn being_caught_ends_the_dash_but_not_the_cooldown() {
        let mut w = world([238., 20.]);
        w.tick(Keys {
            dash: true,
            ..RIGHT
        }); // to 242.5, 7.5 from the warden
        assert_eq!(
            (w.lives, w.player, w.dash_ticks, w.cooldown),
            (2, START, 0, 45)
        );
        w.tick(RIGHT);
        assert_eq!((w.player, w.cooldown), ([21.5, 90.], 44));
    }
    #[test]
    fn three_catches_lose_the_game_and_time_stops() {
        let mut w = world([250., 60.]);
        run(&mut w, NONE, 30);
        assert_eq!(w.lives, 3);
        w.tick(NONE); // the warden reaches y = 51, 9 from the player
        assert_eq!((w.lives, w.player, w.state), (2, START, State::Playing));
        w.player = [250., 55.];
        w.tick(NONE);
        w.player = [250., 55.];
        w.tick(NONE);
        assert_eq!(
            (w.lives, w.player, w.state, w.time),
            (0, START, State::Lost, 33)
        );
        let frozen = w.wardens[0].at;
        run(&mut w, RIGHT, 50);
        assert_eq!((w.time, w.player, w.wardens[0].at), (33, START, frozen));
    }
    #[test]
    fn the_gate_blocks_until_every_lantern_is_lit_and_then_wins() {
        let mut w = world([280., 25.]);
        w.wardens[0] = Warden {
            at: [250., 120.],
            outbound: false,
        };
        run(&mut w, RIGHT, 20);
        assert_eq!((w.player, w.state), ([295., 25.], State::Playing));
        w.lit = vec![true; 4];
        w.tick(RIGHT);
        assert_eq!((w.player, w.state, w.time), ([296.5, 25.], State::Won, 21));
        run(&mut w, RIGHT, 5);
        assert_eq!((w.player, w.time), ([296.5, 25.], 21));
    }
}
