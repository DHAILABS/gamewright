use gamewright::{Game, Input, playback::Playback};
use std::time::Duration;
#[derive(Default)]
struct Cart {
    i: i64,
    v: i64,
}
impl Game for Cart {
    type Command = i64;
    type Observation = i64;
    type Event = i64;
    fn apply(&mut self, command: &i64) {
        self.v = *command;
    }
    fn step(&mut self, emit: &mut dyn FnMut(i64)) {
        self.i += self.v;
        emit(self.i);
    }
    fn observe(&self) -> i64 {
        self.i
    }
}
fn run(fps: u64) -> Vec<(u64, i64)> {
    let commands = [
        Input {
            tick: 1,
            command: 3,
        },
        Input {
            tick: 44,
            command: -2,
        },
        Input {
            tick: 44,
            command: 1,
        },
    ];
    let mut p = Playback::new(Cart::default(), &commands, 60, 12).unwrap();
    let mut events = vec![];
    for rate in [500, 0, 1500] {
        p.pause(rate == 0);
        if rate != 0 {
            p.set_rate(rate).unwrap();
        }
        let mut previous = Duration::ZERO;
        for n in 1..=fps {
            let now = Duration::from_nanos(n * 1_000_000_000 / fps);
            let frame = p
                .advance(now - previous, |e| events.push((e.tick, e.event)))
                .unwrap();
            assert_eq!(frame.discarded_intervals, 0);
            let draw = p.sample(|a, b, t| *a as f32 + (*b - *a) as f32 * t);
            assert!(draw <= *p.current() as f32);
            previous = now;
        }
        if rate == 0 {
            assert_eq!(p.tick(), 30);
        }
    }
    assert_eq!(p.tick(), 120);
    assert_eq!(*p.current(), 206);
    events
}
fn main() {
    let expected = run(24);
    for fps in [30, 59, 60, 120, 144, 240] {
        assert_eq!(run(fps), expected);
    }
    println!(
        "{} identical fixed ticks at seven presentation rates",
        expected.len()
    );
}
#[test]
fn pause_dilation_and_interpolation_match_at_seven_frame_rates() {
    main();
}
