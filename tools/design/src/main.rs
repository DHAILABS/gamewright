#![forbid(unsafe_code)]
mod model;
mod place;
mod ui;
mod world;
use anyhow::{Context, Result, bail};
use std::{env, path::PathBuf, process::Command};
use world::WorldHost;

fn demo() -> Result<PathBuf> {
    let data = env::var_os("XDG_DATA_HOME")
        .or_else(|| env::var_os("LOCALAPPDATA"))
        .map(PathBuf::from)
        .or_else(|| env::home_dir().map(|p| p.join(".local/share")))
        .context("Use --world DIR")?;
    let root = data.join("gamewright/design/signal-house");
    if !root.exists() {
        world::sample(&root)?
    }
    Ok(root)
}

const HELP: &str = "Gamewright Design Mode

  gw-design                         Open the current world or the sample
  gw-design --new DIR               Create and edit the Signal House sample
  gw-design --world DIR             Edit a Gamewright world
  gw-design --zone FILE             Edit a portable zone
  gw-design --new-zone FILE         Start a zone with a spawn and a beacon
  gw-design --export-zone DIR FILE  Export a world layout to a new zone
  gw-design --live [DIR|FILE]       Play and design together
  gw-design --changes PATH [--since N]   Print the agent report
  gw-design --watch PATH [--since N]     Stream agent reports
  gw-design --validate PATH         Validate the graph and runtime bindings
  gw-design --test DIR CASE         Replay a named world route
  gw-design --art DIR [--changes|--watch|--validate]   Review artwork
  gw-design --adapter PROGRAM [ARGS...]  Launch a trusted game adapter
  gw-design --place FILE [--names NAMES.json] [--travel REF=STEP_MM,WADE_MM,WADE_PERMILLE]  View a level plan or GLB in 3D
  gw-design --stdio                 Connect to a game over standard I/O";
fn main() -> Result<()> {
    let mut args: Vec<_> = env::args().skip(1).collect();
    if args.first().is_some_and(|s| s == "--place") {
        let editor = place_editor(&mut args)?;
        let [_, path, rest @ ..] = args.as_slice() else {
            bail!("{HELP}");
        };
        return place_only(editor, path.as_ref(), rest);
    }
    let root = match args.as_slice() {
        [s] if s == "--help" || s == "-h" => {
            println!("{HELP}");
            return Ok(());
        }
        [s, path] if s == "--new-zone" => {
            world::write_zone(path.as_ref(), None)?;
            path.into()
        }
        [s, path] if s == "--zone" => {
            anyhow::ensure!(std::path::Path::new(path).is_file(), "Choose a zone file");
            path.into()
        }
        [s, dir, path] if s == "--export-zone" => {
            return world::write_zone(path.as_ref(), Some(dir.as_ref()));
        }
        [s, path, rest @ ..] if s == "--art" => {
            return gw_design_review::art::browse(path.as_ref(), rest);
        }
        [s, program, args @ ..] if s == "--adapter" => {
            let status = std::process::Command::new(program)
                .args(args)
                .env("GW_DESIGN_EDITOR", env::current_exe()?)
                .status()
                .with_context(|| format!("Starting adapter {program}"))?;
            anyhow::ensure!(status.success(), "Adapter exited with {status}");
            return Ok(());
        }
        [s] if s == "--walk-stdin" => return world::walk(),
        [s] if s == "--stdio" => return ui::run(),
        [s] if s == "--live" => return world::live(&demo()?),
        [s, path] if s == "--live" => return world::live(path.as_ref()),
        [s, path] if s == "--validate" => {
            match world::validate(path.as_ref()) {
                Ok(report) => println!("{report}"),
                Err(e) => {
                    println!(
                        "{}",
                        serde_json::json!({"valid":false,"error":format!("{e:#}")})
                    );
                    return Err(e);
                }
            }
            return Ok(());
        }
        [s, path, case] if s == "--test" => return world::test(path.as_ref(), case),
        [s, path, rest @ ..] if s == "--changes" || s == "--watch" => {
            let since = match rest {
                [] => 0,
                [flag, v] if flag == "--since" => v.parse()?,
                _ => bail!("Use --changes DIR [--since N]"),
            };
            if s == "--watch" {
                return world::watch(path.as_ref(), since);
            }
            println!(
                "{}",
                serde_json::to_string_pretty(&world::changes(path.as_ref(), since)?)?
            );
            return Ok(());
        }
        [s, path] if s == "--world" => PathBuf::from(path),
        [s, path] if s == "--new" => {
            let root = PathBuf::from(path);
            anyhow::ensure!(!root.exists(), "Choose a new directory");
            world::sample(&root)?;
            root
        }
        [] if std::path::Path::new("world.json").is_file() => env::current_dir()?,
        [] => demo()?,
        _ => bail!("{HELP}"),
    };
    // Let the editor show its opening screen while this process reads the
    // world, catalog and zone preview for the first request.
    let mut host = None;
    gw_design_link::launch(env::current_exe()?, |req| {
        match host.get_or_insert_with(|| WorldHost::open(&root)) {
            Ok(host) => host.handle(req),
            Err(e) => gw_design_link::Reply::Error(format!("{e:#}")),
        }
    })?;
    Ok(())
}

fn place_editor(args: &mut Vec<String>) -> Result<Command> {
    let mut editor = Command::new(env::current_exe()?);
    // The place loader runs in the --stdio process, including on reload.
    if let Some(binding) =
        gw_assets::zone_ground::TravelBinding::take(args).map_err(anyhow::Error::msg)?
    {
        let p = binding.parameters;
        editor.env(
            "GW_TRAVEL",
            format!(
                "{}={},{},{}",
                binding.id, p.step_mm, p.wade_mm, p.wade_permille
            ),
        );
    }
    Ok(editor)
}

/// Show one place file without a game, as a project with one record naming it.
fn place_only(editor: Command, file: &std::path::Path, rest: &[String]) -> Result<()> {
    use gw_design_link::*;
    use serde_json::json;
    use std::collections::BTreeMap;
    let names: BTreeMap<String, String> = match rest {
        [] => BTreeMap::new(),
        [flag, path] if flag == "--names" => serde_json::from_slice(&std::fs::read(path)?)
            .with_context(|| format!("{path}: give a JSON object of room ids to names"))?,
        _ => bail!("{HELP}"),
    };
    let path = file
        .canonicalize()
        .with_context(|| format!("Cannot open {}", file.display()))?;
    let shown = path.display().to_string();
    let title = path
        .file_name()
        .map_or(shown.clone(), |n| n.to_string_lossy().into_owned());
    let kind = Kind {
        collection: Some(Collection {
            title: "Places".into(),
            singular: "Place".into(),
            placement: None,
            sections: vec![("Place".into(), vec!["Name".into(), "File".into()])],
        }),
        fields: BTreeMap::from([
            ("Name".into(), Field::Display),
            ("File".into(), Field::Display),
        ]),
        spatial_only: false,
        accepts: vec![],
        defaults: None,
    };
    let part = Part {
        kind: "place-file".into(),
        values: BTreeMap::from([("Name".into(), json!(title)), ("File".into(), json!(shown))]),
        needs: vec![],
    };
    let project = Project {
        progression: None,
        art: Art::default(),
        title: title.clone(),
        source: shown.clone(),
        revision: "1".into(),
        focus: "place".into(),
        can_pick: false,
        proposals: true,
        zone: false,
        files: false,
        walk: false,
        kinds: BTreeMap::from([("place-file".into(), kind)]),
        parts: BTreeMap::from([("place".into(), part)]),
        fixed: vec!["place".into()],
        cases: vec![],
        flags: vec![],
        versions: vec![],
        places: vec![Place {
            record: "place".into(),
            path: shown,
            names,
        }],
    };
    gw_design_link::launch_command(editor, |req| match req {
        Request::Open => Reply::Project(Box::new(project.clone())),
        _ => Reply::Error("This place opens read only.".into()),
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn place_flag_reaches_child_loader() -> Result<()> {
        // Run the loader in a fresh process, just as --stdio does. No window
        // or renderer is needed to check the actual loaded terrain.
        if let Some(plan) = env::var_os("GW_TEST_CHILD_PLAN") {
            let model =
                world_viewer::desktop::level::read_with_progress(plan.as_ref(), true, None)?;
            let travel = model.level.terrain.as_ref().unwrap().travel;
            assert_eq!(
                (travel.step_mm, travel.wade_mm, travel.wade_permille),
                (1520, 640, 475)
            );
            return Ok(());
        }
        let plan = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../crates/assets/tests/data/walk-agreement/walk.plan.json"
        );
        let mut args = [
            "--place",
            plan,
            "--names",
            "names.json",
            "--travel",
            "walk-test=1520,640,475",
        ]
        .map(String::from)
        .to_vec();
        let mut editor = place_editor(&mut args)?;
        assert_eq!(args, ["--place", plan, "--names", "names.json"]);
        let status = editor
            .env("GW_TEST_CHILD_PLAN", plan)
            .args(["--exact", "tests::place_flag_reaches_child_loader"])
            .status()?;
        assert!(status.success());
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn editor_finds_checkout_xlibs_from_another_directory() -> Result<()> {
        use std::{fs, os::unix::fs::PermissionsExt};
        let root = tempfile::tempdir()?;
        let libs = root.path().join("target/xlibs/usr/lib/x86_64-linux-gnu");
        fs::create_dir_all(&libs)?;
        fs::write(libs.join("libxkbcommon-x11.so.0"), "")?;
        let editor = root.path().join("tools/design/target/release/gw-design");
        fs::create_dir_all(editor.parent().unwrap())?;
        fs::write(
            &editor,
            "#!/bin/sh\nprintf %s \"$LD_LIBRARY_PATH\" > paths\n",
        )?;
        fs::set_permissions(&editor, fs::Permissions::from_mode(0o755))?;
        let outside = tempfile::tempdir()?;
        let mut cmd = Command::new(editor);
        cmd.current_dir(outside.path())
            .env("LD_LIBRARY_PATH", "/already-set");
        gw_design_link::launch_command(cmd, |_| unreachable!())?;
        let paths = fs::read_to_string(outside.path().join("paths"))?;
        assert_eq!(
            env::split_paths(&paths).collect::<Vec<_>>(),
            [PathBuf::from("/already-set"), libs]
        );
        Ok(())
    }
}
