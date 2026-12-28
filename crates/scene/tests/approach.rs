//! Count terrain work for a marker separated by a map-spanning river.
use glam::{Vec2, vec2};
use gw_scene::{Rect, navigation::Navigator};
use std::cell::Cell;

#[test]
fn occupied_marker_beyond_river_keeps_near_bank_approach() {
    let blocks: Vec<_> = (0..400)
        .map(|i| Rect {
            center: vec2((i % 20) as f32 * 2. - 20., (i / 20) as f32 * 2. + 2.),
            axis: Vec2::X,
            half: Vec2::splat(0.2),
        })
        .collect();
    let nav = Navigator {
        obstacles: &blocks,
        radius: 0.26,
        spacing: 0.5,
        range: 36.,
        max_expansions: 1800,
    };
    let n = Cell::new(0usize);
    let land = |p: Vec2| {
        n.set(n.get() + 1);
        p.length() >= 0.25 && (p.x <= -1.4 || p.x >= -0.55)
    };
    let start = vec2(-30., 0.);
    let now = std::time::Instant::now();
    let path = nav.approach(start, Vec2::ZERO, 3., land).unwrap();
    eprintln!("{} land probes in {:?}: {path:?}", n.get(), now.elapsed());
    assert!(n.get() < 8000, "searched past the best reachable approach");
    assert_eq!(path, [start, vec2(-1.5, 0.)]);
    assert!(path.windows(2).all(|p| nav.clear(p[0], p[1], &land)));
}

#[test]
fn indexed_grid_matches_exhaustive_sweeps_with_rotated_seams() {
    let mut sampled = 0;
    for angle in [0., 0.07, 0.25, 0.73, 1.18] {
        for x in [-4.01, -4., -3.99, -0.01, 0., 0.01, 3.99, 4., 4.01] {
            let wall = Rect {
                center: vec2(x, 0.),
                axis: Vec2::from_angle(angle),
                half: vec2(1.2, 0.001),
            };
            let mut obstacles = vec![wall];
            obstacles.extend((0..45).map(|i| Rect {
                center: vec2(100., i as f32 * 2.),
                ..wall
            }));
            let exact = Navigator {
                obstacles: &obstacles[..1],
                radius: 0.26,
                spacing: 0.5,
                range: 8.,
                max_expansions: 1024,
            };
            let indexed = Navigator {
                obstacles: &obstacles,
                ..exact
            };
            let start = vec2(x, -3.);
            let end = vec2(x, 3.);
            let land = |_: Vec2| true;
            for target in [end, wall.center] {
                let path = indexed.approach(start, target, 1.5, land).unwrap();
                assert_eq!(path, exact.approach(start, target, 1.5, land).unwrap());
                assert!(path.windows(2).all(|p| exact.clear(p[0], p[1], &land)));
                sampled += 1;
            }
        }
    }
    assert_eq!(sampled, 90);
}
