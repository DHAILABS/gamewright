//! Check the same Rust game as the web export with fixed input at 60 Hz.
use beacons::Beacons;
use gw_web::{Input, Player};

fn main() -> Result<(), String> {
    let [flag, path] = &std::env::args().skip(1).collect::<Vec<_>>()[..] else {
        return Err("usage: cargo run -- --check route.json".into());
    };
    if flag != "--check" {
        return Err("expected --check".into());
    }
    let case: gw_cases::Scenario =
        serde_json::from_slice(&std::fs::read(path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    case.validate()?;
    let mut player = Player::<Beacons>::new()?;
    let mut state = player.tick(
        Input {
            restart: true,
            ..Input::default()
        },
        1.6,
    )?;
    let mut tick = 0;
    for step in case.frames {
        if step.accept || step.click.is_some() {
            return Err("this game takes movement only".into());
        }
        for _ in 0..step.ticks {
            tick += 1;
            state = player.tick(
                Input {
                    time: tick as f32 / 60.,
                    dt: 1. / 60.,
                    motion: step.stick.into(),
                    ..Input::default()
                },
                1.6,
            )?;
        }
        for (pointer, value) in step.expect {
            if state.detail.pointer(&pointer) != Some(&value) {
                return Err(format!(
                    "tick {tick} expected {pointer} = {value}, got {}",
                    state.detail
                ));
            }
        }
    }
    println!("{}", state.detail);
    Ok(())
}
