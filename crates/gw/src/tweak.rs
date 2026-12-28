//! Command-line edits to a block-out plan's tweak file.
use gw_assets::blockout::{
    self, HandleValue, Step,
    tweak::{self, DropTarget, Tweak, TweakFile},
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, error::Error, path::Path};

const USAGE: &str = "expected:\n  gw tweak PLAN set PATH KEY=VALUE...\n  gw tweak PLAN remove PATH\n  gw tweak PLAN add PARENT STEP-JSON\n  gw tweak PLAN handle NAME DELTA\n  gw tweak PLAN list [--json]\n  gw tweak PLAN drop N|PATH";

pub fn command(args: &[String]) -> Result<(), Box<dyn Error>> {
    let out = run(args)?;
    if !out.is_empty() {
        print!("{out}");
    }
    Ok(())
}

fn suggested_name(plan: &str) -> String {
    let file = Path::new(plan)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("plan");
    let stem = file
        .strip_suffix(".plan.json")
        .or_else(|| file.strip_suffix(".json"))
        .unwrap_or(file);
    format!("{stem}.tweaks.json")
}

fn parse_field(arg: &str) -> Result<(String, Value), String> {
    let Some((key, raw)) = arg.split_once('=') else {
        return Err(format!("expected KEY=VALUE, got {arg:?}"));
    };
    if key.is_empty() {
        return Err(format!("empty field name in {arg:?}"));
    }
    let value =
        serde_json::from_str::<Value>(raw).unwrap_or_else(|_| Value::String(raw.to_owned()));
    Ok((key.to_owned(), value))
}

fn parse_delta(raw: &str) -> Result<HandleValue, String> {
    let trimmed = raw.trim();
    if let Some((x, z)) = trimmed.split_once(',')
        && !trimmed.starts_with('[')
    {
        let x: f64 = x
            .trim()
            .parse()
            .map_err(|_| format!("invalid delta {raw:?}: expected a number or X,Z"))?;
        let z: f64 = z
            .trim()
            .parse()
            .map_err(|_| format!("invalid delta {raw:?}: expected a number or X,Z"))?;
        if !(x.is_finite() && z.is_finite()) {
            return Err(format!("invalid delta {raw:?}: values must be finite"));
        }
        return Ok(HandleValue::Pair([x, z]));
    }
    if trimmed.starts_with('[') {
        let pair: [f64; 2] = serde_json::from_str(trimmed)
            .map_err(|_| format!("invalid delta {raw:?}: expected a number or X,Z"))?;
        if !pair.iter().all(|v| v.is_finite()) {
            return Err(format!("invalid delta {raw:?}: values must be finite"));
        }
        return Ok(HandleValue::Pair(pair));
    }
    let v: f64 = trimmed
        .parse()
        .map_err(|_| format!("invalid delta {raw:?}: expected a number or X,Z"))?;
    if !v.is_finite() {
        return Err(format!("invalid delta {raw:?}: value must be finite"));
    }
    Ok(HandleValue::Scalar(v))
}

pub(crate) fn run(args: &[String]) -> Result<String, Box<dyn Error>> {
    let [plan_arg, op, rest @ ..] = args else {
        return Err(USAGE.into());
    };
    let loaded = blockout::read(Path::new(plan_arg))?;
    let Some(tweak_path) = loaded.tweak_path.as_deref() else {
        return Err(format!(
            "{plan_arg} names no tweak file: add \"tweaks\": \"{}\" to it",
            suggested_name(plan_arg)
        )
        .into());
    };
    let file = loaded.tweaks.unwrap_or_default();
    match op.as_str() {
        "set" => {
            let [path, pairs @ ..] = rest else {
                return Err("expected gw tweak PLAN set PATH KEY=VALUE...".into());
            };
            if pairs.is_empty() {
                return Err("expected gw tweak PLAN set PATH KEY=VALUE...".into());
            }
            let mut fields = BTreeMap::new();
            for pair in pairs {
                let (k, v) = parse_field(pair)?;
                fields.insert(k, v);
            }
            let updated = tweak::set(&loaded.source, &file, path, fields)?;
            tweak::save(tweak_path, &updated)?;
            Ok(String::new())
        }
        "remove" => {
            let [path] = rest else {
                return Err("expected gw tweak PLAN remove PATH".into());
            };
            let updated = tweak::remove(&loaded.source, &file, path)?;
            tweak::save(tweak_path, &updated)?;
            Ok(String::new())
        }
        "add" => {
            let [parent, step_json] = rest else {
                return Err("expected gw tweak PLAN add PARENT STEP-JSON".into());
            };
            let step: Step =
                serde_json::from_str(step_json).map_err(|e| format!("invalid step JSON: {e}"))?;
            let (updated, id) = tweak::add(&loaded.source, &file, parent, step)?;
            tweak::save(tweak_path, &updated)?;
            Ok(format!("{id}\n"))
        }
        "handle" => {
            let [name, delta_str] = rest else {
                return Err("expected gw tweak PLAN handle NAME DELTA".into());
            };
            let delta = parse_delta(delta_str)?;
            let updated = tweak::nudge(&loaded.source, &file, name, delta)?;
            tweak::save(tweak_path, &updated)?;
            Ok(String::new())
        }
        "list" => {
            let as_json = match rest {
                [] => false,
                [flag] if flag == "--json" => true,
                _ => return Err("expected gw tweak PLAN list [--json]".into()),
            };
            let statuses = loaded.statuses;
            if as_json {
                let items: Vec<Value> = file
                    .tweaks
                    .iter()
                    .zip(&statuses)
                    .enumerate()
                    .map(|(index, (tweak, status))| {
                        json!({
                            "index": index,
                            "at": tweak.at(),
                            "kind": tweak.kind(),
                            "status": status.name(),
                            "detail": status.detail(),
                            "tweak": tweak,
                        })
                    })
                    .collect();
                let doc = json!({
                    "file": tweak_path.to_string_lossy(),
                    "tweaks": items,
                });
                Ok(format!("{}\n", serde_json::to_string_pretty(&doc)?))
            } else {
                let mut out = String::new();
                for (index, (tweak, status)) in file.tweaks.iter().zip(&statuses).enumerate() {
                    let detail = status.detail().or_else(|| match tweak {
                        Tweak::Add { add, .. } => add.id().map(str::to_owned),
                        _ => None,
                    });
                    match detail {
                        Some(d) => out.push_str(&format!(
                            "{index}  {}  {}  {}  {d}\n",
                            tweak.at(),
                            tweak.kind(),
                            status.name()
                        )),
                        None => out.push_str(&format!(
                            "{index}  {}  {}  {}\n",
                            tweak.at(),
                            tweak.kind(),
                            status.name()
                        )),
                    }
                }
                Ok(out)
            }
        }
        "drop" => {
            let [target_arg] = rest else {
                return Err("expected gw tweak PLAN drop N|PATH".into());
            };
            let target = match target_arg.parse::<usize>() {
                Ok(n) if n < file.tweaks.len() => DropTarget::Index(n),
                Ok(_) if has_path(&file, target_arg) => DropTarget::Path(target_arg),
                Ok(n) => DropTarget::Index(n),
                Err(_) => DropTarget::Path(target_arg),
            };
            let updated = tweak::drop_tweak(&loaded.source, &file, target)?;
            tweak::save(tweak_path, &updated)?;
            Ok(String::new())
        }
        _ => Err(USAGE.into()),
    }
}

fn has_path(file: &TweakFile, path: &str) -> bool {
    file.tweaks.iter().any(|t| {
        t.at() == path
            || t.added_step_path().as_deref() == Some(path)
            || matches!(t, Tweak::Delta { at, .. } if at.strip_prefix("handle/") == Some(path))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn args(xs: &[&str]) -> Vec<String> {
        xs.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn tweak_cli_set_add_handle_list_json_and_drop_end_to_end() -> Result<(), Box<dyn Error>> {
        static N: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "gw-cli-tweak-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir)?;
        let result = (|| -> Result<(), Box<dyn Error>> {
            let plain_path = dir.join("plain.plan.json");
            std::fs::write(
                &plain_path,
                r#"{"version":1,"unit":0.5,"palette":{"s":[0.5,0.5,0.5]},
                "steps":[{"op":"add","min":[0,0,0],"max":[4,1,4],"paint":"s"}]}"#,
            )?;
            let plain = plain_path.to_string_lossy().into_owned();
            let err = run(&args(&[&plain, "list"])).unwrap_err().to_string();
            assert!(
                err.contains("names no tweak file")
                    && err.contains("\"tweaks\": \"plain.tweaks.json\""),
                "{err}"
            );

            let plan_path = dir.join("site.plan.json");
            std::fs::write(
                &plan_path,
                r#"{
                  "version": 1,
                  "unit": 0.5,
                  "tweaks": "site.tweaks.json",
                  "palette": {"stone": [0.4, 0.4, 0.4]},
                  "lights": {"l1": {"colour": [1, 0.8, 0.5], "strength": 10, "reach": 8}},
                  "handles": {"R1.floor": {"label": "R1 floor", "kind": "height", "value": -4}},
                  "parts": {
                    "R1": [
                      {"op": "add", "id": "floor", "min": [0, -1, 0], "max": [8, 0, 8], "paint": "stone"},
                      {"op": "mark", "id": "room", "kind": "room", "at": [4, 0, 4]},
                      {"op": "mark", "id": "p1", "kind": "prop", "at": [2, 0, 2], "yaw": 90}
                    ]
                  },
                  "steps": [{"op": "place", "part": "R1", "at": [0, 0, 0]}]
                }"#,
            )?;
            let plan = plan_path.to_string_lossy().into_owned();

            // set mark position and light strength
            run(&args(&[&plan, "set", "R1/p1", "at=[2.5,0,3]", "snap=wall"]))?;
            run(&args(&[&plan, "set", "lights/l1", "strength=18"]))?;
            // add a new mark and capture printed id
            let added = run(&args(&[
                &plan,
                "add",
                "R1",
                r#"{"op":"mark","kind":"light:l1","at":[5,2,5]}"#,
            ]))?;
            assert_eq!(added.trim(), "edit-1");
            // nudge handle
            run(&args(&[&plan, "handle", "R1.floor", "1.5"]))?;

            // list --json reports all four tweaks with stored entries
            let json_out = run(&args(&[&plan, "list", "--json"]))?;
            let report: Value = serde_json::from_str(&json_out)?;
            assert!(
                report["file"]
                    .as_str()
                    .unwrap()
                    .ends_with("site.tweaks.json")
            );
            let list = report["tweaks"].as_array().unwrap();
            assert_eq!(list.len(), 4);
            assert_eq!(list[0]["index"], 0);
            assert_eq!(list[0]["at"], "R1/p1");
            assert_eq!(list[0]["kind"], "set");
            assert_eq!(list[0]["status"], "applied");
            assert_eq!(list[0]["tweak"]["set"]["snap"], "wall");
            assert_eq!(list[2]["kind"], "add");
            assert_eq!(list[2]["tweak"]["add"]["id"], "edit-1");
            assert_eq!(list[3]["status"], "pending");

            // plain text list has one line per tweak
            let text_out = run(&args(&[&plan, "list"]))?;
            assert_eq!(text_out.lines().count(), 4);

            // drop by index and by path
            run(&args(&[&plan, "drop", "0"]))?;
            run(&args(&[&plan, "drop", "lights/l1"]))?;
            let after: Value = serde_json::from_str(&run(&args(&[&plan, "list", "--json"]))?)?;
            assert_eq!(after["tweaks"].as_array().unwrap().len(), 2);

            // gw tweak PLAN set PATH works on cut_profile's at, yaw and through
            let cut_path = dir.join("cut.plan.json");
            std::fs::write(
                &cut_path,
                r#"{
                  "version": 1,
                  "unit": 0.5,
                  "tweaks": "cut.tweaks.json",
                  "palette": {"stone": [0.4, 0.4, 0.4]},
                  "steps": [
                    {"op": "add", "min": [0, 0, 8], "max": [20, 10, 12], "paint": "stone"},
                    {
                      "op": "cut_profile",
                      "id": "u03-arch-n",
                      "at": [10, 0, 10],
                      "yaw": 0,
                      "through": [-2, 2],
                      "profile": [[-2, 0], [2, 0], [2, 4], [0, 6], [-2, 4]],
                      "paint": "stone"
                    }
                  ]
                }"#,
            )?;
            let cut = cut_path.to_string_lossy().into_owned();
            run(&args(&[
                &cut,
                "set",
                "u03-arch-n",
                "at=[12,0,10]",
                "yaw=20",
                "through=[-3,3]",
            ]))?;
            let cut_list: Value = serde_json::from_str(&run(&args(&[&cut, "list", "--json"]))?)?;
            let entry = &cut_list["tweaks"][0];
            assert_eq!(entry["status"], "applied");
            assert_eq!(entry["tweak"]["set"]["at"], serde_json::json!([12, 0, 10]));
            assert_eq!(entry["tweak"]["set"]["yaw"], serde_json::json!(20));
            assert_eq!(entry["tweak"]["set"]["through"], serde_json::json!([-3, 3]));

            // gw tweak moves and turns an effect mark and edits effects/ID
            let fx_path = dir.join("fx.plan.json");
            std::fs::write(
                &fx_path,
                r#"{
                  "version": 1,
                  "unit": 0.5,
                  "tweaks": "fx.tweaks.json",
                  "palette": {"stone": [0.4, 0.4, 0.4]},
                  "effects": {
                    "drip": {"effect": "drip", "to": [0, -2.4, 0]}
                  },
                  "parts": {
                    "U03": [
                      {"op": "add", "min": [0, 0, 0], "max": [10, 1, 10], "paint": "stone"},
                      {"op": "mark", "id": "u03-drip-1", "kind": "effect:drip", "at": [4, 6, 4], "turn": 0, "yaw": 0}
                    ]
                  },
                  "steps": [{"op": "place", "part": "U03", "at": [0, 0, 0]}]
                }"#,
            )?;
            let fx = fx_path.to_string_lossy().into_owned();
            run(&args(&[
                &fx,
                "set",
                "U03/u03-drip-1",
                "at=[6.5,7,5]",
                "turn=1",
                "yaw=30",
            ]))?;
            run(&args(&[&fx, "set", "effects/drip", "scale=1.5"]))?;
            let loaded_fx = blockout::read(&fx_path)?;
            let built_fx = loaded_fx.plan.build()?;
            let m = &built_fx.markers[0];
            assert_eq!(m.effect(), Some("drip"));
            assert_eq!(m.position, [3.25, 3.5, 2.5]);
            assert_eq!(m.turn, 1);
            assert_eq!(m.yaw, 30.0);
            assert_eq!(loaded_fx.plan.effects["drip"].scale, 1.5);
            Ok(())
        })();
        let _ = std::fs::remove_dir_all(&dir);
        result
    }
}
