//! The world game's side of the link. The GUI knows nothing about world.json.
use anyhow::{Context, Result, ensure};
use gw_design_link::*;
use gw_play::{
    world::{self, Game},
    world_zone::Zone,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

mod catalog;
const INTERACTIVE: [&str; 5] = ["guide", "item", "foe", "gate", "beacon"];

pub fn sample(root: &Path) -> Result<()> {
    // A portable software version of Signal House, without the Cinema asset pack.
    macro_rules! template {
        ($name:literal) => {
            include_str!(concat!("../../../crates/gw/templates/world/", $name))
        };
    }
    fs::create_dir_all(root)?;
    let mut doc: Value = serde_json::from_str(template!("world.json"))?;
    doc.as_object_mut().unwrap().remove("cinema");
    doc["cells"] = json!([]);
    for (name, data) in [
        ("stride.json", template!("stride.json")),
        ("motion-license.txt", template!("motion-license.txt")),
        ("route.json", template!("route.json")),
        ("bypass.json", include_str!("bypass.json")),
        ("world.json", &serde_json::to_string_pretty(&doc)?),
    ] {
        fs::File::create_new(root.join(name))?.write_all(data.as_bytes())?;
    }
    Ok(())
}

fn number(min: f64, max: f64, step: f64) -> Field {
    Field::Number { min, max, step }
}
fn kinds() -> BTreeMap<String, Kind> {
    let mut kinds: BTreeMap<_, _> = INTERACTIVE
        .iter()
        .chain(["room", "wall", "hurdle", "crate"].iter())
        .map(|&kind| {
            let mut fields = BTreeMap::from([
                ("Dialogue".into(), Field::Text),
                ("X".into(), number(-1e9, 1e9, 0.1)),
                ("Z".into(), number(-1e9, 1e9, 0.1)),
            ]);
            let mut defaults = BTreeMap::from([
                ("Dialogue".into(), json!("")),
                ("X".into(), json!(0.0)),
                ("Z".into(), json!(3.0)),
            ]);
            let (size, color) = match kind {
                "room" => ([5.0, 0.04, 4.0], [145, 88, 54]),
                "wall" => ([2.0, 1.8, 0.3], [100, 115, 134]),
                "hurdle" => ([2.0, 0.67, 0.3], [130, 74, 52]),
                "crate" => ([0.6; 3], [144, 82, 33]),
                "gate" => ([0.26, 1.95, 2.], [60, 124, 123]),
                "item" => ([0.34; 3], [255, 189, 45]),
                "beacon" => ([0.83, 1.04, 0.83], [224, 157, 48]),
                "foe" => ([0.6, 1.7, 0.6], [157, 52, 53]),
                _ => ([0.6, 1.7, 0.5], [58, 111, 153]),
            };
            fields.insert("Tint".into(), Field::Color);
            defaults.insert("Tint".into(), json!(color));
            fields.insert("Size".into(), Field::Dimensions);
            defaults.insert("Size".into(), json!(size));
            if !INTERACTIVE.contains(&kind) {
                fields.remove("Dialogue");
                defaults.remove("Dialogue");
            }
            if let Some(target) = catalog::target(kind) {
                for field in ["Dialogue", "Tint"] {
                    fields.remove(field);
                    defaults.remove(field);
                }
                fields.insert(
                    "Definition".into(),
                    Field::Reference {
                        kind: target.into(),
                        optional: false,
                    },
                );
                defaults.insert("Definition".into(), json!(""));
            }
            if kind == "guide" {
                fields.insert("Patrol".into(), number(0., 1e6, 0.1));
                defaults.insert("Patrol".into(), json!(0.5));
            }
            (
                kind.into(),
                Kind {
                    collection: None,
                    fields,
                    spatial_only: !INTERACTIVE.contains(&kind),
                    accepts: if INTERACTIVE.contains(&kind) {
                        INTERACTIVE.map(String::from).to_vec()
                    } else {
                        vec![]
                    },
                    defaults: Some(defaults),
                },
            )
        })
        .collect();
    kinds.insert(
        "spawn".into(),
        Kind {
            collection: None,
            defaults: None,
            spatial_only: true,
            accepts: vec![],
            fields: BTreeMap::from([
                ("X".into(), number(-1e9, 1e9, 0.1)),
                ("Z".into(), number(-1e9, 1e9, 0.1)),
                ("Title".into(), Field::Text),
                ("Finish ID".into(), Field::Text),
            ]),
        },
    );
    catalog::register(&mut kinds);
    kinds
}

const START: &str = "@spawn";
fn parts(doc: &Value) -> Result<Parts> {
    let mut parts = Parts::new();
    ensure!(
        doc["objects"].get(START).is_none(),
        "The editor reserves @spawn"
    );
    parts.insert(
        START.into(),
        Part {
            kind: "spawn".into(),
            needs: vec![],
            values: BTreeMap::from([
                ("Title".into(), doc["title"].clone()),
                ("Finish ID".into(), doc["finish"].clone()),
                (
                    "X".into(),
                    json!(doc["spawn"][0].as_f64().context("Invalid position")?),
                ),
                (
                    "Z".into(),
                    json!(doc["spawn"][1].as_f64().context("Invalid position")?),
                ),
            ]),
        },
    );
    for (id, o) in doc["objects"].as_object().context("Missing objects")? {
        let k = o["kind"].as_str().context("Missing object kind")?;

        let mut values = BTreeMap::from([
            (
                "Dialogue".into(),
                json!(o["line"].as_str().unwrap_or_default()),
            ),
            ("Tint".into(), o["color"].clone()),
            (
                "Size".into(),
                json!(serde_json::from_value::<[f64; 3]>(o["size"].clone())?),
            ),
            (
                "X".into(),
                json!(o["at"][0].as_f64().context("Invalid position")?),
            ),
            (
                "Z".into(),
                json!(o["at"][1].as_f64().context("Invalid position")?),
            ),
        ]);
        if !INTERACTIVE.contains(&k) {
            values.remove("Dialogue");
        }
        if k == "guide" {
            values.insert(
                "Patrol".into(),
                json!(o["patrol"].as_f64().unwrap_or_default()),
            );
        }
        parts.insert(
            id.clone(),
            Part {
                kind: k.into(),
                values,
                needs: serde_json::from_value(o.get("needs").cloned().unwrap_or(json!([])))?,
            },
        );
    }
    catalog::read(doc, &mut parts)?;
    Ok(parts)
}

fn materialize(original: &Value, draft: &Parts) -> Result<Value> {
    let mut doc = original.clone();
    let start = &draft[START].values;
    let old = parts(original)?;
    if old[START].values["X"] != start["X"] || old[START].values["Z"] != start["Z"] {
        doc["spawn"] = json!([start["X"], start["Z"]]);
    }
    doc["title"] = start["Title"].clone();
    doc["finish"] = start["Finish ID"].clone();
    let objects = doc["objects"].as_object_mut().context("Missing objects")?;
    objects.retain(|id, _| !old.contains_key(id) || draft.contains_key(id));
    for (id, p) in draft {
        let before = old.get(id);
        if id == START
            || matches!(p.kind.as_str(), catalog::ITEM | catalog::ENEMY)
            || before == Some(p)
        {
            continue;
        }
        ensure!(
            before.is_some() || !objects.contains_key(id),
            "{id} already belongs to the scenery"
        );
        let o = objects.entry(id).or_insert_with(|| json!({"kind":p.kind}));
        if before.is_none_or(|b| b.needs != p.needs) {
            o["needs"] = json!(p.needs);
        }
        let changed = |key: &str| before.is_none_or(|b| b.values[key] != p.values[key]);
        if changed("X") || changed("Z") {
            o["at"] = json!([p.values["X"], p.values["Z"]]);
        }
        for (key, target) in [
            ("Tint", "color"),
            ("Size", "size"),
            ("Dialogue", "line"),
            ("Patrol", "patrol"),
            ("Health", "hp"),
        ] {
            if p.values.contains_key(key) && changed(key) {
                o[target] = p.values[key].clone();
            }
        }
    }
    catalog::write(&mut doc, &old, draft)?;
    Ok(doc)
}

fn differences(old: &Parts, new: &Parts) -> Vec<Value> {
    let mut result = vec![];
    for id in old
        .keys()
        .chain(new.keys().filter(|id| !old.contains_key(*id)))
    {
        let (a, b) = (old.get(id), new.get(id));
        if a == b {
            continue;
        }
        let action = if a.is_none() {
            "added"
        } else if b.is_none() {
            "removed"
        } else {
            "edited"
        };
        let users: Vec<_> = new
            .iter()
            .filter(|(_, p)| {
                p.needs.contains(id)
                    || ["Definition", "Drop"]
                        .iter()
                        .any(|k| p.values.get(*k).and_then(Value::as_str) == Some(id))
            })
            .map(|(key, _)| key)
            .collect();
        result.push(json!({"part":id,"action":action,"before":a,"after":b,"required_by":users}));
    }
    result
}

fn source(root: &Path) -> PathBuf {
    if root.is_file() {
        root.into()
    } else {
        root.join("world.json")
    }
}
fn parent(root: &Path) -> &Path {
    if root.is_file() {
        root.parent().unwrap()
    } else {
        root
    }
}
fn read_source(root: &Path) -> Result<Vec<u8>> {
    if root.is_file() {
        ensure!(
            root.metadata()?.len() <= 16 * 1024 * 1024,
            "Zone exceeds 16 MiB"
        );
        Ok(fs::read(root)?)
    } else {
        world::read(root, "world.json")
    }
}
fn history(root: &Path) -> PathBuf {
    if root.is_file() {
        root.with_added_extension("design").join("versions")
    } else {
        root.join("design/versions")
    }
}
fn file(root: &Path, n: u64) -> PathBuf {
    history(root).join(format!("{n:08}.json"))
}
fn record(root: &Path, n: u64) -> Result<Value> {
    let doc: Value = serde_json::from_slice(&fs::read(file(root, n))?)?;
    ensure!(
        doc["version"] == n && doc["format"] == 1,
        "Invalid design revision {n}"
    );
    Ok(doc)
}
fn latest(root: &Path) -> Result<u64> {
    let mut last = 0;
    if history(root).try_exists()? {
        for entry in fs::read_dir(history(root))? {
            let path = entry?.path();
            if path.extension().is_some_and(|x| x == "json") {
                let n: u64 = path.file_stem().unwrap().to_string_lossy().parse()?;
                last = last.max(n);
            }
        }
    }
    Ok(last)
}

fn routes(root: &Path) -> Result<BTreeMap<String, String>> {
    if root.is_file() {
        return Ok(BTreeMap::new());
    }
    if root.join("gamewright.json").is_file() {
        let config: Value = world::parse(root, "gamewright.json")?;
        ensure!(
            config["host"] == "world",
            "Expected a Gamewright world project"
        );
        return Ok(serde_json::from_value(config["cases"].clone())?);
    }
    Ok([("Standard", "route.json"), ("Bypass", "bypass.json")]
        .into_iter()
        .filter(|(_, file)| root.join(file).is_file())
        .map(|(a, b)| (a.into(), b.into()))
        .collect())
}

pub fn changes(dir: &Path, since: u64) -> Result<Value> {
    let root = dir.canonicalize()?;
    let _guard = if history(&root).exists() {
        let dir = fs::File::open(history(&root))?;
        dir.lock_shared()?;
        Some(dir)
    } else {
        None
    };
    let last = latest(&root)?;
    ensure!(since <= last, "Unknown revision {since}");
    let mut entries = vec![];
    for n in since + 1..=last {
        let mut entry = record(&root, n)?;
        entry.as_object_mut().unwrap().remove("world");
        entries.push(entry);
    }
    let disk: Value = serde_json::from_slice(&read_source(&root)?)?;
    let head = if last == 0 {
        json!({"world":disk,"flags":[]})
    } else {
        record(&root, last)?
    };
    let cases = routes(&root)?;
    let mut test_commands = vec![json!(["gw-design", "--validate", root])];
    test_commands.extend(
        cases
            .keys()
            .map(|name| json!(["gw-design", "--test", root, name])),
    );
    let mut flags: Vec<Flag> = serde_json::from_value(head["flags"].clone())?;
    flags.retain(|f| !f.resolved);
    Ok(
        json!({"format":1,"since":since,"latest":last,"revisions":entries,"open_tasks":flags,
        "external_edit":head["world"]!=disk,"unversioned_changes":differences(&parts(&head["world"])?,&parts(&disk)?),
        "cases":cases,"test_commands":test_commands,"source":source(&root),"next_steps":["Review changed parts and their dependents","Address open tasks and rerun affected cases before resolving flags"]}),
    )
}

// Standalone zones use a disposable software world for validation. All durable
// edits and revision files go beside the original zone, never into the preview.
fn zone_config(doc: &Value) -> Result<world::World> {
    let mut base: world::World = serde_json::from_str(include_str!(
        "../../../crates/gw/templates/world/world.json"
    ))?;
    base.cells.clear();
    base.cinema = None;
    base.with_zone(serde_json::from_value(doc.clone())?)
}
pub fn walk() -> Result<()> {
    let data: Zone = serde_json::from_reader(std::io::stdin().lock())?;
    let temp = preview(&serde_json::to_value(data)?)?;
    gw_play::play_observed(Game::open(temp.path())?, |_| {})
}
fn preview(doc: &Value) -> Result<tempfile::TempDir> {
    let temp = tempfile::tempdir()?;
    fs::write(
        temp.path().join("stride.json"),
        include_bytes!("../../../crates/gw/templates/world/stride.json"),
    )?;
    fs::write(
        temp.path().join("world.json"),
        serde_json::to_vec(&zone_config(doc)?)?,
    )?;
    Ok(temp)
}

pub fn write_zone(path: &Path, project: Option<&Path>) -> Result<()> {
    let zone: Zone = if let Some(dir) = project {
        Game::open(dir)?.config.zone()
    } else {
        serde_json::from_str(include_str!("empty.zone.json"))?
    };
    let mut f = fs::File::create_new(path)?;
    serde_json::to_writer_pretty(&mut f, &zone)?;
    writeln!(f)?;
    Ok(())
}

pub struct WorldHost {
    preview: Option<tempfile::TempDir>,
    root: PathBuf,
    project: Project,
    doc: Value,
    cases: BTreeMap<String, String>,
}

impl WorldHost {
    pub fn open(dir: &Path) -> Result<Self> {
        let root = dir.canonicalize()?;
        let bytes = read_source(&root)?;
        let doc: Value = serde_json::from_slice(&bytes)?;
        let preview = root.is_file().then(|| preview(&doc)).transpose()?;
        let game = Game::open(preview.as_ref().map_or(&root, |p| p.path()))?;
        let parts = parts(&doc)?;
        let focus = parts
            .iter()
            .filter(|(_, p)| INTERACTIVE.contains(&p.kind.as_str()))
            .max_by_key(|(_, p)| p.needs.len())
            .context("No interactive parts")?
            .0
            .clone();
        let cases = routes(&root)?;
        let mut fixed = vec![START.to_string()];
        if let Some(look) = &game.look {
            fixed.extend(
                look.actors
                    .keys()
                    .filter(|id| parts.contains_key(*id))
                    .cloned(),
            );
        }
        let last = latest(&root)?;
        let mut versions = vec![];
        let mut flags = vec![];
        let mut hash = Sha256::new();
        hash.update(&bytes);
        for n in 1..=last {
            let entry = record(&root, n)?;
            versions.push(Version {
                number: n,
                summary: entry["summary"].as_str().unwrap_or_default().to_string(),
            });
            if n == last {
                hash.update(serde_json::to_vec(&entry)?);
                flags = serde_json::from_value(entry["flags"].clone())?;
            }
        }
        let project = Project {
            progression: None,
            art: Art::default(),
            title: game.config.title,
            source: source(&root).display().to_string(),
            zone: true,
            files: true,
            walk: true,
            revision: format!("{:x}", hash.finalize()),
            focus,
            can_pick: false,
            proposals: false,
            kinds: kinds(),
            parts,
            fixed,
            cases: cases.keys().cloned().collect(),
            versions,
            flags,
            places: vec![],
        };
        project
            .validate(&project.parts)
            .map_err(anyhow::Error::msg)?;
        Ok(Self {
            root,
            preview,
            project,
            doc,
            cases,
        })
    }

    fn candidate(&self, parts: &Parts) -> Result<(Value, Game)> {
        self.project.validate(parts).map_err(anyhow::Error::msg)?;
        let doc = materialize(&self.doc, parts)?;
        let finish = doc["finish"].as_str().context("Missing finish ID")?;
        ensure!(
            parts
                .get(finish)
                .is_some_and(|p| INTERACTIVE.contains(&p.kind.as_str())),
            "Finish ID must name an interactive part"
        );
        let game = if let Some(temp) = &self.preview {
            Game::load(temp.path().into(), zone_config(&doc)?, None)?
        } else {
            Game::load(
                self.root.clone(),
                serde_json::from_value(doc.clone())?,
                None,
            )?
        };
        game.validate_pages()?;
        Ok((doc, game))
    }
    fn check(&self, parts: &Parts, case: &str) -> Result<Vec<Checkpoint>> {
        let (_, mut game) = self.candidate(parts)?;
        let route: gw_cases::Scenario =
            world::parse(&self.root, self.cases.get(case).context("Unknown route")?)?;
        route.validate().map_err(anyhow::Error::msg)?;
        let mut checkpoints = vec![];
        for frame in route.frames {
            ensure!(frame.click.is_none(), "World routes use stick and accept");
            for n in 0..frame.ticks {
                game.step(frame.stick.into(), n == 0 && frame.accept)?
            }
            game.stream(true)?;
            let state = game.observe();
            let fail = frame
                .expect
                .iter()
                .find(|(k, v)| state.pointer(k) != Some(*v));
            let message = match fail {
                Some((k, v)) => format!(
                    "{k} expected {v}, got {}. {}",
                    state.pointer(k).unwrap_or(&Value::Null),
                    game.state.message
                ),
                None if game.state.message.is_empty() => {
                    format!("{} completed", game.state.flags.len())
                }
                None => game.state.message.clone(),
            };
            checkpoints.push(Checkpoint {
                tick: game.state.tick,
                message,
                failed: fail.is_some(),
            });
            if fail.is_some() {
                break;
            }
        }
        Ok(checkpoints)
    }
    fn save(&mut self, draft: Draft, summary: String) -> Result<()> {
        ensure!(
            draft
                .flags
                .iter()
                .all(|f| !f.task.trim().is_empty()
                    && (f.resolved || draft.parts.contains_key(&f.part))),
            "An open task needs a part and a description"
        );
        let (doc, _) = self.candidate(&draft.parts)?;
        let root = &self.root;
        fs::create_dir_all(history(root))?;
        ensure!(
            history(root).canonicalize()?.starts_with(parent(root)),
            "History outside the game"
        );
        let lock = fs::File::open(history(root))?;
        lock.try_lock().context("Another designer is saving")?;
        let current = Self::open(root)?;
        ensure!(
            current.project.revision == self.project.revision,
            "Project changed on disk. Reload before saving."
        );
        let mut n = latest(root)?;
        // Capture any edits made by another tool before this session as their own version.
        let mut previous = if n == 0 { None } else { Some(record(root, n)?) };
        let mut append = |doc: &Value, flags: &Vec<Flag>, label: &str| -> Result<()> {
            let before = match &previous {
                Some(v) => parts(&v["world"])?,
                None => Parts::new(),
            };
            let edits = differences(&before, &parts(doc)?);
            n += 1;
            let time = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_secs();
            let entry = json!({"format":1,"version":n,"parent":n-1,"saved_at":time,"summary":label,
                "world":doc,"changes":edits,"flags":flags});
            let mut tmp = tempfile::NamedTempFile::new_in(history(root))?;
            serde_json::to_writer_pretty(&mut tmp, &entry)?;
            tmp.as_file().sync_all()?;
            tmp.persist_noclobber(file(root, n))?;
            previous = Some(entry);
            Ok(())
        };
        if self.project.versions.is_empty() {
            append(&self.doc, &self.project.flags, "Original world")?;
        } else if record(root, self.project.versions.last().unwrap().number)?["world"] != self.doc {
            append(&self.doc, &self.project.flags, "External changes")?;
        }
        let path = source(root);
        let mut tmp = tempfile::NamedTempFile::new_in(parent(root))?;
        if doc != self.doc {
            ensure!(!path.is_symlink(), "Cannot replace a linked world.json");
            tmp.as_file()
                .set_permissions(path.metadata()?.permissions())?;
            serde_json::to_writer_pretty(&mut tmp, &doc)?;
            writeln!(tmp)?;
            tmp.as_file().sync_all()?;
        }
        ensure!(
            serde_json::from_slice::<Value>(&read_source(root)?)? == self.doc,
            "World changed during save"
        );
        append(
            &doc,
            &draft.flags,
            if summary.trim().is_empty() {
                "Design changes"
            } else {
                summary.trim()
            },
        )?;
        if doc != self.doc
            && let Err(err) = tmp.persist(&path)
        {
            fs::remove_file(file(root, n))?;
            return Err(err.into());
        }
        *self = Self::open(root)?;
        Ok(())
    }

    fn request(&mut self, request: Request) -> Result<Reply> {
        match request {
            Request::File { action, path } => {
                let mut path = PathBuf::from(path);
                if action == FileAction::Open && path.file_name().is_some_and(|n| n == "world.json")
                {
                    path = path
                        .canonicalize()?
                        .parent()
                        .context("Missing project directory")?
                        .into();
                }
                if !path.is_dir() {
                    ensure!(
                        path.to_string_lossy().ends_with(".zone.json"),
                        "Choose a .zone.json file or a world project"
                    );
                }
                match action {
                    FileAction::New => write_zone(&path, None)?,
                    FileAction::Open => {}
                    FileAction::Export => {
                        let (_, game) = self.candidate(&self.project.parts)?;
                        let mut f = fs::File::create_new(&path)?;
                        serde_json::to_writer_pretty(&mut f, &game.config.zone())?;
                        return Ok(Reply::Notice(format!("Exported {}", path.display())));
                    }
                }
                *self = Self::open(&path)?;
                Ok(Reply::Project(Box::new(self.project.clone())))
            }
            Request::Walk { revision, parts } => {
                ensure!(revision == self.project.revision, "Stale revision");
                let (_, game) = self.candidate(&parts)?;
                let mut child = std::process::Command::new(std::env::current_exe()?)
                    .arg("--walk-stdin")
                    .stdin(std::process::Stdio::piped())
                    .stdout(std::process::Stdio::null())
                    .spawn()?;
                let input = child.stdin.take().unwrap();
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
                serde_json::to_writer(input, &game.config.zone())?;
                Ok(Reply::Notice(
                    "Zone preview opened. WASD to move, E to interact, Esc to exit.".into(),
                ))
            }
            Request::Pick => anyhow::bail!("No live game"),
            Request::Open => {
                *self = Self::open(&self.root)?;
                Ok(Reply::Project(Box::new(self.project.clone())))
            }
            Request::Restore { number } => {
                let snapshot = record(&self.root, number)?;
                let parts = parts(&snapshot["world"])?;
                self.project.validate(&parts).map_err(anyhow::Error::msg)?;
                Ok(Reply::Restored(Draft {
                    parts,
                    flags: serde_json::from_value(snapshot["flags"].clone())?,
                }))
            }
            Request::Playtest {
                revision,
                parts,
                case,
            } => {
                ensure!(revision == self.project.revision, "Stale revision");
                Ok(Reply::Report(self.check(&parts, &case)?))
            }
            Request::Save {
                revision,
                draft,
                summary,
            } => {
                ensure!(revision == self.project.revision, "Stale revision");
                self.save(draft, summary)?;
                Ok(Reply::Project(Box::new(self.project.clone())))
            }
        }
    }
    pub fn handle(&mut self, request: Request) -> Reply {
        self.request(request)
            .unwrap_or_else(|error| Reply::Error(format!("{error:#}")))
    }
}

/// Serve Design Mode alongside the actual game. Only the window thread reads live
/// state. Asset loading, testing and IPC stay on the design worker.
pub fn live(root: &Path) -> Result<()> {
    use std::{sync::mpsc, thread, time::Duration};
    let mut host = WorldHost::open(root)?;
    let live_preview = std::sync::Arc::new(
        host.root
            .is_file()
            .then(|| preview(&host.doc))
            .transpose()?,
    );
    let game = Game::open(live_preview.as_ref().as_ref().map_or(root, |p| p.path()))?;
    let keep_preview = live_preview.clone();
    let editor = std::env::current_exe()?;
    let (tx, rx) = mpsc::channel::<mpsc::Sender<Option<String>>>();
    let connection = thread::spawn(move || {
        launch(editor, |req| {
            if matches!(req, Request::File { .. }) {
                return Reply::Error("Live sessions stay attached to their original game".into());
            }
            if matches!(req, Request::Pick) {
                let (send, recv) = mpsc::channel();
                if tx.send(send).is_err() {
                    return Reply::Error("Game window closed".into());
                }
                return match recv.recv_timeout(Duration::from_secs(2)) {
                    Ok(Some(key)) => Reply::Selection(key),
                    Ok(None) => Reply::Error("Move closer to an interaction".into()),
                    Err(_) => Reply::Error("Game window unavailable".into()),
                };
            }
            let save = matches!(req, Request::Save { .. });
            let mut reply = host.handle(req);
            if let Reply::Project(p) = &mut reply {
                if save && let Some(temp) = live_preview.as_ref() {
                    let write = || -> Result<()> {
                        let mut file = tempfile::NamedTempFile::new_in(temp.path())?;
                        serde_json::to_writer(&mut file, &zone_config(&host.doc)?)?;
                        file.persist(temp.path().join("world.json"))?;
                        Ok(())
                    };
                    if let Err(e) = write() {
                        eprintln!("Zone preview refresh failed: {e}");
                    }
                }
                p.files = false;
                p.can_pick = true
            }
            reply
        })
    });
    gw_play::play_observed(game, move |game| {
        if let Ok(send) = rx.try_recv() {
            let _ = send.send(game.nearest());
        }
    })?;
    drop(keep_preview);
    connection
        .join()
        .map_err(|_| anyhow::anyhow!("Design worker failed"))??;
    Ok(())
}

/// Each emitted line is a complete report. External edits to world.json also
/// change the cursor fingerprint, even before the first numbered revision.
pub fn watch(dir: &Path, mut since: u64) -> Result<()> {
    let mut last = None;
    loop {
        let stamp = (latest(dir)?, fs::metadata(source(dir))?.modified()?);
        if last != Some(stamp) {
            let report = match changes(dir, since) {
                Ok(report) => {
                    since = report["latest"].as_u64().unwrap();
                    report
                }
                Err(e) => json!({"format":1,"error":format!("{e:#}"),"since":since}),
            };
            println!("{report}");
            std::io::stdout().flush()?;
            last = Some(stamp);
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
}

pub fn validate(path: &Path) -> Result<Value> {
    let host = WorldHost::open(path)?;
    host.candidate(&host.project.parts)?;
    let links: usize = host.project.parts.values().map(|p| p.needs.len()).sum();
    Ok(
        json!({"valid":true,"title":host.project.title,"source":host.project.source,"objects":host.doc["objects"].as_object().unwrap().len(),"definitions":host.project.parts.len()-1-host.doc["objects"].as_object().unwrap().len(),"links":links,"revision":host.project.revision,"version":latest(path)?}),
    )
}

pub fn test(dir: &Path, case: &str) -> Result<()> {
    let host = WorldHost::open(dir)?;
    let checkpoints = host.check(&host.project.parts, case)?;
    let passed = !checkpoints.iter().any(|p| p.failed);
    println!(
        "{}",
        json!({"case":case,"version":latest(dir)?,"passed":passed,"checkpoints":checkpoints})
    );
    ensure!(passed, "Playtest failed");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Document;

    fn fixture() -> (tempfile::TempDir, WorldHost, Document) {
        let dir = tempfile::tempdir().unwrap();
        sample(dir.path()).unwrap();
        let host = WorldHost::open(dir.path()).unwrap();
        let model = Document::new(host.project.clone()).unwrap();
        (dir, host, model)
    }

    #[test]
    fn portable_zone_round_trip_and_restore_preserve_the_world_host() {
        let (dir, mut host, _) = fixture();
        let path = dir.path().join("harbour.zone.json");
        let base: world::World = serde_json::from_value(host.doc.clone()).unwrap();
        let Reply::Notice(_) = host.handle(Request::File {
            action: FileAction::Export,
            path: path.display().to_string(),
        }) else {
            panic!()
        };
        assert!(write_zone(&path, None).is_err());
        let mut zone = WorldHost::open(&path).unwrap();
        assert_eq!(zone.project.parts, host.project.parts);
        assert!(zone.doc.get("motion").is_none());
        let mut draft = Draft {
            parts: zone.project.parts.clone(),
            flags: vec![],
        };
        draft
            .parts
            .get_mut("amber")
            .unwrap()
            .values
            .insert("X".into(), json!(4.25));
        draft
            .parts
            .get_mut("rail")
            .unwrap()
            .values
            .insert("Size".into(), json!([3.5, 0.67, 1.25]));
        draft
            .parts
            .get_mut(START)
            .unwrap()
            .values
            .insert("Z".into(), json!(-2.));
        zone.save(draft.clone(), "Wider rail".into()).unwrap();
        let mut reopened = WorldHost::open(&path).unwrap();
        assert_eq!(reopened.project.parts, draft.parts);
        let imported: Zone = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let mut tuned = base.clone();
        tuned.speed = 4.5;
        let config = tuned.with_zone(imported).unwrap();
        assert_eq!(config.speed, 4.5);
        assert_eq!(config.motion, base.motion);
        assert_eq!(config.objects["amber"].at.x, 4.25);
        assert_eq!(config.spawn.y, -2.);
        assert_eq!(
            changes(&path, 1).unwrap()["revisions"][0]["changes"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
        assert_eq!(latest(dir.path()).unwrap(), 0);
        let Reply::Restored(old) = reopened.handle(Request::Restore { number: 1 }) else {
            panic!()
        };
        assert_eq!(old.parts, host.project.parts);
        assert_eq!(WorldHost::open(dir.path()).unwrap().doc, host.doc);
    }

    #[test]
    fn reject_bad_zone_and_invalid_spawn_before_saving() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new.zone.json");
        write_zone(&path, None).unwrap();
        let mut zone = WorldHost::open(&path).unwrap();
        let before = fs::read(&path).unwrap();
        let mut model = Document::new(zone.project.clone()).unwrap();
        model.add("wall").unwrap();
        let wall = model.draft.parts.get_mut(&model.selected).unwrap();
        wall.values.insert("Z".into(), json!(0));
        assert!(
            zone.save(model.draft, "bad spawn".into())
                .unwrap_err()
                .to_string()
                .contains("solid")
        );
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(latest(&path).unwrap(), 0);
        zone.doc["version"] = json!(2);
        fs::write(&path, serde_json::to_vec(&zone.doc).unwrap()).unwrap();
        assert!(WorldHost::open(&path).is_err());
    }

    #[test]
    fn bypass_changes_the_first_refusal_without_touching_the_project() {
        let (dir, host, mut model) = fixture();
        let path = dir.path().join("world.json");
        let before = fs::read(&path).unwrap();
        let failed = host.check(&model.draft.parts, "Bypass").unwrap();
        let stop = failed.last().unwrap();
        assert!(stop.failed && stop.message.contains("sentinel"));
        assert_eq!(stop.tick, 181);
        model.draft.parts.get_mut("door").unwrap().needs.pop();
        for (case, tick) in [("Bypass", 275), ("Standard", 755)] {
            let log = host.check(&model.draft.parts, case).unwrap();
            assert!(!log.iter().any(|x| x.failed));
            assert_eq!(log.last().unwrap().tick, tick);
        }
        assert_eq!(before, fs::read(path).unwrap());
        assert!(!history(dir.path()).exists());
    }

    #[test]
    fn copy_rebinds_internal_links_and_preserves_external_inputs() {
        let (_dir, host, mut model) = fixture();
        model.select("door", false);
        model.select("signal", true);
        model.duplicate().unwrap();
        let copy = model.draft.clone();
        assert_eq!(copy.parts["signal_2"].needs, ["door_2"]);
        assert_eq!(copy.parts["door_2"].needs, ["amber", "sentinel"]);
        assert_eq!(copy.parts["signal"].needs, ["door"]);
        let (doc, _) = host.candidate(&copy.parts).unwrap();
        assert_eq!(parts(&doc).unwrap(), copy.parts);
        assert_eq!(
            doc["objects"]["door"]["color"],
            doc["objects"]["door_2"]["color"]
        );
        model.undo();
        assert!(!model.dirty());
        model.redo();
        assert_eq!(model.draft, copy);
        model.delete().unwrap();
        assert!(!model.dirty());
    }

    #[test]
    fn copy_between_projects_checks_the_external_inputs() {
        let (_a, _, mut from) = fixture();
        let (_b, _, mut to) = fixture();
        from.select("signal", false);
        from.select("door", true);
        let selection = from.copy();
        to.paste(&selection).unwrap();
        assert_eq!(to.draft.parts["signal_2"].needs, ["door_2"]);
        assert_eq!(to.draft.parts["door_2"].needs, ["amber", "sentinel"]);
        to.undo();
        let bad = selection.replace("sentinel", "unknown");
        assert!(to.paste(&bad).unwrap_err().contains("unknown"));
        assert!(!to.dirty());
    }

    #[test]
    fn bad_links_and_changes_are_rejected_before_publication() {
        let (dir, mut host, mut model) = fixture();
        assert!(model.connect("door", "keeper").is_err());
        assert!(model.connect("amber", "door").is_err());
        assert!(model.connect("missing", "door").is_err());
        model.select("signal", false);
        assert!(model.delete().is_err());
        model.select("keeper", false);
        assert!(model.delete().is_err());
        assert!(!model.dirty());
        model
            .draft
            .parts
            .get_mut("door")
            .unwrap()
            .values
            .insert("Size".into(), json!([1, 0, 1]));
        assert!(host.save(model.draft, "bad".into()).is_err());
        assert_eq!(latest(dir.path()).unwrap(), 0);
    }

    #[test]
    fn versions_restore_as_drafts_and_report_agent_work() {
        let (dir, mut host, mut model) = fixture();
        let root = dir.path();
        let disk = fs::read(root.join("world.json")).unwrap();
        let old = model.draft.clone();
        model.draft.parts.get_mut("door").unwrap().needs.pop();
        model.draft.flags.push(Flag {
            part: "door".into(),
            task: "Test the bypass".into(),
            resolved: false,
        });
        host.save(model.draft.clone(), "Optional combat".into())
            .unwrap();
        let report = changes(root, 1).unwrap();
        assert_eq!(report["latest"], 2);
        assert_eq!(
            report["revisions"][0]["changes"][0]["before"]["needs"],
            json!(["amber", "sentinel"])
        );
        assert_eq!(
            report["revisions"][0]["changes"][0]["after"]["needs"],
            json!(["amber"])
        );
        assert_eq!(
            report["revisions"][0]["changes"][0]["required_by"],
            json!(["signal"])
        );
        assert_eq!(report["open_tasks"][0]["task"], "Test the bypass");
        let mut reopened = WorldHost::open(root).unwrap();
        let Reply::Restored(restored) = reopened.handle(Request::Restore { number: 1 }) else {
            panic!()
        };
        assert_eq!(restored, old);
        let changed = fs::read(root.join("world.json")).unwrap();
        assert_ne!(changed, disk);
        assert_eq!(latest(root).unwrap(), 2);
        model.draft.flags[0].resolved = true;
        reopened
            .save(model.draft.clone(), "Checked".into())
            .unwrap();
        assert_eq!(changed, fs::read(root.join("world.json")).unwrap());
        assert_eq!(changes(root, 2).unwrap()["open_tasks"], json!([]));
        assert!(host.save(model.draft, "stale".into()).is_err());
        reopened
            .save(restored, "Return to original".into())
            .unwrap();
        assert_eq!(latest(root).unwrap(), 4);
        assert_eq!(record(root, 2).unwrap()["summary"], "Optional combat");
        assert_eq!(reopened.project.parts, old.parts);
    }

    #[test]
    fn detect_external_edits_and_keep_them_in_history() {
        let (dir, mut host, mut model) = fixture();
        let path = dir.path().join("world.json");
        host.save(model.draft.clone(), "baseline".into()).unwrap();
        let mut doc = host.doc.clone();
        doc["objects"]["door"]["line"] = json!("From disk");
        fs::write(&path, serde_json::to_vec(&doc).unwrap()).unwrap();
        assert!(host.save(model.draft.clone(), "stale".into()).is_err());
        let report = changes(dir.path(), 2).unwrap();
        assert_eq!(report["external_edit"], true);
        assert_eq!(
            report["unversioned_changes"][0]["after"]["values"]["Dialogue"],
            "From disk"
        );
        let mut fresh = WorldHost::open(dir.path()).unwrap();
        model.draft.parts = fresh.project.parts.clone();
        model
            .draft
            .parts
            .get_mut("enemy_sentinel")
            .unwrap()
            .values
            .insert("Health".into(), json!(3));
        fresh.save(model.draft, "Tougher foe".into()).unwrap();
        assert_eq!(record(dir.path(), 3).unwrap()["world"], doc);
        assert_eq!(fresh.doc["objects"]["door"]["line"], "From disk");
        assert_eq!(fresh.doc["objects"]["hall"], doc["objects"]["hall"]);
    }
}
