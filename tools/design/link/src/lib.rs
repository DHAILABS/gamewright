//! Protocol shared by a game and the standalone Gamewright Design Mode.
//! Games own the content, validation, preview and persistence. No GUI dependency.
#![forbid(unsafe_code)]
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    io::{self, BufRead, BufReader, Read, Write},
    path::Path,
    process::{Command, Stdio},
};

pub mod progression;
pub type Parts = BTreeMap<String, Part>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub kind: String,
    pub values: BTreeMap<String, Value>,
    /// IDs of prerequisites. Order determines the first unmet requirement.
    pub needs: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Field {
    Number {
        min: f64,
        max: f64,
        step: f64,
    },
    Text,
    /// Game-owned descriptive text, immutable across a draft.
    Display,
    /// Original values indexed by record. A conditional field can be removed
    /// and later restored even when the current proposal has already cleared it.
    Source(BTreeMap<String, Value>),
    /// Render only for existing records where the source has this field.
    Present(Box<Field>),
    Toggle,
    Choice(Vec<String>),
    Integers(Vec<u32>),
    /// The controller selects a branch. No matching branch means the value must be null.
    Conditional {
        on: String,
        cases: BTreeMap<String, Branch>,
    },
    /// Read-only, adapter-resolved relationships. Reverse links are for navigation only.
    Links {
        kind: String,
        reverse: bool,
    },
    /// A list of tagged objects, edited in the native data shape.
    Entries(BTreeMap<String, Entry>),
    Reference {
        kind: String,
        optional: bool,
    },
    Color,
    Dimensions,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Branch {
    pub field: Field,
    pub default: Value,
    pub optional: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub template: Value,
    /// Label, JSON pointer and scalar editor.
    pub fields: Vec<(String, String, Field)>,
}

impl Entry {
    fn valid(&self, value: &Value) -> bool {
        let mut expected = self.template.clone();
        for (_, pointer, field) in &self.fields {
            let Some(v) = value.pointer(pointer) else {
                return false;
            };
            let Some(target) = expected.pointer_mut(pointer) else {
                return false;
            };
            if !field.accepts(v) {
                return false;
            }
            *target = v.clone();
        }
        &expected == value
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Collection {
    pub title: String,
    pub singular: String,
    /// Kind created by Place in zone. It must have a Definition reference.
    pub placement: Option<String>,
    /// Ordered field groups in the editor.
    pub sections: Vec<(String, Vec<String>)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Kind {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collection: Option<Collection>,
    pub fields: BTreeMap<String, Field>,
    #[serde(default)]
    pub spatial_only: bool,
    /// Kinds whose completion can satisfy an input on this part.
    pub accepts: Vec<String>,
    /// None means only the game can create instances of this kind.
    pub defaults: Option<BTreeMap<String, Value>>,
}

/// Local files explicitly published by a trusted adapter. Records carry stable
/// IDs. Paths and links are resolved anew when the game reloads.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct Art {
    pub files: BTreeMap<String, std::path::PathBuf>,
    pub links: BTreeMap<String, Vec<String>>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Project {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progression: Option<progression::Progression>,
    #[serde(default)]
    pub art: Art,
    pub title: String,
    pub source: String,
    pub revision: String,
    pub focus: String,
    pub can_pick: bool,
    /// Saves create local proposals for review, never updates to the live game.
    #[serde(default)]
    pub proposals: bool,
    /// Enable the X/Z canvas for game-supplied spatial fields.
    pub zone: bool,
    pub files: bool,
    pub walk: bool,
    pub kinds: BTreeMap<String, Kind>,
    pub parts: Parts,
    pub fixed: Vec<String>,
    pub cases: Vec<String>,
    pub flags: Vec<Flag>,
    pub versions: Vec<Version>,
    /// Places shown in 3D beside the records, each belonging to one record.
    /// Older adapters omit the field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<Place>,
}

/// A place file the editor draws as the game draws it, such as a zone's
/// block-out level. The editor reads it and redraws when it changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    /// The key of the record the place belongs to, such as a zone.
    pub record: String,
    /// Absolute path of a level plan (`gw level` version 1) or the GLB it wrote.
    pub path: String,
    /// Display names by room id. A version 1 plan holds ids only: each room is
    /// a part placed once at the top level and carrying a `room` marker.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub names: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Flag {
    pub part: String,
    pub task: String,
    pub resolved: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Version {
    pub number: u64,
    pub summary: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Draft {
    pub parts: Parts,
    pub flags: Vec<Flag>,
}

#[derive(Debug, Copy, Clone, PartialEq, Serialize, Deserialize)]
pub enum FileAction {
    New,
    Open,
    Export,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Request {
    Open,
    Pick,
    File {
        action: FileAction,
        path: String,
    },
    Walk {
        revision: String,
        parts: Parts,
    },
    Playtest {
        revision: String,
        parts: Parts,
        case: String,
    },
    Save {
        revision: String,
        draft: Draft,
        summary: String,
    },
    Restore {
        number: u64,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Checkpoint {
    pub tick: u64,
    pub message: String,
    pub failed: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Reply {
    Project(Box<Project>),
    Selection(String),
    Notice(String),
    Report(Vec<Checkpoint>),
    Restored(Draft),
    Error(String),
}

impl Field {
    pub fn inner(&self) -> &Self {
        if let Field::Present(inner) = self {
            inner
        } else {
            self
        }
    }
    pub fn branch(&self, part: &Part) -> Option<&Branch> {
        let Self::Conditional { on, cases } = self else {
            return None;
        };
        let value = part.values.get(on)?;
        match value {
            Value::String(key) => cases.get(key),
            Value::Number(n) => cases.get(&n.to_string()),
            _ => None,
        }
    }
    pub fn effective(&self, part: &Part) -> Option<&Field> {
        match self {
            Field::Conditional { .. } => self.branch(part).map(|b| &b.field),
            _ => Some(self.inner()),
        }
    }
    fn accepts(&self, v: &Value) -> bool {
        match self {
            Field::Number { min, max, step } => {
                *step > 0. && v.as_f64().is_some_and(|n| n >= *min && n <= *max)
            }
            Field::Choice(options) => options.iter().any(|name| v.as_str() == Some(name)),
            Field::Integers(options) => options.iter().any(|n| v.as_u64() == Some(u64::from(*n))),
            Field::Text | Field::Reference { .. } | Field::Display | Field::Source(_) => {
                v.is_string()
            }
            Field::Toggle => v.is_boolean(),
            Field::Entries(variants) => v.as_array().is_some_and(|a| {
                !a.is_empty()
                    && a.iter().all(|item| {
                        item["kind"]
                            .as_str()
                            .and_then(|key| variants.get(key))
                            .is_some_and(|e| e.valid(item))
                    })
            }),
            Field::Color => v.as_array().is_some_and(|a| {
                a.len() == 3 && a.iter().all(|v| v.as_u64().is_some_and(|n| n <= 255))
            }),
            Field::Dimensions => v.as_array().is_some_and(|a| {
                a.len() == 3
                    && a.iter()
                        .all(|v| v.as_f64().is_some_and(|n| n > 0. && n < 10000.))
            }),
            _ => false,
        }
    }
}

impl Kind {
    /// Cascade a controller edit in the same undo step, keeping compatible values.
    pub fn reconcile(&self, id: &str, part: &mut Part, changed: &str) {
        let mut pending = VecDeque::from([changed.to_owned()]);
        let mut seen = BTreeSet::new();
        while let Some(key) = pending.pop_front() {
            if !seen.insert(key.clone()) {
                continue;
            }
            for (name, field) in &self.fields {
                if !matches!(field,Field::Conditional{on,..} if *on==key) {
                    continue;
                }
                let old = &part.values[name];
                let value = match field.branch(part) {
                    None => Value::Null,
                    Some(Branch {
                        field: Field::Source(source),
                        ..
                    }) => source.get(id).cloned().unwrap_or_default(),
                    Some(b) if b.field.accepts(old) => continue,
                    Some(b) if b.optional => Value::Null,
                    Some(b) => b.default.clone(),
                };
                if old != &value {
                    part.values.insert(name.clone(), value);
                    pending.push_back(name.clone());
                }
            }
        }
    }
}

impl Project {
    pub fn references<'a>(&'a self, part: &'a Part) -> impl Iterator<Item = &'a str> {
        self.kinds
            .get(&part.kind)
            .into_iter()
            .flat_map(|kind| &kind.fields)
            .filter(|(_, f)| {
                matches!(
                    f.effective(part),
                    Some(Field::Reference { .. } | Field::Links { reverse: false, .. })
                )
            })
            .filter_map(|(key, _)| part.values.get(key))
            .flat_map(|v| v.as_array().map_or(std::slice::from_ref(v), Vec::as_slice))
            .filter_map(Value::as_str)
            .filter(|key| !key.is_empty())
    }

    /// Validate the editable graph. Hosts should also enforce their own rules.
    pub fn validate(&self, parts: &Parts) -> Result<(), String> {
        if parts.is_empty() || self.fixed.iter().any(|id| !parts.contains_key(id)) {
            return Err("Keep the game's required parts".into());
        }
        for (id, p) in parts {
            let k = self
                .kinds
                .get(&p.kind)
                .ok_or_else(|| format!("Unknown kind on {id}"))?;
            match self.parts.get(id) {
                Some(old) if p.kind != old.kind => {
                    return Err(format!("Cannot change the kind of {id}"));
                }
                None if k.defaults.is_none()
                    || id.is_empty()
                    || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') =>
                {
                    return Err(format!("Cannot create {id}"));
                }
                _ => {}
            }
            if k.fields.len() != p.values.len() {
                return Err(format!("Wrong number of fields on {id}"));
            }
            for (name, field) in &k.fields {
                let Some(value) = p.values.get(name) else {
                    return Err(format!("Missing {name} on {id}"));
                };
                if let Some(g) = &self.progression
                    && (g.derived(id, name)
                        || (name == progression::DIRECT && g.tracks.contains_key(id)))
                {
                    continue;
                }
                let original = self.parts.get(id).and_then(|old| old.values.get(name));
                let valid = match field.effective(p) {
                    None => value.is_null(),
                    _ if matches!(field, Field::Present(_))
                        && original.is_some_and(Value::is_null) =>
                    {
                        value.is_null()
                    }
                    _ if value.is_null() && field.branch(p).is_some_and(|b| b.optional) => true,
                    Some(Field::Reference { kind, optional }) => {
                        value.as_str().is_some_and(|key| {
                            (*optional && key.is_empty())
                                || parts.get(key).is_some_and(|p| p.kind == *kind)
                        })
                    }
                    Some(Field::Links { kind, .. }) => {
                        original == Some(value)
                            && value.as_array().is_some_and(|a| {
                                a.iter().all(|v| {
                                    v.as_str()
                                        .and_then(|key| parts.get(key))
                                        .is_some_and(|p| p.kind == *kind)
                                })
                            })
                    }
                    Some(Field::Source(allowed)) => allowed.get(id) == Some(value),
                    Some(Field::Display) => original == Some(value) && value.is_string(),
                    Some(f) => f.accepts(value),
                };
                if !valid {
                    return Err(format!("Invalid value for {id} / {name}"));
                }
            }
            let mut seen = BTreeSet::new();
            for source in &p.needs {
                if k.spatial_only
                    || k.collection.is_some()
                    || !seen.insert(source)
                    || !parts.get(source).is_some_and(|s| {
                        k.accepts.contains(&s.kind)
                            && self
                                .kinds
                                .get(&s.kind)
                                .is_some_and(|src| !src.spatial_only && src.collection.is_none())
                    })
                {
                    return Err(format!("{id} cannot require {source}"));
                }
            }
        }
        if self.zone {
            for (id, p) in parts {
                if self.kinds[&p.kind].collection.is_none()
                    && !["X", "Z"]
                        .iter()
                        .all(|key| p.values.get(*key).is_some_and(Value::is_number))
                {
                    return Err(format!("Missing spatial coordinates on {id}"));
                }
            }
        }
        if let Some(g) = &self.progression {
            g.validate(parts)?;
        }
        layers(parts)?;
        Ok(())
    }
}

/// Topological depth for layout and cycle rejection. Avoid recursion on game data.
pub fn layers(parts: &Parts) -> Result<BTreeMap<&str, usize>, String> {
    let mut outgoing: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut left = BTreeMap::new();
    let mut queue = VecDeque::new();
    let mut depth = BTreeMap::new();
    for (id, part) in parts {
        left.insert(id.as_str(), part.needs.len());
        if part.needs.is_empty() {
            queue.push_back((id.as_str(), 0));
        }
        for input in &part.needs {
            outgoing.entry(input).or_default().push(id);
        }
    }
    while let Some((id, d)) = queue.pop_front() {
        depth.insert(id, d);
        for &next in outgoing.get(id).into_iter().flatten() {
            let count = left.get_mut(next).unwrap();
            *count -= 1;
            if *count == 0 {
                queue.push_back((next, d + 1));
            }
        }
    }
    if depth.len() != parts.len() {
        return Err("This connection would create a loop or has a missing part".into());
    }
    Ok(depth)
}

const LIMIT: u64 = 16 * 1024 * 1024;
fn receive<T: DeserializeOwned>(input: &mut impl BufRead) -> io::Result<Option<T>> {
    let mut line = Vec::new();
    if input.take(LIMIT + 1).read_until(b'\n', &mut line)? == 0 {
        return Ok(None);
    }
    if line.len() as u64 > LIMIT || !line.ends_with(b"\n") {
        return Err(io::Error::other("Invalid or oversized Design Mode message"));
    }
    let (version, msg): (u8, T) = serde_json::from_slice(&line)?;
    if version != 1 {
        return Err(io::Error::other("Incompatible Design Mode version"));
    }
    Ok(Some(msg))
}

fn send(out: &mut impl Write, message: &impl Serialize) -> io::Result<()> {
    let mut line = serde_json::to_vec(&(1, message))?;
    line.push(b'\n');
    if line.len() as u64 > LIMIT {
        return Err(io::Error::other("Design Mode message exceeds 16 MiB"));
    }
    out.write_all(&line)?;
    out.flush()
}

/// Editor side. Use a worker thread so a game can take its time replaying inputs.
pub fn exchange(
    input: &mut impl BufRead,
    out: &mut impl Write,
    req: &Request,
) -> io::Result<Reply> {
    send_request(out, req)?;
    receive_reply(input)?.ok_or_else(|| io::Error::other("Game disconnected"))
}

/// Write a request when the editor has a dedicated reply reader.
pub fn send_request(out: &mut impl Write, req: &Request) -> io::Result<()> {
    send(out, req)
}

/// Read the next reply, or None when the host closes its pipe.
pub fn receive_reply(input: &mut impl BufRead) -> io::Result<Option<Reply>> {
    receive(input)
}

/// Game side. Call from a worker or a paused design screen. The game may pass
/// requests to its simulation thread and return that thread's validated reply.
pub fn launch(editor: impl AsRef<Path>, handle: impl FnMut(Request) -> Reply) -> io::Result<()> {
    launch_command(Command::new(editor.as_ref()), handle)
}

/// Like [`launch`], with a command configured by the game before spawning.
pub fn launch_command(
    mut editor: Command,
    mut handle: impl FnMut(Request) -> Reply,
) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    if let Ok(exe) = Path::new(editor.get_program()).canonicalize()
        && let Some(dir) = bundled_xlibs(&exe)
    {
        let inherited = editor
            .get_envs()
            .find(|(key, _)| *key == "LD_LIBRARY_PATH")
            .map(|(_, value)| value.map(ToOwned::to_owned))
            .unwrap_or_else(|| std::env::var_os("LD_LIBRARY_PATH"));
        let mut paths: Vec<_> = inherited
            .filter(|s| !s.is_empty())
            .iter()
            .flat_map(std::env::split_paths)
            .collect();
        if !paths.contains(&dir) {
            paths.push(dir);
            editor.env(
                "LD_LIBRARY_PATH",
                std::env::join_paths(paths).map_err(io::Error::other)?,
            );
        }
    }
    let mut child = editor
        .arg("--stdio")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut input = BufReader::new(child.stdout.take().unwrap());
    let mut output = child.stdin.take().unwrap();
    let result = (|| -> io::Result<()> {
        while let Some(request) = receive(&mut input)? {
            send(&mut output, &handle(request))?;
        }
        Ok(())
    })();
    drop(output);
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    result?;
    if !status.success() {
        return Err(io::Error::other(format!(
            "Design Mode exited with {status}"
        )));
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn bundled_xlibs(exe: &Path) -> Option<std::path::PathBuf> {
    // The design script builds under tools/design/target. Also support a
    // checkout-wide target and binaries built into a shared Cargo target.
    let checkout = exe
        .ancestors()
        .find(|p| p.ends_with("tools/design"))
        .and_then(|p| p.parent()?.parent());
    let target_root = exe
        .ancestors()
        .find(|p| p.ends_with("target"))
        .and_then(Path::parent);
    let build_root = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(3);
    [checkout, target_root, build_root]
        .into_iter()
        .flatten()
        .map(|root| root.join("target/xlibs/usr/lib/x86_64-linux-gnu"))
        .find(|dir| dir.join("libxkbcommon-x11.so.0").is_file())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn places_are_optional_and_round_trip() {
        let place = Place {
            record: "zone:old-mill".into(),
            path: "/places/old-mill.plan.json".into(),
            names: BTreeMap::from([("U01".into(), "Drop Basin".into())]),
        };
        let text = serde_json::to_string(&place).unwrap();
        assert_eq!(serde_json::from_str::<Place>(&text).unwrap(), place);
        let bare: Place =
            serde_json::from_str(r#"{"record":"zone:a","path":"/a.plan.json"}"#).unwrap();
        assert!(bare.names.is_empty());
        assert!(serde_json::from_str::<Place>(r#"{"record":"a","path":"b","title":"c"}"#).is_err());
    }
    #[test]
    fn versioned_protocol_handles_multiple_requests_and_disconnect() {
        let mut wire = vec![];
        send(&mut wire, &Request::Open).unwrap();
        send(&mut wire, &Request::Restore { number: 17 }).unwrap();
        let mut input = wire.as_slice();
        assert!(matches!(
            receive::<Request>(&mut input).unwrap(),
            Some(Request::Open)
        ));
        assert!(matches!(
            receive::<Request>(&mut input).unwrap(),
            Some(Request::Restore { number: 17 })
        ));
        assert!(receive::<Request>(&mut input).unwrap().is_none());
        assert!(receive::<Request>(&mut &b"[2,\"Open\"]\n"[..]).is_err());
        assert!(receive::<Request>(&mut &b"[1,\"Open\"]"[..]).is_err());
    }
}
