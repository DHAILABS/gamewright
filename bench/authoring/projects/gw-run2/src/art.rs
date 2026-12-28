//! The picture: the arena fitted whole into the frame and centred, with every
//! rectangle snapped to whole frame pixels. A frame of twice the arena's size,
//! such as 640 x 360 for the default level, is exactly 2 pixels per unit with
//! no bars.
use crate::rules::{self, Point, Rect, State, World};
use glam::{Vec2, vec2};
use std::sync::OnceLock;
use world_viewer::{
    font::{FONT, Type},
    overlay::{Overlay, srgb},
};

const BARS: u32 = 0x0B0C10;
const BACKGROUND: u32 = 0x14161C;
const WALL: u32 = 0x5B6C7D;
const GATE_CLOSED: u32 = 0x7A4E2D;
const GATE_OPEN: u32 = 0x6BCB77;
const LANTERN_LIT: u32 = 0xFFE9A8;
const LANTERN_DARK: u32 = 0x3A3F4B;
const WARDEN: u32 = 0xD1495B;
const PLAYER: u32 = 0xF2C14E;
const HUD_TEXT: u32 = 0xE6E8EC;
/// Side of a lantern's square.
const LANTERN: f64 = 4.;
/// The HUD stays inside the arena's bottom-left corner, this wide and high.
const HUD: Point = [120., 8.];
/// Line heights the HUD text comes in, in design units. An arena unit is a
/// different number of design units for each arena and frame shape (3.5 for
/// the default level's `shot`), so the text takes the largest that fits.
const HUD_LINES: [f32; 21] = [
    3., 4., 5., 6., 7., 8., 10., 12., 14., 16., 18., 20., 22., 25., 28., 32., 40., 48., 56., 64.,
    80.,
];
static HUD_FONTS: [OnceLock<Type>; HUD_LINES.len()] = [const { OnceLock::new() }; HUD_LINES.len()];
/// Design units kept free above and below the text together, because the
/// engine snaps text to whole design units.
const HUD_SLACK: f32 = 1.1;

/// Maps arena units to frame pixels.
struct View {
    origin: Vec2,
    scale: f32,
}
impl View {
    fn new(ui: &Overlay, arena: Point) -> Self {
        let frame = ui.frame().map(|v| v as f32);
        let arena = vec2(arena[0] as f32, arena[1] as f32);
        let scale = (frame[0] / arena.x).min(frame[1] / arena.y);
        Self {
            origin: ((Vec2::from(frame) - arena * scale) / 2.).floor(),
            scale,
        }
    }
    /// The frame pixel of an arena point, not rounded.
    fn pixel(&self, x: f64, y: f64) -> Vec2 {
        self.origin + vec2(x as f32, y as f32) * self.scale
    }
    fn fill(&self, ui: &mut Overlay, r: Rect, hex: u32) {
        let a = self.pixel(r[0], r[1]).round();
        let b = self.pixel(r[0] + r[2], r[1] + r[3]).round();
        ui.rect(ui.pixel(a), (b - a) * ui.pixel_size(), srgb(hex), 1.);
    }
}

pub fn hud_text(w: &World) -> String {
    let seconds = w.time as f64 / f64::from(rules::HZ);
    let end = match w.state {
        State::Playing if w.dash_ready() => "  DASH",
        State::Playing => "",
        State::Won => "  WON",
        State::Lost => "  LOST",
    };
    format!(
        "LIT {}/{}  LIVES {}  TIME {seconds:.1}{end}",
        w.lit_count(),
        w.lit.len(),
        w.lives
    )
}

pub fn draw(w: &World, ui: &mut Overlay) {
    let arena = w.level.arena;
    let view = View::new(ui, arena);
    let [width, height] = ui.frame().map(|v| v as f32);
    ui.rect(
        ui.pixel(Vec2::ZERO),
        vec2(width, height) * ui.pixel_size(),
        srgb(BARS),
        1.,
    );
    view.fill(ui, [0., 0., arena[0], arena[1]], BACKGROUND);
    for wall in &w.level.walls {
        view.fill(ui, *wall, WALL);
    }
    let gate = if w.gate_open() {
        GATE_OPEN
    } else {
        GATE_CLOSED
    };
    view.fill(ui, w.level.gate, gate);
    for (at, lit) in w.level.lanterns.iter().zip(&w.lit) {
        let square = [at[0] - LANTERN / 2., at[1] - LANTERN / 2., LANTERN, LANTERN];
        view.fill(ui, square, if *lit { LANTERN_LIT } else { LANTERN_DARK });
    }
    for warden in &w.wardens {
        view.fill(ui, rules::body(warden.at), WARDEN);
    }
    view.fill(ui, rules::body(w.player), PLAYER);
    hud(w, ui, &view);
}

/// One line of text in the arena's bottom-left corner. Text is placed by its
/// baseline, about 0.79 of the line height below the top of the line. One unit
/// of margin on the left and right keeps soft edges inside.
fn hud(w: &World, ui: &mut Overlay, view: &View) {
    let arena = w.level.arena;
    let unit = view.scale * ui.pixel_size();
    let room = vec2((HUD[0].min(arena[0]) - 2.) as f32, HUD[1] as f32) * unit;
    let Some(size) = HUD_LINES
        .iter()
        .rposition(|line| line + HUD_SLACK <= room.y)
    else {
        return; // no room: an arena thousands of units across in a small frame
    };
    let line = HUD_LINES[size];
    let font = HUD_FONTS[size].get_or_init(|| Type::new(FONT, line));
    let text = font.fit(&hud_text(w), room.x);
    let color = match w.state {
        State::Playing => HUD_TEXT,
        State::Won => GATE_OPEN,
        State::Lost => WARDEN,
    };
    let top_left = ui.pixel(view.pixel(1., arena[1] - HUD[1]));
    let baseline = top_left.y + (room.y - line) / 2. + line * 0.79;
    ui.label(vec2(top_left.x, baseline), &text, font, srgb(color));
}
