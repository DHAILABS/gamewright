//! The picture, the same in the window and in `shot`: the arena fitted into the
//! frame and centred, with every rectangle snapped to whole pixels. `shot` uses
//! a frame of exactly 2 pixels per unit.
use crate::level::{Point, Rect};
use crate::rules::{self, State, World};
use glam::{Vec2, vec2};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use world_viewer::{
    font::{FONT, Type},
    overlay::{Overlay, srgb},
};

pub const BACKGROUND: u32 = 0x14161C;
pub const WALL: u32 = 0x5B6C7D;
pub const GATE_CLOSED: u32 = 0x7A4E2D;
pub const GATE_OPEN: u32 = 0x6BCB77;
pub const LANTERN_LIT: u32 = 0xFFE9A8;
pub const LANTERN_DARK: u32 = 0x3A3F4B;
pub const WARDEN: u32 = 0xD1495B;
pub const PLAYER: u32 = 0xF2C14E;
const HUD_TEXT: u32 = 0xE8ECF4;
const LANTERN_SIZE: f64 = 4.;
/// The HUD stays inside the bottom-left 120 × 8 units of the arena.
const HUD_WIDTH: f64 = 120.;
/// The HUD's line height in units. Capitals and digits are about half as tall.
const HUD_LINE: f32 = 7.45;

/// The engine's font at a line height in design units. A font must live for
/// the whole run, so each height is made once and kept.
fn font(height: u32) -> &'static Type {
    static FONTS: LazyLock<Mutex<HashMap<u32, &'static Type>>> = LazyLock::new(Default::default);
    let mut fonts = FONTS.lock().unwrap();
    fonts
        .entry(height)
        .or_insert_with(|| Box::leak(Box::new(Type::new(FONT, height as f32))))
}

/// Arena units to frame pixels.
struct Fit {
    origin: Vec2,
    scale: f32,
}
impl Fit {
    fn new(ui: &Overlay, arena: Point) -> Self {
        let frame = Vec2::from(ui.frame().map(|v| v as f32));
        let arena = Vec2::from(arena.map(|v| v as f32));
        let scale = (frame / arena).min_element();
        Self {
            origin: ((frame - arena * scale) / 2.).floor(),
            scale,
        }
    }
    /// The frame pixel of an arena point, snapped to the pixel grid.
    fn pixel(&self, [x, y]: [f64; 2]) -> Vec2 {
        (self.origin + vec2(x as f32, y as f32) * self.scale + 0.5).floor()
    }
    fn rect(&self, ui: &mut Overlay, [x, y, w, h]: Rect, hex: u32) {
        let (a, b) = (self.pixel([x, y]), self.pixel([x + w, y + h]));
        ui.rect(ui.pixel(a), (b - a) * ui.pixel_size(), srgb(hex), 1.);
    }
    fn square(&self, ui: &mut Overlay, [x, y]: [f64; 2], side: f64, hex: u32) {
        self.rect(ui, [x - side / 2., y - side / 2., side, side], hex);
    }
}

pub fn hud_text(world: &World) -> String {
    let seconds = world.time as f64 / f64::from(rules::HZ);
    let mut text = format!(
        "LIT {}/{}   LIVES {}   TIME {seconds:.1}",
        world.lit_count(),
        world.lit.len(),
        world.lives,
    );
    match world.state {
        State::Playing if world.dash_ready() => text += "   DASH",
        State::Playing => {}
        State::Won => text += "   WON",
        State::Lost => text += "   LOST",
    }
    text
}

pub fn draw(world: &World, ui: &mut Overlay) {
    let level = &world.level;
    let [width, height] = level.arena;
    let fit = Fit::new(ui, level.arena);
    fit.rect(ui, [0., 0., width, height], BACKGROUND);
    for wall in &level.walls {
        fit.rect(ui, *wall, WALL);
    }
    let gate = if world.gate_open() {
        GATE_OPEN
    } else {
        GATE_CLOSED
    };
    fit.rect(ui, level.gate, gate);
    for (at, lit) in level.lanterns.iter().zip(&world.lit) {
        let color = if *lit { LANTERN_LIT } else { LANTERN_DARK };
        fit.square(ui, *at, LANTERN_SIZE, color);
    }
    for warden in &world.wardens {
        fit.square(ui, warden.at, rules::WARDEN_SIZE, WARDEN);
    }
    fit.square(ui, world.player, rules::PLAYER_SIZE, PLAYER);

    // Text is placed by its baseline, here 2 units above the arena's bottom edge.
    // A line too long for the HUD gets a smaller font, so the state always shows.
    let unit = fit.scale * ui.pixel_size();
    let room = (HUD_WIDTH.min(width) as f32 - 3.) * unit;
    let text = hud_text(world);
    let mut line = ((HUD_LINE * unit) as u32).max(1);
    let wide = font(line).width(&text);
    if wide > room {
        line = ((line as f32 * room / wide) as u32).max(1);
    }
    while line > 1 && font(line).width(&text) > room {
        line -= 1;
    }
    let face = font(line);
    let baseline = ui.pixel(fit.pixel([1.5, height - 2.]));
    ui.label(baseline, &face.fit(&text, room), face, srgb(HUD_TEXT));
}
