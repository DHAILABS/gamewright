//! Single-instance bridge. Borrow mesh bytes only until the next mutating export.
use super::*;
use std::cell::RefCell;

#[derive(Default)]
struct State {
    game: Game,
    data: [Vec<f32>; 5],
    flowers: Vec<gw_spatial::splat::Gaussian>,
    frame: gw_spatial::splat::Projected,
}

thread_local! {static APP:RefCell<State>=RefCell::default();}
#[unsafe(no_mangle)]
pub extern "C" fn start() {
    APP.with_borrow_mut(|s| {
        if s.data[0].is_empty() {
            s.data[0] = mesh::valley().0;
            s.data[1] = mesh::lake().0;
            let garden = mesh::Garden::new();
            s.data[4] = garden.scenery.0;
            s.flowers = garden.blossoms;
        }
        s.game = Game::default();
    });
}
#[unsafe(no_mangle)]
pub extern "C" fn step(x: f32, z: f32, turn: f32, cast: u32, auto: u32) {
    APP.with_borrow_mut(|s| {
        let g = &mut s.game;
        let cmd = if auto != 0 {
            g.guide()
        } else {
            Controls {
                x,
                z,
                turn,
                cast: if cast == 4 { SPELLS[g.stage()] } else { cast },
            }
        };
        g.step(cmd);
    });
}
#[unsafe(no_mangle)]
pub extern "C" fn prepare(auto: u32, aspect: f32, width: u32, height: u32) {
    APP.with_borrow_mut(|s| {
        s.data[2] = mesh::traveler(&s.game).0;
        s.data[3] = s.game.uniform(auto != 0, aspect);
        s.frame.instances.clear();
        if s.game.age(3) > 0. {
            Game::project(&s.data[3], &s.flowers, [width, height], &mut s.frame);
        }
    });
}
#[unsafe(no_mangle)]
pub extern "C" fn ptr(i: usize) -> *const f32 {
    APP.with_borrow(|s| {
        if i == 5 {
            s.frame.instances.as_ptr().cast()
        } else {
            s.data[i].as_ptr()
        }
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn size(i: usize) -> usize {
    APP.with_borrow(|s| {
        if i == 5 {
            s.frame.instances.len() * 48
        } else if i == 6 {
            s.flowers.len() * 48
        } else {
            s.data[i].len() * 4
        }
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn info(i: u32) -> f32 {
    APP.with_borrow(|s| {
        let g = &s.game;
        match i {
            0 => g.seconds(),
            1 => g.level as f32,
            2 => g.available() as u32 as f32,
            3 => g.finished,
            4 => g.pos.z,
            5 => g.cast.start,
            6 => g.cast.kind as f32,
            7 => g.foot as f32,
            8 => g.pos.x,
            9 => g.yaw,
            10 => g.frozen(),
            11 => DURATION,
            12 => g.age(3),
            _ => 0.,
        }
    })
}
