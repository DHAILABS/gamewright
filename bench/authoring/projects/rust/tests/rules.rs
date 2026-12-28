//! Rule checks with hand-computed expectations, run through the script path
//! that `./check` uses.

#![allow(clippy::approx_constant)] // the rules say 0.7071

use lantern_run::game::{Game, Input, State};
use lantern_run::level::Level;
use lantern_run::render::{self, draw, Frame};
use lantern_run::script::{observe, Runner, Script, Span};
use serde_json::Value;

/// The level in `level.json`.
fn default_level() -> Level {
    Level::load(None).unwrap()
}

/// Build a script from `(keys, ticks)` segments played back to back, e.g. `("right+down", 10)`.
fn route(segments: &[(&str, u64)]) -> Script {
    let mut script = Script::default();
    let mut tick = 0;
    for &(keys, ticks) in segments {
        let has = |k| keys.split('+').any(|p| p == k);
        let keys = Input { left: has("left"), right: has("right"), up: has("up"), down: has("down"), dash: has("dash") };
        script.inputs.push(Span { from: tick + 1, to: tick + ticks, keys });
        tick += ticks;
    }
    script
}

/// The game after playing all of `segments` on the default level.
fn after(segments: &[(&str, u64)]) -> Game {
    let script = route(segments);
    at(&script, script.inputs.iter().map(|s| s.to).max().unwrap_or(0))
}

/// The game after `tick` ticks of `script` on the default level.
fn at(script: &Script, tick: u64) -> Game {
    at_on(&default_level(), script, tick)
}

fn at_on(level: &Level, script: &Script, tick: u64) -> Game {
    let mut runner = Runner::new(script, level);
    runner.run_to(tick);
    runner.game
}

fn load_json(path: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[track_caller]
fn assert_pos(game: &Game, x: f64, y: f64) {
    assert!(close(game.player.x, x) && close(game.player.y, y), "player at {:?}, expected ({x}, {y})", game.player);
}

/// The first example predates wardens, lantern lists and the dash, so only the
/// fields it has are compared.
#[test]
fn first_worked_example_still_plays_the_same() {
    let got = observe(&Script::load("example1/script.json").unwrap(), &default_level());
    let expected = load_json("example1/expected.json");
    let (got, expected) = (got["observations"].as_array().unwrap(), expected["observations"].as_array().unwrap());
    assert_eq!(got.len(), expected.len());
    for (g, e) in got.iter().zip(expected) {
        for key in ["tick", "lit", "lives", "state", "time"] {
            assert_eq!(g[key], e[key], "{key} at tick {}", e["tick"]);
        }
        for axis in 0..2 {
            assert!(close(g["player"][axis].as_f64().unwrap(), e["player"][axis].as_f64().unwrap()));
            assert!(close(g["wardens"][0][axis].as_f64().unwrap(), e["warden"][axis].as_f64().unwrap()));
        }
    }
}

/// Every field of every observation, numbers to within 1e-6.
#[track_caller]
fn assert_same_observations(got: &Value, expected: &Value) {
    fn same(g: &Value, e: &Value) -> bool {
        match (g, e) {
            (Value::Number(g), Value::Number(e)) => close(g.as_f64().unwrap(), e.as_f64().unwrap()),
            (Value::Array(g), Value::Array(e)) => g.len() == e.len() && g.iter().zip(e).all(|(g, e)| same(g, e)),
            (Value::Object(g), Value::Object(e)) => {
                g.len() == e.len() && e.iter().all(|(k, e)| g.get(k).is_some_and(|g| same(g, e)))
            }
            _ => g == e,
        }
    }
    let (got, expected) = (got["observations"].as_array().unwrap(), expected["observations"].as_array().unwrap());
    assert_eq!(got.len(), expected.len());
    for (g, e) in got.iter().zip(expected) {
        assert!(same(g, e), "got {g}\nexpected {e}");
    }
}

#[test]
fn second_worked_example_matches_on_both_levels() {
    let script = Script::load("example2/script.json").unwrap();
    let on_default = load_json("example2/expected-default-level.json");
    assert_same_observations(&observe(&script, &default_level()), &on_default);
    assert_same_observations(&observe(&script, &Level::load(Some("example2/level.json")).unwrap()), &on_default);
    let sample = Level::load(Some("example2/sample-level.json")).unwrap();
    assert_same_observations(&observe(&script, &sample), &load_json("example2/expected-sample-level.json"));
}

#[test]
fn default_level_is_the_original_one() {
    assert_eq!(default_level(), Level::load(Some("example2/level.json")).unwrap());
}

#[test]
fn walls_and_arena_edges_stop_without_snapping() {
    // 20 + 50 × 1.5 = 95 touches the wall at x = 100 without overlapping it.
    assert_pos(&after(&[("right", 49)]), 93.5, 90.0);
    assert_pos(&after(&[("right", 60)]), 95.0, 90.0);
    // 90 − 56 × 1.5 = 6; one more step would leave the arena, so y stays at 6, not 5.
    assert_pos(&after(&[("up", 70)]), 20.0, 6.0);
    assert_pos(&after(&[("left", 30)]), 5.0, 90.0);
    assert_pos(&after(&[("down", 70)]), 20.0, 174.0);
}

#[test]
fn blocked_axis_still_uses_the_diagonal_step() {
    assert_pos(&after(&[("right", 60), ("right+down", 10)]), 95.0, 90.0 + 10.0 * 1.5 * 0.7071);
}

#[test]
fn opposite_keys_cancel() {
    assert_pos(&after(&[("left+right+down", 10)]), 20.0, 105.0);
    assert_pos(&after(&[("left+right+up+down", 10)]), 20.0, 90.0);
}

#[test]
fn overlapping_entries_hold_all_their_keys() {
    let script = Script::parse(
        r#"{"inputs": [{"from": 1, "to": 10, "keys": ["right"]}, {"from": 6, "to": 10, "keys": ["down"]}], "observe": [10]}"#,
    )
    .unwrap();
    assert_pos(&at(&script, 10), 20.0 + 7.5 + 5.0 * 1.5 * 0.7071, 90.0 + 5.0 * 1.5 * 0.7071);
}

#[test]
fn warden_patrols_between_its_ends() {
    let idle = Script::default();
    for (tick, y) in [(0, 20.0), (1, 21.0), (99, 119.0), (100, 120.0), (101, 119.0), (200, 20.0), (201, 21.0), (350, 70.0)] {
        let game = at(&idle, tick);
        let warden = game.wardens[0].pos;
        assert!(close(warden.x, 250.0) && close(warden.y, y), "tick {tick}: {warden:?}");
        assert_eq!(game.time, tick);
    }
}

#[test]
fn lantern_lights_at_exactly_five_units() {
    // x = 65 is exactly 5 from the lantern at (60, 30); y reaches 34.5 on the 37th step up.
    assert_eq!(after(&[("right", 30), ("up", 36)]).lit, [false, false, false, false]);
    assert_eq!(after(&[("right", 30), ("up", 37)]).lit, [true, false, false, false]);
}

#[test]
fn closed_gate_is_solid() {
    let game = after(&[("down", 17), ("right", 108), ("up", 60), ("right", 80)]);
    assert_pos(&game, 294.5, 25.5);
    assert_eq!((game.state, game.lit_count(), game.lives), (State::Playing, 0, 3));
}

#[test]
fn full_run_lights_every_lantern_and_wins_at_the_gate() {
    let script = Script::load("tests/scripts/win.json").unwrap();
    for (tick, lit) in [(63, 0), (64, 1), (203, 1), (204, 2), (319, 2), (320, 3), (464, 3), (465, 4)] {
        assert_eq!(at(&script, tick).lit_count(), lit, "tick {tick}");
    }
    let before = at(&script, 574);
    assert_pos(&before, 294.5, 25.5);
    assert_eq!((before.state, before.time, before.lives), (State::Playing, 574, 3));
    let won = at(&script, 575);
    assert_pos(&won, 296.0, 25.5);
    assert_eq!((won.state, won.time), (State::Won, 575));
    assert!(close(won.wardens[0].pos.y, 45.0));
    // Nothing moves afterwards, even though `right` is still held at tick 576.
    assert_eq!(at(&script, 600), won);
}

#[test]
fn three_catches_lose_the_game() {
    let script = Script::load("tests/scripts/lose.json").unwrap();
    for (tick, x, lives, warden_y) in [(230, 251.0, 3, 50.0), (431, 239.0, 2, 51.0), (632, 239.0, 1, 52.0)] {
        let before = at(&script, tick);
        assert_pos(&before, x, 60.0);
        assert_eq!((before.lives, before.state), (lives, State::Playing), "tick {tick}");
        assert!(close(before.wardens[0].pos.y, warden_y), "tick {tick}");
        let caught = at(&script, tick + 1);
        assert_pos(&caught, 20.0, 90.0);
        assert_eq!(caught.lives, lives - 1, "tick {}", tick + 1);
    }
    let lost = at(&script, 633);
    assert_eq!((lost.state, lost.time, lost.lives), (State::Lost, 633, 0));
    assert!(close(lost.wardens[0].pos.y, 53.0));
    assert_eq!(at(&script, 700), lost);
}

#[test]
fn script_parsing_is_forgiving_about_missing_parts() {
    assert_eq!(Script::parse("{}").unwrap(), Script::default());
    let script = Script::parse(r#"{"inputs": [{"from": 2.0, "to": 3, "keys": []}], "observe": [0, 5]}"#).unwrap();
    assert_eq!((script.inputs[0].from, script.inputs[0].to, script.final_tick()), (2, 3, 5));
    assert!(Script::parse("[1,").is_err());
}

fn pixel(frame: &Frame, x: usize, y: usize) -> u32 {
    frame.pixels[y * frame.w + x]
}

#[test]
fn picture_uses_the_given_colours_at_two_pixels_per_unit() {
    let mut frame = Frame::new(&default_level());
    assert_eq!((frame.w, frame.h), (640, 360));
    draw(&Game::new(default_level()), &mut frame);
    assert_eq!(pixel(&frame, 0, 0), render::BACKGROUND);
    assert_eq!(pixel(&frame, 200, 0), render::WALL);
    assert_eq!(pixel(&frame, 219, 219), render::WALL);
    assert_eq!(pixel(&frame, 220, 220), render::BACKGROUND);
    assert_eq!(pixel(&frame, 600, 20), render::GATE_CLOSED);
    assert_eq!(pixel(&frame, 627, 79), render::GATE_CLOSED);
    assert_eq!(pixel(&frame, 116, 56), render::LANTERN_DARK);
    assert_eq!(pixel(&frame, 123, 63), render::LANTERN_DARK);
    assert_eq!(pixel(&frame, 124, 64), render::BACKGROUND);
    assert_eq!(pixel(&frame, 490, 30), render::WARDEN);
    assert_eq!(pixel(&frame, 509, 49), render::WARDEN);
    assert_eq!(pixel(&frame, 30, 170), render::PLAYER);
    assert_eq!(pixel(&frame, 49, 189), render::PLAYER);
    assert_eq!(pixel(&frame, 50, 190), render::BACKGROUND);

    let won = at(&Script::load("tests/scripts/win.json").unwrap(), 600);
    draw(&won, &mut frame);
    assert_eq!(pixel(&frame, 620, 70), render::GATE_OPEN);
    assert_eq!(pixel(&frame, 120, 60), render::LANTERN_LIT);
    assert_eq!(pixel(&frame, 592, 51), render::PLAYER); // drawn over the gate
}

#[test]
fn hud_stays_in_its_corner_and_names_the_outcome() {
    let playing = Game::new(default_level());
    let won = at(&Script::load("tests/scripts/win.json").unwrap(), 600);
    let lost = at(&Script::load("tests/scripts/lose.json").unwrap(), 700);
    assert_eq!(render::hud_text(&playing), "LIT 0/4 LIVES 3 TIME 0.0");
    assert_eq!(render::hud_text(&won), "LIT 4/4 LIVES 3 TIME 9.6 WON");
    assert_eq!(render::hud_text(&lost), "LIT 0/4 LIVES 0 TIME 10.6 LOST");

    // Only HUD pixels use the HUD colour, and all of them are in the bottom-left 240 × 16.
    let mut long = lost.clone();
    long.time = 60 * 123_456;
    for game in [&playing, &won, &lost, &long] {
        let mut frame = Frame::new(&game.level);
        draw(game, &mut frame);
        let hud: Vec<usize> = (0..frame.pixels.len()).filter(|&i| frame.pixels[i] == render::HUD_TEXT).collect();
        assert!(!hud.is_empty());
        assert!(hud.iter().all(|i| i % frame.w < 240 && i / frame.w >= 344), "{}", render::hud_text(game));
    }
}

#[test]
fn window_copy_scales_and_centres_the_picture() {
    let mut frame = Frame::new(&default_level());
    draw(&Game::new(default_level()), &mut frame);
    const BARS: u32 = 0x123456;
    const FRAME_W: usize = 640;
    const FRAME_H: usize = 360;

    let mut same = vec![0; FRAME_W * FRAME_H];
    frame.blit_scaled(&mut same, FRAME_W, FRAME_H, BARS);
    assert_eq!(same, frame.pixels);

    let mut doubled = vec![0; 4 * FRAME_W * FRAME_H];
    frame.blit_scaled(&mut doubled, 2 * FRAME_W, 2 * FRAME_H, BARS);
    for (x, y) in [(0, 0), (61, 341), (639, 359), (400, 139), (400, 140)] {
        assert_eq!(doubled[2 * y * 2 * FRAME_W + 2 * x + 1], pixel(&frame, x, y));
    }

    // A window twice as tall as the picture needs: bars above and below.
    let mut tall = vec![0; FRAME_W * 2 * FRAME_H];
    frame.blit_scaled(&mut tall, FRAME_W, 2 * FRAME_H, BARS);
    assert_eq!(tall[0], BARS);
    assert_eq!(&tall[FRAME_W * FRAME_H / 2..][..FRAME_W * FRAME_H], &frame.pixels[..]);
    assert_eq!(tall[tall.len() - 1], BARS);

    // Odd sizes must not run out of bounds.
    for (w, h) in [(1, 1), (333, 777), (1000, 300), (1919, 1079), (7, 360), (641, 2)] {
        frame.blit_scaled(&mut vec![0; w * h], w, h, BARS);
    }
}

// ---- Levels from files, dousing and the dash ----

/// A bare arena: no walls or lanterns, and wardens that stand still at (60, 50)
/// and (62, 50), right of the start at (20, 50).
const STILL_WARDENS: &str = r#"{"arena": [200, 100], "start": [20, 50], "lives": 3,
    "wardens": [{"a": [60, 50], "b": [60, 50], "speed": 0}, {"a": [62, 50], "b": [62, 50], "speed": 0}],
    "gate": [180, 0, 10, 10]}"#;

/// One lantern beside the start, which a warden comes down to douse at tick 35,
/// and a gate to the right that the player overlaps once x > 55.
const DOUSING: &str = r#"{"arena": [200, 100], "start": [20, 50], "lives": 3, "walls": [],
    "lanterns": [[24, 50]], "wardens": [{"a": [24, 10], "b": [24, 46], "speed": 1.0}],
    "gate": [60, 40, 10, 20]}"#;

#[test]
fn level_files_are_read_and_checked() {
    let level = Level::load(Some("example2/sample-level.json")).unwrap();
    assert_eq!((level.lives, level.walls.len(), level.lanterns.len(), level.wardens.len()), (2, 2, 3, 2));
    assert_eq!((level.start.x, level.start.y, level.wardens[0].speed), (160.0, 90.0, 1.5));
    assert_eq!((level.gate.x, level.gate.y, level.gate.w, level.gate.h), (10.0, 150.0, 20.0, 20.0));

    let bare = Level::parse(STILL_WARDENS).unwrap();
    assert!(bare.walls.is_empty() && bare.lanterns.is_empty());
    assert!(Level::parse(r#"{"arena": [320], "start": [1, 2], "gate": [0, 0, 1, 1]}"#).is_err());
    assert!(Level::parse(r#"{"arena": [320, 180], "gate": [0, 0, 1, 1]}"#).is_err());
    assert!(Level::load(Some("no-such-level.json")).is_err());
}

#[test]
fn wardens_move_their_speed_along_each_axis() {
    let level = Level::parse(
        r#"{"arena": [200, 100], "start": [150, 80], "gate": [180, 0, 10, 10],
            "wardens": [{"a": [10, 10], "b": [40, 20], "speed": 4}]}"#,
    )
    .unwrap();
    let idle = Script::default();
    for (tick, x, y) in [(1, 14.0, 14.0), (2, 18.0, 18.0), (3, 22.0, 20.0), (7, 38.0, 20.0), (8, 40.0, 20.0)] {
        let warden = at_on(&level, &idle, tick).wardens[0].pos;
        assert!(close(warden.x, x) && close(warden.y, y), "tick {tick}: {warden:?}");
    }
    for (tick, x, y) in [(9, 36.0, 16.0), (11, 28.0, 10.0), (16, 10.0, 10.0), (17, 14.0, 14.0)] {
        let warden = at_on(&level, &idle, tick).wardens[0].pos;
        assert!(close(warden.x, x) && close(warden.y, y), "tick {tick}: {warden:?}");
    }
}

#[test]
fn a_warden_douses_a_lantern_and_the_gate_closes_again() {
    let level = Level::parse(DOUSING).unwrap();
    // Walk clear of the warden's path, wait, then walk on toward the gate.
    let script = route(&[("right", 20), ("", 19), ("right", 21)]);
    assert_eq!(at_on(&level, &script, 1).lit, [true]);
    let before = at_on(&level, &script, 34);
    assert!(before.lit == [true] && before.gate_open());
    let doused = at_on(&level, &script, 35);
    assert!(close(doused.wardens[0].pos.y, 45.0));
    assert!(doused.lit == [false] && !doused.gate_open());
    // It stays dark after the warden has gone, and the gate is solid again.
    let end = at_on(&level, &script, 60);
    assert_pos(&end, 54.5, 50.0);
    assert_eq!((end.lit_count(), end.state, end.lives), (0, State::Playing, 3));

    // Without the wait the gate is still open when the player gets there.
    let won = at_on(&level, &route(&[("right", 30)]), 30);
    assert_pos(&won, 56.0, 50.0);
    assert_eq!((won.state, won.time), (State::Won, 24));
}

#[test]
fn a_lantern_lit_and_doused_in_one_tick_stays_dark() {
    // Player and warden both stand exactly 5 from the lantern, touching each other.
    let level = Level::parse(
        r#"{"arena": [200, 100], "start": [45, 50], "lanterns": [[50, 50]], "gate": [180, 0, 10, 10],
            "wardens": [{"a": [55, 50], "b": [55, 50], "speed": 0}]}"#,
    )
    .unwrap();
    let game = at_on(&level, &Script::default(), 10);
    assert_eq!((game.lit.clone(), game.lives, game.state), (vec![false], 3, State::Playing));
}

#[test]
fn dash_runs_ten_ticks_then_cools_down() {
    // 10 ticks × 4.5 + 11 ticks × 1.5 = 61.5; the dash goes on after the key is let go.
    assert_pos(&after(&[("right+dash", 1), ("right", 20)]), 81.5, 90.0);
    assert_pos(&after(&[("right+down+dash", 2)]), 20.0 + 2.0 * 4.5 * 0.7071, 90.0 + 2.0 * 4.5 * 0.7071);
    // Dash ticks are used up whether or not the player moves.
    assert_pos(&after(&[("dash", 5), ("right", 10)]), 20.0 + 5.0 * 4.5 + 5.0 * 1.5, 90.0);

    let script = route(&[("dash", 1)]);
    for (tick, ready) in [(0, true), (1, false), (45, false), (46, true)] {
        assert_eq!(at(&script, tick).dash_ready(), ready, "tick {tick}");
    }
}

#[test]
fn dash_needs_a_fresh_press_and_no_cooldown() {
    // Held throughout: one dash only.
    let held = at(&route(&[("dash", 100)]), 100);
    assert!(held.dash_ready() && held.dash_ticks == 0);
    // Pressed again during the cooldown, and kept down past its end: nothing.
    let early = at(&route(&[("dash", 1), ("", 1), ("dash", 58)]), 60);
    assert!(early.dash_ready() && early.dash_ticks == 0);
    // Pressed on tick 46, the first tick with no cooldown left: a new dash.
    let again = at(&route(&[("dash", 1), ("", 44), ("dash", 1)]), 46);
    assert!(!again.dash_ready() && again.dash_ticks == 9);
    let late = at(&route(&[("dash", 1), ("", 43), ("dash", 1)]), 45);
    assert!(!late.dash_ready() && late.dash_ticks == 0);
}

#[test]
fn being_caught_ends_the_dash_but_not_the_cooldown() {
    let level = Level::parse(STILL_WARDENS).unwrap();
    let script = route(&[("right+dash", 1), ("right", 7)]);
    assert_pos(&at_on(&level, &script, 6), 47.0, 50.0);
    // Tick 7 reaches 51.5 and overlaps both wardens: one life lost, back to the start.
    let caught = at_on(&level, &script, 7);
    assert_pos(&caught, 20.0, 50.0);
    assert_eq!((caught.lives, caught.dash_ticks, caught.dash_ready()), (2, 0, false));
    // The next step is a plain one although three dash ticks were left.
    assert_pos(&at_on(&level, &script, 8), 21.5, 50.0);
    assert!(!at_on(&level, &script, 45).dash_ready());
    assert!(at_on(&level, &script, 46).dash_ready());
}

#[test]
fn observations_list_wardens_lanterns_and_dash() {
    let level = Level::load(Some("example2/sample-level.json")).unwrap();
    let mut script = route(&[("left+dash", 1)]);
    script.observe = vec![1];
    let got = observe(&script, &level);
    let expected: Value = serde_json::from_str(
        r#"{"observations": [{"tick": 1, "player": [155.5, 90.0], "wardens": [[131.5, 60.0], [230.0, 61.0]],
            "lanterns": [false, false, false], "lit": 0, "lives": 2, "state": "playing", "time": 1,
            "dash_ready": false}]}"#,
    )
    .unwrap();
    assert_same_observations(&got, &expected);
}

#[test]
fn picture_follows_the_level() {
    let level = Level::parse(STILL_WARDENS).unwrap();
    let mut frame = Frame::new(&level);
    assert_eq!((frame.w, frame.h), (400, 200));
    draw(&Game::new(level), &mut frame);
    assert_eq!(pixel(&frame, 30, 90), render::PLAYER);
    assert_eq!(pixel(&frame, 110, 90), render::WARDEN);
    assert_eq!(pixel(&frame, 133, 109), render::WARDEN); // the second warden
    assert_eq!(pixel(&frame, 134, 110), render::BACKGROUND);
    assert_eq!(pixel(&frame, 370, 10), render::GATE_OPEN); // no lanterns: nothing left to light
    let hud: Vec<usize> = (0..frame.pixels.len()).filter(|&i| frame.pixels[i] == render::HUD_TEXT).collect();
    assert!(!hud.is_empty() && hud.iter().all(|i| i % frame.w < 240 && i / frame.w >= 184));

    let sample = Level::load(Some("example2/sample-level.json")).unwrap();
    let mut frame = Frame::new(&sample);
    draw(&at_on(&sample, &Script::load("example2/script.json").unwrap(), 42), &mut frame);
    assert_eq!(pixel(&frame, 200, 180), render::LANTERN_LIT);
    assert_eq!(pixel(&frame, 320, 120), render::LANTERN_DARK);
    assert_eq!(pixel(&frame, 374, 120), render::WARDEN);
    assert_eq!(pixel(&frame, 460, 204), render::WARDEN);
    assert_eq!(pixel(&frame, 40, 320), render::GATE_CLOSED);
    assert_eq!(pixel(&frame, 100, 100), render::WALL);
}
