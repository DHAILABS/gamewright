mod assets;
mod bind;
mod doctor;
mod guide;
mod import;
mod model;
mod navmesh;
mod network;
mod new;
mod note;
mod physics;
mod planar;
mod project;
mod scene;
mod tiles;
mod timeline;
mod tweak;
mod web;
mod workflow;
use gamewright::{Input, Record, Run};
use serde::{Deserialize, Serialize};
use settlement::{Command, Event, Settlement, Site};
use std::{env, fs, process::ExitCode};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    version: u32,
    initial: Settlement,
    commands: Vec<Input<Command>>,
    checkpoints: Vec<u64>,
}

#[derive(Debug, PartialEq, Serialize)]
struct Sample {
    tick: u64,
    site: Site,
}

#[derive(Debug, PartialEq, Serialize)]
struct Report {
    version: u32,
    module: &'static str,
    checkpoints: Vec<Sample>,
    events: Vec<Record<Event>>,
}

fn simulate(case: &Case, split: bool) -> Result<Report, &'static str> {
    if case.version != 1 {
        return Err("unsupported scenario version");
    }
    let Some(&end) = case.checkpoints.last() else {
        return Err("no checkpoints");
    };
    if end > 100_000 || !case.checkpoints.is_sorted() {
        return Err("use ordered checkpoints through tick 100000");
    }
    if case.commands.iter().any(|i| i.tick > end) {
        return Err("command after last checkpoint");
    }
    let mut run = Run::new(case.initial.clone(), &case.commands)?;
    let mut report = Report {
        version: 1,
        module: "settlement",
        checkpoints: vec![],
        events: vec![],
    };
    let mut record = |e| report.events.push(e);
    let mut previous = 0;
    for &tick in &case.checkpoints {
        if split {
            for t in previous + 1..=tick {
                run.advance(t, &mut record)?;
            }
        } else {
            run.advance(tick, &mut record)?;
        }
        report.checkpoints.push(Sample {
            tick,
            site: run.observe(),
        });
        previous = tick;
    }
    Ok(report)
}

fn execute(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    if args == ["bind"] {
        return bind::command();
    }
    if args == ["install"] || args == ["install", "--docs"] {
        if !new::engine().join("tools/install_local.py").is_file() {
            if new::engine().join("local.json").is_file() {
                return doctor::command();
            }
            return Err("gw install needs the downloaded Gamewright folder or a checkout".into());
        }
        let py = env::var_os("GW_PYTHON")
            .unwrap_or_else(|| if cfg!(windows) { "python" } else { "python3" }.into());
        let status = std::process::Command::new(py)
            .arg("-B")
            .arg(new::engine().join("tools/install_local.py"))
            .arg(env::current_exe()?)
            .args(&args[1..])
            .status()?;
        if !status.success() {
            return Err("local install failed".into());
        }
        if let Err(e) = model::setup() {
            eprintln!("Gamewright is installed. The model builder isn't yet: {e}");
        }
        return Ok(());
    }
    if let [cmd, query @ ..] = args
        && cmd == "api"
    {
        return guide::search(query);
    }
    if let [cmd, rest @ ..] = args
        && cmd == "model"
    {
        return model::command(rest);
    }
    if workflow::matches(args) {
        return workflow::command(args);
    }
    if let [cmd, rest @ ..] = args
        && cmd == "android"
    {
        let python = env::var_os("GW_PYTHON")
            .unwrap_or_else(|| if cfg!(windows) { "python" } else { "python3" }.into());
        let status = std::process::Command::new(python)
            .arg("-B")
            .arg(new::engine().join("tools/android_package.py"))
            .args(rest)
            .status()?;
        if !status.success() {
            return Err("Android export failed".into());
        }
        return Ok(());
    }
    if let [cmd, rest @ ..] = args
        && cmd == "web"
    {
        return web::command(rest);
    }
    if args == ["doctor"] {
        return doctor::command();
    }
    if args == ["--help"] || args == ["help"] {
        println!(
            "gw install [--docs] | bind Install the local SDK or switch this project to it\ngw api [--symbols] [WORDS] [--json]   Search the offline guide or Rust signatures\ngw doctor                 Check Rust and engine paths\ngw new [--empty-3d|--top-down|--isometric|--third-person|--tower-defense|--gameplay|--windmill|--3d|--world|--web|--android] DIRECTORY  Create a standalone game\ngw project DIRECTORY      Show controls, checks and hashes\ngw run | inspect | check | cook | record | profile | export   From a project directory\ngw profile [--budget-ms N]   Measure stage draws and enforce a p95 limit\ngw record --video CASE NEW.mp4 [--fps 30]   Render a full desktop replay with audio\ngw mcp [--write]         Serve the model tools and the current world over stdio\ngw mcp --stage [--live] [--write]   Build and debug a trusted desktop game\ngw model build FILE.py    Build a 3D model from a script. gw model guide explains how\ngw inspect FILE.glb       Inspect a model\ngw import [--wind] INPUT NEW.glb   Convert art through Blender or add wind to a rigid GLB\ngw level PLAN [NEW.glb]   Compile or inspect a level\ngw index PLAN [--travel REF=STEP_MM,WADE_MM,WADE_PERMILLE] [--root DIR] [--zone ID] --out index.json   Index a scene package\ngw tweak PLAN set|remove|add|handle|list|drop ...   Edit a plan's tweak file\ngw note PLAN add|list|done|open|drop ...   Pin and list notes on a plan\ngw web MANIFEST NEW.html [--example NAME]   Export an offline browser game\ngw android MANIFEST NEW.apk [--example NAME]  Export a native Android game\ngw verify FILE.json       Check a simulation"
        );
        return Ok(());
    }
    if let [cmd, rest @ ..] = args
        && cmd == "timeline"
    {
        return timeline::command(rest);
    }
    if let [cmd, path] = args
        && cmd == "project"
    {
        return project::command(path);
    }
    if let [cmd, path] = args
        && cmd == "new"
    {
        return new::create(std::path::Path::new(path), new::Template::Arcade);
    }
    if let [cmd, flag, path] = args
        && cmd == "new"
    {
        let template = match flag.as_str() {
            "--world" => new::Template::World,
            "--3d" => new::Template::Forest,
            "--empty-3d" => new::Template::Empty,
            "--top-down" => new::Template::Top,
            "--isometric" => new::Template::Iso,
            "--third-person" => new::Template::Third,
            "--gameplay" => new::Template::Resonance,
            "--tower-defense" => new::Template::Defense,
            "--windmill" => new::Template::Windmill,
            "--web" => new::Template::Web,
            "--android" => new::Template::Android,
            _ => {
                return Err(
                    "expected gw new [--empty-3d|--top-down|--isometric|--third-person|--tower-defense|--gameplay|--windmill|--3d|--world|--web|--android] DIRECTORY".into(),
                );
            }
        };
        return new::create(std::path::Path::new(path), template);
    }
    if let [cmd, rest @ ..] = args
        && cmd == "tiles"
    {
        return tiles::command(rest);
    }
    if let [cmd, rest @ ..] = args
        && cmd == "physics2d"
    {
        return planar::command(rest);
    }
    if let [cmd, rest @ ..] = args
        && cmd == "network"
    {
        return network::command(rest);
    }
    if let [cmd, rest @ ..] = args
        && cmd == "index"
    {
        return assets::index(rest);
    }
    if let [cmd, rest @ ..] = args
        && cmd == "level"
    {
        return assets::level(rest);
    }
    if let [cmd, rest @ ..] = args
        && cmd == "tweak"
    {
        return tweak::command(rest);
    }
    if let [cmd, rest @ ..] = args
        && cmd == "note"
    {
        return note::command(rest);
    }
    if let [cmd, rest @ ..] = args
        && cmd == "import"
    {
        return import::command(rest);
    }
    if let [cmd, rest @ ..] = args
        && cmd == "bundle"
    {
        return assets::bundle(rest);
    }
    if let [cmd, rest @ ..] = args
        && cmd == "preview"
    {
        return assets::preview(rest);
    }
    if let [cmd, rest @ ..] = args
        && cmd == "assets"
    {
        return assets::command(rest);
    }
    if let [cmd, rest @ ..] = args
        && cmd == "physics"
    {
        return physics::command(rest);
    }
    if let [cmd, file, times @ ..] = args
        && cmd == "camera"
    {
        let track: gw_scene::spatial::cinematic::Track = serde_json::from_slice(&fs::read(file)?)?;
        let seq = track.compile()?;
        let frames = times
            .iter()
            .map(|s| s.parse::<u32>().map(|ms| seq.sample(ms)))
            .collect::<Result<Vec<_>, _>>()?;
        println!(
            "{}",
            serde_json::json!({"duration_ms":seq.duration(),"markers":seq.markers(),"frames":frames})
        );
        return Ok(());
    }
    if let [cmd, rest @ ..] = args
        && cmd == "scene"
    {
        return scene::command(rest);
    }
    if let [cmd, rest @ ..] = args
        && cmd == "navmesh"
    {
        return navmesh::command(rest);
    }
    if let [cmd, dir, paths @ ..] = args
        && cmd == "cook"
        && !paths.is_empty()
    {
        let mut report = std::collections::BTreeMap::new();
        for path in paths {
            let source = fs::read(path)?;
            let mut info = gw_assets::rigid::cook(dir.as_ref(), &source)
                .map_err(|msg| format!("{path}: {msg}"))?;
            // The textured form, or null for a model without textures.
            info["painted"] = gw_assets::rigid::cook_painted(dir.as_ref(), &source)
                .map_err(|msg| format!("{path}: {msg}"))?;
            report.insert(path, info);
        }
        println!("{}", serde_json::json!({"version":1,"models":report}));
        return Ok(());
    }
    let [mode, path] = args else {
        return Err(
            "usage: gw new [--3d] DIRECTORY or gw run|verify FILE.json or gw inspect FILE.glb"
                .into(),
        );
    };
    if mode == "inspect" {
        println!("{}", gw_assets::inspect_glb(&fs::read(path)?)?);
        return Ok(());
    }
    if !matches!(mode.as_str(), "run" | "verify") {
        return Err("expected run, verify or inspect".into());
    }
    let case: Case = serde_json::from_slice(&fs::read(path)?)?;
    let report = simulate(&case, false)?;
    if mode == "verify" {
        if report != simulate(&case, true)? {
            return Err("tick-by-tick and batched reports differ".into());
        }
        println!(
            "matched {} checkpoints and {} events",
            report.checkpoints.len(),
            report.events.len()
        );
    } else {
        println!("{}", serde_json::to_string_pretty(&report)?);
    }
    Ok(())
}

include!("entry.rs");

#[cfg(test)]
mod tests {
    use super::*;
    use settlement::Status;
    #[test]
    fn cottage_replay_conserves_wood_and_explains_the_wait() {
        let case: Case =
            serde_json::from_str(include_str!("../../../examples/cottage.json")).unwrap();
        let report = simulate(&case, false).unwrap();
        assert_eq!(report, simulate(&case, true).unwrap());
        assert_eq!(report.checkpoints[1].site.status, Status::NoCarriers);
        assert_eq!(report.checkpoints[2].site.delivered, 2);
        assert_eq!(report.checkpoints[3].site.status, Status::Supplied);
        assert!(
            report
                .checkpoints
                .iter()
                .all(|s| s.site.stock + s.site.delivered == 30)
        );
        assert_eq!(report.events.len(), 7);
        assert_eq!(
            report.events.last(),
            Some(&Record {
                tick: 66,
                event: Event::Supplied
            })
        );
    }
}

#[test]
fn inspect_bundled_skin_and_key_ranges() {
    let fox = gw_assets::inspect_glb(include_bytes!("../templates/forest/fox.glb")).unwrap();
    assert_eq!(fox["kind"], "skinned");
    assert_eq!(fox["joint_count"], 31);
    assert_eq!(fox["joints"][0], "Root");
    assert_eq!(
        fox["clips"],
        serde_json::json!(["idle", "walk", "trot", "run"])
    );
    let idle = &fox["animations"][0];
    assert_eq!(idle["name"], "idle");
    assert!((idle["duration_seconds"].as_f64().unwrap() - 3.6).abs() < 0.0001);
    let tree = gw_assets::inspect_glb(include_bytes!("../templates/forest/spruce.glb")).unwrap();
    assert_eq!(tree["kind"], "rigid");
    assert!(tree["nodes"].as_array().unwrap().len() > 1);
}
