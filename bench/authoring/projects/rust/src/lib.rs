//! Lantern Run: a small fixed-tick arena game.
//!
//! * `game`   – the rules. No I/O, no rendering, fully deterministic.
//! * `level`  – the level file format and the default level.
//! * `script` – input scripts and observations for the headless tools.
//! * `render` – software renderer shared by `./shot` and `./play`.
//! * `font`   – the tiny bitmap font used by the HUD.

pub mod font;
pub mod game;
pub mod level;
pub mod render;
pub mod script;
