//! Presentation controls for deterministic, tick-addressed input recordings.
use crate::{
    Game, Input, Record, Run,
    clock::{Fixed, Frame},
};
use std::time::Duration;

pub struct Playback<'a, G: Game> {
    run: Run<'a, G>,
    clock: Fixed,
    previous: G::Observation,
    current: G::Observation,
    rate: u32,
    paused: bool,
    alpha: f32,
    fraction: u32,
}
impl<'a, G: Game> Playback<'a, G> {
    pub fn new(
        game: G,
        inputs: &'a [Input<G::Command>],
        hz: u32,
        catch_up: u32,
    ) -> Result<Self, &'static str> {
        let run = Run::new(game, inputs)?;
        Ok(Self {
            previous: run.observe(),
            current: run.observe(),
            run,
            clock: Fixed::new(hz, catch_up)?,
            rate: 1000,
            paused: false,
            alpha: 0.,
            fraction: 0,
        })
    }
    /// 1000 is normal speed. A paused clock retains its interpolation phase.
    pub fn set_rate(&mut self, permille: u32) -> Result<(), &'static str> {
        if !(1..=16000).contains(&permille) {
            return Err("expected speed in 1..=16000");
        }
        self.rate = permille;
        Ok(())
    }
    pub fn pause(&mut self, pause: bool) {
        self.paused = pause;
    }
    pub fn tick(&self) -> u64 {
        self.run.tick
    }
    pub fn current(&self) -> &G::Observation {
        &self.current
    }
    pub fn sample<T>(&self, mix: impl FnOnce(&G::Observation, &G::Observation, f32) -> T) -> T {
        mix(&self.previous, &self.current, self.alpha)
    }
    pub fn advance(
        &mut self,
        wall: Duration,
        mut emit: impl FnMut(Record<G::Event>),
    ) -> Result<Frame, &'static str> {
        let rate = u128::from(self.rate);
        let units = if self.paused {
            0
        } else {
            wall.as_nanos() * rate + u128::from(self.fraction)
        };
        let nanos = units / 1000;
        let seconds = u64::try_from(nanos / 1_000_000_000).map_err(|_| "wall time overflow")?;
        if !self.paused {
            self.fraction = (units % 1000) as u32;
        }
        let mut frame = self
            .clock
            .advance(Duration::new(seconds, (nanos % 1_000_000_000) as u32));
        frame.until_next = if self.paused {
            Duration::MAX
        } else {
            Duration::from_nanos(
                (frame.until_next.as_nanos() * 1000 - u128::from(self.fraction)).div_ceil(rate)
                    as u64,
            )
        };
        self.alpha = frame.alpha;
        for _ in 0..frame.steps {
            self.run.advance(
                self.run.tick.checked_add(1).ok_or("tick overflow")?,
                &mut emit,
            )?;
            self.previous = std::mem::replace(&mut self.current, self.run.observe());
        }
        Ok(frame)
    }
}
