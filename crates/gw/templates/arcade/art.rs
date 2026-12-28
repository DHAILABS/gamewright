use super::*;
use std::{f32::consts::TAU, sync::LazyLock};
use world_viewer::font::{FONT, Type};
type Color = [f32; 3];
const CYAN: Color = [0.19, 0.94, 0.81];
const GOLD: Color = [1., 0.54, 0.16];
const ICE: Color = [0.72, 0.89, 0.99];
const MUTED: Color = [0.22, 0.39, 0.51];
static TITLE: LazyLock<Type> = LazyLock::new(|| Type::new(FONT, 32.));
fn ring(ui: &mut Overlay, p: Vec2, r: f32, c: Color, width: f32, alpha: f32) {
    let at = |i| p + Vec2::from_angle(i as f32 * TAU / 64.) * r;
    for i in 0..64 {
        ui.line(at(i), at(i + 1), width, c, alpha);
    }
}
pub fn draw(game: &Flight, ui: &mut Overlay) {
    ui.gradient(
        Vec2::ZERO,
        vec2(1008., 630.),
        [
            [0.003, 0.006, 0.025, 1.],
            [0.009, 0.028, 0.069, 1.],
            [0.002, 0.006, 0.016, 1.],
            [0.009, 0.05, 0.062, 1.],
        ],
    );
    let viewport = vec2(1008., 630.);
    let camera = world_viewer::sprites::Camera::new(viewport, game.position, 1., 0.).unwrap();
    let stars = [0.018, 0.046, 0.088]
        .map(|speed| camera.layer(Vec2::splat(speed), viewport * 0.5).unwrap());
    for i in 0..460u32 {
        let n = i.wrapping_mul(0x9e3779b9);
        let p = vec2((n % 1008) as f32, ((n.rotate_left(11) ^ n) % 630) as f32);
        let p = stars[(i % 3) as usize].project(p).rem_euclid(viewport);
        ui.diamond(
            p,
            if i % 15 == 0 { 1.35 } else { 0.65 },
            if i % 7 == 0 { ICE } else { MUTED },
        );
    }
    for r in [90., 160., 230., 300., 370., 440., 510., 580., 650.] {
        ring(ui, vec2(468., 711.), r, MUTED, 0.8, 0.18);
    }
    for (i, pair) in NODES.windows(2).enumerate() {
        let (a, b) = (pair[0], pair[1]);
        if i < game.linked {
            ui.line(a, b, 7., CYAN, 0.13);
            ui.line(a, b, 2., CYAN, 0.88);
        } else {
            for j in (0..36).step_by(2) {
                ui.line(
                    a.lerp(b, j as f32 / 36.),
                    a.lerp(b, (j + 1) as f32 / 36.),
                    1.5,
                    MUTED,
                    0.75,
                );
            }
        }
    }
    for (i, &p) in NODES.iter().enumerate() {
        let current = i == game.linked + 1;
        let c = if current {
            GOLD
        } else if i <= game.linked {
            CYAN
        } else {
            MUTED
        };
        if current {
            ring(
                ui,
                p,
                32. + (game.tick as f32 * 0.09).sin() * 5.,
                c,
                1.4,
                0.6,
            );
            ui.text(p + vec2(-26., -48.), "NEXT", GOLD);
        }
        ring(ui, p, 19., c, 7., 0.13);
        ring(ui, p, 19., c, 1.5, 1.);
        ui.diamond(p, 7., c);
        ui.text(p + vec2(-12., 51.), &format!("{i:02}"), c);
    }
    let p = game.position;
    let f = game.heading;
    let a = p - f * 10.;
    let side = f.perp() * 8.;
    ui.line(a, p - f * 30., 5., CYAN, 0.4);
    ui.quad([a - side, p + f * 17., a + side, p + f * 1.], ICE, 1.);
    for y in [0., 550.] {
        ui.rect(vec2(0., y), vec2(1008., 80.), [0.002, 0.006, 0.019], 0.92);
    }
    ui.label(vec2(42., 51.), "L U M E N", &TITLE, ICE);
    ui.text(
        vec2(706., 47.),
        &format!(
            "SIGNALS     {:02}   /   {:02}",
            game.linked,
            NODES.len() - 1
        ),
        CYAN,
    );
    for i in 1..NODES.len() {
        ui.diamond(
            vec2(882. + i as f32 * 17., 41.),
            5.,
            if i <= game.linked { CYAN } else { MUTED },
        );
    }
    if game.linked + 1 == NODES.len() {
        ui.label(vec2(42., 601.), "All signals online", &TITLE, CYAN);
        ui.text(vec2(728., 596.), "Enter    Fly again", ICE);
    } else {
        ui.text(vec2(42., 596.), "Link the amber signal", GOLD);
        ui.text(
            vec2(371., 596.),
            "Click to fly    /    WASD or stick    /    R   Restart    /    Esc   Exit",
            ICE,
        );
    }
}
