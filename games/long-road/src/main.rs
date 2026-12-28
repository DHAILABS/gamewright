//! The Long Road. An independent game built entirely through public APIs.
mod art;
mod cast;
mod game;
mod network;
mod pages;
mod score;
mod view;
use anyhow::{Result, ensure};
use game::{Input, Journey, Run};
use gamewright::tuning::Tuning;
use score::Score;
use serde_json::json;
use std::path::{Path, PathBuf};
use view::{Style, View};
use winit::keyboard::KeyCode::*;
use world_viewer::{
    desktop::{self, Demo, Quality},
    renderer::Renderer,
};

struct Road {
    game: Run,
    view: View,
    clock: f64,
    held: [bool; 6],
    queued: u8,
    style: Tuning<Style>,
    score: Option<Score>,
    save: PathBuf,
    rate: u32,
    last_speed: f32,
    client: Option<network::Client>,
}
impl Demo for Road {
    const NAME: &'static str = "The Long Road";
    fn load(r: &mut Renderer, q: Quality) -> Result<Self> {
        let style: Style = serde_json::from_str(include_str!("../road.json"))?;
        let rate = std::env::var("GW_ROAD_RATE").map_or(Ok(1), |s| s.parse::<u32>())?;
        ensure!((1..=60).contains(&rate), "GW_ROAD_RATE must be 1..60");
        let save = std::env::var_os("GW_ROAD_SAVE")
            .map_or_else(|| PathBuf::from("road-save.json"), PathBuf::from);
        Ok(Self {
            game: Run::default(),
            view: View::new(r, q)?,
            clock: 0.,
            held: [false; 6],
            queued: 0,
            style: Tuning::new(style),
            score: None,
            save,
            rate,
            last_speed: 0.,
            client: std::env::var("GW_ROAD_SERVER")
                .ok()
                .map(|v| network::Client::connect(v.parse()?))
                .transpose()?,
        })
    }
    fn frame(
        &mut self,
        r: &mut Renderer,
        input: &desktop::Input,
        target: Option<&wgpu::Texture>,
    ) -> Result<()> {
        let live = target.is_some();
        if live && self.score.is_none() {
            self.score = Some(Score::build(true)?)
        }
        if let Some(client) = &mut self.client {
            ensure!(live, "GW_ROAD_SERVER requires an interactive game");
            if client.update(&mut self.game)? {
                self.view.reset();
                r.reset_history()
            }
        }
        let keys = [Digit1, Digit2, KeyE, F5, F9, KeyR].map(|k| input.down(k));
        for (i, pressed) in keys.iter().enumerate() {
            if *pressed && !self.held[i] {
                if self.client.is_some() && i >= 3 {
                    self.view
                        .flash(&self.game.j, "Offline saves only in solo play".into());
                    continue;
                }
                match i {
                    0..=2 => self.queued = (i + 1) as u8,
                    3 => {
                        let msg = match self.game.j.save(&self.save) {
                            Ok(()) => "Journey saved".into(),
                            Err(e) => format!("Save failed   {e}"),
                        };
                        self.view.flash(&self.game.j, msg)
                    }
                    4 | 5 => {
                        let run = if i == 4 {
                            Journey::read(&self.save).and_then(Run::restore)
                        } else {
                            Ok(Run::default())
                        };
                        match run {
                            Ok(s) => {
                                self.game = s;
                                self.queued = 0;
                                self.view.reset();
                                r.reset_history();
                                self.clock = self.game.j.tick as f64;
                                self.last_speed = 0.;
                                self.view.flash(
                                    &self.game.j,
                                    if i == 4 {
                                        "Journey restored"
                                    } else {
                                        "New journey"
                                    }
                                    .into(),
                                )
                            }
                            Err(e) => self
                                .view
                                .flash(&self.game.j, format!("Cannot resume   {e}")),
                        }
                    }
                    _ => unreachable!(),
                }
            }
        }
        self.held = keys;
        self.view.yaw =
            (self.view.yaw + input.axis(ArrowRight, ArrowLeft) * input.dt * 1.6).clamp(-0.95, 0.95);
        self.view.pitch =
            (self.view.pitch + input.axis(ArrowDown, ArrowUp) * input.dt * 1.8).clamp(-0.8, 2.);
        if input.scripted {
            self.clock = (input.time as f64 * 60. * self.rate as f64)
                .round()
                .min(38400.)
        } else {
            self.clock += input.dt as f64 * 60.
        }
        while self.game.j.tick < (self.clock.floor() as u64) {
            if self.client.as_ref().is_some_and(|c| c.history.full()) {
                self.clock = self.game.j.tick as f64;
                self.view
                    .flash(&self.game.j, "Waiting for the party server".into());
                break;
            }
            let j = &self.game.j;
            if live && j.tick % 30 == 0 && Path::new("road.json").exists() {
                match self.style.refresh(Path::new("road.json"), Style::validate) {
                    Ok(true) => self.view.flash(j, "Lighting and camera updated".into()),
                    Err(e) => self
                        .view
                        .flash(j, format!("Keeping previous settings   {e}")),
                    _ => (),
                }
            }
            let cmd = if input.scripted {
                j.pilot()
            } else {
                Input {
                    forward: input.axis(KeyW, KeyS) as i32,
                    side: input.axis(KeyD, KeyA) as i32,
                    action: std::mem::take(&mut self.queued),
                    fast: input.down(ShiftLeft),
                }
            };
            let old = j.flecks;
            let foot = j.stride / 1060;
            let before = j.distance;
            let attempts = j.efforts;
            let event = self.game.step(cmd)?;
            let j = &self.game.j;
            if let Some(client) = &mut self.client {
                ensure!(
                    client.history.record(cmd, j.clone()) == Some(j.tick),
                    "prediction window exhausted"
                );
            }
            self.last_speed = (j.distance - before) as f32 * 0.06;
            if attempts != j.efforts && event.is_none() {
                self.view.flash(j, "Try the highlighted action".into())
            }
            if event.is_some() {
                self.view.until = 0;
            }
            self.view.effects(j, event, old != j.flecks)?;
            if let Some(score) = &self.score {
                score.tick(j, event.is_some(), old != j.flecks, foot != j.stride / 1060)
            }
        }
        self.view.draw(
            r,
            target,
            &self.game,
            self.last_speed,
            *self.style.get(),
            self.client.as_ref().map_or(&[], |c| c.peers.as_slice()),
        )
    }
    fn trace_detail(&self) -> serde_json::Value {
        let j = &self.game.j;
        let s = &self.view.stats;
        let stream = &self.view.pages.stream;
        let scatter = self.view.s.scatter.as_ref().unwrap();
        json!({"tick":j.tick,"metres":j.m(),"district":game::NAMES[game::district(j.m())],"stage":j.stage,
           "lights":j.flecks.count_ones(),"motion":self.view.actors.motion,"complete":j.next().is_none(),
           "rain":j.ground[2][0],"snow":j.ground[6][1],"page":stream.center(),"publications":stream.publications(),
           "bytes":stream.bytes(),"peak_bytes":stream.peak_bytes(),"payload_bound":stream.bound(),
           "gpu_culling":scatter.gpu_driven(),"cover":scatter.len(),"instances":s.visible_instances,
           "stand_ins":s.stand_in_instances,"triangles":s.visible_triangles,"ground":s.terrain_triangles})
    }
}
fn main() -> Result<()> {
    let a: Vec<_> = std::env::args().collect();
    match a.get(1).map(String::as_str) {
        Some("--serve") => network::serve(
            a.get(2)
                .map(String::as_str)
                .unwrap_or("127.0.0.1:38750")
                .parse()?,
        ),
        Some("--network-check") => network::stress(),
        Some("--score") => {
            ensure!(a.len() == 4, "--score FILE.wav SECONDS");
            Score::export(Path::new(&a[2]), a[3].parse()?)
        }
        Some("--check") => {
            let mut run = Run::default();
            let mut marks = vec![];
            for _ in 0..38400 {
                if let Some(i) = run.step(run.j.pilot())? {
                    marks.push(json!({"tick":run.j.tick,"objective":game::STOPS[i].2}))
                }
                if run.j.next().is_none() {
                    break;
                }
            }
            ensure!(
                run.j.next().is_none() && run.j.flecks.count_ones() == 37 && run.j.tick >= 36000,
                "incomplete journey"
            );
            println!("{}", json!({"stops":marks,"journey":run.j}));
            Ok(())
        }
        _ => desktop::run::<Road>(),
    }
}
