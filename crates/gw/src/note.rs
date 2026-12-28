//! Command-line management of a block-out plan's companion notes file.
use gw_assets::blockout::{
    self,
    notes::{self, Filter, Note, NoteState, Target},
};
use serde::Deserialize;
use std::{error::Error, path::Path};

const USAGE: &str = "expected:\n  gw note PLAN add (--at X,Y,Z | --on PATH) [--by NAME] [--picture FILE] TEXT\n  gw note PLAN add --from FILE.jsonl [--by NAME]\n  gw note PLAN list [--json] [--state open|done] [--room ID]\n  gw note PLAN done ID\n  gw note PLAN open ID\n  gw note PLAN drop ID";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BatchLine {
    at: Option<[f32; 3]>,
    on: Option<String>,
    text: String,
    by: Option<String>,
    picture: Option<String>,
}

struct ParsedLine {
    line_no: usize,
    target: Target,
    text: String,
    by: String,
    picture: Option<String>,
}

fn parse_batch(path: &Path, default_by: &str) -> Result<Vec<ParsedLine>, String> {
    let raw = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut parsed = vec![];
    let mut errors = vec![];
    for (idx, line) in raw.lines().enumerate() {
        let line_no = idx + 1;
        if line.trim().is_empty() {
            continue;
        }
        let item: BatchLine = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => {
                errors.push(format!("{}:{line_no}: {e}", path.display()));
                continue;
            }
        };
        let target = match (item.at, item.on) {
            (Some(pos), None) => {
                if !pos.iter().all(|v| v.is_finite()) {
                    errors.push(format!(
                        "{}:{line_no}: `at` must be three finite numbers",
                        path.display()
                    ));
                    continue;
                }
                Target::At(pos)
            }
            (None, Some(path_str)) => Target::On(path_str),
            (Some(_), Some(_)) => {
                errors.push(format!(
                    "{}:{line_no}: give either `at` or `on`, not both",
                    path.display()
                ));
                continue;
            }
            (None, None) => {
                errors.push(format!(
                    "{}:{line_no}: expected `at` or `on`",
                    path.display()
                ));
                continue;
            }
        };
        if item.text.trim().is_empty() {
            errors.push(format!(
                "{}:{line_no}: note text must not be empty",
                path.display()
            ));
            continue;
        }
        let by = item.by.unwrap_or_else(|| default_by.to_owned());
        if by.trim().is_empty() {
            errors.push(format!(
                "{}:{line_no}: note author must not be empty",
                path.display()
            ));
            continue;
        }
        if let Some(ref pic) = item.picture
            && pic.trim().is_empty()
        {
            errors.push(format!(
                "{}:{line_no}: picture path must not be empty",
                path.display()
            ));
            continue;
        }
        parsed.push(ParsedLine {
            line_no,
            target,
            text: item.text,
            by,
            picture: item.picture,
        });
    }
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    Ok(parsed)
}

pub fn command(args: &[String]) -> Result<(), Box<dyn Error>> {
    let out = run(args)?;
    if !out.is_empty() {
        print!("{out}");
    }
    Ok(())
}

fn parse_point(raw: &str) -> Result<[f32; 3], String> {
    let parts: Vec<f32> = raw
        .split(',')
        .map(|s| s.trim().parse::<f32>())
        .collect::<Result<_, _>>()
        .map_err(|_| format!("invalid --at {raw:?}: expected X,Y,Z in metres"))?;
    let [x, y, z] = parts.as_slice() else {
        return Err(format!("invalid --at {raw:?}: expected X,Y,Z in metres"));
    };
    if !(*x).is_finite() || !(*y).is_finite() || !(*z).is_finite() {
        return Err(format!("invalid --at {raw:?}: values must be finite"));
    }
    Ok([*x, *y, *z])
}

fn parse_state(raw: &str) -> Result<NoteState, String> {
    match raw {
        "open" => Ok(NoteState::Open),
        "done" => Ok(NoteState::Done),
        _ => Err(format!("invalid --state {raw:?}: expected open or done")),
    }
}

fn format_line(note: &Note) -> String {
    let room = note.room.as_deref().unwrap_or("-");
    let quoted = serde_json::to_string(&note.text).unwrap_or_else(|_| format!("{:?}", note.text));
    let mut line = format!(
        "{}  {}  {}  {}  {}  at {:.1},{:.1},{:.1}",
        note.id,
        note.state.as_str(),
        room,
        note.by,
        quoted,
        note.at[0],
        note.at[1],
        note.at[2],
    );
    if let Some(on) = &note.on {
        line.push_str(&format!("  on {on}"));
    }
    if let Some(pic) = &note.picture {
        line.push_str(&format!("  picture {pic}"));
    }
    line
}

pub(crate) fn run(args: &[String]) -> Result<String, Box<dyn Error>> {
    let [plan_arg, op, rest @ ..] = args else {
        return Err(USAGE.into());
    };
    let plan_path = Path::new(plan_arg);
    let loaded = blockout::read(plan_path)?;
    let notes_path = notes::file_path(plan_path, &loaded.plan)?;
    let file = notes::read(&notes_path)?;
    match op.as_str() {
        "add" => {
            let mut from: Option<String> = None;
            let mut at: Option<[f32; 3]> = None;
            let mut on: Option<String> = None;
            let mut by: Option<String> = None;
            let mut picture: Option<String> = None;
            let mut texts: Vec<String> = vec![];
            let mut iter = rest.iter();
            while let Some(arg) = iter.next() {
                match arg.as_str() {
                    "--from" => {
                        let v = iter.next().ok_or("--from needs a JSONL file path")?;
                        from = Some(v.clone());
                    }
                    "--at" => {
                        let v = iter.next().ok_or("--at needs X,Y,Z")?;
                        at = Some(parse_point(v)?);
                    }
                    "--on" => {
                        let v = iter.next().ok_or("--on needs a tweak path or room id")?;
                        on = Some(v.clone());
                    }
                    "--by" => {
                        let v = iter.next().ok_or("--by needs a name")?;
                        by = Some(v.clone());
                    }
                    "--picture" => {
                        let v = iter.next().ok_or("--picture needs a file path")?;
                        picture = Some(v.clone());
                    }
                    "--" => {
                        texts.extend(iter.cloned());
                        break;
                    }
                    flag if flag.starts_with('-') => {
                        return Err(format!("unknown option {flag:?}\n{USAGE}").into());
                    }
                    _ => texts.push(arg.clone()),
                }
            }
            if let Some(from_arg) = from {
                if at.is_some() || on.is_some() || picture.is_some() || !texts.is_empty() {
                    return Err(
                        "--from cannot be combined with --at, --on, --picture or TEXT".into(),
                    );
                }
                let default_by = by.unwrap_or_else(notes::default_author);
                let entries = parse_batch(Path::new(&from_arg), &default_by)?;
                if entries.is_empty() {
                    return Ok(String::new());
                }
                let needs_level = entries.iter().any(|e| matches!(e.target, Target::On(_)));
                let level = if needs_level {
                    Some(loaded.plan.build()?)
                } else {
                    None
                };
                let rooms = blockout::rooms(&loaded.plan);
                let mut updated = file;
                let mut added_ids = Vec::with_capacity(entries.len());
                let mut errors = vec![];
                for entry in entries {
                    match notes::add_with_level(
                        &updated,
                        level.as_ref(),
                        &rooms,
                        entry.target,
                        entry.text,
                        entry.by,
                        entry.picture,
                    ) {
                        Ok((next_file, note)) => {
                            updated = next_file;
                            added_ids.push(note.id);
                        }
                        Err(e) => {
                            errors.push(format!("{from_arg}:{}: {e}", entry.line_no));
                        }
                    }
                }
                if !errors.is_empty() {
                    return Err(errors.join("\n").into());
                }
                notes::save(&notes_path, &updated)?;
                let mut out = String::new();
                for id in added_ids {
                    out.push_str(&id);
                    out.push('\n');
                }
                return Ok(out);
            }
            let target = match (at, on) {
                (Some(p), None) => Target::At(p),
                (None, Some(path)) => Target::On(path),
                (Some(_), Some(_)) => {
                    return Err("give either --at or --on, not both".into());
                }
                (None, None) => {
                    return Err("expected --at X,Y,Z, --on PATH, or --from FILE.jsonl".into());
                }
            };
            let [text] = texts.as_slice() else {
                return Err("expected a single TEXT argument (quote multi-word text)".into());
            };
            let level = match &target {
                Target::On(_) => Some(loaded.plan.build()?),
                Target::At(_) => None,
            };
            let rooms = blockout::rooms(&loaded.plan);
            let author = by.unwrap_or_else(notes::default_author);
            let (updated, note) = notes::add_with_level(
                &file,
                level.as_ref(),
                &rooms,
                target,
                text.clone(),
                author,
                picture,
            )?;
            notes::save(&notes_path, &updated)?;
            Ok(format!("{}\n", note.id))
        }
        "list" => {
            let mut as_json = false;
            let mut state: Option<NoteState> = None;
            let mut room: Option<String> = None;
            let mut iter = rest.iter();
            while let Some(arg) = iter.next() {
                match arg.as_str() {
                    "--json" => as_json = true,
                    "--state" => {
                        let v = iter.next().ok_or("--state needs open or done")?;
                        state = Some(parse_state(v)?);
                    }
                    "--room" => {
                        let v = iter.next().ok_or("--room needs a room id")?;
                        room = Some(v.clone());
                    }
                    other => {
                        return Err(format!(
                            "unexpected argument {other:?}; expected gw note PLAN list [--json] [--state open|done] [--room ID]"
                        )
                        .into());
                    }
                }
            }
            let items = notes::list(
                &file,
                Filter {
                    state,
                    room: room.as_deref(),
                },
            );
            if as_json {
                Ok(format!("{}\n", serde_json::to_string_pretty(&items)?))
            } else {
                let mut out = String::new();
                for note in items {
                    out.push_str(&format_line(note));
                    out.push('\n');
                }
                Ok(out)
            }
        }
        "done" => {
            let [id] = rest else {
                return Err("expected gw note PLAN done ID".into());
            };
            let updated = notes::set_state(&file, id, NoteState::Done)?;
            notes::save(&notes_path, &updated)?;
            Ok(String::new())
        }
        "open" => {
            let [id] = rest else {
                return Err("expected gw note PLAN open ID".into());
            };
            let updated = notes::set_state(&file, id, NoteState::Open)?;
            notes::save(&notes_path, &updated)?;
            Ok(String::new())
        }
        "drop" => {
            let [id] = rest else {
                return Err("expected gw note PLAN drop ID".into());
            };
            let updated = notes::drop_note(&file, id)?;
            notes::save(&notes_path, &updated)?;
            Ok(String::new())
        }
        _ => Err(USAGE.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn args(xs: &[&str]) -> Vec<String> {
        xs.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn note_cli_add_list_done_open_drop_end_to_end() -> Result<(), Box<dyn Error>> {
        static N: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "gw-cli-note-{}-{}",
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
            assert_eq!(
                err,
                r#"the plan names no notes file; add "notes": "plain.notes.json" beside "tweaks""#
            );

            let plan_path = dir.join("site.plan.json");
            std::fs::write(
                &plan_path,
                r#"{
                  "version": 1,
                  "unit": 0.5,
                  "notes": "site.notes.json",
                  "palette": {"stone": [0.4, 0.4, 0.4]},
                  "parts": {
                    "U03": [
                      {"op": "add", "min": [0, -1, 0], "max": [20, 0, 20], "paint": "stone"},
                      {"op": "add", "min": [0, 0, 0], "max": [20, 8, 1], "paint": "stone"},
                      {"op": "mark", "id": "room-1", "kind": "room", "at": [10, 0, 10]},
                      {"op": "mark", "id": "boulder-1", "kind": "prop", "at": [8, 0, 12]}
                    ]
                  },
                  "steps": [{"op": "place", "part": "U03", "at": [0, 0, 0]}]
                }"#,
            )?;
            let plan = plan_path.to_string_lossy().into_owned();

            // Missing file reads as empty list.
            assert_eq!(run(&args(&[&plan, "list"]))?, "");
            assert_eq!(run(&args(&[&plan, "list", "--json"]))?.trim(), "[]");

            let id1 = run(&args(&[
                &plan,
                "add",
                "--on",
                "U03/boulder-1",
                "--by",
                "critic",
                "--picture",
                "tour/U03-1.png",
                "boulder blocks doorway",
            ]))?;
            assert_eq!(id1.trim(), "n-1");

            let id2 = run(&args(&[
                &plan,
                "add",
                "--at",
                "2.5,0.0,3.5",
                "--by",
                "critic",
                "dim corner",
            ]))?;
            assert_eq!(id2.trim(), "n-2");

            run(&args(&[&plan, "done", "n-2"]))?;
            let open_json: Value =
                serde_json::from_str(&run(&args(&[&plan, "list", "--json", "--state", "open"]))?)?;
            assert_eq!(open_json.as_array().unwrap().len(), 1);
            assert_eq!(open_json[0]["id"], "n-1");
            assert_eq!(open_json[0]["room"], "U03");

            let text = run(&args(&[&plan, "list", "--room", "U03"]))?;
            assert_eq!(text.lines().count(), 2);
            assert!(text.contains("on U03/boulder-1"));
            assert!(text.contains("picture tour/U03-1.png"));

            run(&args(&[&plan, "open", "n-2"]))?;
            run(&args(&[&plan, "drop", "n-1"]))?;
            let id3 = run(&args(&[&plan, "add", "--on", "U03", "overall scale"]))?;
            assert_eq!(id3.trim(), "n-3");
            Ok(())
        })();
        let _ = std::fs::remove_dir_all(&dir);
        result
    }

    #[test]
    fn note_cli_from_batch_validation_and_author_precedence() -> Result<(), Box<dyn Error>> {
        static N: AtomicU64 = AtomicU64::new(100);
        let dir = std::env::temp_dir().join(format!(
            "gw-cli-note-batch-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir)?;
        let result = (|| -> Result<(), Box<dyn Error>> {
            let plan_path = dir.join("site.plan.json");
            std::fs::write(
                &plan_path,
                r#"{
                  "version": 1,
                  "unit": 0.5,
                  "notes": "site.notes.json",
                  "palette": {"stone": [0.4, 0.4, 0.4]},
                  "parts": {
                    "U03": [
                      {"op": "add", "min": [0, -1, 0], "max": [20, 0, 20], "paint": "stone"},
                      {"op": "add", "min": [0, 0, 0], "max": [20, 8, 1], "paint": "stone"},
                      {"op": "mark", "id": "room-1", "kind": "room", "at": [10, 0, 10]},
                      {"op": "mark", "id": "boulder-1", "kind": "prop", "at": [8, 0, 12]}
                    ]
                  },
                  "steps": [{"op": "place", "part": "U03", "at": [0, 0, 0]}]
                }"#,
            )?;
            let plan = plan_path.to_string_lossy().into_owned();
            let notes_path = dir.join("site.notes.json");

            // Bad batch: line 2 has an unknown field, line 4 has both `at` and `on`.
            let bad_path = dir.join("bad.jsonl");
            std::fs::write(
                &bad_path,
                concat!(
                    "{\"at\": [2.0, 0.0, 2.0], \"text\": \"ok\"}\n",
                    "{\"at\": [2.0, 0.0, 2.0], \"text\": \"bad\", \"extra\": 1}\n",
                    "\n",
                    "{\"at\": [2.0, 0.0, 2.0], \"on\": \"U03\", \"text\": \"both\"}\n",
                ),
            )?;
            let bad = bad_path.to_string_lossy().into_owned();
            let err = run(&args(&[&plan, "add", "--from", &bad, "--by", "critic"]))
                .unwrap_err()
                .to_string();
            assert!(err.contains(":2:"), "should name line 2: {err}");
            assert!(err.contains(":4:"), "should name line 4: {err}");
            assert!(!notes_path.exists(), "must add nothing on bad batch");

            // Semantic error on line 2 (unknown `on` target) also adds nothing.
            let bad_on_path = dir.join("bad_on.jsonl");
            std::fs::write(
                &bad_on_path,
                concat!(
                    "{\"at\": [2.0, 0.0, 2.0], \"text\": \"ok\"}\n",
                    "{\"on\": \"U03/missing\", \"text\": \"nope\"}\n",
                ),
            )?;
            let bad_on = bad_on_path.to_string_lossy().into_owned();
            let err = run(&args(&[&plan, "add", "--from", &bad_on]))
                .unwrap_err()
                .to_string();
            assert!(err.contains(":2:"), "should name line 2: {err}");
            assert!(!notes_path.exists(), "must add nothing when an `on` fails");

            // Good three-line batch with blank lines, `--by` default and per-line `by`.
            let good_path = dir.join("good.jsonl");
            std::fs::write(
                &good_path,
                concat!(
                    "{\"at\": [2.0, 0.0, 2.0], \"text\": \"first note\"}\n",
                    "\n",
                    "{\"on\": \"U03/boulder-1\", \"text\": \"second note\", \"by\": \"alice\", \"picture\": \"tour/U03-1.png\"}\n",
                    "{\"on\": \"U03\", \"text\": \"third note\"}\n",
                ),
            )?;
            let good = good_path.to_string_lossy().into_owned();
            let out = run(&args(&[&plan, "add", "--from", &good, "--by", "critic"]))?;
            assert_eq!(out, "n-1\nn-2\nn-3\n");

            let listed: Value = serde_json::from_str(&run(&args(&[&plan, "list", "--json"]))?)?;
            let arr = listed.as_array().unwrap();
            assert_eq!(arr.len(), 3);
            assert_eq!(arr[0]["by"], "critic");
            assert_eq!(arr[0]["room"], "U03");
            assert_eq!(arr[1]["by"], "alice");
            assert_eq!(arr[1]["on"], "U03/boulder-1");
            assert_eq!(arr[1]["picture"], "tour/U03-1.png");
            assert_eq!(arr[2]["by"], "critic");
            assert_eq!(arr[2]["on"], "U03");
            Ok(())
        })();
        let _ = std::fs::remove_dir_all(&dir);
        result
    }
}
