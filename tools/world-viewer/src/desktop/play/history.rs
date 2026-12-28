//! One clock for live play, scripted inputs and debugger forks.
use super::*;
use anyhow::Context;
pub use gw_cases::history::{History, Retention};

/// Implement the checkpoint pair on a serde game. Only state is serialized.
/// GPU handles, audio devices and transient presentation belong in View.
#[macro_export]
macro_rules! checkpoint {
    () => {
        fn checkpoint(&self) -> anyhow::Result<Option<Vec<u8>>> {
            Ok(Some(serde_json::to_vec(self)?))
        }
        fn restore(bytes: &[u8]) -> anyhow::Result<Self> {
            Ok(serde_json::from_slice(bytes)?)
        }
    };
}

struct Saved {
    state: Vec<u8>,
    input: Input,
}

/// Bounded, branchable game clock. The cursor always points to a completed
/// tick. Seeking leaves the future available until the first step or edit.
pub struct Timeline<G: Game> {
    pub(super) session: Session<G>,
    history: History<Saved>,
    limit: Retention,
    native: bool,
    journal: Tape,
    recording: bool,
    pub(super) changed: bool,
}
impl<G: Game> Timeline<G> {
    pub fn new(scripted: bool, limit: Retention) -> Result<Self> {
        let session = Session::new(scripted)?;
        let mut this = Self {
            session,
            history: History::new(limit),
            limit,
            native: false,
            journal: Tape::default(),
            recording: false,
            changed: false,
        };
        if limit.ticks > 0
            && let Some(bytes) = this.session.game.checkpoint()?
        {
            this.native = true;
            this.save(bytes);
        }
        Ok(this)
    }
    fn save(&mut self, state: Vec<u8>) -> bool {
        let input = self.session.input.clone();
        let size = state.capacity()
            + std::mem::size_of::<Saved>()
            + input.keys.len() * 16
            + input.controls.held_bytes();
        // A single oversized frame is a discontinuity. Keep playing and
        // resume history as soon as snapshots fit again.
        self.history.push(self.tick(), size, Saved { state, input })
    }
    pub fn game(&self) -> &G {
        &self.session.game
    }
    pub fn tick(&self) -> u64 {
        self.session.tick
    }
    pub fn oldest(&self) -> u64 {
        if self.limit.ticks == 0 {
            return self.tick();
        }
        if self.native {
            self.history.oldest().unwrap_or(self.tick())
        } else if self.journal.exhausted {
            self.tick()
        } else {
            self.journal.ticks.saturating_sub(self.limit.ticks as u64)
        }
    }
    pub fn latest(&self) -> u64 {
        if self.native {
            self.history.latest().unwrap_or(self.tick())
        } else if self.journal.exhausted || self.limit.ticks == 0 {
            self.tick()
        } else {
            self.journal.ticks
        }
    }
    pub fn status(&self) -> Value {
        json!({"tick":self.tick(),"oldest":self.oldest(),"latest":self.latest(),"snapshot":self.native,
        "bytes":self.history.bytes()+self.journal.bytes,"points":self.history.len(),"exhausted":self.journal.exhausted||(self.native&&self.history.is_empty())})
    }
    pub fn advance(&mut self, frame: &Frame) -> Result<()> {
        let case = Scenario {
            version: 2,
            frames: vec![frame.clone()],
        };
        case.validate_desktop().map_err(anyhow::Error::msg)?;
        ensure!(frame.ticks > 0, "expected positive tick count");
        for t in 0..frame.ticks {
            self.session.input.block(frame, t == 0)?;
            self.step()?;
        }
        Ok(())
    }
    pub(super) fn step(&mut self) -> Result<()> {
        if self.recording || (!self.native && self.limit.ticks > 0 && !self.journal.exhausted) {
            if self.tick() < self.journal.ticks {
                self.journal.trim(self.tick());
            }
            let push = self.journal.push(&self.session.input);
            if self.recording {
                push?;
            } else if push.is_err() || self.journal.bytes > self.limit.bytes {
                self.journal = Tape {
                    exhausted: true,
                    ..Default::default()
                };
            }
        }
        self.session.step()?;
        if self.native {
            self.save(
                self.game()
                    .checkpoint()?
                    .context("checkpoint support changed")?,
            );
        }
        Ok(())
    }
    fn at(&self, tick: u64) -> Result<Session<G>> {
        ensure!(
            tick >= self.oldest() && tick <= self.latest(),
            "tick {tick} outside retained history {}..={}",
            self.oldest(),
            self.latest()
        );
        if self.native {
            let snap = self.history.at(tick).context("checkpoint unavailable")?;
            return Ok(Session {
                game: G::restore(&snap.state)?,
                input: snap.input.clone(),
                tick,
            });
        }
        ensure!(
            !self.journal.exhausted && (tick == 0 || self.limit.ticks > 0),
            "replay history unavailable"
        );
        let mut next = Session::new(self.session.input.scripted)?;
        for frame in &self.journal.frames {
            for t in 0..(tick - next.tick).min(frame.ticks as u64) {
                next.input.block(frame, t == 0)?;
                next.step()?;
            }
            if next.tick == tick {
                break;
            }
        }
        ensure!(next.tick == tick, "incomplete journal");
        Ok(next)
    }
    pub fn seek(&mut self, tick: u64) -> Result<()> {
        if tick != self.tick() {
            let candidate = self.at(tick)?;
            self.session = candidate;
            self.changed = true;
        }
        Ok(())
    }
    pub fn rewind(&mut self, ticks: u64) -> Result<u64> {
        let to = self.tick().saturating_sub(ticks).max(self.oldest());
        self.seek(to)?;
        Ok(to)
    }
    pub fn fork(&self) -> Result<Self> {
        let candidate = self.at(self.tick())?;
        ensure!(
            candidate.game.observe() == self.game().observe(),
            "restore diverged at tick {}",
            self.tick()
        );
        Ok(Self {
            session: candidate,
            history: self.history.clone(),
            limit: self.limit,
            native: self.native,
            journal: self.journal.clone(),
            recording: self.recording,
            changed: true,
        })
    }
    /// Only opt-in, validated game edits are permitted. Commit a fresh snapshot
    /// after validation, keeping the previous state on any failure.
    pub fn edit(&mut self, path: &str, value: Value) -> Result<()> {
        ensure!(
            self.native && !self.recording,
            "editing requires snapshots and no active input recording"
        );
        let mut candidate = self.fork()?;
        candidate.session.game.edit(path, value)?;
        ensure!(
            candidate.save(
                candidate
                    .game()
                    .checkpoint()?
                    .context("edit lost checkpoint")?,
            ),
            "edited state exceeds history budget"
        );
        *self = candidate;
        Ok(())
    }
    pub fn record(&mut self) -> Result<()> {
        ensure!(self.tick() == 0, "record from tick zero");
        self.recording = true;
        Ok(())
    }
    pub fn recording(&self) -> Result<Scenario> {
        ensure!(self.recording, "input recording disabled");
        let mut tape = self.journal.clone();
        tape.trim(self.tick());
        tape.finish(self.game().observe())
    }
    /// Reseed controls from the physical device after a jump. Cancel is
    /// recorded, so replay never inherits held buttons from a discarded future.
    fn reconcile(&mut self, physical: &Input) -> Result<()> {
        let input = &mut self.session.input;
        input.finish_tick();
        input.feed(Event::Cancel)?;
        if let Some(p) = physical.controls.pointer {
            input.feed(Event::Pointer { at: p.to_array() })?;
        }
        let mut keys: Vec<_> = physical
            .keys
            .iter()
            .copied()
            .filter(|k| !G::transport(*k))
            .collect();
        keys.sort();
        for key in keys {
            input.key(key, true)?;
        }
        Ok(())
    }
}

/// The same transport is used by the native window and by scripted window tests.
#[derive(Default)]
pub(super) struct Transport {
    pub(super) paused: bool,
    pub(super) back: bool,
    pub(super) carry: f64,
}
impl Transport {
    pub(super) fn frame<G: Game>(&mut self, time: &mut Timeline<G>, input: &Input) -> Result<()> {
        use KeyCode::*;
        let c = &input.controls;
        let key = |k| G::transport(k) && c.pressed_key(k);
        if key(F6) {
            self.paused = !self.paused;
            self.carry = 0.;
        }
        let back = G::transport(Backspace) && input.down(Backspace);
        if back {
            if !self.back {
                self.carry = 0.;
            }
            self.carry += input.dt as f64 * HZ * 2.;
            let n = self.carry.floor();
            self.carry -= n;
            time.rewind(n as u64)?;
            self.back = true;
            return Ok(());
        }
        if self.back || key(F6) && !self.paused {
            time.reconcile(input)?;
            self.carry = 0.;
            self.back = false;
        }
        if self.paused && !key(F7) {
            return Ok(());
        }
        time.session.input.scripted = input.scripted;
        for event in c.events() {
            if let Event::Key { code, .. } = event
                && let Ok(k) = serde_json::from_value(json!(code))
                && G::transport(k)
            {
                continue;
            }
            time.session.input.feed(event.clone())?;
        }
        if self.paused {
            time.reconcile(input)?;
            time.step()?;
        } else {
            self.carry += input.dt as f64 * HZ;
            while self.carry >= 1. {
                time.step()?;
                self.carry -= 1.;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::keyboard::KeyCode::*;

    #[derive(serde::Serialize, serde::Deserialize, Default)]
    struct Runner {
        x: u64,
        presses: u64,
    }
    impl Game for Runner {
        const NAME: &'static str = "history";
        type View = ();
        crate::checkpoint!();
        fn start() -> Result<Self> {
            Ok(Self::default())
        }
        fn tick(&mut self, i: &Input) -> Result<()> {
            self.x += i.down(KeyW) as u64;
            self.presses += i.controls.pressed_key(KeyW) as u64;
            ensure!(
                !i.down(Backspace) && !i.down(F6) && !i.down(F7),
                "transport leaked"
            );
            Ok(())
        }
        fn observe(&self) -> Value {
            json!([self.x, self.presses])
        }
        fn edit(&mut self, path: &str, v: Value) -> Result<()> {
            self.x = serde_json::from_value(v)?;
            ensure!(path == "/x" && self.x < 100, "bad edit");
            Ok(())
        }
        fn load(_: &mut Renderer, _: Quality) -> Result<()> {
            unreachable!()
        }
        fn draw(&self, _: &mut (), _: &mut Renderer, _: Option<&wgpu::Texture>) -> Result<()> {
            unreachable!()
        }
    }
    #[test]
    fn window_transport_records_only_the_retained_branch() -> Result<()> {
        let mut small = Timeline::<Runner>::new(
            false,
            Retention {
                bytes: 1,
                ticks: 100,
            },
        )?;
        small.advance(&Frame {
            ticks: 5,
            ..Default::default()
        })?;
        assert_eq!(small.rewind(100)?, 5);
        assert_eq!(small.status()["exhausted"], true);
        let mut t = Timeline::<Runner>::new(false, Retention::default())?;
        t.record()?;
        let mut tr = Transport::default();
        let mut device = Input::replay(0., 1. / 60.);
        let mut frame = |t: &mut Timeline<Runner>, key: Option<(KeyCode, bool)>| -> Result<()> {
            if let Some((k, down)) = key {
                device.key(k, down)?;
            }
            tr.frame(t, &device)?;
            device.finish_tick();
            Ok(())
        };
        frame(&mut t, Some((KeyW, true)))?;
        for _ in 0..9 {
            frame(&mut t, None)?;
        }
        assert_eq!(t.game().x, 10);
        frame(&mut t, Some((Backspace, true)))?;
        frame(&mut t, Some((KeyW, false)))?;
        assert_eq!(t.tick(), 6);
        assert_eq!(t.latest(), 10);
        frame(&mut t, Some((Backspace, false)))?;
        assert_eq!(t.latest(), 7);
        assert_eq!(t.game().x, 6);
        frame(&mut t, Some((F6, true)))?;
        frame(&mut t, Some((F6, false)))?;
        assert_eq!(t.tick(), 7);
        frame(&mut t, Some((F7, true)))?;
        frame(&mut t, Some((F7, false)))?;
        assert_eq!(t.tick(), 8);
        frame(&mut t, Some((F6, true)))?;
        frame(&mut t, Some((KeyW, true)))?;
        assert_eq!(t.game().observe(), json!([7, 2]));
        let case = t.recording()?;
        assert_eq!(case.frames.iter().map(|f| f.ticks).sum::<u32>(), 10);
        assert!(check_game::<Runner>(&case, None)?["passed"] == true);
        Ok(())
    }
    #[test]
    fn bounded_forks_and_rejected_edits_are_atomic() -> Result<()> {
        let mut t = Timeline::<Runner>::new(
            true,
            Retention {
                ticks: 4,
                bytes: 65536,
            },
        )?;
        t.advance(&Frame {
            ticks: 13,
            events: vec![Event::Key {
                code: "KeyW".into(),
                down: true,
            }],
            ..Default::default()
        })?;
        let fork = t.fork()?;
        assert_eq!(t.oldest(), 9);
        assert!(t.seek(8).is_err());
        assert_eq!(t.rewind(100)?, 9);
        assert!(t.edit("/x", json!(300)).is_err());
        assert_eq!(t.latest(), 13);
        assert_eq!(t.game().x, 9);
        t.edit("/x", json!(50))?;
        assert!(t.seek(10).is_err());
        t.advance(&Frame {
            ticks: 2,
            ..Default::default()
        })?;
        assert_eq!(t.game().x, 52);
        assert_eq!(fork.game().x, 13);
        assert_eq!(fork.tick(), 13);
        Ok(())
    }
}
