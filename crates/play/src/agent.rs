//! Local, newline-delimited MCP. Confined to the selected world. A client
//! cannot execute project code, pick arbitrary paths or request shell commands.
use crate::{view::*, world::*};
use anyhow::{Context, Result, bail, ensure};
use glam::Vec2;
use gw_cases::history::{History, Retention};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, io::Write, path::Path, time::Instant};

fn tools() -> Vec<Value> {
    let xy = json!({"type":"array","items":{"type":"number"},"minItems":2,"maxItems":2});
    let number = json!({"type":"number"});
    let name = json!({"type":"string","minLength":1,"maxLength":100});
    let camera = json!({"type":"object","properties":{"target":xy,"yaw":number,"pitch":number,"span":number},"additionalProperties":false});
    let mut v = vec![];
    let mut add = |tool: &str, desc: &str, props: Value, required: &[&str]| {
        v.push(json!({"name":tool,"description":desc,"inputSchema":{"type":"object","properties":props,"required":required,"additionalProperties":false}}))
    };
    add(
        "scene",
        "World, live state, next action and active page statistics.",
        json!({}),
        &[],
    );
    add(
        "step",
        "Advance from 1 to 3600 ticks. Accept fires once, on the first tick.",
        json!({"ticks":{"type":"integer","minimum":1,"maximum":3600},"stick":xy,"accept":{"type":"boolean"}}),
        &["ticks"],
    );
    add(
        "rewind",
        "Restore an earlier tick in the current timeline.",
        json!({"tick":{"type":"integer","minimum":0}}),
        &["tick"],
    );
    add(
        "branch",
        "Name a snapshot including scene edits and motion.",
        json!({"name":name}),
        &["name"],
    );
    add(
        "restore",
        "Restore a named branch and start a new timeline.",
        json!({"name":name}),
        &["name"],
    );
    add(
        "probe",
        "Sweep the player's collision disk toward [x,z]. Return the first blocker and missing items.",
        json!({"to":xy}),
        &["to"],
    );
    add(
        "edit",
        "Replace an existing world.json value by JSON Pointer. Edits are in memory unless persist is true and the server has --write.",
        json!({"path":name,"value":{},"persist":{"type":"boolean"}}),
        &["path", "value"],
    );
    add(
        "edit_state",
        "Change /at, /yaw or /hp in memory. Requires --write.",
        json!({"path":name,"value":{}}),
        &["path", "value"],
    );
    add(
        "trace",
        "Inspect a retained tick without moving the player.",
        json!({"tick":{"type":"integer","minimum":0}}),
        &["tick"],
    );
    add(
        "reload",
        "Validate and reload the project, retaining player state.",
        json!({}),
        &[],
    );
    add(
        "mesh",
        "Inspect a referenced Meshwright GLB, including sockets and extras.",
        json!({"file":name}),
        &["file"],
    );
    add(
        "camera",
        "Render an 800x450 PNG and visible IDs with sample pixels. Optional target [x,z], yaw and pitch in radians, span in metres.",
        json!({"camera":camera}),
        &[],
    );
    add(
        "pick",
        "Read the frontmost object ID at pixel x,y in the specified camera.",
        json!({"camera":camera,"x":{"type":"integer","minimum":0,"maximum":799},"y":{"type":"integer","minimum":0,"maximum":449}}),
        &["x", "y"],
    );
    add(
        "profile",
        "Measure CPU frame times, triangle counts, residency and evictions at this pose.",
        json!({"camera":camera}),
        &[],
    );
    add(
        "baseline",
        "Store a named visual baseline in this session.",
        json!({"camera":camera,"name":name}),
        &["name"],
    );
    add(
        "compare",
        "Compare a named visual baseline in RGB byte units.",
        json!({"camera":camera,"name":name,"tolerance":{"type":"number","minimum":0,"maximum":255}}),
        &["name"],
    );
    v
}
pub struct Session {
    pub game: Game,
    write: bool,
    history: History<Vec<u8>>,
    branches: BTreeMap<String, (World, State)>,
    images: BTreeMap<String, Vec<u32>>,
}
pub fn difference(a: &[u32], b: &[u32], limit: f64) -> Result<Value> {
    ensure!(
        !a.is_empty() && a.len() == b.len() && (0.0..=255.).contains(&limit),
        "invalid baseline or tolerance"
    );
    let mut sum = 0u64;
    let mut changed = 0;
    for (x, y) in a.iter().zip(b) {
        if x != y {
            changed += 1;
        }
        for shift in [0, 8, 16] {
            sum += ((x >> shift) & 255u32).abs_diff((y >> shift) & 255u32) as u64;
        }
    }
    let mae = sum as f64 / (a.len() * 3) as f64;
    Ok(json!({"mean_absolute_error":mae,"changed_pixels":changed,"passed":mae<=limit}))
}
impl Session {
    pub fn open(root: &Path, write: bool) -> Result<Self> {
        Ok(Self {
            game: Game::open(root)?,
            write,
            history: History::new(Retention {
                ticks: 7200,
                bytes: 64 * 1024 * 1024,
            }),
            branches: BTreeMap::new(),
            images: BTreeMap::new(),
        })
    }
    fn execute(&mut self, tool: &str, a: &Value, image: &mut Option<Vec<u8>>) -> Result<Value> {
        gw_cases::mcp::validate(tools(), tool, a)?;
        let name = a["name"].as_str().unwrap_or("");
        let g = &mut self.game;
        match tool {
            "scene" => {
                g.stream(true)?;
                return Ok(
                    json!({"history":{"oldest":self.history.oldest().unwrap_or(g.state.tick),"bytes":self.history.bytes()},"world":g.config,"state":g.observe(),"next":g.nearest(),"pages":g.pages.stats(),"active":g.pages.active().map(|(n,_)|n).collect::<Vec<_>>(),"files":g.files,"branches":self.branches.keys().collect::<Vec<_>>()}),
                );
            }
            "probe" => return Ok(g.probe(serde_json::from_value(a["to"].clone())?)),
            "mesh" => {
                let file = a["file"].as_str().unwrap();
                ensure!(
                    file.ends_with(".glb") && g.files.contains_key(file),
                    "expected a declared .glb"
                );
                return Ok(gw_assets::Asset::from_glb(&read(&g.root, file)?)
                    .map_err(anyhow::Error::msg)?
                    .inspect());
            }
            "step" => {
                let ticks = a["ticks"].as_u64().unwrap();
                let stick: Vec2 =
                    serde_json::from_value(a.get("stick").cloned().unwrap_or(json!([0, 0])))?;
                let start = self.history.clone();
                let before = g.state.clone();
                let result = (|| -> Result<()> {
                    for i in 0..ticks {
                        let data = serde_json::to_vec(&g.state)?;
                        self.history.push(g.state.tick, data.capacity(), data);
                        g.step(stick, i == 0 && a["accept"] == true)?;
                    }
                    g.stream(true)?;
                    Ok(())
                })();
                if let Err(e) = result {
                    g.state = before;
                    self.history = start;
                    g.stream(true)?;
                    return Err(e);
                }
            }
            "trace" | "rewind" => {
                let tick = a["tick"].as_u64().unwrap();
                if tick != g.state.tick {
                    let state = serde_json::from_slice(
                        self.history
                            .at(tick)
                            .context("tick outside retained timeline")?,
                    )?;
                    let before = std::mem::replace(&mut g.state, state);
                    if tool == "trace" {
                        let out = g.observe();
                        g.state = before;
                        return Ok(out);
                    }
                    if let Err(e) = g.stream(true) {
                        g.state = before;
                        g.stream(true)?;
                        return Err(e);
                    }
                    self.history.truncate(tick);
                }
            }
            "edit_state" => {
                ensure!(self.write, "start gw mcp --write to edit gameplay");
                let mut state = g.state.clone();
                match a["path"].as_str().unwrap() {
                    "/hp" => {
                        state.hp = serde_json::from_value(a["value"].clone())?;
                        ensure!(state.hp <= 5, "health outside 0..5");
                    }
                    "/yaw" => {
                        state.yaw = serde_json::from_value(a["value"].clone())?;
                        ensure!(state.yaw.is_finite(), "invalid yaw");
                    }
                    "/at" => {
                        state.at = serde_json::from_value(a["value"].clone())?;
                        ensure!(
                            state.leap.is_none()
                                && state.carried.is_none()
                                && state.at.is_finite()
                                && g.probe(state.at)["clear"] == true,
                            "blocked or busy"
                        );
                    }
                    _ => bail!("expected /hp, /at or /yaw"),
                }
                *g = Game::load(g.root.clone(), g.config.clone(), Some(state))?;
            }
            "branch" => {
                ensure!(
                    self.branches.len() < 24 && !self.branches.contains_key(name),
                    "duplicate branch or branch limit"
                );
                self.branches
                    .insert(name.into(), (g.config.clone(), g.state.clone()));
            }
            "restore" => {
                let (config, state) = self.branches.get(name).context("unknown branch")?;
                *g = Game::load(g.root.clone(), config.clone(), Some(state.clone()))?;
                self.history.clear();
            }
            "reload" => {
                let next = Game::load(
                    g.root.clone(),
                    parse(&g.root, "world.json")?,
                    Some(g.state.clone()),
                )?;
                next.validate_pages()?;
                *g = next;
                self.history.clear();
            }
            "edit" => {
                let mut doc = serde_json::to_value(&g.config)?;
                let key = a["path"].as_str().unwrap();
                ensure!(
                    key.starts_with('/') && gw_cases::pointer(key),
                    "invalid JSON pointer"
                );
                *doc.pointer_mut(key).context("missing field")? = a["value"].clone();
                let mut next = Game::load(
                    g.root.clone(),
                    serde_json::from_value(doc)?,
                    Some(g.state.clone()),
                )?;
                next.validate_pages()?;
                if a["persist"] == true {
                    ensure!(
                        self.write,
                        "start gw mcp --write to allow world.json updates"
                    );
                    let file = g.root.join("world.json");
                    ensure!(
                        format!("{:x}", Sha256::digest(fs::read(&file)?)) == g.files["world.json"],
                        "file changed on disk, reload first"
                    );
                    let tmp = g.root.join(format!(".world.{}.tmp", std::process::id()));
                    let data = serde_json::to_vec_pretty(&next.config)?;
                    let mut f = fs::File::create_new(&tmp)?;
                    f.write_all(&data)?;
                    f.sync_all()?;
                    drop(f);
                    fs::rename(tmp, file)?;
                    next.files
                        .insert("world.json".into(), format!("{:x}", Sha256::digest(data)));
                }
                *g = next;
                self.history.clear();
            }
            _ => {
                let cam: Camera =
                    serde_json::from_value(a.get("camera").cloned().unwrap_or(json!({})))?;
                g.stream(true)?;
                let frame = draw(g, cam)?;
                return match tool {
                    "camera" => {
                        *image = Some(frame.png()?);
                        Ok(
                            json!({"visible":frame.visible(),"tick":g.state.tick,"columns":["pixel_count","sample_x","sample_y"]}),
                        )
                    }
                    "pick" => Ok(
                        json!({"id":frame.pick(a["x"].as_u64().unwrap() as usize,a["y"].as_u64().unwrap() as usize)}),
                    ),
                    "baseline" => {
                        ensure!(
                            self.images.len() < 8 || self.images.contains_key(name),
                            "baseline limit"
                        );
                        self.images.insert(name.into(), frame.pixels);
                        Ok(json!({"saved":name}))
                    }
                    "compare" => difference(
                        self.images.get(name).context("unknown baseline")?,
                        &frame.pixels,
                        a["tolerance"].as_f64().unwrap_or(0.),
                    ),
                    "profile" => {
                        let mut times = vec![];
                        for _ in 0..20 {
                            let t = Instant::now();
                            std::hint::black_box(draw(g, cam)?);
                            times.push(t.elapsed().as_micros());
                        }
                        times.sort();
                        Ok(
                            json!({"cpu_draw_us":{"median":times[9],"p95":times[18]},"triangles":frame.triangles,"pages":g.pages.stats(),"frames":times.len()}),
                        )
                    }
                    _ => bail!("unknown tool"),
                };
            }
        }
        Ok(g.observe())
    }
}
/// `models` is the command of a model server whose tools are passed on.
pub fn serve(root: &Path, write: bool, models: Option<String>) -> Result<()> {
    let mut session = Session::open(root, write)?;
    gw_cases::mcp::serve_with(models, tools, |tool, a, image| {
        session.execute(tool, a, image)
    })
}
