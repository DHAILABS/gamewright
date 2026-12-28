use super::{observe::{Condition, Timings}, Facts, filming::{Ending, Film, Order}, input::{Held, Input}, picture::Picture, transport::{Message, Transport}};
use crate::host::{Event, PhysicalSize, WindowEvent};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{path::PathBuf, time::{Duration, Instant}};

#[derive(Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case", deny_unknown_fields)]
enum Command {
    Read {},
    Input { input: Input },
    Look { name: Option<String>, width: Option<u32>, crop: Option<[u32; 4]> },
    Do { steps: Vec<Input>, max_ms: u64, every_ms: Option<u64>, until: Option<Value> },
    Interface { show: String },
    /// Film what is shown from the next picture on. The answer to `film_end` comes when the file is whole.
    Film(Order),
    FilmEnd {},
    Stop {},
}

struct Script {
    id: Value,
    start: Instant,
    max: Duration,
    every: Option<Duration>,
    cycle: Instant,
    due: Instant,
    steps: Vec<Input>,
    index: usize,
    until: Option<Condition>,
}

pub(super) struct Runtime {
    io: Transport,
    dir: Option<PathBuf>,
    held: Held,
    script: Option<Script>,
    picture: Option<Picture>,
    frame: u64,
    timings: Timings,
    focused: bool,
    size: PhysicalSize<u32>,
    pub ear: Option<gw_audio::Ear>,
    film: Option<Film>,
    ending: Vec<(Value, Ending)>,
}

impl Drop for Runtime {
    // The game ends: the film gets its end, too. A pipe that nobody reads doesn't hold the game.
    fn drop(&mut self) {
        if let Some(film) = self.film.take() { self.ending.push((Value::Null, film.end())); }
        let start = Instant::now();
        while self.ending.iter().any(|(_, film)| !film.is_finished()) && start.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Runtime {
    pub fn open(endpoint: PathBuf, dir: Option<PathBuf>) -> Result<Self> {
        let dir = dir.map(|p| -> Result<_> {
            ensure!(!p.as_os_str().is_empty(), "empty GW_DRIVE_DIR");
            std::fs::create_dir_all(&p)?;
            Ok(p.canonicalize()?)
        }).transpose()?;
        Ok(Self::new(Transport::open(endpoint)?, dir))
    }

    pub(super) fn new(io: Transport, dir: Option<PathBuf>) -> Self {
        Self { io, dir, held: Held::default(), script: None, picture: None, frame: 0,
               timings: Timings::default(), focused: false, size: PhysicalSize::new(0, 0),
               ear: None, film: None, ending: Vec::new() }
    }

    pub fn allow(&mut self, event: &WindowEvent) -> bool {
        match event {
            WindowEvent::Focused(f) => self.focused = *f,
            WindowEvent::Resized(s) if s.width > 0 && s.height > 0 => self.size = *s,
            _ => {}
        }
        self.held.allow(event)
    }

    fn reply(&mut self, id: Value, result: Result<Value>) {
        let mut reply = match result {
            Ok(mut object) => { object["ok"] = true.into(); object }
            Err(e) => json!({"ok": false, "error": e.to_string()}),
        };
        reply["v"] = 1.into();
        reply["id"] = id;
        let bytes = serde_json::to_vec(&reply).unwrap();
        if bytes.len() > 1024 * 1024 {
            self.io.reply(json!({"v":1,"id":reply["id"],"ok":false,"error":"reply exceeds 1 MiB"})
                .to_string().into_bytes());
        } else {
            self.io.reply(bytes);
        }
    }

    // One request per frame. A following command sees the previous input applied.
    pub fn poll(&mut self, facts: &dyn Facts) -> Vec<Event> {
        let mut events = Vec::new();
        let now = Instant::now();
        match self.io.receive() {
            Some(Message::Closed) => {
                self.script = None;
                self.picture = None;
                self.held.release(false, &mut events);
            }
            Some(Message::TooLong) => self.reply(Value::Null, Err(anyhow::anyhow!("line exceeds 65536 bytes"))),
            Some(Message::Line(bytes)) => {
                let mut id = Value::Null;
                let result = (|| {
                    let mut request: Value = serde_json::from_slice(&bytes)?;
                    let obj = request.as_object_mut().context("expected JSON object")?;
                    id = obj.remove("id").context("missing id")?;
                    ensure!(id.is_string() || id.is_number(), "expected string or number id");
                    ensure!(obj.remove("v") == Some(1.into()), "expected v=1");
                    let command = serde_json::from_value(request)?;
                    self.command(command, &id, now, facts, &mut events)
                })();
                match result {
                    Ok(None) => {}
                    Ok(Some(data)) => self.reply(id, Ok(data)),
                    Err(err) => self.reply(id, Err(err)),
                }
            }
            None => {}
        }
        while let Some(i) = self.ending.iter().position(|(_, film)| film.is_finished()) {
            let (id, film) = self.ending.remove(i);
            let result = film.join().unwrap_or_else(|_| Err(anyhow::anyhow!("the film's thread has failed")));
            self.reply(id, result);
        }
        self.advance(now, facts, &mut events);
        events
    }

    fn command(&mut self, command: Command, id: &Value, now: Instant, facts: &dyn Facts,
               events: &mut Vec<Event>) -> Result<Option<Value>> {
        match command {
            Command::Read {} => {
                let mut data = json!({
                    "frame":self.frame, "frame_ms":self.timings.report(now),
                    "window":[self.size.width,self.size.height], "focused":self.focused,
                    "facts":facts.facts(),
                    "film":self.film.as_ref().map(|film| if film.failed() { "failed" } else { "running" }),
                });
                if let Some(tree) = facts.controls() { data["controls"] = serde_json::to_value(tree)?; }
                return Ok(Some(data));
            }
            Command::Input { input } => {
                input.validate(self.size)?;
                ensure!(!matches!(input, Input::Wait { .. }), "wait requires do");
                self.held.send(&input, false, events);
            }
            Command::Look { name, width, crop } => {
                ensure!(self.picture.is_none(), "look already pending");
                self.picture = Some(Picture::new(id.clone(), &self.dir, name, width, crop, self.frame + 1)?);
                return Ok(None);
            }
            Command::Do { steps, max_ms, every_ms, until } => {
                let until = until.map(Condition::parse).transpose()?;
                ensure!((1..=86400000).contains(&max_ms), "max_ms must be 1..86400000");
                ensure!(every_ms.is_none_or(|n| (1..=86400000).contains(&n)), "invalid every_ms");
                ensure!((1..=256).contains(&steps.len()), "expected 1..256 steps");
                for step in &steps { step.validate(self.size)?; }
                self.finish("replaced", now, facts, events);
                self.script = Some(Script {
                    id: id.clone(), start: now, max: Duration::from_millis(max_ms),
                    every: every_ms.map(Duration::from_millis),
                    cycle: now, due: now, steps, index: 0, until,
                });
                return Ok(None);
            }
            Command::Interface { show } => facts.interface(&show)?,
            Command::Film(order) => {
                ensure!(self.film.is_none(), "a film is running already");
                let film = Film::begin(order, self.ear.clone())?;
                let begun = film.begun();
                self.film = Some(film);
                return Ok(Some(begun));
            }
            Command::FilmEnd {} => {
                let film = self.film.take().context("no film is running")?;
                self.ending.push((id.clone(), film.end()));
                return Ok(None);
            }
            Command::Stop {} => self.finish("stopped", now, facts, events),
        }
        Ok(Some(json!({})))
    }

    fn advance(&mut self, now: Instant, facts: &dyn Facts, events: &mut Vec<Event>) {
        let Some(script) = self.script.as_mut() else { return; };
        if now.duration_since(script.start) >= script.max {
            self.finish("timeout", now, facts, events);
            return;
        }
        if let Some(until) = &script.until {
            let snapshot = facts.facts();
            if until.matches(&snapshot) {
                self.complete("condition", now, snapshot, events);
                return;
            }
        }
        if now < script.due { return; }
        if script.index == script.steps.len() {
            let Some(every) = script.every else {
                // A single sequence can hold its final state until the condition.
                if script.until.is_none() { self.finish("complete", now, facts, events); }
                return;
            };
            if now < script.cycle + every { return; }
            script.index = 0;
            script.cycle = now;
        }
        // At most one cycle. Never replay missed periods after a slow frame.
        while let Some(step) = script.steps.get(script.index) {
            script.index += 1;
            if let Input::Wait { ms } = step {
                script.due = now + Duration::from_millis(*ms);
                break;
            }
            self.held.send(step, true, events);
        }
    }

    fn finish(&mut self, reason: &str, now: Instant, facts: &dyn Facts, events: &mut Vec<Event>) {
        if self.script.is_some() { self.complete(reason, now, facts.facts(), events); }
    }

    fn complete(&mut self, reason: &str, now: Instant, snapshot: Value, events: &mut Vec<Event>) {
        if let Some(script) = self.script.take() {
            self.held.release(true, events);
            self.reply(script.id, Ok(json!({
                "reason":reason, "elapsed_ms":now.duration_since(script.start).as_millis(),
                "facts":snapshot,
            })));
        }
    }

    pub fn film(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, picture: &wgpu::Texture) {
        if let Some(film) = &mut self.film { film.shown(device, queue, picture); }
    }

    pub fn after(&mut self, size: PhysicalSize<u32>, read: impl FnOnce() -> Result<image::RgbaImage>) {
        self.timings.record(Instant::now());
        self.frame += 1;
        self.size = size;
        if let Some(picture) = self.picture.take() {
            let result = read().and_then(|pixels| picture.save(self.frame, size, &pixels));
            self.reply(picture.id, result);
        }
    }
}
