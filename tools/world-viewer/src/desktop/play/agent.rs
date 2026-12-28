//! Stdio debugger for games using desktop::play. The simulation thread owns
//! the timeline even in live mode. Only RPC arguments and replies cross threads.
use super::*;
use anyhow::{Context, bail};
use gw_cases::mcp;
use image::{ImageFormat, RgbaImage};
use std::{collections::BTreeMap, io::Cursor, sync::mpsc};

fn tools() -> Vec<Value> {
    let mut specs = vec![];
    let mut add = |tool: &str, desc: &str, props: Value, required: &[&str]| {
        specs.push(json!({"name":tool,"description":desc,"inputSchema":{"type":"object","properties":props,"required":required,"additionalProperties":false}}));
    };
    let tick = json!({"type":"integer","minimum":0});
    let name = json!({"type":"string","minLength":1,"maxLength":100});
    let xy = json!({"type":"array","items":{"type":"number"},"minItems":2,"maxItems":2});
    let debug = json!({"type":"boolean"});
    add(
        "scene",
        "Current observations, game diagnostics and retained history.",
        json!({}),
        &[],
    );
    add("pause", "Freeze at a completed tick.", json!({}), &[]);
    add(
        "resume",
        "Return control to the live window.",
        json!({}),
        &[],
    );
    add(
        "step",
        "Advance fixed ticks with optional v2 device events, stick, click or accept.",
        json!({"ticks":{"type":"integer","minimum":1,"maximum":3600},"stick":xy,"click":xy,"events":{"type":"array"},"accept":{"type":"boolean"}}),
        &["ticks"],
    );
    add(
        "rewind",
        "Seek to a retained tick. Step or edit to replace its future.",
        json!({"tick":tick}),
        &["tick"],
    );
    add(
        "trace",
        "Inspect observations and diagnostics at a tick without moving the cursor.",
        json!({"tick":tick}),
        &["tick"],
    );
    for (tool, description) in [
        ("branch", "Keep this timeline and cursor."),
        ("restore", "Restore a saved timeline and pause."),
        ("drop", "Release a saved branch."),
    ] {
        add(tool, description, json!({"name":name}), &["name"]);
    }
    add(
        "edit",
        "Apply a validated in-memory game edit. Requires --write.",
        json!({"path":name,"value":{}}),
        &["path", "value"],
    );
    add(
        "verify",
        "Run a v1/v2 route from the cursor and check JSON Pointer assertions. Commits only on success and explicit commit.",
        json!({"route":{"type":"object"},"commit":{"type":"boolean"}}),
        &["route"],
    );
    add(
        "camera",
        "PNG of this state. Optionally draw diagnostics or store a baseline.",
        json!({"name":name,"debug":debug}),
        &[],
    );
    add(
        "compare",
        "Absolute RGB difference PNG against a stored baseline. Limit is mean error in 0..255.",
        json!({"name":name,"limit":{"type":"number","minimum":0,"maximum":255},"debug":debug}),
        &["name"],
    );
    add(
        "pick",
        "Read RGBA and optional game selection at design canvas coordinates.",
        json!({"at":xy}),
        &["at"],
    );
    add(
        "profile",
        "Warm up then measure offscreen GPU passes at this tick.",
        json!({"samples":{"type":"integer","minimum":1,"maximum":60}}),
        &[],
    );
    specs
}

struct Agent<G: Game> {
    write: bool,
    live: bool,
    branches: BTreeMap<String, Timeline<G>>,
    images: BTreeMap<String, RgbaImage>,
    graphics: Option<Renderer>,
}
impl<G: Game> Agent<G> {
    fn new(write: bool, live: bool) -> Self {
        Self {
            write,
            live,
            branches: BTreeMap::new(),
            images: BTreeMap::new(),
            graphics: None,
        }
    }
    fn render(
        &mut self,
        game: &G,
        tool: &str,
        a: &Value,
        image: &mut Option<Vec<u8>>,
    ) -> Result<Value> {
        if self.graphics.is_none() {
            let mut r = Renderer::headless()?;
            r.set_frame_kind(FrameKind::Check);
            let q = quality(&r.info);
            prepare(&mut r, q);
            r.enable_capture_timing();
            self.graphics = Some(r);
        }
        let r = self.graphics.as_mut().unwrap();
        // A fresh view prevents one branch's particles or temporal render
        // history from leaking into another branch's visual baseline.
        let mut view = G::load(r, quality(&r.info))?;
        r.reset_history();
        game.on_seek(&mut view, r)?;
        G::diagnostics(&mut view, a["debug"] == true);
        if tool == "profile" {
            game.draw(&mut view, r, None)?;
            r.finish_capture();
            let mut samples = vec![];
            for _ in 0..a["samples"].as_u64().unwrap_or(5) {
                samples.push(measure(game, &mut view, r)?);
            }
            return Ok(
                json!({"samples":samples,"summary":distribution(&samples),"cache":r.landscape_cache_stats()}),
            );
        }
        game.draw(&mut view, r, None)?;
        r.finish_capture();
        let mut frame = r.readback()?;
        let (w, h) = frame.dimensions();
        let mut report = json!({"size":[w,h]});
        if tool == "pick" {
            let [x, y]: [f32; 2] = serde_json::from_value(a["at"].clone())?;
            ensure!(
                (0.0..1008.).contains(&x) && (0.0..630.).contains(&y),
                "outside design canvas"
            );
            let px = ((x * w as f32 / 1008.) as u32).min(w - 1);
            let py = ((y * h as f32 / 630.) as u32).min(h - 1);
            return Ok(
                json!({"at":[x,y],"pixel":[px,py],"rgba":frame.get_pixel(px,py).0,"selection":game.pick([x,y])}),
            );
        }
        if let Some(name) = a["name"].as_str() {
            if tool == "compare" {
                let base = self.images.get(name).context("unknown baseline")?;
                let limit = a["limit"].as_f64().unwrap_or(0.);
                ensure!((0.0..=255.).contains(&limit), "invalid limit");
                report = difference(base, &mut frame, limit)?;
            } else {
                let others: usize = self
                    .images
                    .iter()
                    .filter(|(k, _)| k.as_str() != name)
                    .map(|(_, v)| v.len())
                    .sum();
                ensure!(
                    others + frame.len() <= 64 * 1024 * 1024,
                    "baseline storage exceeds 64 MiB"
                );
                self.images.insert(name.into(), frame.clone());
            }
        }
        let mut buf = Cursor::new(vec![]);
        frame.write_to(&mut buf, ImageFormat::Png)?;
        *image = Some(buf.into_inner());
        Ok(report)
    }
    fn execute(
        &mut self,
        time: &mut Timeline<G>,
        transport: &mut Transport,
        tool: &str,
        a: &Value,
        image: &mut Option<Vec<u8>>,
    ) -> Result<Value> {
        mcp::validate(tools(), tool, a)?;
        let name = a["name"].as_str().unwrap_or("");
        let tick = a["tick"].as_u64().unwrap_or_default();
        let pause = |tr: &mut Transport| {
            *tr = Transport {
                paused: true,
                ..Default::default()
            }
        };
        match tool {
            "scene" => {}
            "pause" => pause(transport),
            "resume" => {
                ensure!(self.live, "resume requires --live");
                *transport = Transport::default();
            }
            "rewind" => {
                time.seek(tick)?;
                pause(transport);
            }
            "trace" => {
                let mut trace = time.fork()?;
                trace.seek(tick)?;
                return Ok(
                    json!({"tick":tick,"state":trace.game().observe(),"debug":trace.game().debug()}),
                );
            }
            "branch" => {
                ensure!(
                    self.branches.len() < 8 && !self.branches.contains_key(name),
                    "duplicate branch or branch limit"
                );
                self.branches.insert(name.into(), time.fork()?);
            }
            "restore" => {
                *time = self.branches.get(name).context("unknown branch")?.fork()?;
                pause(transport);
            }
            "drop" => {
                self.branches.remove(name).context("unknown branch")?;
            }
            "edit" => {
                ensure!(self.write, "start with --write to edit gameplay");
                let p = a["path"].as_str().unwrap();
                ensure!(gw_cases::pointer(p), "expected JSON Pointer");
                time.edit(p, a["value"].clone())?;
                pause(transport);
            }
            "step" => {
                let mut candidate = time.fork()?;
                candidate.advance(&serde_json::from_value(a.clone())?)?;
                *time = candidate;
                pause(transport);
            }
            "verify" => {
                let route: Scenario = serde_json::from_value(a["route"].clone())?;
                route.validate_desktop().map_err(anyhow::Error::msg)?;
                ensure!(
                    route.frames.iter().map(|f| u64::from(f.ticks)).sum::<u64>() <= 36000,
                    "route exceeds ten minutes"
                );
                let mut candidate = time.fork()?;
                for (index, frame) in route.frames.iter().enumerate() {
                    if frame.ticks > 0 {
                        candidate.advance(frame)?;
                    } else {
                        ensure!(
                            !frame.accept && frame.click.is_none() && frame.stick == [0., 0.],
                            "input needs at least one tick"
                        );
                    }
                    let state = candidate.game().observe();
                    for (pointer, expected) in &frame.expect {
                        let actual = state.pointer(pointer);
                        if actual != Some(expected) {
                            return Ok(
                                json!({"passed":false,"frame":index,"tick":candidate.tick(),"pointer":pointer,"expected":expected,"actual":actual,"debug":candidate.game().debug()}),
                            );
                        }
                    }
                }
                let result = json!({"passed":true,"tick":candidate.tick(),"state":candidate.game().observe()});
                if a["commit"] == true {
                    *time = candidate;
                    pause(transport);
                }
                return Ok(result);
            }
            "camera" | "pick" | "compare" | "profile" => {
                return self.render(time.game(), tool, a, image);
            }
            _ => bail!("unknown tool"),
        }
        Ok(
            json!({"name":G::NAME,"live":self.live,"paused":transport.paused,"history":time.status(),"state":time.game().observe(),"debug":time.game().debug(),"branches":self.branches.keys().collect::<Vec<_>>()}),
        )
    }
}

fn difference(base: &RgbaImage, frame: &mut RgbaImage, limit: f64) -> Result<Value> {
    ensure!(
        frame.dimensions() == base.dimensions(),
        "baseline dimensions differ"
    );
    let (mut sum, mut changed) = (0u64, 0u64);
    for (x, y) in frame.pixels_mut().zip(base.pixels()) {
        let mut any = false;
        for i in 0..3 {
            x[i] = x[i].abs_diff(y[i]);
            sum += x[i] as u64;
            any |= x[i] != 0;
        }
        x[3] = 255;
        changed += u64::from(any);
    }
    let mae = sum as f64 / (frame.width() as f64 * frame.height() as f64 * 3.);
    Ok(
        json!({"size":[frame.width(),frame.height()],"mae":mae,"changed":changed,"passed":mae<=limit}),
    )
}

pub(super) fn serve<G: Game>(write: bool) -> Result<()> {
    let mut time = Timeline::<G>::new(true, G::retention())?;
    let mut transport = Transport {
        paused: true,
        ..Default::default()
    };
    let mut agent = Agent::new(write, false);
    mcp::serve(tools, |tool, a, image| {
        agent.execute(&mut time, &mut transport, tool, a, image)
    })
}

struct Request {
    tool: String,
    args: Value,
    reply: mpsc::Sender<(Result<Value>, Option<Vec<u8>>)>,
}
pub(super) struct LiveAgent<G: Game> {
    agent: Agent<G>,
    rx: mpsc::Receiver<Request>,
    pub(super) closed: bool,
}
impl<G: Game> LiveAgent<G> {
    pub(super) fn listen(write: bool) -> Result<Self> {
        let (tx, rx) = mpsc::sync_channel::<Request>(1);
        std::thread::Builder::new()
            .name("Gamewright MCP".into())
            .spawn(move || {
                if let Err(e) = mcp::serve(tools, |tool, a, image| {
                    let (reply, wait) = mpsc::channel();
                    tx.send(Request {
                        tool: tool.into(),
                        args: a.clone(),
                        reply,
                    })
                    .context("window closed")?;
                    let (result, png) = wait.recv()?;
                    *image = png;
                    result
                }) {
                    eprintln!("MCP closed: {e:#}");
                }
            })?;
        Ok(Self {
            agent: Agent::new(write, true),
            rx,
            closed: false,
        })
    }
    pub(super) fn pump(&mut self, time: &mut Timeline<G>, transport: &mut Transport, r: &Renderer) {
        match self.rx.try_recv() {
            Ok(req) => {
                let mut image = None;
                let mut result = self
                    .agent
                    .execute(time, transport, &req.tool, &req.args, &mut image);
                if req.tool == "scene"
                    && let Ok(v) = &mut result
                {
                    v["renderer"] = r.budget_report();
                }
                let _ = req.reply.send((result, image));
            }
            Err(mpsc::TryRecvError::Disconnected) => self.closed = true,
            Err(mpsc::TryRecvError::Empty) => {}
        }
    }
}
