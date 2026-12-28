//! Read project descriptions without compiling or executing project code.
use gw_cases::Scenario;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    path::{Component, Path},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Project {
    version: u32,
    name: String,
    host: String,
    hz: u32,
    sources: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    animations: BTreeMap<String, String>,
    actions: BTreeMap<String, String>,
    observations: BTreeMap<String, String>,
    cases: BTreeMap<String, String>,
}

fn local(root: &Path, name: &str) -> Result<Vec<u8>> {
    if name.is_empty()
        || !Path::new(name)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
    {
        return Err(format!("expected project-relative file {name:?}").into());
    }
    let p = root
        .join(name)
        .canonicalize()
        .map_err(|e| format!("{name}: {e}"))?;
    if !p.starts_with(root) || !p.is_file() || p.metadata()?.len() > 16 * 1024 * 1024 {
        return Err(format!("expected file within project, up to 16 MiB: {name}").into());
    }
    Ok(fs::read(p)?)
}
fn parse<T: serde::de::DeserializeOwned>(file: &str, bytes: &[u8]) -> Result<T> {
    serde_json::from_slice(bytes)
        .map_err(|e| format!("{file}:{}:{}: {e}", e.line(), e.column()).into())
}

fn graph(path: &str, text: &[u8], file: &str, glb: &[u8]) -> Result<()> {
    use gw_assets::skin::{Clip, Skin, director::Director};
    let mut skin = Skin::default();
    skin.append(glb, |_, c| c)
        .map_err(|e| format!("{file}: {e}"))?;
    let source = std::str::from_utf8(text).map_err(|e| format!("{path}: {e}"))?;
    Director::parse(source, &skin, |name| {
        Clip::load(glb, name, &skin).map_err(|e| format!("clip {name:?} in {file}: {e}"))
    })
    .map_err(|e| format!("{path}: {e}"))?;
    Ok(())
}

fn model_info(file: &str, bytes: &[u8]) -> Result<Value> {
    let mut info = gw_assets::inspect_glb(bytes).map_err(|e| format!("{file}: {e}"))?;
    if let Some(obj) = info.as_object_mut() {
        obj.remove("nodes");
        obj.remove("version");
    }
    Ok(info)
}

pub(crate) fn inspect(root: &Path) -> Result<Value> {
    let root = root.canonicalize()?;
    let manifest = local(&root, "gamewright.json")?;
    let project: Project = parse("gamewright.json", &manifest)?;
    if project.version != 1
        || !matches!(
            project.host.as_str(),
            "arcade" | "stage" | "world" | "forest" | "web" | "android"
        )
        || project.hz == 0
        || project.name.trim().is_empty()
        || project.cases.is_empty()
        || project.sources.is_empty()
        || project.actions.is_empty()
        || project.observations.is_empty()
        || project
            .observations
            .keys()
            .any(|p| p.is_empty() || !gw_cases::pointer(p))
    {
        return Err("expected a v1 project with a name, clock, sources, actions, observation paths and cases".into());
    }
    if project.host == "stage" && project.hz != 60 {
        return Err("the desktop stage runs at 60 Hz".into());
    }
    let mut digests = BTreeMap::new();
    let mut add = |name: &str, data: &[u8]| {
        digests.insert(name.to_owned(), format!("{:x}", Sha256::digest(data)));
    };
    add("gamewright.json", &manifest);
    let mut sources = std::collections::BTreeSet::new();
    let mut models = BTreeMap::new();
    for file in &project.sources {
        if !sources.insert(file) {
            return Err(format!("gamewright.json: duplicate source {file}").into());
        }
        let data = local(&root, file)?;
        add(file, &data);
        if file.ends_with(".glb") {
            models.insert(file, model_info(file, &data)?);
        } else if file.ends_with(".json") {
            let _: Value = parse(file, &data)?;
        }
    }
    for (path, model) in &project.animations {
        if !sources.contains(path) || !models.contains_key(model) {
            return Err(format!(
                "gamewright.json: animation {path} and GLB {model} must be declared sources"
            )
            .into());
        }
        graph(path, &local(&root, path)?, model, &local(&root, model)?)?;
    }
    if root.join("Cargo.lock").exists() {
        add("Cargo.lock", &local(&root, "Cargo.lock")?);
    }
    let mut checks = BTreeMap::new();
    for (id, path) in &project.cases {
        let bytes = local(&root, path)?;
        add(path, &bytes);
        let case: Scenario = parse(path, &bytes)?;
        (if project.host == "stage" {
            case.validate_desktop()
        } else {
            case.validate()
        })
        .map_err(|e| format!("{path}: {e}"))?;
        let mut tick = 0;
        let mut assertions = vec![];
        for (i, f) in case.frames.iter().enumerate() {
            tick += f.ticks;
            for (pointer, expected) in &f.expect {
                if !pointer.is_empty()
                    && !project.observations.keys().any(|key| {
                        pointer
                            .strip_prefix(key)
                            .is_some_and(|s| s.is_empty() || s.starts_with('/'))
                    })
                {
                    return Err(
                        format!("case {id} frame {i}: unknown observation {pointer}").into(),
                    );
                }
                assertions.push(json!({"tick":tick,"path":pointer,"expected":expected}));
            }
        }
        if assertions.is_empty() {
            return Err(format!("case {id}: no expectations").into());
        }
        checks.insert(
            id,
            json!({"ticks":tick,"frames":case.frames.len(),"assertions":assertions,
            "command":["cargo","run","--","--check",path]}),
        );
    }
    if project.host == "world" {
        let world = gw_play::world::Game::open(&root).map_err(|e| format!("{e:#}"))?;
        world.validate_pages().map_err(|e| format!("{e:#}"))?;
        for (file, hash) in world.files {
            if digests.get(&file) != Some(&hash) {
                return Err(format!("add {file} to gamewright.json sources").into());
            }
        }
    }
    Ok(json!({"project":project,"sha256":digests,"checks":checks,"models":models}))
}
pub fn command(path: &str) -> Result<()> {
    println!("{}", inspect(Path::new(path))?);
    Ok(())
}

#[test]
fn asset_preflight() {
    let glb = include_bytes!("../templates/forest/fox.glb");
    assert_eq!(model_info("fox.glb", glb).unwrap()["kind"], "skinned");
    assert_eq!(
        model_info(
            "spruce.glb",
            include_bytes!("../templates/forest/spruce.glb")
        )
        .unwrap()["kind"],
        "rigid"
    );
    let anim = include_str!("../templates/forest/fox.json");
    graph("fox.json", anim.as_bytes(), "fox.glb", glb).unwrap();
    let e = graph(
        "fox.json",
        anim.replace("trot", "missing").as_bytes(),
        "fox.glb",
        glb,
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("fox.json") && e.contains("missing"), "{e}");
    assert!(
        parse::<Value>("rules.json", b"{\n?")
            .unwrap_err()
            .to_string()
            .starts_with("rules.json:2:1:")
    );
}
