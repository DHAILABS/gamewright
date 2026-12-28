//! Game rules. One call to [`Game::tick`] advances the world by 1/60 s.

use crate::level::Level;

pub const TICKS_PER_SECOND: u32 = 60;

pub const PLAYER_SIZE: f64 = 10.0;
pub const PLAYER_STEP: f64 = 1.5;
/// The rules give this rounded figure, not 1/√2.
#[allow(clippy::approx_constant)]
pub const DIAGONAL_FACTOR: f64 = 0.7071;

/// A dash replaces the step for `DASH_TICKS` ticks; `DASH_COOLDOWN` ticks pass
/// from its first tick until the next one may start.
pub const DASH_STEP: f64 = 4.5;
pub const DASH_TICKS: u32 = 10;
pub const DASH_COOLDOWN: u32 = 45;

/// A lantern lights when the player centre is within this distance on both
/// axes, and goes dark when a warden centre is.
pub const LANTERN_REACH: f64 = 5.0;

pub const WARDEN_SIZE: f64 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vec2 {
    pub x: f64,
    pub y: f64,
}

/// Axis-aligned rectangle, `x, y` is the top-left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn centered(c: Vec2, w: f64, h: f64) -> Rect {
        Rect { x: c.x - w / 2.0, y: c.y - h / 2.0, w, h }
    }

    pub fn center(&self) -> Vec2 {
        Vec2 { x: self.x + self.w / 2.0, y: self.y + self.h / 2.0 }
    }

    /// Strict overlap: rectangles that only touch do not overlap.
    pub fn overlaps(&self, other: &Rect) -> bool {
        let (a, b) = (self.center(), other.center());
        (a.x - b.x).abs() < (self.w + other.w) / 2.0 && (a.y - b.y).abs() < (self.h + other.h) / 2.0
    }
}

/// Keys held during one tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Input {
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
    pub pos: Vec2,
    /// The patrol end it is currently walking toward.
    pub target: Vec2,
    /// The patrol end it walks toward after reaching `target`.
    pub other: Vec2,
    /// Units per tick along each axis.
    pub speed: f64,
}

/// Move `from` toward `to` by at most `step`, stopping on it.
fn approach(from: f64, to: f64, step: f64) -> f64 {
    if (to - from).abs() <= step {
        to
    } else {
        from + step.copysign(to - from)
    }
}

impl Warden {
    fn step(&mut self) {
        self.pos.x = approach(self.pos.x, self.target.x, self.speed);
        self.pos.y = approach(self.pos.y, self.target.y, self.speed);
        if self.pos == self.target {
            std::mem::swap(&mut self.target, &mut self.other);
        }
    }

    pub fn rect(&self) -> Rect {
        Rect::centered(self.pos, WARDEN_SIZE, WARDEN_SIZE)
    }
}

/// Is `a` within `reach` of `b` on both axes?
fn near(a: Vec2, b: Vec2, reach: f64) -> bool {
    (a.x - b.x).abs() <= reach && (a.y - b.y).abs() <= reach
}

#[derive(Clone, Debug, PartialEq)]
pub struct Game {
    pub level: Level,
    pub player: Vec2,
    pub lives: u32,
    /// One per entry of `level.wardens`.
    pub wardens: Vec<Warden>,
    /// One flag per entry of `level.lanterns`.
    pub lit: Vec<bool>,
    pub state: State,
    /// Ticks simulated while the state was `Playing`.
    pub time: u64,
    /// Ticks of the current dash still to come.
    pub dash_ticks: u32,
    /// Ticks until a new dash may start.
    pub dash_cooldown: u32,
    /// Was `dash` held on the previous tick? A dash needs a fresh press.
    dash_was_held: bool,
}

impl Game {
    pub fn new(level: Level) -> Game {
        Game {
            player: level.start,
            lives: level.lives,
            wardens: level
                .wardens
                .iter()
                .map(|p| Warden { pos: p.a, target: p.b, other: p.a, speed: p.speed })
                .collect(),
            lit: vec![false; level.lanterns.len()],
            state: State::Playing,
            time: 0,
            dash_ticks: 0,
            dash_cooldown: 0,
            dash_was_held: false,
            level,
        }
    }

    pub fn lit_count(&self) -> usize {
        self.lit.iter().filter(|&&l| l).count()
    }

    /// The gate is open only while every lantern is lit.
    pub fn gate_open(&self) -> bool {
        self.lit.iter().all(|&l| l)
    }

    pub fn dash_ready(&self) -> bool {
        self.dash_cooldown == 0
    }

    pub fn player_rect(&self) -> Rect {
        Rect::centered(self.player, PLAYER_SIZE, PLAYER_SIZE)
    }

    /// May the player square stand centred on `pos`?
    fn player_fits(&self, pos: Vec2) -> bool {
        let r = Rect::centered(pos, PLAYER_SIZE, PLAYER_SIZE);
        let half = PLAYER_SIZE / 2.0;
        let inside = pos.x - half >= 0.0
            && pos.y - half >= 0.0
            && pos.x + half <= self.level.arena.x
            && pos.y + half <= self.level.arena.y;
        inside
            && !self.level.walls.iter().any(|w| r.overlaps(w))
            && (self.gate_open() || !r.overlaps(&self.level.gate))
    }

    /// Advance one tick. Does nothing once the game is won or lost.
    pub fn tick(&mut self, input: Input) {
        if self.state != State::Playing {
            return;
        }
        self.time += 1;

        // 1. Cooldown and dash. A dash starts on a fresh press with no cooldown left.
        self.dash_cooldown = self.dash_cooldown.saturating_sub(1);
        if input.dash && !self.dash_was_held && self.dash_cooldown == 0 {
            self.dash_ticks = DASH_TICKS;
            self.dash_cooldown = DASH_COOLDOWN;
        }
        self.dash_was_held = input.dash;
        let mut step = PLAYER_STEP;
        if self.dash_ticks > 0 {
            step = DASH_STEP;
            self.dash_ticks -= 1;
        }

        // 2. Player: x first, then y from the new x. A blocked axis does not move at all.
        let dx = f64::from(input.right as i8 - input.left as i8);
        let dy = f64::from(input.down as i8 - input.up as i8);
        if dx != 0.0 && dy != 0.0 {
            step *= DIAGONAL_FACTOR;
        }
        let try_x = Vec2 { x: self.player.x + dx * step, y: self.player.y };
        if self.player_fits(try_x) {
            self.player = try_x;
        }
        let try_y = Vec2 { x: self.player.x, y: self.player.y + dy * step };
        if self.player_fits(try_y) {
            self.player = try_y;
        }

        // 3. Wardens.
        for warden in &mut self.wardens {
            warden.step();
        }

        // 4. The player lights lanterns, 5. then wardens douse them.
        for (lit, &lantern) in self.lit.iter_mut().zip(&self.level.lanterns) {
            if near(self.player, lantern, LANTERN_REACH) {
                *lit = true;
            }
            if self.wardens.iter().any(|w| near(w.pos, lantern, LANTERN_REACH)) {
                *lit = false;
            }
        }

        // 6. Caught: one life per tick, however many wardens overlap. Ends the dash.
        let player = self.player_rect();
        if self.wardens.iter().any(|w| player.overlaps(&w.rect())) {
            self.lives = self.lives.saturating_sub(1);
            self.player = self.level.start;
            self.dash_ticks = 0;
            if self.lives == 0 {
                self.state = State::Lost;
                return;
            }
        }

        // 7. Gate.
        if self.gate_open() && self.player_rect().overlaps(&self.level.gate) {
            self.state = State::Won;
        }
    }
}
