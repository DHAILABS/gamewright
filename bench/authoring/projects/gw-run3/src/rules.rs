//! Lantern Run rules. Plain f64 and integers, no engine types, so the window,
//! `check`, `shot` and the tests all run exactly the same game.
use crate::level::{Level, Point, Rect};

pub const HZ: u32 = 60;
pub const PLAYER_SIZE: f64 = 10.;
pub const PLAYER_STEP: f64 = 1.5;
/// The rules give this factor to four places. It is not 1/√2.
#[allow(clippy::approx_constant)]
pub const DIAGONAL: f64 = 0.7071;
pub const DASH_STEP: f64 = 4.5;
pub const DASH_TICKS: u32 = 10;
pub const DASH_COOLDOWN: u32 = 45;
pub const WARDEN_SIZE: f64 = 10.;
/// How near, on each axis, the player lights a lantern and a warden douses it.
pub const LANTERN_REACH: f64 = 5.;

/// A rectangle by centre and size, the form the overlap rule is stated in.
#[derive(Clone, Copy)]
struct Body {
    centre: Point,
    size: Point,
}
impl Body {
    fn square(centre: Point, side: f64) -> Self {
        Self {
            centre,
            size: [side; 2],
        }
    }
    fn rect([x, y, w, h]: Rect) -> Self {
        Self {
            centre: [x + w / 2., y + h / 2.],
            size: [w, h],
        }
    }
    /// Strictly closer than half the summed sizes on both axes. Touching is not overlap.
    fn overlaps(self, other: Self) -> bool {
        (0..2)
            .all(|i| (self.centre[i] - other.centre[i]).abs() < (self.size[i] + other.size[i]) / 2.)
    }
    fn inside(self, arena: Point) -> bool {
        (0..2).all(|i| {
            self.centre[i] - self.size[i] / 2. >= 0.
                && self.centre[i] + self.size[i] / 2. <= arena[i]
        })
    }
}
fn near(a: Point, b: Point) -> bool {
    (0..2).all(|i| (a[i] - b[i]).abs() <= LANTERN_REACH)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Keys {
    pub left: bool,
    pub right: bool,
    pub up: bool,
    pub down: bool,
    pub dash: bool,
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

#[derive(Clone, Debug, PartialEq)]
pub struct Warden {
    pub at: Point,
    /// Heading for the patrol's `b` end, otherwise for `a`.
    pub outbound: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct World {
    pub level: Level,
    pub player: Point,
    /// One per patrol in the level, in level order.
    pub wardens: Vec<Warden>,
    /// One per lantern in the level, in level order.
    pub lit: Vec<bool>,
    pub lives: u32,
    pub state: State,
    /// Ticks simulated while the state was `Playing`.
    pub time: u64,
    /// Ticks until a dash may start again.
    pub cooldown: u32,
    /// Ticks left of the dash under way.
    pub dash_ticks: u32,
    /// Whether `dash` was held on the previous tick.
    pub dash_held: bool,
}
impl World {
    pub fn new(level: Level) -> Self {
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
            state: State::Playing,
            time: 0,
            cooldown: 0,
            dash_ticks: 0,
            dash_held: false,
            level,
        }
    }
    pub fn lit_count(&self) -> usize {
        self.lit.iter().filter(|lit| **lit).count()
    }
    /// The gate is open only while every lantern is lit.
    pub fn gate_open(&self) -> bool {
        self.lit.iter().all(|lit| *lit)
    }
    pub fn dash_ready(&self) -> bool {
        self.cooldown == 0
    }
    fn player_body(&self) -> Body {
        Body::square(self.player, PLAYER_SIZE)
    }
    /// Whether the player square may stand at `at`.
    fn free(&self, at: Point) -> bool {
        let body = Body::square(at, PLAYER_SIZE);
        body.inside(self.level.arena)
            && !(self.level.walls.iter()).any(|wall| body.overlaps(Body::rect(*wall)))
            && (self.gate_open() || !body.overlaps(Body::rect(self.level.gate)))
    }

    /// One fixed tick. Nothing happens once the game is won or lost.
    pub fn tick(&mut self, keys: Keys) {
        if self.state != State::Playing {
            return;
        }
        self.time += 1;
        let step = self.dash(keys.dash);
        self.move_player(keys, step);
        self.move_wardens();
        for (lit, lantern) in self.lit.iter_mut().zip(&self.level.lanterns) {
            *lit |= near(self.player, *lantern);
            *lit &= !self.wardens.iter().any(|warden| near(warden.at, *lantern));
        }
        let player = self.player_body();
        if (self.wardens.iter()).any(|w| player.overlaps(Body::square(w.at, WARDEN_SIZE))) {
            self.lives = self.lives.saturating_sub(1);
            self.player = self.level.start;
            self.dash_ticks = 0;
            if self.lives == 0 {
                self.state = State::Lost;
                return;
            }
        }
        if self.gate_open() && self.player_body().overlaps(Body::rect(self.level.gate)) {
            self.state = State::Won;
        }
    }

    /// Cooldown, then a dash on a fresh press, then this tick's step length.
    fn dash(&mut self, held: bool) -> f64 {
        self.cooldown = self.cooldown.saturating_sub(1);
        if held && !self.dash_held && self.cooldown == 0 {
            self.dash_ticks = DASH_TICKS;
            self.cooldown = DASH_COOLDOWN;
        }
        self.dash_held = held;
        if self.dash_ticks > 0 {
            self.dash_ticks -= 1;
            DASH_STEP
        } else {
            PLAYER_STEP
        }
    }

    /// X first, then y from the new x. A blocked axis does not move at all.
    fn move_player(&mut self, keys: Keys, mut step: f64) {
        let axis = |plus: bool, minus: bool| f64::from(u8::from(plus)) - f64::from(u8::from(minus));
        let delta = [axis(keys.right, keys.left), axis(keys.down, keys.up)];
        if delta[0] != 0. && delta[1] != 0. {
            step *= DIAGONAL;
        }
        for i in 0..2 {
            let mut to = self.player;
            to[i] += delta[i] * step;
            if self.free(to) {
                self.player = to;
            }
        }
    }

    /// Each axis steps toward the target without passing it. On the target, turn round.
    fn move_wardens(&mut self) {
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level::Patrol;
    const START: Point = [20., 90.];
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
    const LEFT: Keys = Keys { left: true, ..NONE };
    fn world() -> World {
        World::new(Level::standard())
    }
    fn run(world: &mut World, keys: Keys, ticks: u32) {
        for _ in 0..ticks {
            world.tick(keys);
        }
    }

    #[test]
    fn walls_and_arena_edges_stop_the_player_where_it_touches() {
        let mut w = world();
        run(&mut w, RIGHT, 80);
        assert_eq!(w.player, [95., 90.], "touching the wall at x = 100");
        let mut w = world();
        run(&mut w, LEFT, 80);
        assert_eq!(w.player, [5., 90.], "touching the arena's left edge");
        let mut w = world();
        let up_left = Keys { up: true, ..LEFT };
        run(&mut w, up_left, 200);
        assert!(w.player[0] >= 5. && w.player[0] < 5. + PLAYER_STEP);
        assert!(w.player[1] >= 5. && w.player[1] < 5. + PLAYER_STEP);
    }

    #[test]
    fn a_blocked_axis_leaves_the_other_one_moving() {
        let mut w = World {
            player: [95., 90.],
            ..world()
        };
        let down_right = Keys {
            down: true,
            ..RIGHT
        };
        run(&mut w, down_right, 2);
        assert_eq!(w.player[0], 95.);
        assert!((w.player[1] - (90. + 2. * PLAYER_STEP * DIAGONAL)).abs() < 1e-9);
    }

    #[test]
    fn opposite_keys_cancel() {
        let mut w = world();
        let all = Keys {
            left: true,
            right: true,
            up: true,
            down: true,
            dash: false,
        };
        run(&mut w, all, 5);
        assert_eq!(w.player, START);
        let both = Keys {
            left: true,
            ..RIGHT
        };
        run(&mut w, both, 1);
        assert_eq!(w.player, START);
    }

    #[test]
    fn the_warden_turns_round_on_each_end() {
        let mut w = world();
        let at = |w: &mut World, ticks| {
            run(w, NONE, ticks);
            w.wardens[0].at
        };
        assert_eq!(at(&mut w, 1), [250., 21.]);
        assert_eq!(at(&mut w, 99), [250., 120.]);
        assert_eq!(at(&mut w, 1), [250., 119.]);
        assert_eq!(at(&mut w, 99), [250., 20.]);
        assert_eq!(at(&mut w, 1), [250., 21.]);
    }

    #[test]
    fn a_warden_steps_along_each_axis_and_stops_on_its_target() {
        let mut level = Level::standard();
        level.wardens = vec![Patrol {
            a: [10., 10.],
            b: [40., 22.],
            speed: 4.,
        }];
        let mut w = World::new(level);
        let mut seen = vec![];
        for _ in 0..10 {
            w.tick(NONE);
            seen.push(w.wardens[0].at);
        }
        assert_eq!(seen[..3], [[14., 14.], [18., 18.], [22., 22.]]);
        assert_eq!(seen[3], [26., 22.]);
        assert_eq!(seen[6..], [[38., 22.], [40., 22.], [36., 18.], [32., 14.]]);
    }

    #[test]
    fn a_lantern_lights_at_exactly_five_units() {
        let mut w = World {
            player: [65., 35.],
            ..world()
        };
        w.tick(NONE);
        assert_eq!(w.lit, [true, false, false, false]);
        let mut w = World {
            player: [65.01, 30.],
            ..world()
        };
        w.tick(NONE);
        assert_eq!(w.lit_count(), 0);
    }

    #[test]
    fn a_warden_douses_the_lanterns_it_passes_and_the_gate_closes() {
        // The first warden walks from x = 130 along y = 60 at 1.5 a tick, past the lantern at (160, 60).
        let mut w = World::new(Level::sample());
        w.lit = vec![true; 3];
        run(&mut w, NONE, 16);
        assert_eq!((w.wardens[0].at, w.gate_open()), ([154., 60.], true));
        w.tick(NONE);
        assert_eq!((w.wardens[0].at, w.gate_open()), ([155.5, 60.], false));
        assert_eq!(w.lit, [false, true, true]);
        // The gate at [10, 150, 20, 20] blocks again.
        w.player = [36., 160.];
        w.tick(LEFT);
        assert_eq!((w.player, w.state), ([36., 160.], State::Playing));
    }

    #[test]
    fn a_lantern_lit_under_a_warden_is_dark_by_the_end_of_the_tick() {
        let mut w = World::new(Level::sample());
        w.wardens[0].at = [153.5, 60.];
        w.player = [165., 60.];
        w.tick(NONE);
        // The warden at 155 is 5 from the lantern and 10 from the player: it douses and only touches.
        assert_eq!(
            (w.wardens[0].at, w.lit[0], w.lives),
            ([155., 60.], false, 2)
        );
        let mut w = World::new(Level::sample());
        w.player = [165., 65.];
        w.tick(NONE);
        assert!(w.lit[0]);
    }

    #[test]
    fn touching_a_warden_is_safe_and_overlapping_any_of_them_costs_a_life() {
        // After the tick the warden is at (250, 21).
        let mut w = World {
            player: [240., 21.],
            ..world()
        };
        w.tick(NONE);
        assert_eq!((w.lives, w.player), (3, [240., 21.]));
        let mut w = World {
            player: [240.5, 30.5],
            ..world()
        };
        w.tick(NONE);
        assert_eq!((w.lives, w.player, w.state), (2, START, State::Playing));
        // The sample level's second warden is at (230, 61) after the tick.
        let mut w = World::new(Level::sample());
        w.player = [225., 68.];
        w.tick(NONE);
        assert_eq!((w.lives, w.player), (1, [160., 90.]));
    }

    #[test]
    fn the_last_life_ends_the_game_and_stops_time() {
        let mut w = World {
            player: [250., 25.],
            lives: 1,
            lit: vec![true; 4],
            ..world()
        };
        w.tick(NONE);
        assert_eq!((w.lives, w.state, w.time), (0, State::Lost, 1));
        assert_eq!(w.player, START);
        let frozen = w.clone();
        run(&mut w, RIGHT, 10);
        assert_eq!(w, frozen);
    }

    #[test]
    fn the_gate_blocks_until_every_lantern_is_lit() {
        let near = World {
            player: [294.5, 25.],
            ..world()
        };
        let mut closed = near.clone();
        run(&mut closed, RIGHT, 3);
        assert_eq!(
            (closed.player, closed.state),
            ([294.5, 25.], State::Playing)
        );
        let mut open = World {
            lit: vec![true; 4],
            ..near
        };
        open.tick(RIGHT);
        assert_eq!(
            (open.player, open.state, open.time),
            ([296., 25.], State::Won, 1)
        );
        run(&mut open, RIGHT, 5);
        assert_eq!((open.player, open.time), ([296., 25.], 1));
    }

    #[test]
    fn a_dash_lasts_ten_ticks_and_is_ready_again_after_forty_five() {
        let mut w = world();
        let dash = Keys { dash: true, ..NONE };
        w.tick(Keys {
            dash: true,
            ..RIGHT
        });
        assert_eq!((w.player, w.dash_ready()), ([24.5, 90.], false));
        run(&mut w, NONE, 5);
        run(&mut w, RIGHT, 4);
        assert_eq!(
            w.player,
            [42.5, 90.],
            "dash ticks pass whether or not the player moves"
        );
        w.tick(RIGHT);
        assert_eq!(w.player, [44., 90.]);
        run(&mut w, dash, 34);
        assert_eq!((w.time, w.dash_ready()), (45, false));
        w.tick(dash);
        assert_eq!((w.time, w.dash_ready()), (46, true));
        // Still held from before: no new dash until it is released and pressed again.
        run(
            &mut w,
            Keys {
                dash: true,
                ..RIGHT
            },
            2,
        );
        assert_eq!((w.player, w.dash_ready()), ([47., 90.], true));
        w.tick(RIGHT);
        w.tick(Keys {
            dash: true,
            ..RIGHT
        });
        assert_eq!((w.player, w.dash_ready()), ([53., 90.], false));
    }

    #[test]
    fn a_dash_stops_short_of_a_wall_and_shortens_on_diagonals() {
        let mut w = World {
            player: [88., 90.],
            ..world()
        };
        w.tick(Keys {
            dash: true,
            ..RIGHT
        });
        assert_eq!(w.player, [92.5, 90.]);
        run(&mut w, RIGHT, 9);
        assert_eq!(
            w.player,
            [92.5, 90.],
            "4.5 more would overlap the wall at x = 100"
        );
        run(&mut w, RIGHT, 3);
        assert_eq!(w.player, [94., 90.]);
        let mut w = world();
        w.tick(Keys {
            dash: true,
            down: true,
            ..RIGHT
        });
        let step = DASH_STEP * DIAGONAL;
        assert_eq!(w.player, [20. + step, 90. + step]);
    }

    #[test]
    fn being_caught_ends_the_dash_and_keeps_the_cooldown() {
        let mut w = World {
            player: [236., 21.],
            ..world()
        };
        w.tick(Keys {
            dash: true,
            ..RIGHT
        });
        assert_eq!(
            (w.lives, w.player, w.dash_ticks, w.cooldown),
            (2, START, 0, 45)
        );
        w.tick(RIGHT);
        assert_eq!((w.player, w.cooldown), ([21.5, 90.], 44));
    }
}
