//! Hand edits layered on top of a generated block-out plan so they survive
//! regeneration.
use super::{Connection, Effect, HandleValue, Light, Plan, RoomAir, Step};
use serde::{Deserialize, Deserializer, Serialize, de};
use serde_json::{Map, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
};

const TOLERANCE: f64 = 1e-6;

/// A plan's companion tweak file. Only editors and `gw tweak` write it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TweakFile {
    pub version: u32,
    /// Next numeric id for `add` steps (`edit-N`), monotonically increasing.
    pub next: u64,
    #[serde(default)]
    pub tweaks: Vec<Tweak>,
}

impl Default for TweakFile {
    fn default() -> Self {
        Self {
            version: 1,
            next: 1,
            tweaks: vec![],
        }
    }
}

/// One tweak entry stored in a tweak file.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Tweak {
    /// Replace top-level fields of a step, light, connection or room air.
    Set {
        at: String,
        set: BTreeMap<String, Value>,
        was: BTreeMap<String, Value>,
    },
    /// Hide a step from a part or top-level steps.
    Remove {
        at: String,
        remove: bool,
        was: Value,
    },
    /// Append a new step with id `edit-N` to a part or `steps`.
    Add { at: String, add: Step },
    /// Request a delta on a generator handle.
    Delta {
        at: String,
        delta: HandleValue,
        was: HandleValue,
    },
}

impl<'de> Deserialize<'de> for Tweak {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Raw {
            at: String,
            set: Option<BTreeMap<String, Value>>,
            remove: Option<bool>,
            add: Option<Step>,
            delta: Option<HandleValue>,
            was: Option<Value>,
        }
        let raw = Raw::deserialize(deserializer)?;
        let count = usize::from(raw.set.is_some())
            + usize::from(raw.remove.is_some())
            + usize::from(raw.add.is_some())
            + usize::from(raw.delta.is_some());
        if count != 1 {
            return Err(de::Error::custom(
                "each tweak must have exactly one of set, remove, add or delta",
            ));
        }
        if let Some(set) = raw.set {
            let was = match raw.was {
                Some(Value::Object(map)) => map.into_iter().collect(),
                _ => return Err(de::Error::custom("set tweak requires a JSON object in was")),
            };
            Ok(Self::Set {
                at: raw.at,
                set,
                was,
            })
        } else if let Some(remove) = raw.remove {
            if !remove {
                return Err(de::Error::custom("remove tweak must set remove to true"));
            }
            let was = match raw.was {
                Some(v @ Value::Object(_)) => v,
                _ => {
                    return Err(de::Error::custom(
                        "remove tweak requires the original step object in was",
                    ));
                }
            };
            Ok(Self::Remove {
                at: raw.at,
                remove: true,
                was,
            })
        } else if let Some(add) = raw.add {
            if raw.was.is_some() {
                return Err(de::Error::custom("add tweak must not have a was field"));
            }
            Ok(Self::Add { at: raw.at, add })
        } else if let Some(delta) = raw.delta {
            let was_val = raw
                .was
                .ok_or_else(|| de::Error::custom("delta tweak requires a was value"))?;
            let was: HandleValue = serde_json::from_value(was_val)
                .map_err(|e| de::Error::custom(format!("invalid handle was value: {e}")))?;
            Ok(Self::Delta {
                at: raw.at,
                delta,
                was,
            })
        } else {
            unreachable!()
        }
    }
}

impl Tweak {
    /// Target path as stored in the tweak file.
    pub fn at(&self) -> &str {
        match self {
            Self::Set { at, .. }
            | Self::Remove { at, .. }
            | Self::Add { at, .. }
            | Self::Delta { at, .. } => at,
        }
    }
    /// Short kind name: `set`, `remove`, `add` or `delta`.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Set { .. } => "set",
            Self::Remove { .. } => "remove",
            Self::Add { .. } => "add",
            Self::Delta { .. } => "delta",
        }
    }
    /// Path that addresses the step created by an `add` tweak, if any.
    pub fn added_step_path(&self) -> Option<String> {
        let Self::Add { at, add } = self else {
            return None;
        };
        let id = add.id()?;
        if at == "steps" {
            Some(id.to_owned())
        } else {
            Some(format!("{at}/{id}"))
        }
    }
}

/// Outcome of applying one tweak entry to a plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Applied cleanly; the generator values still match `was`.
    Applied,
    /// Generator values changed under these keys; step/entry edits still win.
    Changed(Vec<String>),
    /// Could not be applied (target missing or merged entry no longer parses).
    Gone(String),
    /// Handle request still waiting for the generator to absorb it.
    Pending,
    /// Handle's value in the plan now equals `was + delta`.
    Absorbed,
}

impl Status {
    /// Short status word for listings and JSON reports.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Applied => "applied",
            Self::Changed(_) => "changed",
            Self::Gone(_) => "gone",
            Self::Pending => "pending",
            Self::Absorbed => "absorbed",
        }
    }
    /// Extra detail when present: changed keys or gone reason.
    pub fn detail(&self) -> Option<String> {
        match self {
            Self::Changed(keys) if !keys.is_empty() => Some(keys.join(", ")),
            Self::Gone(reason) => Some(reason.clone()),
            _ => None,
        }
    }
}

/// One-line summary of applied tweaks for CLI tools, or `None` when there are
/// no tweaks.
pub fn summary(statuses: &[Status]) -> Option<String> {
    if statuses.is_empty() {
        return None;
    }
    let mut applied = 0usize;
    let mut changed = 0usize;
    let mut gone = 0usize;
    let mut pending = 0usize;
    let mut absorbed = 0usize;
    for s in statuses {
        match s {
            Status::Applied => applied += 1,
            Status::Changed(_) => changed += 1,
            Status::Gone(_) => gone += 1,
            Status::Pending => pending += 1,
            Status::Absorbed => absorbed += 1,
        }
    }
    let mut parts = vec![];
    if applied > 0 {
        parts.push(format!("{applied} applied"));
    }
    if changed > 0 {
        parts.push(format!("{changed} changed underneath"));
    }
    if gone > 0 {
        parts.push(format!("{gone} no longer applies"));
    }
    if pending > 0 {
        parts.push(format!("{pending} pending"));
    }
    if absorbed > 0 {
        parts.push(format!("{absorbed} absorbed"));
    }
    Some(format!("tweaks: {}", parts.join(", ")))
}

/// A plan read from disk along with its tweak file and statuses, if any.
#[derive(Debug, Clone)]
pub struct Read {
    /// The plan as written, before tweaks.
    pub source: Plan,
    /// The plan with tweaks applied.
    pub plan: Plan,
    /// Path to the named tweak file, if the plan names one.
    pub tweak_path: Option<PathBuf>,
    /// The parsed tweak file, if the named file existed on disk.
    pub tweaks: Option<TweakFile>,
    /// One status per entry in `tweaks`, in file order.
    pub statuses: Vec<Status>,
}

/// Read a plan file and apply its named tweak file if it exists.
///
/// A plan naming a tweak file that does not exist yet reads as no tweaks. A
/// tweak file with another `version` or invalid JSON returns an error naming
/// the file.
pub fn read(path: &Path) -> Result<Read, String> {
    read_with(path, |file| fs::read(file))
}

/// Package reads check confinement and fingerprint the same bytes we parse.
pub(super) fn read_with(
    path: &Path,
    mut load: impl FnMut(&Path) -> io::Result<Vec<u8>>,
) -> Result<Read, String> {
    let bytes = load(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let source: Plan = serde_json::from_slice(&bytes).map_err(|e| {
        let detail = mark_error(&bytes).unwrap_or_else(|| e.to_string());
        format!("{}: {detail}", path.display())
    })?;
    apply_file(source, path, load)
}

pub(super) fn apply_file(
    source: Plan,
    path: &Path,
    mut load: impl FnMut(&Path) -> io::Result<Vec<u8>>,
) -> Result<Read, String> {
    let Some(rel) = source.tweaks.as_deref() else {
        return Ok(Read {
            plan: source.clone(),
            source,
            tweak_path: None,
            tweaks: None,
            statuses: vec![],
        });
    };
    let dir = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let tweak_path = dir.join(rel);
    let data = match load(&tweak_path) {
        Ok(data) => data,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Ok(Read {
                plan: source.clone(),
                source,
                tweak_path: Some(tweak_path),
                tweaks: None,
                statuses: vec![],
            });
        }
        Err(e) => return Err(format!("{}: {e}", tweak_path.display())),
    };
    let file = parse_file(&tweak_path, &data)?;
    let (plan, statuses) = apply(&source, &file);
    Ok(Read {
        source,
        plan,
        tweak_path: Some(tweak_path),
        tweaks: Some(file),
        statuses,
    })
}

// A tagged step can fail before the builder sees its kind. Only on a failed
// read, recover the model name for an invalid per-mark motion or heat override.
fn mark_error(bytes: &[u8]) -> Option<String> {
    let source: Value = serde_json::from_slice(bytes).ok()?;
    let parts = source["parts"].as_object().into_iter().flat_map(|m| m.values());
    for steps in std::iter::once(&source["steps"]).chain(parts) {
        for step in steps.as_array().into_iter().flatten() {
            if step.get("motion").is_none() && step.get("heat").is_none() { continue; }
            if let Some(kind) = step["kind"].as_str()
                && let Err(e) = Step::deserialize(step)
            {
                return Some(format!("marker {kind}: {e}"));
            }
        }
    }
    None
}

fn parse_file(path: &Path, data: &[u8]) -> Result<TweakFile, String> {
    let file: TweakFile =
        serde_json::from_slice(data).map_err(|e| format!("{}: {e}", path.display()))?;
    if file.version != 1 {
        return Err(format!(
            "{}: unsupported tweak version {} (expected 1)",
            path.display(),
            file.version
        ));
    }
    Ok(file)
}

/// Write a tweak file atomically as pretty JSON with two-space indent and a
/// trailing newline.
pub fn save(path: &Path, file: &TweakFile) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let mut text = serde_json::to_string_pretty(file).map_err(|e| e.to_string())?;
    text.push('\n');
    crate::cache::publish(path, text.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))
}

/// Apply every tweak in `file` to `plan` in file order, returning the tweaked
/// plan and one status per tweak.
pub fn apply(plan: &Plan, file: &TweakFile) -> (Plan, Vec<Status>) {
    let mut out = plan.clone();
    let mut statuses = Vec::with_capacity(file.tweaks.len());
    for tweak in &file.tweaks {
        let status = match tweak {
            Tweak::Set { at, set, was } => apply_set(&mut out, at, set, was),
            Tweak::Remove { at, was, .. } => apply_remove(&mut out, at, was),
            Tweak::Add { at, add } => apply_add(&mut out, at, add),
            Tweak::Delta { at, delta, was } => apply_delta(&out, at, *delta, *was),
        };
        statuses.push(status);
    }
    (out, statuses)
}

enum Target<'a> {
    Light(&'a str),
    Effect(&'a str),
    Connection(&'a str),
    AmbientRoom(&'a str),
    Handle(&'a str),
    PartStep(&'a str, &'a str),
    TopStep(&'a str),
}

fn parse_target(path: &str) -> Target<'_> {
    match path.split_once('/') {
        Some(("lights", id)) => Target::Light(id),
        Some(("effects", id)) => Target::Effect(id),
        Some(("connections", id)) => Target::Connection(id),
        Some(("ambient", room)) => Target::AmbientRoom(room),
        Some(("handle", name)) => Target::Handle(name),
        Some((part, id)) => Target::PartStep(part, id),
        None => Target::TopStep(path),
    }
}

fn find_step_index(steps: &[Step], id: &str, allow_place_part: bool) -> Result<usize, String> {
    if let Some(idx) = steps.iter().position(|s| s.id() == Some(id)) {
        return Ok(idx);
    }
    if allow_place_part {
        let matches: Vec<usize> = steps
            .iter()
            .enumerate()
            .filter_map(|(i, s)| match s {
                Step::Place { part, .. } if part == id => Some(i),
                _ => None,
            })
            .collect();
        match matches.as_slice() {
            [idx] => return Ok(*idx),
            [] => {}
            many => {
                return Err(format!(
                    "top-level has {} placements of {id}; give it an id",
                    many.len()
                ));
            }
        }
    }
    Err(format!("no step {id}"))
}

fn find_ambient_index(plan: &Plan, room: &str) -> Result<usize, String> {
    let Some(ambient) = &plan.ambient else {
        return Err(format!("plan has no ambient room air for {room}"));
    };
    ambient
        .rooms
        .iter()
        .position(|entry| entry.rooms.iter().any(|r| r == room))
        .ok_or_else(|| format!("no ambient room air for {room}"))
}

fn to_object<T: Serialize>(value: &T) -> Result<Map<String, Value>, String> {
    match serde_json::to_value(value).map_err(|e| e.to_string())? {
        Value::Object(map) => Ok(map),
        _ => Err("expected JSON object".into()),
    }
}

fn merge_fields(base: &Map<String, Value>, set: &BTreeMap<String, Value>) -> Map<String, Value> {
    let mut merged = base.clone();
    for (k, v) in set {
        if v.is_null() {
            merged.remove(k);
        } else {
            merged.insert(k.clone(), v.clone());
        }
    }
    merged
}

fn changed_keys_set(
    current: &Map<String, Value>,
    set: &BTreeMap<String, Value>,
    was: &BTreeMap<String, Value>,
) -> Vec<String> {
    let mut keys = vec![];
    for k in set.keys() {
        let cur = current.get(k).unwrap_or(&Value::Null);
        let old = was.get(k).unwrap_or(&Value::Null);
        if !json_approx_eq(cur, old) {
            keys.push(k.clone());
        }
    }
    keys
}

fn changed_keys_object(current: &Map<String, Value>, was: &Value) -> Vec<String> {
    let Some(was_obj) = was.as_object() else {
        return vec![];
    };
    let all_keys: BTreeSet<&str> = current
        .keys()
        .chain(was_obj.keys())
        .map(String::as_str)
        .collect();
    let mut changed = vec![];
    for k in all_keys {
        let cur = current.get(k).unwrap_or(&Value::Null);
        let old = was_obj.get(k).unwrap_or(&Value::Null);
        if !json_approx_eq(cur, old) {
            changed.push(k.to_owned());
        }
    }
    changed
}

fn apply_set(
    plan: &mut Plan,
    path: &str,
    set: &BTreeMap<String, Value>,
    was: &BTreeMap<String, Value>,
) -> Status {
    if set.contains_key("op") || set.contains_key("id") {
        return Status::Gone("may not change op or id".into());
    }
    match parse_target(path) {
        Target::Light(id) => {
            let Some(light) = plan.lights.get_mut(id) else {
                return Status::Gone(format!("no light {id}"));
            };
            let Ok(base) = to_object(light) else {
                return Status::Gone(format!("cannot serialize light {id}"));
            };
            let changed = changed_keys_set(&base, set, was);
            let merged = merge_fields(&base, set);
            match serde_json::from_value::<Light>(Value::Object(merged)) {
                Ok(updated) => {
                    *light = updated;
                    if changed.is_empty() {
                        Status::Applied
                    } else {
                        Status::Changed(changed)
                    }
                }
                Err(e) => Status::Gone(format!("light {id} no longer parses: {e}")),
            }
        }
        Target::Effect(id) => {
            let Some(fx) = plan.effects.get_mut(id) else {
                return Status::Gone(format!("no effect {id}"));
            };
            let Ok(base) = to_object(fx) else {
                return Status::Gone(format!("cannot serialize effect {id}"));
            };
            let changed = changed_keys_set(&base, set, was);
            let merged = merge_fields(&base, set);
            match serde_json::from_value::<Effect>(Value::Object(merged)) {
                Ok(updated) => {
                    *fx = updated;
                    if changed.is_empty() {
                        Status::Applied
                    } else {
                        Status::Changed(changed)
                    }
                }
                Err(e) => Status::Gone(format!("effect {id} no longer parses: {e}")),
            }
        }
        Target::Connection(id) => {
            let Some(conn) = plan.connections.get_mut(id) else {
                return Status::Gone(format!("no connection {id}"));
            };
            let Ok(base) = to_object(conn) else {
                return Status::Gone(format!("cannot serialize connection {id}"));
            };
            let changed = changed_keys_set(&base, set, was);
            let merged = merge_fields(&base, set);
            match serde_json::from_value::<Connection>(Value::Object(merged)) {
                Ok(updated) => {
                    *conn = updated;
                    if changed.is_empty() {
                        Status::Applied
                    } else {
                        Status::Changed(changed)
                    }
                }
                Err(e) => Status::Gone(format!("connection {id} no longer parses: {e}")),
            }
        }
        Target::AmbientRoom(room) => {
            let idx = match find_ambient_index(plan, room) {
                Ok(idx) => idx,
                Err(reason) => return Status::Gone(reason),
            };
            let Some(ambient) = &mut plan.ambient else {
                return Status::Gone(format!("no ambient room air for {room}"));
            };
            let entry = &mut ambient.rooms[idx];
            let Ok(base) = to_object(entry) else {
                return Status::Gone(format!("cannot serialize ambient/{room}"));
            };
            let changed = changed_keys_set(&base, set, was);
            let merged = merge_fields(&base, set);
            match serde_json::from_value::<RoomAir>(Value::Object(merged)) {
                Ok(updated) => {
                    *entry = updated;
                    if changed.is_empty() {
                        Status::Applied
                    } else {
                        Status::Changed(changed)
                    }
                }
                Err(e) => Status::Gone(format!("ambient/{room} no longer parses: {e}")),
            }
        }
        Target::Handle(name) => Status::Gone(format!("handle/{name}: use delta, not set")),
        Target::PartStep(part, id) => {
            let Some(steps) = plan.parts.get_mut(part) else {
                return Status::Gone(format!("no part {part}"));
            };
            let idx = match find_step_index(steps, id, false) {
                Ok(idx) => idx,
                Err(_) => return Status::Gone(format!("no step {id} in part {part}")),
            };
            apply_set_step(&mut steps[idx], path, set, was)
        }
        Target::TopStep(id) => {
            let idx = match find_step_index(&plan.steps, id, true) {
                Ok(idx) => idx,
                Err(reason) => return Status::Gone(reason),
            };
            apply_set_step(&mut plan.steps[idx], path, set, was)
        }
    }
}

fn apply_set_step(
    step: &mut Step,
    path: &str,
    set: &BTreeMap<String, Value>,
    was: &BTreeMap<String, Value>,
) -> Status {
    let Ok(base) = to_object(step) else {
        return Status::Gone(format!("cannot serialize {path}"));
    };
    let changed = changed_keys_set(&base, set, was);
    let merged = merge_fields(&base, set);
    match serde_json::from_value::<Step>(Value::Object(merged)) {
        Ok(updated) => {
            *step = updated;
            if changed.is_empty() {
                Status::Applied
            } else {
                Status::Changed(changed)
            }
        }
        Err(e) => Status::Gone(format!("{path} no longer parses: {e}")),
    }
}

fn apply_remove(plan: &mut Plan, path: &str, was: &Value) -> Status {
    let removed = match parse_target(path) {
        Target::PartStep(part, id) => {
            let Some(steps) = plan.parts.get_mut(part) else {
                return Status::Gone(format!("no part {part}"));
            };
            let Ok(idx) = find_step_index(steps, id, false) else {
                return Status::Gone(format!("no step {id} in part {part}"));
            };
            steps.remove(idx)
        }
        Target::TopStep(id) => {
            let idx = match find_step_index(&plan.steps, id, true) {
                Ok(idx) => idx,
                Err(reason) => return Status::Gone(reason),
            };
            plan.steps.remove(idx)
        }
        _ => return Status::Gone(format!("{path}: remove only acts on steps")),
    };
    let changed = to_object(&removed)
        .map(|cur| changed_keys_object(&cur, was))
        .unwrap_or_default();
    if changed.is_empty() {
        Status::Applied
    } else {
        Status::Changed(changed)
    }
}

fn apply_add(plan: &mut Plan, parent: &str, step: &Step) -> Status {
    let steps = if parent == "steps" {
        &mut plan.steps
    } else {
        let Some(part_steps) = plan.parts.get_mut(parent) else {
            return Status::Gone(format!("no part {parent}"));
        };
        part_steps
    };
    if let Some(id) = step.id()
        && steps.iter().any(|s| s.id() == Some(id))
    {
        return Status::Gone(format!("{parent} already has a step with id {id}"));
    }
    steps.push(step.clone());
    Status::Applied
}

fn apply_delta(plan: &Plan, path: &str, delta: HandleValue, was: HandleValue) -> Status {
    let Target::Handle(name) = parse_target(path) else {
        return Status::Gone(format!("{path}: delta only acts on handle/NAME"));
    };
    let Some(handle) = plan.handles.get(name) else {
        return Status::Gone(format!("no handle {name}"));
    };
    if !delta.is_finite()
        || !was.is_finite()
        || !delta.matches_kind(handle.kind)
        || !was.matches_kind(handle.kind)
    {
        return Status::Gone(format!("handle {name}: delta does not match handle kind"));
    }
    let Some(target) = was.checked_add(delta) else {
        return Status::Gone(format!("handle {name}: incompatible delta"));
    };
    if handle.value.approx_eq(was) {
        Status::Pending
    } else if handle.value.approx_eq(target) {
        Status::Absorbed
    } else {
        Status::Changed(vec!["value".into()])
    }
}

/// Compare two JSON values with numbers matching within `1e-6`.
pub fn json_approx_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => match (x.as_f64(), y.as_f64()) {
            (Some(xf), Some(yf)) => (xf - yf).abs() <= TOLERANCE,
            _ => x == y,
        },
        (Value::Array(xs), Value::Array(ys)) => {
            xs.len() == ys.len() && xs.iter().zip(ys).all(|(x, y)| json_approx_eq(x, y))
        }
        (Value::Object(xs), Value::Object(ys)) => {
            xs.len() == ys.len()
                && xs
                    .iter()
                    .all(|(k, xv)| ys.get(k).is_some_and(|yv| json_approx_eq(xv, yv)))
        }
        _ => a == b,
    }
}

/// Read the serialized object of a target in `plan`, along with a parser/round-trip
/// check for the target type.
fn target_object(plan: &Plan, path: &str) -> Result<Map<String, Value>, String> {
    match parse_target(path) {
        Target::Light(id) => {
            let light = plan
                .lights
                .get(id)
                .ok_or_else(|| format!("no light {id}"))?;
            to_object(light)
        }
        Target::Effect(id) => {
            let fx = plan
                .effects
                .get(id)
                .ok_or_else(|| format!("no effect {id}"))?;
            to_object(fx)
        }
        Target::Connection(id) => {
            let conn = plan
                .connections
                .get(id)
                .ok_or_else(|| format!("no connection {id}"))?;
            to_object(conn)
        }
        Target::AmbientRoom(room) => {
            let idx = find_ambient_index(plan, room)?;
            let ambient = plan
                .ambient
                .as_ref()
                .ok_or_else(|| format!("no ambient room air for {room}"))?;
            to_object(&ambient.rooms[idx])
        }
        Target::Handle(name) => Err(format!("handle/{name}: use handle/nudge, not set")),
        Target::PartStep(part, id) => {
            let steps = plan
                .parts
                .get(part)
                .ok_or_else(|| format!("no part {part}"))?;
            let idx = find_step_index(steps, id, false)
                .map_err(|_| format!("no step {id} in part {part}"))?;
            to_object(&steps[idx])
        }
        Target::TopStep(id) => {
            let idx = find_step_index(&plan.steps, id, true)?;
            to_object(&plan.steps[idx])
        }
    }
}

/// Validate that `merged` parses back as the target's type and return its
/// normalized JSON object.
fn roundtrip_target(path: &str, merged: Map<String, Value>) -> Result<Map<String, Value>, String> {
    let val = Value::Object(merged);
    match parse_target(path) {
        Target::Light(id) => {
            let parsed: Light =
                serde_json::from_value(val).map_err(|e| format!("light {id}: {e}"))?;
            to_object(&parsed)
        }
        Target::Effect(id) => {
            let parsed: Effect =
                serde_json::from_value(val).map_err(|e| format!("effect {id}: {e}"))?;
            to_object(&parsed)
        }
        Target::Connection(id) => {
            let parsed: Connection =
                serde_json::from_value(val).map_err(|e| format!("connection {id}: {e}"))?;
            to_object(&parsed)
        }
        Target::AmbientRoom(room) => {
            let parsed: RoomAir =
                serde_json::from_value(val).map_err(|e| format!("ambient/{room}: {e}"))?;
            to_object(&parsed)
        }
        Target::Handle(name) => Err(format!("handle/{name}: use handle/nudge, not set")),
        Target::PartStep(_, _) | Target::TopStep(_) => {
            let parsed: Step = serde_json::from_value(val).map_err(|e| format!("{path}: {e}"))?;
            to_object(&parsed)
        }
    }
}

fn validate_build(plan: &Plan, file: &TweakFile, check_index: Option<usize>) -> Result<(), String> {
    let (tweaked, statuses) = apply(plan, file);
    if let Some(idx) = check_index
        && let Some(Status::Gone(reason)) = statuses.get(idx)
    {
        return Err(reason.clone());
    }
    tweaked.build()?;
    Ok(())
}

/// Set one or more top-level fields on the target at `path`.
///
/// Merges into an existing `set` on `path` (preserving the first `was` and
/// dropping keys returned to `was`), or edits an `add` tweak in place when
/// `path` names a step added by this tweak file.
pub fn set(
    plan: &Plan,
    file: &TweakFile,
    path: &str,
    fields: BTreeMap<String, Value>,
) -> Result<TweakFile, String> {
    if fields.is_empty() {
        return Err("no fields given".into());
    }
    if fields.contains_key("op") || fields.contains_key("id") {
        return Err("may not change op or id".into());
    }
    let mut next = file.clone();
    // Editing a step created by an `add` tweak updates that `add` in place.
    if let Some(idx) = next
        .tweaks
        .iter()
        .position(|t| t.added_step_path().as_deref() == Some(path))
    {
        let Tweak::Add { add, .. } = &mut next.tweaks[idx] else {
            unreachable!()
        };
        let base = to_object(add)?;
        let merged = merge_fields(&base, &fields);
        let updated: Step =
            serde_json::from_value(Value::Object(merged)).map_err(|e| format!("{path}: {e}"))?;
        *add = updated;
        validate_build(plan, &next, Some(idx))?;
        return Ok(next);
    }
    if next
        .tweaks
        .iter()
        .any(|t| matches!(t, Tweak::Remove { at, .. } if at == path))
    {
        return Err(format!("{path} is removed; drop the remove tweak first"));
    }
    let base = target_object(plan, path)?;
    let existing = next
        .tweaks
        .iter()
        .position(|t| matches!(t, Tweak::Set { at, .. } if at == path));
    let check_idx = match existing {
        Some(idx) => {
            let Tweak::Set { set, was, .. } = &mut next.tweaks[idx] else {
                unreachable!()
            };
            for (k, v) in fields {
                was.entry(k.clone())
                    .or_insert_with(|| base.get(&k).cloned().unwrap_or(Value::Null));
                set.insert(k, v);
            }
            let merged = merge_fields(&base, set);
            let normalized = roundtrip_target(path, merged)?;
            let mut drop_keys = vec![];
            for (k, v) in set.iter() {
                let old = was.get(k).unwrap_or(&Value::Null);
                let eff = normalized.get(k).unwrap_or(&Value::Null);
                if json_approx_eq(v, old) || json_approx_eq(eff, old) {
                    drop_keys.push(k.clone());
                }
            }
            for k in drop_keys {
                set.remove(&k);
                was.remove(&k);
            }
            if set.is_empty() {
                next.tweaks.remove(idx);
                None
            } else {
                Some(idx)
            }
        }
        None => {
            let mut was = BTreeMap::new();
            for k in fields.keys() {
                was.insert(k.clone(), base.get(k).cloned().unwrap_or(Value::Null));
            }
            let merged = merge_fields(&base, &fields);
            let normalized = roundtrip_target(path, merged)?;
            let mut set = fields;
            let mut drop_keys = vec![];
            for (k, v) in set.iter() {
                let old = was.get(k).unwrap_or(&Value::Null);
                let eff = normalized.get(k).unwrap_or(&Value::Null);
                if json_approx_eq(v, old) || json_approx_eq(eff, old) {
                    drop_keys.push(k.clone());
                }
            }
            for k in drop_keys {
                set.remove(&k);
                was.remove(&k);
            }
            if set.is_empty() {
                None
            } else {
                next.tweaks.push(Tweak::Set {
                    at: path.to_owned(),
                    set,
                    was,
                });
                Some(next.tweaks.len() - 1)
            }
        }
    };
    validate_build(plan, &next, check_idx)?;
    Ok(next)
}

/// Remove the step at `path`.
///
/// Deletes an `add` tweak when `path` names a step added by this tweak file,
/// and replaces any `set` tweak on `path`.
pub fn remove(plan: &Plan, file: &TweakFile, path: &str) -> Result<TweakFile, String> {
    let mut next = file.clone();
    if let Some(idx) = next
        .tweaks
        .iter()
        .position(|t| t.added_step_path().as_deref() == Some(path))
    {
        next.tweaks.remove(idx);
        validate_build(plan, &next, None)?;
        return Ok(next);
    }
    let was = match parse_target(path) {
        Target::PartStep(part, id) => {
            let steps = plan
                .parts
                .get(part)
                .ok_or_else(|| format!("no part {part}"))?;
            let idx = find_step_index(steps, id, false)
                .map_err(|_| format!("no step {id} in part {part}"))?;
            Value::Object(to_object(&steps[idx])?)
        }
        Target::TopStep(id) => {
            let idx = find_step_index(&plan.steps, id, true)?;
            Value::Object(to_object(&plan.steps[idx])?)
        }
        _ => return Err(format!("{path}: remove only acts on steps")),
    };
    if next
        .tweaks
        .iter()
        .any(|t| matches!(t, Tweak::Remove { at, .. } if at == path))
    {
        return Err(format!("{path} is already removed"));
    }
    let entry = Tweak::Remove {
        at: path.to_owned(),
        remove: true,
        was,
    };
    let check_idx = if let Some(idx) = next
        .tweaks
        .iter()
        .position(|t| matches!(t, Tweak::Set { at, .. } if at == path))
    {
        next.tweaks[idx] = entry;
        idx
    } else {
        next.tweaks.push(entry);
        next.tweaks.len() - 1
    };
    validate_build(plan, &next, Some(check_idx))?;
    Ok(next)
}

/// Append a new step to `parent` (a part name, or `"steps"` for the top level),
/// assigning the next `edit-N` id.
pub fn add(
    plan: &Plan,
    file: &TweakFile,
    parent: &str,
    mut step: Step,
) -> Result<(TweakFile, String), String> {
    let existing_steps = if parent == "steps" {
        &plan.steps
    } else {
        plan.parts
            .get(parent)
            .ok_or_else(|| format!("no part {parent}"))?
    };
    let mut next = file.clone();
    if next.next == 0 {
        next.next = 1;
    }
    let id = loop {
        let candidate = format!("edit-{}", next.next);
        next.next = next
            .next
            .checked_add(1)
            .ok_or("tweak id counter overflowed")?;
        let taken_in_plan = existing_steps
            .iter()
            .any(|s| s.id() == Some(candidate.as_str()));
        let taken_in_tweaks = next.tweaks.iter().any(|t| {
            matches!(t, Tweak::Add { at, add } if at == parent && add.id() == Some(candidate.as_str()))
        });
        if !taken_in_plan && !taken_in_tweaks {
            break candidate;
        }
    };
    *step.id_mut() = Some(id.clone());
    next.tweaks.push(Tweak::Add {
        at: parent.to_owned(),
        add: step,
    });
    let idx = next.tweaks.len() - 1;
    validate_build(plan, &next, Some(idx))?;
    Ok((next, id))
}

/// Request a delta on a declared handle. Adds to an existing request on the
/// same handle and drops it when the sum returns to zero.
pub fn nudge(
    plan: &Plan,
    file: &TweakFile,
    handle: &str,
    delta: HandleValue,
) -> Result<TweakFile, String> {
    let name = handle.strip_prefix("handle/").unwrap_or(handle);
    let spec = plan
        .handles
        .get(name)
        .ok_or_else(|| format!("no handle {name}"))?;
    if !delta.is_finite() {
        return Err(format!("handle {name}: delta must be finite"));
    }
    if !delta.matches_kind(spec.kind) {
        return Err(format!("handle {name}: delta does not match handle kind"));
    }
    let path = format!("handle/{name}");
    let mut next = file.clone();
    let check_idx = if let Some(idx) = next
        .tweaks
        .iter()
        .position(|t| matches!(t, Tweak::Delta { at, .. } if at == &path))
    {
        let Tweak::Delta {
            delta: existing, ..
        } = &mut next.tweaks[idx]
        else {
            unreachable!()
        };
        let sum = existing
            .checked_add(delta)
            .ok_or_else(|| format!("handle {name}: delta does not match existing tweak"))?;
        if sum.is_zero() {
            next.tweaks.remove(idx);
            None
        } else {
            *existing = sum;
            Some(idx)
        }
    } else if delta.is_zero() {
        None
    } else {
        next.tweaks.push(Tweak::Delta {
            at: path,
            delta,
            was: spec.value,
        });
        Some(next.tweaks.len() - 1)
    };
    validate_build(plan, &next, check_idx)?;
    Ok(next)
}

/// How `drop` picks the tweak entry to remove.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropTarget<'a> {
    Index(usize),
    Path(&'a str),
}

/// Drop one tweak by index or path without reusing `next` ids.
pub fn drop_tweak(
    plan: &Plan,
    file: &TweakFile,
    target: DropTarget<'_>,
) -> Result<TweakFile, String> {
    let idx = match target {
        DropTarget::Index(i) => {
            if i >= file.tweaks.len() {
                return Err(format!(
                    "tweak index {i} out of range (have {})",
                    file.tweaks.len()
                ));
            }
            i
        }
        DropTarget::Path(path) => file
            .tweaks
            .iter()
            .position(|t| {
                t.at() == path
                    || t.added_step_path().as_deref() == Some(path)
                    || matches!(t, Tweak::Delta { at, .. } if at.strip_prefix("handle/") == Some(path))
            })
            .ok_or_else(|| format!("no tweak for {path}"))?,
    };
    let mut next = file.clone();
    next.tweaks.remove(idx);
    validate_build(plan, &next, None)?;
    Ok(next)
}
