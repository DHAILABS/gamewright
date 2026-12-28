//! Machine-readable scene inspection and non-destructive instance edits.
mod merge;
use gw_scene::graph::{Override, Scene, Transform};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{error::Error, fs};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
fn parse(document: &Value) -> Result<Scene<Value>> {
    let scene: Scene<Value> =
        serde_json::from_value(document.get("graph").unwrap_or(document).clone())?;
    scene.resolve()?;
    Ok(scene)
}
fn set_local(document: &mut Value, path: &str, local: Transform) -> Result<()> {
    if !local.valid() {
        return Err("invalid local transform".into());
    }
    let mut scene = parse(document)?;
    let (instance, relative) = path
        .split_once('/')
        .map_or((path, None), |(i, p)| (i, Some(p)));
    let root = scene
        .instances
        .iter_mut()
        .find(|i| i.id == instance)
        .ok_or_else(|| format!("unknown instance {instance}"))?;
    if let Some(node) = relative {
        root.overrides
            .entry(node.to_owned())
            .or_insert(Override {
                local: None,
                component: None,
            })
            .local = Some(local);
    } else {
        root.local = local
    }
    scene.resolve()?;
    let target = if document.get("graph").is_some() {
        &mut document["graph"]
    } else {
        document
    };
    // Keep unrelated components, explicit nulls and instance defaults as authored.
    let original = target["instances"]
        .as_array_mut()
        .ok_or("missing instances")?
        .iter_mut()
        .find(|i| i["id"] == instance)
        .ok_or("instance missing")?;
    let destination = if let Some(n) = relative {
        &mut original["overrides"][n]["local"]
    } else {
        &mut original["local"]
    };
    *destination = serde_json::to_value(local)?;
    Ok(())
}
pub fn command(args: &[String]) -> Result<()> {
    let [mode, file, rest @ ..] = args else {
        return Err(
            "expected scene inspect FILE, set-local FILE PATH TRANSFORM_JSON, diff BEFORE AFTER or merge BASE LEFT RIGHT".into(),
        );
    };
    let bytes = fs::read(file)?;
    let mut doc: Value = serde_json::from_slice(&bytes)?;
    match (mode.as_str(), rest) {
        ("merge", [left, right]) => {
            let read = |p: &str| -> Result<Value> { Ok(serde_json::from_slice(&fs::read(p)?)?) };
            let out = merge::merge(doc, read(left)?, read(right)?)?;
            println!("{}", serde_json::to_string_pretty(&out)?);
        }
        ("diff", [after]) => {
            let out = merge::diff(doc, serde_json::from_slice(&fs::read(after)?)?)?;
            println!("{}", serde_json::to_string_pretty(&out)?);
        }
        ("inspect", []) => {
            let scene = parse(&doc)?;
            let entities = scene.resolve()?;
            let roots = scene
                .instances
                .iter()
                .map(|i| json!({"path":i.id,"prefab":i.prefab,"world":i.local}))
                .collect::<Vec<_>>();
            println!(
                "{}",
                json!({"version":1,"sha256":format!("{:x}",Sha256::digest(bytes)),"instances":roots,"entities":entities})
            );
        }
        ("set-local", [path, local]) => {
            set_local(&mut doc, path, serde_json::from_str(local)?)?;
            println!("{}", serde_json::to_string_pretty(&doc)?);
        }
        _ => {
            return Err(
                "expected scene inspect FILE, set-local FILE PATH TRANSFORM_JSON, diff BEFORE AFTER or merge BASE LEFT RIGHT".into(),
            );
        }
    }
    Ok(())
}
#[test]
fn instance_edits_do_not_rewrite_other_components() -> Result<()> {
    let mut doc: Value = serde_json::from_str(include_str!("../../../games/room/instances.json"))?;
    let old = doc.clone();
    let shift: Transform = serde_json::from_value(json!({"position":[1.,0.,0.]}))?;
    assert!(set_local(&mut doc, "east/missing", shift).is_err());
    assert_eq!(doc, old);
    set_local(&mut doc, "east/frame", shift)?;
    assert_eq!(doc["graph"]["instances"][0], old["graph"]["instances"][0]);
    assert_eq!(doc["graph"]["prefabs"], old["graph"]["prefabs"]);
    let scene = parse(&doc)?;
    let nodes = scene.resolve()?;
    let gate = nodes.iter().find(|n| n.path == "east/frame/gate").unwrap();
    assert_eq!(gate.world.position.z, -1.5);
    assert!(gate.component_override && !gate.local_override);
    assert_eq!(gate.component.unwrap()["width"], 5);
    Ok(())
}
