mod archive;
mod draw;
mod geometry;

use anyhow::{Context, Result, ensure};
use clap::Parser;
use draw::Painter;
use gw_assets::fingerprint::Recipe;
use gw_room::{Controls, DEMO_TICKS, Event, HZ, Layout, Observation, Room, demo};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs::{self, File},
    io::{BufRead, BufReader, BufWriter, Write},
    path::PathBuf,
    sync::Arc,
    time::Instant,
};
use winit::{
    application::ApplicationHandler,
    event::{DeviceEvent, DeviceId, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{CursorGrabMode, Window, WindowId},
};
use world_viewer::renderer::{Display, Renderer};

#[derive(Parser)]
#[command(about = "The Lantern Archive | gamewright offline room")]
struct Options {
    /// New directory for the recording, summary and screenshots.
    #[arg(long)]
    out: Option<PathBuf>,
    /// Play the automated refusal, recovery and collection route.
    #[arg(long, group = "automation", conflicts_with = "replay")]
    demo: bool,
    /// Verify a previous recording, stopping on the first difference.
    #[arg(long, group = "automation")]
    replay: Option<PathBuf>,
    /// Render selected ticks without a window.
    #[arg(long, requires = "automation")]
    headless: bool,
    /// Check observations without initializing the window or GPU.
    #[arg(long, requires="automation", conflicts_with_all=["headless","shot"])]
    verify_only: bool,
    /// Write a checkpoint after this tick. F5 saves the next live tick.
    #[arg(long)]
    checkpoint: Option<u32>,
    /// Read a room layout from JSON. With --resume, match doors by ID.
    #[arg(long, conflicts_with = "replay")]
    scene: Option<PathBuf>,
    /// Start play or continue the demo from a saved checkpoint.
    #[arg(long, conflicts_with = "replay")]
    resume: Option<PathBuf>,
    /// Also save an image at each of these ticks.
    #[arg(long, value_delimiter = ',')]
    shot: Vec<u32>,
    /// Omit the default demo captures. The final image is still saved.
    #[arg(long,requires_all=["demo","shot"])]
    only_shots: bool,
}
// Migrate only builds with a checked fixture. Keep replay and save versions independent.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Checkpoint {
    version: u32,
    build: String,
    #[serde(default)]
    simulation: Option<String>,
    #[serde(default)]
    hz: u32,
    tick: u32,
    room: Room,
    notice: Option<(Event, u32)>,
}
impl Checkpoint {
    fn upgrade(&mut self) -> Result<()> {
        const PREVIOUS: &str = "76e5e763b460552305736222a5189d98f64f46cae32cebc1c16c933459a75006";
        const V3: &str = "bf07341a1fef90e9645bb606424ccc91a95e0bfd466f89d548e665ed96980e0f";
        let valid = match (self.version, self.hz, &self.simulation) {
            (2, 0, None) => self.build == PREVIOUS,
            (3, HZ, None) => self.build == V3,
            (4, HZ, Some(sim)) => {
                self.build.len() == 64
                    && self.build.bytes().all(|c| c.is_ascii_hexdigit())
                    && *sim == simulation().id()
            }
            _ => false,
        };
        ensure!(
            valid,
            "incompatible or invalid checkpoint (version {}, tick rate {})",
            self.version,
            self.hz
        );
        if self.version < 4 {
            self.version = 4;
            self.hz = HZ;
            self.simulation = Some(simulation().id());
        }
        Ok(())
    }
}
fn build_recipe() -> &'static Recipe {
    static RECIPE: std::sync::LazyLock<Recipe> = std::sync::LazyLock::new(|| {
        let mut build = Recipe::new("lantern-archive.v2");
        for (i, maps) in draw::MAPS.iter().enumerate() {
            for (channel, map) in ["color", "normal", "arm"].into_iter().zip(maps) {
                build.add(format!("material/{i}/{channel}"), map).unwrap()
            }
        }
        macro_rules! source {($($path:literal),*)=>{$(build.add($path,include_bytes!($path)).unwrap();)*}}
        source!(
            "../../materials.rs",
            "../../materials/filter.rs",
            "../../surface.wgsl",
            "../../../../../crates/assets/src/lib.rs",
            "../../../../../crates/assets/src/fingerprint.rs",
            "../../../../../games/room/src/lib.rs",
            "../../../../../games/room/src/layout.rs",
            "../../../../../games/room/courtyard.json",
            "../../../../../games/room/archive.json",
            "../../../../../games/room/instances.json",
            "../../../../../crates/scene/src/lib.rs",
            "../../../../../crates/scene/src/sweep.rs",
            "../../../../../crates/scene/src/graph.rs",
            "../../../../../crates/scene/src/navigation.rs",
            "../../../../../crates/scene/src/triggers.rs",
            "../../../../../crates/gamewright/src/clock.rs",
            "../../../../../crates/gamewright/src/actions.rs",
            "../../../../../crates/gamewright/src/save.rs",
            "../../../../../crates/gamewright/src/lib.rs",
            "archive.rs",
            "door.bin",
            "geometry.rs",
            "draw.rs",
            "room.wgsl",
            "main.rs",
            "../../../Cargo.lock"
        );
        build.add("font", geometry::FONT).unwrap();
        build.add("archive.glb", archive::GLB).unwrap();
        build.add("authored.json", archive::AUTHORED).unwrap();
        build
    });
    &RECIPE
}
fn simulation() -> &'static Recipe {
    static SIM: std::sync::LazyLock<Recipe> = std::sync::LazyLock::new(|| {
        build_recipe()
            .subset(
                "lantern.simulation.v1",
                &[
                    "../../../../../games/room/src/lib.rs",
                    "../../../../../games/room/src/layout.rs",
                    "../../../../../games/room/courtyard.json",
                    "../../../../../games/room/archive.json",
                    "../../../../../crates/scene/src/lib.rs",
                    "../../../../../crates/scene/src/sweep.rs",
                    "../../../../../crates/scene/src/graph.rs",
                    "../../../../../crates/scene/src/triggers.rs",
                    "../../../../../crates/gamewright/src/lib.rs",
                ],
            )
            .expect("declared room simulation sources")
    });
    &SIM
}
fn build_id() -> String {
    build_recipe().id()
}
#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Row {
    Start {
        version: u32,
        hz: u32,
        scene: Layout,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        initial: Option<Checkpoint>,
    },
    Step {
        tick: u32,
        input: Controls,
        observed: Observation,
    },
    End {
        ticks: u32,
    },
}

fn decode_v2<T: serde::de::DeserializeOwned>(data: &[u8]) -> Result<T> {
    #[derive(Deserialize)]
    struct Header {
        version: u32,
    }
    let Header { version } = serde_json::from_slice(data)?;
    ensure!(
        version == 2,
        "unsupported room format version {version}, expected 2"
    );
    Ok(serde_json::from_slice(data)?)
}

struct Session {
    dir: PathBuf,
    writer: BufWriter<File>,
    saves: gamewright::save::Writer,
    playback: Option<std::io::Lines<BufReader<File>>>,
    tick: u32,
    demo: bool,
    shots: Vec<u32>,
    default_shots: bool,
    room: Room,
    state: Observation,
    notice: Option<(Event, u32)>,
    checkpoint: Option<u32>,
}
impl Session {
    fn new(opt: Options) -> Result<Self> {
        let mut playback = None;
        let mut scene = opt
            .scene
            .map(fs::read)
            .transpose()?
            .map(|data| Layout::read_scene(&data).map_err(anyhow::Error::msg))
            .transpose()?;
        let mut initial: Option<Checkpoint> = opt
            .resume
            .map(fs::read)
            .transpose()?
            .map(|data| serde_json::from_slice(&data))
            .transpose()?;
        if let Some(path) = opt.replay {
            let mut lines = BufReader::new(File::open(path)?).lines();
            let first: Row = decode_v2(lines.next().context("empty recording")??.as_bytes())?;
            let Row::Start {
                version: 2,
                hz: HZ,
                scene: recorded,
                initial: saved,
            } = first
            else {
                anyhow::bail!("wrong recording format or tick rate")
            };
            ensure!(
                saved.as_ref().is_none_or(|c| c.room.layout() == &recorded),
                "checkpoint and recorded scene disagree"
            );
            scene = Some(recorded);
            initial = saved;
            playback = Some(lines);
        }
        if let Some(save) = &mut initial {
            save.upgrade()?;
            ensure!(
                save.room.snapshot_valid()
                    && save.tick < u32::MAX - 1000
                    && (!opt.demo || save.tick < DEMO_TICKS),
                "incompatible or invalid checkpoint"
            );
            if playback.is_none()
                && let Some(layout) = &scene
            {
                save.room
                    .relocate(layout.clone())
                    .map_err(anyhow::Error::msg)?;
            }
        }
        let scene = scene
            .or_else(|| initial.as_ref().map(|c| c.room.layout().clone()))
            .unwrap_or_default();
        let fresh = Room::new(scene.clone()).map_err(anyhow::Error::msg)?;
        let start_tick = initial.as_ref().map_or(0, |c| c.tick);
        ensure!(
            opt.checkpoint.is_none_or(|n| n > start_tick)
                && opt.shot.iter().all(|n| *n > start_tick),
            "capture must be after the starting tick"
        );
        let dir = opt.out.unwrap_or_else(|| {
            PathBuf::from(format!(
                "captures/room-{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_millis()
            ))
        });
        if let Some(parent) = dir.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::create_dir(&dir).with_context(|| format!("need a new directory {}", dir.display()))?;
        let mut writer = BufWriter::new(File::create_new(dir.join("recording.jsonl"))?);
        fs::write(dir.join("scene.json"), serde_json::to_vec_pretty(&scene)?)?;
        let header = Row::Start {
            scene,
            version: 2,
            hz: HZ,
            initial,
        };
        writeln!(writer, "{}", serde_json::to_string(&header)?)?;
        let (room, notice) = match header {
            Row::Start {
                initial: Some(c), ..
            } => (c.room, c.notice),
            _ => (fresh, None),
        };
        let state = room.observation();
        Ok(Self {
            dir,
            writer,
            saves: gamewright::save::Writer::new(4, 4 * 1024 * 1024)?,
            playback,
            tick: start_tick,
            demo: opt.demo,
            shots: opt.shot,
            default_shots: opt.demo && !opt.only_shots,
            room,
            state,
            notice,
            checkpoint: opt.checkpoint,
        })
    }
    fn step(&mut self, mut input: Controls) -> Result<bool> {
        self.saves.poll()?;
        let mut expected = None;
        if let Some(lines) = &mut self.playback {
            let row: Row = serde_json::from_str(&lines.next().context("recording missing end")??)?;
            match row {
                Row::End { ticks } => {
                    ensure!(
                        ticks == self.tick && ticks > 0 && lines.next().is_none(),
                        "invalid recording length"
                    );
                    return Ok(true);
                }
                Row::Step {
                    tick,
                    input: recorded,
                    observed,
                } if tick == self.tick + 1 => {
                    input = recorded;
                    expected = Some(observed);
                }
                _ => anyhow::bail!("invalid sequence after tick {}", self.tick),
            }
        } else if self.demo {
            if self.tick == DEMO_TICKS {
                ensure!(self.state.collected, "demo failed to collect relic");
                return Ok(true);
            }
            input = demo(self.tick + 1);
        }
        self.tick += 1;
        self.state = self.room.advance(input);
        let row = Row::Step {
            tick: self.tick,
            input,
            observed: self.state.clone(),
        };
        writeln!(self.writer, "{}", serde_json::to_string(&row)?)?;
        if let Some(want) = expected
            && want != self.state
        {
            let expected = serde_json::to_value(want)?;
            let actual = serde_json::to_value(&self.state)?;
            let pointer = gamewright::save::first_difference(&expected, &actual);
            let failure = json!({"status":"failed","tick":self.tick,"first_difference":pointer,"expected":expected,"actual":actual,"input":input});
            fs::write(self.dir.join("run.json"), failure.to_string())?;
            anyhow::bail!("{failure}");
        }
        if let Some(&event) = self.state.events.last() {
            self.notice = Some((event, self.tick + 32));
        }
        if self.checkpoint == Some(self.tick) {
            let file = self.dir.join(format!("checkpoint-{}.json", self.tick));
            self.writer.flush()?;
            let data = Checkpoint {
                version: 4,
                simulation: Some(simulation().id()),
                hz: HZ,
                build: build_id(),
                tick: self.tick,
                room: std::mem::take(&mut self.room),
                notice: self.notice,
            };
            let result = self.saves.submit(&file, &data);
            self.room = data.room;
            result?;
            self.checkpoint = None;
        }
        Ok(false)
    }
    fn shot_due(&self) -> bool {
        self.shots.contains(&self.tick)
            || self.default_shots
                && matches!(
                    self.tick,
                    1 | 40 | 54 | 57 | 110 | 128 | 195 | 245 | 270 | 320 | 333 | 355 | 400
                )
    }
    fn draw(&self, painter: &Painter, r: &Renderer, target: Option<&wgpu::Texture>) {
        painter.render(
            r,
            target,
            &self.room,
            &self.state,
            match self
                .notice
                .filter(|(_, until)| self.tick < *until)
                .map(|(event, _)| event)
            {
                Some(Event::Refused) => "REFUSED - TRY AGAIN",
                Some(Event::Blocked) => "STEP CLEAR",
                Some(Event::Miss) => "AIM CLOSER",
                Some(Event::Collected) => "RELIC RECOVERED",
                _ => "",
            },
        );
    }
    fn shot(&self, r: &Renderer) -> Result<()> {
        r.readback()?
            .save(self.dir.join(format!("tick-{:05}.png", self.tick)))?;
        Ok(())
    }
    fn finish(&mut self, r: Option<&Renderer>, completed: bool) -> Result<()> {
        writeln!(
            self.writer,
            "{}",
            serde_json::to_string(&Row::End { ticks: self.tick })?
        )?;
        self.writer.flush()?;
        self.saves.flush()?;
        let mode = if self.demo {
            "demo"
        } else if self.playback.is_some() {
            "replay"
        } else {
            "live"
        };
        ensure!(
            !completed || (self.checkpoint.is_none() && self.shots.iter().all(|n| *n <= self.tick)),
            "requested capture past last tick"
        );
        let return_path = match self.room.route(self.room.layout().spawn.xz) {
            Ok(points) => json!({"state":"ready","points":points}),
            Err(error) => json!({"state":"unavailable","reason":format!("{error:?}")}),
        };
        let result = json!({
            "return_path":return_path,
            "simulation":simulation().inspect(),
            "build":build_id(),"dependencies":build_recipe().inspect(),"version":2,"mode":mode,"completed":completed,"ticks":self.tick,
            "adapter":r.map(|r| &r.info.name), "last":self.state, "out":self.dir
        });
        if let Some(r) = r {
            r.readback()?.save(self.dir.join("final.png"))?;
        }
        fs::write(self.dir.join("run.json"), result.to_string())?;
        println!("{result}");
        Ok(())
    }
    fn headless(mut self) -> Result<()> {
        let r = Renderer::headless()?;
        let painter = Painter::new(&r, self.room.layout());
        while !self.step(Controls::default())? {
            if self.shot_due() {
                self.draw(&painter, &r, None);
                self.shot(&r)?;
            }
        }
        self.draw(&painter, &r, None);
        self.finish(Some(&r), true)
    }
}

#[derive(Debug, Clone, Copy, PartialOrd, Ord, PartialEq, Eq)]
enum Action {
    Forward,
    Back,
    Left,
    Right,
    LookUp,
    LookDown,
    TurnLeft,
    TurnRight,
    Interact,
    Refuse,
    Reset,
}

struct Input {
    held: gamewright::actions::Actions<(), KeyCode, Action>,
    edge: Controls,
    grabbed: bool,
}
impl Default for Input {
    fn default() -> Self {
        use Action::*;
        use KeyCode::*;
        let mut held = gamewright::actions::Actions::new(());
        for (key, action) in [
            (KeyW, Forward),
            (KeyS, Back),
            (KeyA, Left),
            (KeyD, Right),
            (ArrowUp, LookUp),
            (ArrowDown, LookDown),
            (ArrowLeft, TurnLeft),
            (ArrowRight, TurnRight),
            (KeyE, Interact),
            (KeyF, Refuse),
            (KeyR, Reset),
        ] {
            held.bind((), key, action);
        }
        Self {
            held,
            edge: Controls::default(),
            grabbed: false,
        }
    }
}
impl Input {
    fn take(&mut self) -> Controls {
        use Action::*;
        use gamewright::actions::Edge::Pressed;
        let mut input = std::mem::take(&mut self.edge);
        for event in self.held.drain() {
            match event {
                Pressed(Interact) => input.interact = true,
                Pressed(Refuse) => {
                    input.interact = true;
                    input.refuse = true;
                }
                Pressed(Reset) => input.reset = true,
                _ => (),
            }
        }
        input.forward = self.held.axis(Back, Forward) as i8;
        input.strafe = self.held.axis(Left, Right) as i8;
        input.yaw = input
            .yaw
            .saturating_add(32 * self.held.axis(TurnLeft, TurnRight) as i16);
        input.pitch = input
            .pitch
            .saturating_add(24 * self.held.axis(LookDown, LookUp) as i16);
        input
    }
    fn grab(&mut self, window: &Window, grab: bool) {
        self.grabbed = grab
            && window
                .set_cursor_grab(CursorGrabMode::Locked)
                .or_else(|_| window.set_cursor_grab(CursorGrabMode::Confined))
                .is_ok();
        if !self.grabbed {
            let _ = window.set_cursor_grab(CursorGrabMode::None);
        }
        window.set_cursor_visible(!self.grabbed);
    }
}

struct Live {
    window: Arc<Window>,
    display: Display,
    painter: Painter,
    input: Input,
    next: Instant,
    last: Instant,
    steps: gamewright::clock::Fixed,
}
impl Live {
    fn new(el: &ActiveEventLoop, layout: &Layout) -> Result<Self> {
        let attributes = Window::default_attributes()
            .with_title("gamewright | The Lantern Archive   •   Click for mouse look   •   Tab releases mouse")
            .with_inner_size(winit::dpi::LogicalSize::new(1120,700))
            .with_resizable(false);
        let window = Arc::new(el.create_window(attributes)?);
        let display = pollster::block_on(Display::new(window.clone()))?;
        let painter = Painter::new(&display.renderer, layout);
        window.request_redraw();
        Ok(Self {
            window,
            display,
            painter,
            input: Input::default(),
            next: Instant::now(),
            last: Instant::now(),
            steps: gamewright::clock::Fixed::new(HZ, 9)
                .expect("room clock")
                .primed(),
        })
    }
    fn handle(&mut self, event: WindowEvent, s: &mut Session) -> Result<Option<bool>> {
        use KeyCode::*;
        match event {
            WindowEvent::CloseRequested => return Ok(Some(!s.demo && s.playback.is_none())),
            WindowEvent::Focused(false) => {
                self.input.grab(&self.window, false);
                self.input = Input::default();
            }
            WindowEvent::Resized(size) => self.display.resize(size)?,
            WindowEvent::MouseInput { state, .. } if state.is_pressed() => {
                self.input.grab(&self.window, true)
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(key) = event.physical_key {
                    if event.state.is_pressed() && !event.repeat {
                        self.input.held.press(key, event.repeat);
                        match key {
                            Escape => return Ok(Some(!s.demo && s.playback.is_none())),
                            Tab => self.input.grab(&self.window, !self.input.grabbed),
                            F5 => s.checkpoint = Some(s.tick + 1),
                            F12 => s.shots.push(s.tick + 1),
                            _ => {}
                        }
                    } else if !event.state.is_pressed() {
                        self.input.held.release(key);
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                let Some(target) = self.display.acquire()? else {
                    return Ok(None);
                };
                let now = Instant::now();
                let frame = self.steps.advance(now.duration_since(self.last));
                self.last = now;
                self.next = now + frame.until_next;
                let r = &self.display.renderer;
                let mut done = false;
                for _ in 0..frame.steps {
                    if s.step(self.input.take())? {
                        done = true;
                        break;
                    }
                    if s.shot_due() {
                        s.draw(&self.painter, r, None);
                        s.shot(r)?;
                    }
                }
                s.draw(&self.painter, r, Some(&target.texture));
                self.window.pre_present_notify();
                target.present();
                if done {
                    return Ok(Some(true));
                }
            }
            _ => {}
        }
        Ok(None)
    }
}
struct App {
    session: Session,
    live: Option<Live>,
    error: Option<anyhow::Error>,
}
impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.live.is_none() {
            match Live::new(el, self.session.room.layout()) {
                Ok(l) => self.live = Some(l),
                Err(e) => {
                    self.error = Some(e);
                    el.exit();
                }
            }
        }
    }
    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        if let Some(l) = &mut self.live
            && l.input.grabbed
            && let DeviceEvent::MouseMotion { delta: (x, y) } = event
        {
            let e = &mut l.input.edge;
            e.yaw = e.yaw.saturating_add((x * 2.) as i16);
            e.pitch = e.pitch.saturating_sub((y * 2.) as i16);
        }
    }
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if let Some(l) = &self.live {
            if Instant::now() >= l.next {
                l.window.request_redraw();
            }
            el.set_control_flow(ControlFlow::WaitUntil(l.next));
        }
    }
    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(l) = &mut self.live else { return };
        match l.handle(event, &mut self.session) {
            Ok(None) => return,
            Ok(Some(completed)) => {
                self.error = self
                    .session
                    .finish(Some(&l.display.renderer), completed)
                    .err();
            }
            Err(e) => self.error = Some(e),
        }
        // Drop the surface while winit still owns its native display connection.
        self.live.take();
        el.exit();
    }
}

fn main() -> Result<()> {
    if let Err(e) = world_viewer::diagnostics::install_from_env(
        env!("CARGO_BIN_NAME"),
        env!("CARGO_PKG_VERSION"),
    ) {
        eprintln!("panic reporting unavailable {e}");
    }
    let options = Options::parse();
    let headless = options.headless;
    let verify = options.verify_only;
    let mut session = Session::new(options)?;
    if verify {
        while !session.step(Controls::default())? {}
        return session.finish(None, true);
    }
    if headless {
        return session.headless();
    }
    let mut app = App {
        session,
        live: None,
        error: None,
    };
    EventLoop::new()?.run_app(&mut app)?;
    if let Some(e) = app.error {
        Err(e)
    } else {
        Ok(())
    }
}

#[test]
fn taps_between_room_ticks_survive_once() {
    use KeyCode::*;
    let mut input = Input::default();
    input.held.press(KeyW, false);
    input.held.press(KeyF, false);
    input.held.release(KeyF);
    let first = input.take();
    assert!(first.interact && first.refuse);
    let next = input.take();
    assert!(!next.interact && !next.refuse);
    assert_eq!(next.forward, 1);
    input.held.clear();
    assert_eq!(input.take().forward, 0);
}

#[test]
fn room_tick_trace_is_independent_of_display_rate() {
    let mut reference = Room::default();
    let expected = (1..=DEMO_TICKS)
        .map(|tick| reference.advance(demo(tick)))
        .collect::<Vec<_>>();
    for fps in [24u64, 50, 60, 75, 144] {
        let mut clock = gamewright::clock::Fixed::new(HZ, 9).unwrap();
        let mut room = Room::default();
        let mut previous = std::time::Duration::ZERO;
        let mut tick = 0;
        for frame in 1..=fps * u64::from(DEMO_TICKS) / u64::from(HZ) {
            let now = std::time::Duration::from_nanos(frame * 1_000_000_000 / fps);
            let due = clock.advance(now - previous);
            previous = now;
            for _ in 0..due.steps {
                tick += 1;
                assert_eq!(
                    room.advance(demo(tick)),
                    expected[tick as usize - 1],
                    "fps {fps} tick {tick}"
                );
            }
        }
        assert_eq!(tick, DEMO_TICKS);
    }
}
