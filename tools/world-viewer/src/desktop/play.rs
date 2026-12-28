//! Optional fixed-step game host. Logic checks construct no GPU or window.
//! A game owns the state and can keep graphics exclusively in its View.
use super::*;
use anyhow::ensure;
use glam::Vec2;
use gw_cases::{Frame, Scenario};
use serde_json::{Value, json};
use std::{fs, io::Write, path::Path};
mod agent;
mod capture;
mod history;
pub use capture::capture_game;
use history::Transport;
pub use history::{Retention, Timeline};
const TICKS_PER_SECOND: u32 = 60;
const HZ: f64 = TICKS_PER_SECOND as f64;

pub trait Game: Sized {
    const NAME: &'static str;
    type View;
    fn start() -> Result<Self>;
    fn tick(&mut self, input: &Input) -> Result<()>;
    fn observe(&self) -> Value;
    /// Return a complete, device-independent snapshot, or use the replay journal.
    fn checkpoint(&self) -> Result<Option<Vec<u8>>> {
        Ok(None)
    }
    fn restore(_bytes: &[u8]) -> Result<Self> {
        anyhow::bail!("checkpoints unavailable")
    }
    /// Automatic GPU budget applies only to interactive play.
    fn target_fps() -> Option<u32> {
        Some(60)
    }
    fn retention() -> Retention {
        Retention::default()
    }
    fn transport(key: KeyCode) -> bool {
        matches!(key, KeyCode::Backspace | KeyCode::F6 | KeyCode::F7)
    }
    /// Discard presentation history, audio from the future and transient effects.
    fn on_seek(&self, _view: &mut Self::View, _r: &mut Renderer) -> Result<()> {
        Ok(())
    }
    fn edit(&mut self, _pointer: &str, _value: Value) -> Result<()> {
        anyhow::bail!("no editable fields")
    }
    fn diagnostics(_view: &mut Self::View, _enabled: bool) {}
    fn pick(&self, _at: [f32; 2]) -> Value {
        Value::Null
    }
    fn suspended(_view: &mut Self::View, _paused: bool) {}
    fn debug(&self) -> Value {
        json!({})
    }
    /// Offline route capture only. Called immediately after each gameplay tick
    /// with 800 zeroed stereo PCM frames at 48 kHz, including ticks between
    /// pictures. Mix the same cues as live play. Leave gameplay state alone.
    fn capture_audio(&mut self, _view: &mut Self::View, _stereo: &mut [[i16; 2]]) -> Result<()> {
        Ok(())
    }
    fn load(r: &mut Renderer, q: Quality) -> Result<Self::View>;
    fn load_with_progress(r: &mut Renderer, q: Quality, _progress: &crate::waiting::Progress) -> Result<Self::View> {
        Self::load(r, q)
    }
    fn draw(
        &self,
        view: &mut Self::View,
        r: &mut Renderer,
        target: Option<&wgpu::Texture>,
    ) -> Result<()>;
}
struct Session<G> {
    game: G,
    tick: u64,
    input: Input,
}
impl<G: Game> Session<G> {
    fn new(scripted: bool) -> Result<Self> {
        let mut input = Input::replay(0., 1. / HZ as f32);
        input.scripted = scripted;
        Ok(Self {
            game: G::start()?,
            tick: 0,
            input,
        })
    }
    fn step(&mut self) -> Result<()> {
        self.input.time = self.tick as f32 / HZ as f32;
        self.game.tick(&self.input)?;
        self.input.finish_tick();
        self.tick += 1;
        Ok(())
    }
}
impl Input {
    /// Convert a portable click to a complete left-button gesture. Its edges
    /// survive together even though the button ends this tick released.
    pub fn click(&mut self, at: [f32; 2]) -> Result<()> {
        self.feed(Event::Pointer { at })?;
        for down in [true, false] {
            self.feed(Event::Button {
                button: Button::Left,
                down,
            })?;
        }
        Ok(())
    }
    pub fn block(&mut self, f: &Frame, first: bool) -> Result<()> {
        self.controls.stick = Vec2::from(f.stick);
        self.controls.accept = first && f.accept;
        if first {
            for e in &f.events {
                self.feed(e.clone())?
            }
            if let Some(at) = f.click {
                self.click(at)?
            }
        }
        Ok(())
    }
}
#[derive(Default, Clone)]
struct Tape {
    ticks: u64,
    bytes: usize,
    exhausted: bool,
    frames: Vec<Frame>,
}
impl Tape {
    fn push(&mut self, input: &Input) -> Result<()> {
        let events = input.controls.events();
        self.ticks += 1;
        if events.is_empty()
            && !input.controls.accept
            && let Some(f) = self.frames.last_mut()
            && f.stick == input.controls.stick.to_array()
        {
            f.ticks += 1;
        } else {
            ensure!(
                self.frames.len() < 100000 && events.len() <= 4096,
                "input recording limit reached"
            );
            self.bytes +=
                std::mem::size_of::<Frame>() + events.len() * (std::mem::size_of::<Event>() + 64);
            self.frames.push(Frame {
                stick: input.controls.stick.to_array(),
                accept: input.controls.accept,
                events: events.to_vec(),
                ticks: 1,
                ..Default::default()
            });
        }
        Ok(())
    }
    fn trim(&mut self, tick: u64) {
        while self.ticks > tick {
            let f = self.frames.last_mut().unwrap();
            let remove = (self.ticks - tick).min(f.ticks as u64);
            f.ticks -= remove as u32;
            self.ticks -= remove;
            if f.ticks == 0 {
                self.bytes -= std::mem::size_of::<Frame>()
                    + f.events.len() * (std::mem::size_of::<Event>() + 64);
                self.frames.pop();
            }
        }
    }
    fn finish(mut self, state: Value) -> Result<Scenario> {
        let f = self
            .frames
            .last_mut()
            .ok_or_else(|| anyhow::anyhow!("no input ticks recorded"))?;
        f.expect.insert(String::new(), state);
        let s = Scenario {
            version: 2,
            frames: self.frames,
        };
        s.validate_desktop().map_err(anyhow::Error::msg)?;
        Ok(s)
    }
}
struct Host<G: Game> {
    time: Timeline<G>,
    view: G::View,
    transport: Transport,
    agent: Option<agent::LiveAgent<G>>,
}
impl<G: Game> Demo for Host<G> {
    const NAME: &'static str = G::NAME;
    fn default_fps() -> Option<u32> {
        G::target_fps()
    }
    fn load(r: &mut Renderer, q: Quality) -> Result<Self> {
        Self::load_with_progress(r, q, &crate::waiting::Progress::new())
    }
    fn load_with_progress(r: &mut Renderer, q: Quality, progress: &crate::waiting::Progress) -> Result<Self> {
        let paused = std::env::args_os().nth(1).is_some_and(|s| s == "--mcp");
        let agent = paused
            .then(|| agent::LiveAgent::listen(std::env::args_os().any(|a| a == "--write")))
            .transpose()?;
        Ok(Self {
            time: Timeline::new(false, G::retention())?,
            view: G::load_with_progress(r, q, progress)?,
            transport: Transport {
                paused,
                ..Default::default()
            },
            agent,
        })
    }
    fn finished(&self) -> bool {
        self.agent.as_ref().is_some_and(|a| a.closed)
    }
    fn record_input(&mut self) -> Result<()> {
        self.time.record()
    }
    fn finish(&mut self, path: &Path) -> Result<()> {
        let route = self.time.recording()?;
        fs::File::create_new(path)?.write_all(&serde_json::to_vec_pretty(&route)?)?;
        Ok(())
    }
    fn frame(
        &mut self,
        r: &mut Renderer,
        input: &Input,
        target: Option<&wgpu::Texture>,
    ) -> Result<()> {
        self.transport.frame(&mut self.time, input)?;
        if let Some(agent) = &mut self.agent {
            agent.pump(&mut self.time, &mut self.transport, r);
        }
        G::suspended(&mut self.view, self.transport.paused || self.transport.back);
        if self.time.changed {
            r.reset_history();
            self.time.game().on_seek(&mut self.view, r)?;
            self.time.changed = false;
        }
        self.time.game().draw(&mut self.view, r, target)
    }
}
pub fn check_game<G: Game>(route: &Scenario, dir: Option<&Path>) -> Result<Value> {
    run_check::<G>(route, dir, false)
}
fn quality(info: &wgpu::AdapterInfo) -> Quality {
    if info.device_type == wgpu::DeviceType::Cpu {
        Quality::Low
    } else {
        Quality::High
    }
}
fn measure<G: Game>(game: &G, view: &mut G::View, r: &mut Renderer) -> Result<Value> {
    let start = Instant::now();
    game.draw(view, r, None)?;
    let submit = start.elapsed().as_secs_f64() * 1000.;
    let gpu = r.finish_capture();
    Ok(json!({"submit_ms":submit,"wall_ms":start.elapsed().as_secs_f64()*1000.,"gpu":gpu}))
}
fn distribution(samples: &[Value]) -> Value {
    let mut summary = json!({});
    for field in [
        "submit_ms",
        "wall_ms",
        "shadow_ms",
        "cascades_ms",
        "local_shadows_ms",
        "reflection_ms",
        "scene_ms",
        "post_ms",
        "hud_ms",
    ] {
        let mut values: Vec<_> = samples
            .iter()
            .filter_map(|s| s[field].as_f64().or_else(|| s["gpu"][field].as_f64()))
            .collect();
        if !values.is_empty() {
            values.sort_by(f64::total_cmp);
            let p = |q: usize| values[(values.len() * q).div_ceil(100) - 1];
            summary[field] = json!({"p50":p(50),"p95":p(95),"max":p(100),"samples":values.len()});
        }
    }
    summary
}
fn run_check<G: Game>(route: &Scenario, dir: Option<&Path>, profile: bool) -> Result<Value> {
    route.validate_desktop().map_err(anyhow::Error::msg)?;
    let mut session = Session::<G>::new(true)?;
    let mut graphics = if let Some(d) = dir {
        fs::create_dir_all(d)?;
        let mut r = Renderer::headless()?;
        r.set_frame_kind(FrameKind::Check);
        let q = quality(&r.info);
        if profile {
            r.enable_capture_timing();
        }
        prepare(&mut r, q);
        let view = G::load(&mut r, q)?;
        Some((r, view, d))
    } else {
        None
    };
    walk_route(
        route,
        &mut session,
        |_, _| Ok(()),
        |game, index, sample| {
            if let Some((r, view, dir)) = &mut graphics {
                let start = Instant::now();
                game.draw(view, r, None)?;
                if profile {
                    r.finish_capture();
                }
                let image = r.readback()?;
                sample["profile"] = json!({"size":[image.width(),image.height()],"draw_us":start.elapsed().as_micros()});
                if profile {
                    let mut samples = vec![];
                    for _ in 0..9 {
                        samples.push(measure(game, view, r)?);
                    }
                    sample["cache"] = json!(r.landscape_cache_stats());
                    sample["passes"] = distribution(&samples);
                    sample["samples"] = json!(samples);
                }

                image.save(dir.join(format!("{index:02}.png")))?;
            }
            Ok(())
        },
    )
}

// Both paths use the same fixed-step input delivery, checkpoint selection
// and JSON Pointer comparisons. Extra video frames never consume input.
fn walk_route<G: Game>(
    route: &Scenario,
    session: &mut Session<G>,
    mut after_tick: impl FnMut(&mut G, u64) -> Result<()>,
    mut checkpoint: impl FnMut(&G, usize, &mut Value) -> Result<()>,
) -> Result<Value> {
    let mut reports = vec![];
    for (idx, f) in route.frames.iter().enumerate() {
        ensure!(
            f.ticks != 0 || (!f.accept && f.click.is_none() && f.stick == [0., 0.]),
            "block {idx}: input needs at least one tick"
        );
        for n in 0..f.ticks {
            session.input.block(f, n == 0)?;
            session.step()?;
            after_tick(&mut session.game, session.tick)?;
        }
        // A recording can contain thousands of moves. Save checkpoints only.
        if route.version == 2 && f.expect.is_empty() && idx + 1 < route.frames.len() {
            continue;
        }
        let state = session.game.observe();
        let mut sample = json!({"tick":session.tick,"state":state});
        checkpoint(&session.game, reports.len(), &mut sample)?;
        reports.push(sample);
        for (pointer, expected) in &f.expect {
            if state.pointer(pointer) != Some(expected) {
                return Ok(
                    json!({"passed":false,"tick":session.tick,"block":idx,"frames":reports,
                    "path":pointer,"expected":expected,"actual":state.pointer(pointer)}),
                );
            }
        }
    }
    Ok(json!({"passed":true,"frames":reports}))
}
/// Use as the game's main function. Handles native play, recording, smoke
/// tests, headless checkpoints and optional screenshots.
pub fn play<G: Game + Send + 'static>() -> Result<()>
where G::View: Send + 'static {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|a| a == "--mcp") {
        ensure!(
            args[1..].iter().all(|a| a == "--live" || a == "--write"),
            "usage: --mcp [--live] [--write]"
        );
        if args.iter().any(|a| a == "--live") {
            return run_with::<Host<G>>(Options::parse_from(["game"]), |_| Ok(()));
        }
        return agent::serve::<G>(args.iter().any(|a| a == "--write"));
    }
    if args.first().is_some_and(|a| a == "--capture") {
        return capture::command::<G>(args);
    }
    if args.first().is_some_and(|a| a == "--check") {
        ensure!(
            (2..=3).contains(&args.len()),
            "expected --check ROUTE.json [FRAMES]"
        );
        let route = serde_json::from_slice(&fs::read(&args[1])?)?;
        let report = run_check::<G>(
            &route,
            args.get(2).map(Path::new),
            std::env::var_os("GW_PROFILE_STAGE").is_some(),
        )?;
        println!("{report}");
        ensure!(report["passed"] == true, "checkpoint failed");
        Ok(())
    } else {
        run::<Host<G>>()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    struct Counter(usize);
    impl Game for Counter {
        const NAME: &'static str = "test";
        type View = ();
        fn start() -> Result<Self> {
            Ok(Self(0))
        }
        fn tick(&mut self, i: &Input) -> Result<()> {
            self.0 += i.controls.select().is_some() as usize
                + 2 * i.down(KeyCode::KeyW) as usize
                + 4 * i.controls.pressed_key(KeyCode::KeyW) as usize;
            Ok(())
        }
        fn observe(&self) -> Value {
            json!(self.0)
        }
        fn load(_: &mut Renderer, _: Quality) -> Result<()> {
            panic!("logic requested GPU")
        }
        fn draw(&self, _: &mut (), _: &mut Renderer, _: Option<&wgpu::Texture>) -> Result<()> {
            unreachable!()
        }
    }
    #[test]
    fn deterministic_fallback_replays_edges_and_exhaustion_keeps_playing() -> Result<()> {
        let mut t = Timeline::<Counter>::new(true, Retention::default())?;
        let input = Frame {
            ticks: 10,
            events: vec![Event::Key {
                code: "KeyW".into(),
                down: true,
            }],
            ..Default::default()
        };
        t.advance(&input)?;
        t.seek(2)?;
        assert_eq!(t.game().0, 8);
        t.seek(10)?;
        assert_eq!(t.game().0, 24);
        t.rewind(7)?;
        t.advance(&Frame {
            ticks: 4,
            events: vec![Event::Cancel],
            ..Default::default()
        })?;
        assert_eq!(t.game().0, 10);
        assert_eq!(t.latest(), 7);
        let mut limited = Timeline::<Counter>::new(
            true,
            Retention {
                bytes: 1,
                ticks: 1800,
            },
        )?;
        limited.advance(&input)?;
        assert_eq!(limited.rewind(12)?, 10);
        assert_eq!(limited.game().0, 24);
        assert_eq!(limited.status()["exhausted"], true);
        Ok(())
    }
    #[test]
    fn record_replay_edges_and_holds() {
        let mut session = Session::<Counter>::new(false).unwrap();
        let mut tape = Tape::default();
        for tick in 0..15 {
            let i = &mut session.input;
            if tick == 0 {
                i.key(KeyCode::KeyW, true).unwrap();
                i.click([15., 8.]).unwrap();
            }
            if tick == 5 {
                i.feed(Event::Cancel).unwrap();
            }
            tape.push(i).unwrap();
            session.step().unwrap();
        }
        let route = tape.finish(session.game.observe()).unwrap();
        assert_eq!(route.frames.len(), 2);
        let bytes = serde_json::to_vec(&route).unwrap();
        let report = check_game::<Counter>(&serde_json::from_slice(&bytes).unwrap(), None).unwrap();
        assert_eq!(report["passed"], true);
        assert_eq!(report["frames"][0]["state"], 15);
    }
}
