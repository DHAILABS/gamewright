//! Query recorded observations without starting the game or a GPU.
use serde::Deserialize;
use serde_json::{Value, json};
use std::{fs, io::BufReader};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Tape {
    version: u32,
    title: String,
    hz: u32,
    initial: Value,
    entries: Vec<Entry>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    input: Event,
    expected: Value,
}
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Event {
    Tick(Value),
    Action(Value),
}

impl Tape {
    fn trace(&self, path: &str, start: u64, end: u64) -> Result<Value> {
        if self.version != 1
            || self.hz == 0
            || self.entries.len() > 100_000
            || start > end
            || !gw_cases::pointer(path)
        {
            return Err("invalid tape, tick interval or JSON Pointer".into());
        }
        let mut tick = 0;
        let mut changes = vec![];
        let mut previous = self.initial.pointer(path);
        let mut found = previous.is_some();
        if start == 0 {
            changes
                .push(json!({"tick":0,"index":null,"value":previous,"missing":previous.is_none()}));
        }
        for (index, e) in self.entries.iter().enumerate() {
            let (kind, input) = match &e.input {
                Event::Tick(data) => {
                    tick += 1;
                    ("tick", data)
                }
                Event::Action(data) => ("action", data),
            };
            let value = e.expected.pointer(path);
            found |= value.is_some();
            if (start..=end).contains(&tick) && (value != previous || changes.is_empty()) {
                changes.push(json!({"tick":tick,"index":index,"kind":kind,"input":input,"value":value,"missing":value.is_none()}));
            }
            previous = value;
        }
        if start > tick {
            return Err(format!("recording ends at tick {tick}").into());
        }
        if !found {
            return Err(format!("no observations at {path}").into());
        }
        Ok(
            json!({"version":1,"title":self.title,"hz":self.hz,"ticks":tick,"path":path,"changes":changes}),
        )
    }
}
pub fn command(args: &[String]) -> Result<()> {
    let [file, path, rest @ ..] = args else {
        return Err("usage: gw timeline RECORDING POINTER [FIRST LAST]".into());
    };
    let (start, end) = match rest {
        [] => (0, u64::MAX),
        [a, b] => (a.parse()?, b.parse()?),
        _ => return Err("expected first and last tick".into()),
    };
    let f = fs::File::open(file)?;
    if f.metadata()?.len() > 64 * 1024 * 1024 {
        return Err("recording exceeds 64 MiB".into());
    }
    let tape: Tape = serde_json::from_reader(BufReader::new(f))?;
    println!("{}", tape.trace(path, start, end)?);
    Ok(())
}
#[test]
fn distinguishes_absent_and_null_and_retains_actions_between_ticks() {
    let tape: Tape = serde_json::from_value(json!({
        "version":1,"title":"test","hz":60,"initial":{},
        "entries":[
            {"input":{"tick":{}},"expected":{"x":null}},
            {"input":{"action":{"Key":"KeyR"}},"expected":{"x":2}},
            {"input":{"tick":{}},"expected":{"x":2}},
            {"input":{"tick":{}},"expected":{}}
        ]
    }))
    .unwrap();
    let r = tape.trace("/x", 1, 3).unwrap();
    let values = r["changes"].as_array().unwrap();
    assert_eq!(values.len(), 3);
    assert_eq!(values[0]["missing"], false);
    assert_eq!(values[1]["tick"], 1);
    assert_eq!(values[2]["missing"], true);
    assert_eq!(tape.trace("/x", 2, 2).unwrap()["changes"][0]["value"], 2);
    assert!(tape.trace("/other", 0, 3).is_err());
}
