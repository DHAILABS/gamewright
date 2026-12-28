//! The one picture of the game, drawn in the brief's order for both the window and `./shot`.
use crate::sim::{HZ, Rect, State, WARDEN_SIZE, World};
use glam::{Vec2, vec2};
use world_viewer::{
    font::{FONT, Type},
    overlay::Overlay,
    renderer::SIZE,
};

const BACKGROUND: u32 = 0x14161C;
const WALL: u32 = 0x5B6C7D;
const GATE_CLOSED: u32 = 0x7A4E2D;
const GATE_OPEN: u32 = 0x6BCB77;
const LANTERN_LIT: u32 = 0xFFE9A8;
const LANTERN_DARK: u32 = 0x3A3F4B;
const WARDEN: u32 = 0xD1495B;
const PLAYER: u32 = 0xF2C14E;
const HUD_TEXT: u32 = 0xE8ECF2;
const LANTERN_SIZE: f64 = 4.;
/// Shots are 2 pixels per unit. Shapes snap to that grid so their edges stay crisp.
pub const PIXELS_PER_UNIT: f64 = 2.;
/// The HUD stays inside the bottom-left 120 × 8 units: one line of text with a margin.
const HUD_SIZE: [f32; 2] = [120., 8.];
const HUD_MARGIN: f32 = 2.;
const HUD_FONT: f32 = 7.5;
const HUD_BASELINE: f32 = 1.6;

/// The overlay takes linear colour and the frame stores sRGB, so decode the hex value here.
fn rgb(hex: u32) -> [f32; 3] {
    [16, 8, 0].map(|shift| {
        let c = f64::from((hex >> shift) & 0xff) / 255.;
        let linear = if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        };
        linear as f32
    })
}

/// Places a level's arena units in the engine's logical 1008 × 630 design coordinates.
pub struct View {
    scale: f32,
    origin: Vec2,
    font: &'static Type,
}
impl View {
    /// Fit the whole arena, centred, in a frame of this many physical pixels.
    /// The engine centres its design area in the frame the same way.
    pub fn fit(arena: [f64; 2], width: u32, height: u32) -> Self {
        let frame = [f64::from(width), f64::from(height)];
        let design = [f64::from(SIZE.width), f64::from(SIZE.height)];
        let pixels_per = |size: [f64; 2]| (frame[0] / size[0]).min(frame[1] / size[1]);
        let scale = (pixels_per(arena) / pixels_per(design)) as f32;
        let centre = |size: [f64; 2]| vec2(size[0] as f32, size[1] as f32) / 2.;
        Self {
            scale,
            origin: centre(design) - centre(arena) * scale,
            // One view lives as long as the program, and labels need a static font.
            font: Box::leak(Box::new(Type::new(FONT, HUD_FONT * scale))),
        }
    }
    /// The window: the arena fills the design area, which the host keeps visible at any size.
    pub fn window(arena: [f64; 2]) -> Self {
        Self::fit(arena, SIZE.width, SIZE.height)
    }
    fn point(&self, x: f32, y: f32) -> Vec2 {
        self.origin + vec2(x, y) * self.scale
    }
    fn rect(&self, ui: &mut Overlay, rect: &Rect, color: u32) {
        let [x, y] = rect
            .top_left()
            .map(|v| ((v * PIXELS_PER_UNIT + 0.5).floor() / PIXELS_PER_UNIT) as f32);
        let size = vec2(rect.size[0] as f32, rect.size[1] as f32);
        ui.rect(self.point(x, y), size * self.scale, rgb(color), 1.);
    }
}

/// Lanterns lit, lives and time in seconds, then `DASH` while a dash is ready. The outcome
/// leads once the game is over, so it survives if a very long line has to be cut to fit.
pub fn hud(world: &World) -> String {
    let outcome = match world.state {
        State::Playing => "",
        State::Won => "WON  ",
        State::Lost => "LOST  ",
    };
    let dash = if world.dash_ready() { "  DASH" } else { "" };
    format!(
        "{outcome}LIT {}/{}  LIVES {}  TIME {:.1}{dash}",
        world.lit_count(),
        world.lit.len(),
        world.lives,
        world.time as f64 / f64::from(HZ)
    )
}

pub fn draw(world: &World, view: &View, ui: &mut Overlay) {
    let level = &world.level;
    let [width, height] = level.arena;
    view.rect(ui, &Rect::corner(0., 0., width, height), BACKGROUND);
    for wall in &level.walls {
        view.rect(ui, wall, WALL);
    }
    let gate = if world.gate_open() {
        GATE_OPEN
    } else {
        GATE_CLOSED
    };
    view.rect(ui, &level.gate, gate);
    for (lantern, lit) in level.lanterns.iter().zip(&world.lit) {
        let color = if *lit { LANTERN_LIT } else { LANTERN_DARK };
        view.rect(ui, &Rect::square(*lantern, LANTERN_SIZE), color);
    }
    for warden in &world.wardens {
        view.rect(ui, &Rect::square(warden.at, WARDEN_SIZE), WARDEN);
    }
    view.rect(ui, &world.player_rect(), PLAYER);
    let room = (HUD_SIZE[0] - 2. * HUD_MARGIN) * view.scale;
    let text = view.font.fit(&hud(world), room);
    let baseline = view.point(HUD_MARGIN, height as f32 - HUD_BASELINE);
    ui.label(baseline, &text, view.font, rgb(HUD_TEXT));
}
