use anyhow::{Result, ensure};
use game::*;
use gamewright::{loading::KeepAlive, script::Program};
type Session = KeepAlive<(network::Client, Game)>;
use glam::{Vec2, vec2};
use gw_devices::Controllers;
use serde_json::json;
use std::{cell::RefCell, path::Path};
use view::View;
use winit::keyboard::KeyCode::*;
use world_viewer::{
    desktop::{self, Demo, Input, Quality},
    renderer::Renderer,
};
thread_local! {static PADS:RefCell<Option<Controllers>>=RefCell::new(Controllers::open());}
const SAVE: &str = if SIEGE {
    "valley-save.json"
} else {
    "crown-save.json"
};
struct Kingdom {
    g: Game,
    town: Town,
    p: Program,
    edits: Option<gamewright::script::Watcher>,
    view: View,
    heading: f32,
    clock: f64,
    rate: u32,
    held: [bool; 8],
    action: u8,
    menu: ui::Menu,
    walking: bool,
    peers: Vec<Vec2>,
    client: Option<network::Client>,
    sound: Option<sound::Sound>,
}
impl Kingdom {
    fn controls(&mut self, input: &Input) -> Result<Command> {
        let pad = PADS.with(|value| {
            value
                .borrow_mut()
                .as_mut()
                .and_then(|c| c.poll().into_iter().next())
        });
        let button = |index: usize| pad.as_ref().is_some_and(|p| p.buttons[index]);
        let contacts = &input.touches;
        let touch = |lo: f32, hi: f32| contacts.iter().any(|c| c.start.x >= lo && c.start.x < hi);
        let keys = [
            input.down(KeyE) || button(0) || touch(0.5, 0.7),
            input.down(Digit1) || button(2) || touch(0.7, 0.85),
            input.down(Digit2) || button(3) || touch(0.85, 1.01),
            input.down(KeyI) || button(6),
            input.down(F5),
            input.down(F9),
            input.down(KeyR),
            input.down(KeyL),
        ];
        if SIEGE && self.client.is_none() {
            use world_viewer::widgets::field::{Edit, TextField};
            if self.menu.editor.is_some() || input.down(F2) {
                self.action = 0;
                self.held = keys;
                let editor = self
                    .menu
                    .editor
                    .get_or_insert_with(|| TextField::new(&self.g.keeper, 20));
                for e in &input.edits {
                    match e {
                        Edit::Cancel => {
                            self.menu.editor = None;
                            break;
                        }
                        Edit::Submit => {
                            let value = editor.text().trim();
                            if value.len() <= 128 {
                                self.g.keeper = value.to_owned();
                                self.menu.editor = None;
                            }
                            break;
                        }
                        _ => editor.apply(e, &mut self.menu.clipboard),
                    }
                }
                return Ok(Command::default());
            }
        }
        for i in 0..keys.len() {
            if keys[i] && !self.held[i] {
                match i {
                    0..=2 => self.action = (i + 1) as u8,
                    3 => self.menu.open = !self.menu.open,
                    4..=6 if self.client.is_some() => {
                        self.menu.notice = Some((self.g.tick, "Solo only".into()))
                    }
                    4 => {
                        self.menu.notice = Some((
                            self.g.tick,
                            match self.town.save(&self.g, Path::new(SAVE)) {
                                Ok(()) => "Saved".to_owned(),
                                Err(e) => e.to_string(),
                            },
                        ))
                    }
                    5 | 6 => {
                        let next = if i == 6 {
                            Ok(Game::default())
                        } else {
                            Game::load(Path::new(SAVE), &self.p)
                        };
                        match next {
                            Ok(g) => {
                                self.g = g;
                                self.clock = self.g.tick as f64;
                                self.town.restore(&mut self.g);
                                self.heading = self.g.facing.x.atan2(self.g.facing.y);
                                self.action = 0;
                                self.menu.open = false;
                                self.menu.notice = Some((self.g.tick, "Ready".into()));
                                self.view.previous = None
                            }
                            Err(e) => self.menu.notice = Some((self.g.tick, e.to_string())),
                        }
                    }
                    _ => self.menu.norsk = !self.menu.norsk,
                }
            }
        }
        self.held = keys;
        let mut movement = vec2(input.axis(KeyD, KeyA), input.axis(KeyW, KeyS));
        let mut turn = input.axis(ArrowRight, ArrowLeft);
        if let Some(p) = pad {
            let axis = |i: usize| if p.axes[i].abs() > 0.2 { p.axes[i] } else { 0. };
            movement += vec2(axis(0), -axis(1));
            turn += axis(2)
        }
        if let Some(c) = contacts.iter().find(|c| c.start.x < 0.5) {
            movement += (c.at - c.start) * vec2(9., -9.)
        }
        self.heading += turn * input.dt * 2.12;
        let dir = Vec2::from_angle(-self.heading)
            .rotate(movement)
            .clamp_length_max(1.);
        Ok(Command {
            dir,
            run: input.down(ShiftLeft)
                || button(1)
                || contacts
                    .iter()
                    .any(|c| c.pressure.unwrap_or_default() > 0.8),
            action: 0,
        })
    }
    fn draw(&mut self, r: &Renderer, target: Option<&wgpu::Texture>) -> Result<()> {
        let Self {
            g,
            view,
            heading,
            town,
            menu,
            walking,
            peers,
            ..
        } = self;
        view.draw(r, target, g, town, *heading, *walking, peers, |o| {
            menu.draw(o, g, *heading)
        })
    }
}
impl Demo for Kingdom {
    const NAME: &'static str = if SIEGE {
        "The Shattered Kingdom"
    } else {
        "The Living Kingdom"
    };
    fn load(r: &mut Renderer, q: Quality) -> Result<Self> {
        if SIEGE && std::env::var("GW_KINGDOM_HD").as_deref() == Ok("1") {
            r.resize_frame(1280, 720);
        }
        let rate = std::env::var("GW_KINGDOM_RATE").map_or(Ok(1), |s| s.parse::<u32>())?;
        ensure!((1..=60).contains(&rate), "invalid script rate");
        Ok(Self {
            g: Game::default(),
            town: Town::new(),
            p: rules()?,
            edits: if SIEGE && std::env::var_os("GW_KINGDOM_SERVER").is_none() {
                std::env::var_os("GW_KINGDOM_RULES")
                    .map(|dir| {
                        gamewright::script::Watcher::start(
                            sources(Path::new(&dir)),
                            std::time::Duration::from_millis(300),
                        )
                    })
                    .transpose()?
            } else {
                None
            },
            view: View::new(r, q)?,
            heading: 0.,
            clock: 0.,
            rate,
            held: [false; 8],
            action: 0,
            menu: ui::Menu::new()?,
            walking: false,
            peers: vec![],
            client: None,
            sound: None,
        })
    }
    fn editing(&self) -> bool {
        self.menu.editor.is_some()
    }
    fn prewarm(&mut self, r: &mut Renderer) -> Result<()> {
        self.draw(r, None)?;
        r.finish_capture();
        Ok(())
    }
    fn frame(
        &mut self,
        r: &mut Renderer,
        input: &Input,
        target: Option<&wgpu::Texture>,
    ) -> Result<()> {
        if target.is_some() && self.sound.is_none() {
            self.sound = Some(sound::Sound::new(true)?);
            if let Some(pending) = JOIN.with(|cell| cell.take()) {
                let (client, g) = pending.resume()?;
                self.client = Some(client);
                self.g = g;
                self.clock = self.g.tick as f64;
            }
        }
        if let Some(c) = &mut self.client {
            if c.pump(&mut self.g, &self.p)? {
                self.clock = self.g.tick as f64;
                r.reset_history()
            }
            self.peers.clone_from(&c.peers);
            if !c.ready() {
                self.menu.notice = Some((self.g.tick, "Connecting to the kingdom".into()));
                return self.draw(r, target);
            }
        }
        if !input.scripted && self.client.is_none() {
            if let Some(edit) = self.edits.as_ref().and_then(|e| e.poll()) {
                let result = edit.and_then(|p| validate_rules(&p, &self.g).map(|_| p));
                let notice = match result {
                    Ok(p) => {
                        self.p = p;
                        "Quest rules updated"
                    }
                    Err(e) => {
                        eprintln!("Quest edit rejected: {e}");
                        "Invalid edit / keeping previous rules"
                    }
                };
                self.menu.notice = Some((self.g.tick, notice.into()));
            }
        }
        let mut cmd = if target.is_some() {
            self.controls(input)?
        } else {
            Command {
                dir: vec2(input.axis(KeyD, KeyA), input.axis(KeyW, KeyS)),
                ..Default::default()
            }
        };
        if input.scripted {
            self.clock = (input.time as f64 * HZ as f64 * self.rate as f64)
                .round()
                .min((TICKS + 120) as f64)
        } else {
            self.clock += input.dt as f64 * HZ as f64
        }
        while self.g.tick < (self.clock as u32) {
            if input.scripted {
                cmd = self.g.pilot()
            } else {
                cmd.action = std::mem::take(&mut self.action)
            }
            if self.client.as_ref().is_some_and(|c| !c.ready()) {
                self.clock = self.g.tick as f64;
                break;
            }
            let step = sound::foot(&self.g);
            let prev = self.g.pos;
            let event = self.g.step(cmd, &self.p)?;
            if let Some(c) = &mut self.client {
                c.record(cmd, &self.g)?
            }
            if let Some(sound) = &self.sound {
                sound.tick(&self.g, event.is_some(), step != sound::foot(&self.g))
            }
            self.walking = self.g.pos != prev;
            if input.scripted && self.walking {
                let h = self.g.facing.x.atan2(self.g.facing.y) - self.heading;
                self.heading += h.sin().atan2(h.cos()) * 0.135
            }
            if event.is_some() && target.is_some() {
                PADS.with(|p| {
                    if let Some(c) = p.borrow_mut().as_mut() {
                        for pad in c.poll() {
                            c.rumble(pad.id, 5900, 11200, 95);
                        }
                    }
                })
            }
            self.town.advance(&self.g);
            self.view
                .effect(&self.g, event, cmd.action == 2 || cmd.action == 3);
            self.menu.tick();
        }
        self.draw(r, target)
    }
    fn trace_detail(&self) -> serde_json::Value {
        let b = self.view.country.budget.peak();
        json!({"damage":self.g.damage,"rescued":self.g.count("rescued"),"wards":self.g.count("wards"),"vault":siege::depth(self.g.pos)>6.,"tick":self.g.tick,"metres":self.g.distance,"stage":self.g.stage,"bells":self.g.count("bells"),"visits":self.g.stalls,"complete":self.g.next().is_none(),"indoors":inside(self.g.pos),"mounted":self.g.mounted(),"swimming":self.g.wet(),"climbing":self.g.steep(),"residents":self.town.residents.len(),"terrain_changes":self.view.country.changes,"cpu_payload":b.cpu,"gpu_payload":b.gpu,"triangles":self.view.stats.visible_triangles,"instances":self.view.stats.visible_instances})
    }
}
fn main() -> Result<()> {
    match std::env::args().nth(1).as_deref() {
        Some("--check") => game::check(),
        Some("--endurance") if SIEGE => endurance(false),
        Some("--soak") if SIEGE => endurance(true),
        Some("--serve") => network::serve(
            std::env::args()
                .nth(2)
                .unwrap_or("127.0.0.1:38751".into())
                .parse()?,
        ),
        Some("--network-check") => network::stress(),
        Some("--clients") => network::clients(std::env::args().nth(2).unwrap_or_default().parse()?),
        Some("--inspect") if SIEGE => inspect(),
        Some("--debug") => {
            let args = std::env::args().collect::<Vec<_>>();
            ensure!(args.len() == 4, "--debug event instruction");
            let p = rules()?;
            let mut frame = p
                .start(&args[2], &gamewright::script::State::new())
                .map_err(anyhow::Error::msg)?;
            let status = frame
                .run_until(Some(args[3].parse()?))
                .map_err(anyhow::Error::msg)?;
            println!(
                "{}",
                json!({"event":args[2],"status":format!("{status:?}"),"pc":frame.pc,"registers":frame.state,"messages":frame.output})
            );
            Ok(())
        }
        Some("--score") => {
            let args = std::env::args().collect::<Vec<_>>();
            ensure!(args.len() == 5, "--score file.wav first_tick ticks");
            sound::Sound::export(Path::new(&args[2]), args[3].parse()?, args[4].parse()?)
        }
        _ => {
            if let Some(client) = network::Client::environment()? {
                let p = rules()?;
                let running = KeepAlive::start(
                    (client, Game::default()),
                    std::time::Duration::from_millis(8),
                    move |(c, g)| c.pump(g, &p).map(|_| ()).map_err(std::io::Error::other),
                )?;
                JOIN.with(|cell| cell.replace(Some(running)));
            }
            let result = desktop::run_prepared::<Kingdom>(|_| {
                JOIN.with(|cell| {
                    if cell.borrow().as_ref().is_some_and(KeepAlive::finished) {
                        cell.take().unwrap().resume()?;
                    }
                    Ok(())
                })
            });
            JOIN.with(|cell| cell.take());
            result
        }
    }
}

/// Fixed-rate simulation with five completed GPU frames per second. Keep one
/// device alive across restarts to catch retained resources and stale history.
fn endurance(paced: bool) -> Result<()> {
    use std::io::Write;
    use std::time::{Duration, Instant};
    let mut r = Renderer::headless()?;
    r.resize_frame(640, 400);
    let begin = Instant::now();
    let mut previous = None;
    let mut frames = 0;
    let mut worst = 0.0f64;
    let mut restores = 0;
    let mut expected = None;
    let mut max_kib = 0u64;
    for run in 0..4 {
        r.reset_history();
        let mut game = Kingdom::load(&mut r, Quality::Low)?;
        game.rate = 1;
        game.prewarm(&mut r)?;
        let n = TICKS / 6;
        for sample in 1..=n {
            let deadline = Duration::from_millis((frames + 1) * 200);
            if paced {
                std::thread::sleep(deadline.saturating_sub(begin.elapsed()));
            }
            let now = Instant::now();
            let tick = sample * 6;
            let input = Input::replay(tick as f32 / HZ, 0.2);
            game.frame(&mut r, &input, None)?;
            r.finish_capture();
            worst = worst.max(now.elapsed().as_secs_f64() * 1000.);
            frames += 1;
            ensure!(
                game.g.tick == tick && game.g.pos.is_finite(),
                "clock or pose"
            );
            if sample % 300 == 0 {
                let kib = std::fs::read_to_string("/proc/self/status")
                    .ok()
                    .and_then(|s| {
                        s.lines()
                            .find(|l| l.starts_with("VmRSS:"))?
                            .split_whitespace()
                            .nth(1)?
                            .parse::<u64>()
                            .ok()
                    });
                if let Some(k) = kib {
                    max_kib = max_kib.max(k);
                    ensure!(k < 1024 * 1024, "resident memory over 1 GiB");
                }
                if sample % 1500 == 0 {
                    let file = std::env::temp_dir()
                        .join(format!("gw-endurance-{}.json", std::process::id()));
                    game.town.save(&game.g, &file)?;
                    let mut saved = Game::load(&file, &game.p)?;
                    std::fs::remove_file(&file)?;
                    let before = game.town.residents.clone();
                    game.town.restore(&mut saved);
                    ensure!(
                        saved == game.g && before == game.town.residents,
                        "save divergence"
                    );
                    game.g = saved;
                    restores += 1;
                }
                println!(
                    "{}",
                    json!({"route":run+1,"elapsed":begin.elapsed().as_secs_f64(),"frame":frames,"tick":tick,"stage":game.g.stage,"terrain_changes":game.view.country.changes,"rss_kib":kib,"max_ms":worst})
                );
                std::io::stdout().flush()?;
            }
        }
        ensure!(
            game.g.next().is_none() && game.g.count("wards") == 2,
            "incomplete journey"
        );
        if let Some(last) = previous {
            ensure!(game.g == last, "world diverged between restarts");
        }
        let changes = game.view.country.changes;
        if let Some(base) = expected {
            ensure!(changes == base, "stream transitions changed");
        }
        previous = Some(game.g);
        expected = Some(changes);
    }
    println!(
        "{}",
        json!({"passed":true,"real_time":paced,"elapsed":begin.elapsed().as_secs_f64(),"frames":frames,"ticks":TICKS*4,"restores":restores,"max_rss_kib":max_kib,"max_ms":worst})
    );
    Ok(())
}

fn sources(dir: &Path) -> Vec<std::path::PathBuf> {
    ["guild.json", "siege.json"].map(|f| dir.join(f)).into()
}

fn validate_rules(p: &Program, g: &Game) -> Result<(), String> {
    let mut state = gamewright::script::State::new();
    for (index, stop) in ROUTE.iter().enumerate() {
        if stop.2 != "pass" {
            let lines = p
                .fire(stop.2, &mut state)
                .map_err(|e| format!("stop {index} {}: {e}", stop.2))?;
            if lines.iter().map(String::len).sum::<usize>() > 512 {
                return Err(format!("stop {index}: dialogue exceeds 512 bytes"));
            }
        }
        if index + 1 == g.stage && state != g.bag {
            return Err(format!("stop {index}: edit would invalidate inventory"));
        }
    }
    for (field, n) in [("bells", 4), ("gates", 4), ("rescued", 2), ("wards", 2)] {
        if state.get(field) != Some(&n) {
            return Err(format!("route needs {n} {field}"));
        }
    }
    Ok(())
}

fn inspect() -> Result<()> {
    use gamewright::script::{State, Status};
    let args = std::env::args().collect::<Vec<_>>();
    ensure!(
        (3..=5).contains(&args.len()),
        "--inspect EVENT [STATE_JSON] [BREAKPOINT]"
    );
    let state: State = if let Some(s) = args.get(3) {
        serde_json::from_str(s)?
    } else {
        State::new()
    };
    let pause = args.get(4).map(|s| s.parse::<usize>()).transpose()?;
    let p = if let Some(dir) = std::env::var_os("GW_KINGDOM_RULES") {
        gamewright::script::from_files(&sources(Path::new(&dir))).map_err(anyhow::Error::msg)?
    } else {
        rules()?
    };
    validate_rules(&p, &Game::default()).map_err(anyhow::Error::msg)?;
    let mut frame = p.start(&args[2], &state).map_err(anyhow::Error::msg)?;
    let mut trace = vec![];
    let status = loop {
        if Some(frame.pc) == pause {
            break "paused";
        }
        if trace.len() >= 256 {
            break "trace limit";
        }
        let pc = frame.pc;
        let op = json!(frame.instruction());
        let old = frame.state.clone();
        let done = frame.step().map_err(anyhow::Error::msg)? == Status::Done;
        let writes = frame
            .state
            .iter()
            .filter(|(k, v)| old.get(*k) != Some(*v))
            .collect::<std::collections::BTreeMap<_, _>>();
        trace.push(json!({"pc":pc,"op":op,"writes":writes}));
        if done {
            break "done";
        }
    };
    println!(
        "{}",
        json!({"event":args[2],"trace":trace,"pc":frame.pc,"next":frame.instruction(),"status":status,"registers":frame.state,"messages":frame.output,"remaining":frame.remaining()})
    );
    Ok(())
}
