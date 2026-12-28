//! Project commands use declared cases. Only an explicit build, run, replay
//! or export executes trusted project code.
use crate::{new, project};
use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    time::Instant,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub fn matches(a: &[String]) -> bool {
    match a {
        [cmd] => matches!(
            cmd.as_str(),
            "run" | "inspect" | "check" | "record" | "profile" | "cook" | "export" | "mcp"
        ),
        [cmd, flag, ..] => {
            matches!(cmd.as_str(), "record" | "profile" | "export" | "mcp")
                || cmd == "run" && flag == "--"
        }
        _ => false,
    }
}
fn success(c: &mut Command) -> Result<()> {
    let status = c.status()?;
    if !status.success() {
        return Err(format!("{} failed with {status}", c.get_program().to_string_lossy()).into());
    }
    Ok(())
}
fn build(root: &Path) -> Result<PathBuf> {
    let data = Command::new("cargo")
        .args(["build", "--message-format=json-render-diagnostics"])
        .current_dir(root)
        .stderr(std::process::Stdio::inherit())
        .output()?;
    if !data.status.success() {
        return Err("project build failed".into());
    }
    let executables = String::from_utf8(data.stdout)?
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|r| r["target"]["kind"] == json!(["bin"]) && r["reason"] == "compiler-artifact")
        .filter_map(|r| r["executable"].as_str().map(PathBuf::from))
        .collect::<Vec<_>>();
    if executables.len() != 1 {
        return Err("expected one player executable".into());
    }
    Ok(executables[0].clone())
}
pub fn command(args: &[String]) -> Result<()> {
    let cmd = args[0].as_str();
    let root = env::current_dir()?;
    let models = if cmd == "mcp" {
        crate::model::offer()
    } else {
        None
    };
    if cmd == "mcp" && args.len() == 1 && !root.join("gamewright.json").is_file() {
        return gw_cases::mcp::serve_with(models.map(|m| m.1), Vec::new, |_, _, _| {
            Err(std::io::Error::other("open a project folder for the game tools").into())
        })
        .map_err(Into::into);
    }
    if !root.join("gamewright.json").is_file() {
        return Err(
            "run in a project folder containing gamewright.json (try gw new --world village)"
                .into(),
        );
    }
    if cmd == "inspect" {
        return project::command(".");
    }
    if cmd == "mcp" {
        if args[1..].iter().any(|s| s == "--stage" || s == "--live") {
            if !args[1..]
                .iter()
                .all(|s| matches!(s.as_str(), "--stage" | "--write" | "--live"))
            {
                return Err("usage: gw mcp --stage [--live] [--write]".into());
            }
            super::bind::ensure(&root)?;
            if project::inspect(&root)?["project"]["host"] != "stage" {
                return Err("expected a trusted desktop stage".into());
            }
            return success(
                Command::new(build(&root)?)
                    .arg("--mcp")
                    .envs(models)
                    .args(args[1..].iter().filter(|s| s.as_str() != "--stage")),
            );
        }
        if args.len() != 1 && args[1..] != ["--write"] {
            return Err("usage: gw mcp [--write]".into());
        }
        return gw_play::agent::serve(&root, args.len() == 2, models.map(|m| m.1))
            .map_err(Into::into);
    }
    super::bind::ensure(&root)?;
    let summary = project::inspect(&root)?;
    let project = &summary["project"];
    let host = project["host"].as_str().unwrap();
    let portable = matches!(host, "web" | "android");
    let name = project["name"].as_str().unwrap();
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("invalid project name".into());
    }
    if cmd == "cook" {
        let mut models = serde_json::Map::new();
        let painted = host == "world"
            && serde_json::from_slice::<Value>(&fs::read("world.json")?)?["cinema"].is_string();
        for path in summary["models"].as_object().unwrap().keys() {
            if summary["models"][path]["kind"] == "rigid" {
                models.insert(
                    path.clone(),
                    if painted {
                        gw_assets::rigid::cook_painted(&root.join(".gw/cache"), &fs::read(path)?)?
                    } else {
                        gw_assets::rigid::cook(&root.join(".gw/cache"), &fs::read(path)?)?
                    },
                );
            }
        }
        fs::create_dir_all(".gw")?;
        let report = json!({"models":models,"sha256":summary["sha256"]});
        fs::write(".gw/cook.json", serde_json::to_vec_pretty(&report)?)?;
        println!("{report}");
        return Ok(());
    }
    if cmd == "export" {
        if args.len() > 2 {
            return Err("usage: gw export [NEW_FILE]".into());
        }
        let ext = match host {
            "web" => "html",
            "android" => "apk",
            _ => "zip",
        };
        let output = args
            .get(1)
            .cloned()
            .unwrap_or_else(|| format!("{name}.{ext}"));
        if Path::new(&output).exists() {
            return Err(format!("refusing to overwrite {output}").into());
        }
        if portable {
            return success(Command::new(env::current_exe()?).args([host, "Cargo.toml", &output]));
        }
        let python = env::var_os("GW_PYTHON")
            .unwrap_or_else(|| if cfg!(windows) { "python" } else { "python3" }.into());
        return success(
            Command::new(python)
                .arg("-B")
                .arg(new::engine().join("tools/starter_package.py"))
                .arg(&root)
                .arg(root.join(output))
                .arg("--gw")
                .arg(env::current_exe()?)
                .arg("--refresh-lock")
                .arg("--render"),
        );
    }
    if cmd == "record" && args.get(1).is_some_and(|a| a == "--video") {
        if host != "stage" {
            return Err("gw record --video requires a desktop stage project".into());
        }
        let [_, _, case, output, options @ ..] = args else {
            return Err(
                "usage: gw record --video CASE NEW.mp4 [--fps 30] [--quality high|low]".into(),
            );
        };
        let route = project["cases"][case]
            .as_str()
            .ok_or_else(|| format!("unknown case {case:?}, choose from {}", project["cases"]))?;
        let path = Path::new(output);
        if path.try_exists()?
            || !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4"))
        {
            return Err("choose a new .mp4 output path".into());
        }
        return success(
            Command::new(build(&root)?)
                .args(["--capture", route, output])
                .args(options),
        );
    }
    let budget = if cmd == "profile" && args.len() == 3 && args[1] == "--budget-ms" {
        let value = args[2].parse::<f64>()?;
        if host != "stage" || !value.is_finite() || value <= 0. {
            return Err("expected a positive desktop stage budget in ms".into());
        }
        Some(value)
    } else {
        None
    };
    if budget.is_none() && args.len() > 1 && cmd != "run" && !(cmd == "record" && args.len() == 2) {
        return Err("use gw check, gw profile or gw record [NEW_DIRECTORY]".into());
    }
    if cmd == "run" && portable {
        return Err(
            "use gw export for browser or Android play, gw check to simulate locally".into(),
        );
    }
    let exe = build(&root)?;
    if cmd == "run" {
        return success(Command::new(exe).args(args.iter().skip(2)));
    }
    let capture = cmd == "record" || cmd == "profile";
    let out = if capture {
        let dir = args
            .get(1)
            .filter(|_| cmd == "record")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(".gw").join(format!(
                    "{}-{}",
                    cmd,
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap()
                        .as_millis()
                ))
            });
        if let Some(parent) = dir.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::create_dir(&dir)?;
        Some(dir)
    } else {
        None
    };
    let mut results = serde_json::Map::new();
    for (i, (case, f)) in project["cases"].as_object().unwrap().iter().enumerate() {
        let f = f.as_str().unwrap();
        let mut player = Command::new(&exe);
        player.args(["--check", f]);
        if let Some(dir) = &out {
            fs::copy(f, dir.join(format!("route-{i}.json")))?;
            if !portable {
                player.arg(dir.join(i.to_string()));
            }
        }
        let start = Instant::now();
        if cmd == "profile" && host == "stage" {
            player.env("GW_PROFILE_STAGE", "1");
        }
        let output = player.stderr(std::process::Stdio::inherit()).output()?;
        let elapsed = start.elapsed().as_micros();
        if !output.status.success() {
            println!("{}", String::from_utf8_lossy(&output.stdout));
            return Err(format!("case {case} failed").into());
        }
        let report: Value = serde_json::from_slice(&output.stdout)?;
        let report = if portable && report.get("passed").is_none() {
            portable_report(report, &summary["checks"][case])?
        } else {
            report
        };
        if report["passed"] != true {
            return Err(format!("case {case}: {report}").into());
        }
        results.insert(case.clone(), json!({"wall_us":elapsed,"report":report}));
        if host == "world" && cmd == "record" {
            success(
                Command::new(&exe)
                    .args(["--record", f])
                    .arg(out.as_ref().unwrap().join(format!("play-{i}.mp4"))),
            )?;
        }
    }
    let mut result = json!({"passed":true,"cases":results,"output":out,"project":name,"host":host});
    if cmd == "profile" && host == "stage" {
        let mut slow = Vec::new();
        let mut worst = 0.0_f64;
        for (name, case) in result["cases"].as_object().unwrap() {
            for frame in case["report"]["frames"]
                .as_array()
                .ok_or("missing stage checkpoint")?
            {
                let Some(ms) = frame["passes"]["wall_ms"]["p95"].as_f64() else {
                    if budget.is_some() {
                        return Err("rebind this project to an SDK with GPU profiling".into());
                    }
                    continue;
                };
                worst = worst.max(ms);
                if budget.is_some_and(|b| ms > b) {
                    slow.push(json!({"case":name,"tick":frame["tick"],"p95_ms":ms}));
                }
            }
        }
        result["passed"] = json!(slow.is_empty());
        result["performance"] = json!({"worst_p95_ms":worst,"budget_ms":budget,"over_budget":slow});
    }
    if let Some(dir) = out {
        fs::write(dir.join("report.json"), serde_json::to_vec_pretty(&result)?)?;
        fs::write(
            dir.join("project.json"),
            serde_json::to_vec_pretty(&project::inspect(&root)?)?,
        )?;
    }
    println!("{result}");
    if result["passed"] == false {
        return Err("stage draw budget exceeded, see report.json".into());
    }
    Ok(())
}

// Portable starters validate each checkpoint before exiting successfully,
// then print the final observation for compatibility with the export tools.
fn portable_report(state: Value, check: &Value) -> Result<Value> {
    let tick = check["ticks"].as_u64().ok_or("missing check clock")?;
    if !state.as_object().is_some_and(|s| !s.is_empty()) {
        return Err("missing portable game state".into());
    }
    for a in check["assertions"].as_array().ok_or("missing assertions")? {
        let path = a["path"].as_str().ok_or("invalid assertion path")?;
        if a["tick"] == tick && state.pointer(path) != Some(&a["expected"]) {
            return Err(format!("tick {tick}: final state does not match {path}").into());
        }
    }
    Ok(json!({"passed":true,"frames":[{"tick":tick,"state":state}]}))
}

#[test]
fn portable_routes_check_final_state() {
    let case = json!({"ticks":220,"assertions":[{"tick":0,"path":"/lit","expected":0},
                                             {"tick":220,"path":"/lit","expected":3}]});
    let report = portable_report(json!({"lit":3,"complete":true}), &case).unwrap();
    assert_eq!(report["frames"][0]["state"]["lit"], 3);
    for bad in [
        json!({"lit":2}),
        Value::Null,
        json!({}),
        json!({"complete":true}),
    ] {
        assert!(portable_report(bad, &case).is_err());
    }
}
