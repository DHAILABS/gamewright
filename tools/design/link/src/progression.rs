//! Ordered grants with one authoritative list per owner. Both ends of the
//! relationship can edit the list. Everything else is a checked projection.
use super::*;
use serde_json::json;

pub const DIRECT: &str = "Kit abilities";
pub const OWNERS: &str = "Classes";
pub const INHERITED: &str = "Inherited";
pub const DESCENDANTS: &str = "Inherited by";
pub const SUMMARY: &str = "Unlocks";
pub const FIRST: &str = "First level";
pub const KIT: &str = "Kit";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Track {
    pub start: u32,
    /// Exclusive upper bound, if the game has a next tier.
    pub end: Option<u32>,
    pub ancestors: Vec<String>,
    pub kit: String,
    pub file: String,
    pub existing: bool,
    pub keep_empty: bool,
    /// Direct dependencies (e.g. routines) and dependencies satisfied by an ancestor.
    pub required: BTreeMap<String, String>,
    pub required_on_path: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Progression {
    pub tracks: BTreeMap<String, Track>,
    /// True for grants that take up one level, false for unlevelled grants.
    pub members: BTreeMap<String, bool>,
}

#[derive(Debug, Clone)]
pub enum Change {
    Move(u32),
    Add(String),
    Remove,
    Replace(String),
}

type Projection = BTreeMap<String, BTreeMap<String, Value>>;

pub fn grants(owner: &Part) -> Vec<String> {
    owner
        .values
        .get(DIRECT)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect()
}

impl Progression {
    pub fn derived(&self, id: &str, field: &str) -> bool {
        (self.tracks.contains_key(id) && matches!(field, KIT | SUMMARY | INHERITED | "Branch"))
            || (self.members.contains_key(id)
                && matches!(field, FIRST | SUMMARY | OWNERS | DESCENDANTS))
    }

    pub fn level(&self, owner: &str, list: &[String], member: &str) -> Option<u32> {
        if !self.members.get(member).copied()? {
            return None;
        }
        let i = list.iter().position(|m| m == member)?;
        self.tracks
            .get(owner)?
            .start
            .checked_add(list[..i].iter().filter(|m| self.members[*m]).count() as u32)
    }

    /// Operate on a candidate only. Rebuild inverse links before returning
    /// the candidate to the caller for preview and a single undo step.
    pub fn plan(
        &self,
        parts: &Parts,
        owner: &str,
        member: &str,
        change: Change,
    ) -> Result<Parts, String> {
        let track = self.tracks.get(owner).ok_or("Unknown progression track")?;
        let mut list = grants(&parts[owner]);
        if let Change::Add(key) = change {
            list.push(key);
        } else {
            let i = list
                .iter()
                .position(|m| m == member)
                .ok_or("Edit the class that grants this ability")?;
            match change {
                Change::Move(to) => {
                    let level = self
                        .level(owner, &list, member)
                        .ok_or("World abilities have no level")?;
                    let slots: Vec<_> = list
                        .iter()
                        .enumerate()
                        .filter_map(|(i, m)| self.members[m].then_some(i))
                        .collect();
                    let from = (level - track.start) as usize;
                    let dest = to
                        .checked_sub(track.start)
                        .ok_or("Level precedes the start of this class")?
                        as usize;
                    if dest >= slots.len() {
                        return Err(
                            "Levels must stay consecutive. Add another ability to extend this kit."
                                .into(),
                        );
                    }
                    // Rotate only numbered slots, leaving world entries in place.
                    let mut ordered: Vec<_> = slots.iter().map(|i| list[*i].clone()).collect();
                    let moved = ordered.remove(from);
                    ordered.insert(dest, moved);
                    for (index, key) in slots.into_iter().zip(ordered) {
                        list[index] = key;
                    }
                }
                Change::Remove => {
                    list.remove(i);
                }
                Change::Replace(key) => list[i] = key,
                Change::Add(_) => unreachable!(),
            }
        }
        let mut candidate = parts.clone();
        for (id, other) in &self.tracks {
            if other.kit == track.kit {
                candidate
                    .get_mut(id)
                    .unwrap()
                    .values
                    .insert(DIRECT.into(), json!(list));
            }
        }
        self.refresh(&mut candidate)?;
        Ok(candidate)
    }

    fn project(&self, parts: &Parts) -> Result<Projection, String> {
        let mut data = Projection::new();
        let mut first = BTreeMap::<String, u32>::new();
        let mut summaries = BTreeMap::<String, Vec<String>>::new();
        let mut shared = BTreeMap::new();
        let name = |key: &str| {
            parts
                .get(key)
                .and_then(|p| p.values.get("Name"))
                .and_then(Value::as_str)
                .unwrap_or("Unknown")
        };
        for id in self.members.keys() {
            data.insert(
                id.clone(),
                BTreeMap::from([(OWNERS.into(), json!([])), (DESCENDANTS.into(), json!([]))]),
            );
        }
        for (id, track) in &self.tracks {
            let owner = parts.get(id).ok_or_else(|| format!("Missing {id}"))?;
            let list = grants(owner);
            if owner.values.get(DIRECT) != Some(&json!(list)) {
                return Err(format!("Invalid grants on {id}"));
            }
            if let Some(prior) = shared.insert(&track.kit, &owner.values[DIRECT])
                && prior != &owner.values[DIRECT]
            {
                return Err(format!("Conflicting edits to shared kit {}", track.kit));
            }
            let mut inherited = vec![];
            for parent in &track.ancestors {
                for key in grants(parts.get(parent).ok_or("Missing ancestor")?) {
                    if !inherited.contains(&key) {
                        inherited.push(key);
                    }
                }
            }
            let mut seen = BTreeSet::new();
            let mut lines = vec![];
            let mut level = track.start;
            for key in &list {
                let timed = *self
                    .members
                    .get(key)
                    .ok_or_else(|| format!("Unknown ability {key}"))?;
                if !seen.insert(key) || inherited.contains(key) {
                    return Err(format!(
                        "{} already learns {} on this path",
                        name(id),
                        name(key)
                    ));
                }
                let at = if timed {
                    if track.end.is_some_and(|end| level >= end) {
                        return Err(format!(
                            "{} has no free level before the next tier. Replace an ability instead.",
                            name(id)
                        ));
                    }
                    first
                        .entry(key.clone())
                        .and_modify(|n| *n = (*n).min(level))
                        .or_insert(level);
                    let at = format!("Level {level}");
                    level = level.checked_add(1).ok_or("Level overflow")?;
                    at
                } else {
                    "World".into()
                };
                lines.push(format!("{at} · {}", name(key)));
                summaries
                    .entry(key.clone())
                    .or_default()
                    .push(format!("{} · {at}", name(id)));
            }
            for (key, reason) in &track.required {
                if !list.contains(key) {
                    return Err(format!("{} needs {} for {reason}", name(id), name(key)));
                }
            }
            for key in &track.required_on_path {
                if !list.contains(key) && !inherited.contains(key) {
                    return Err(format!(
                        "{} modifies {}. Keep it in that class or an ancestor.",
                        name(id),
                        name(key)
                    ));
                }
            }
            for (keys, reverse) in [(&list, OWNERS), (&inherited, DESCENDANTS)] {
                for key in keys {
                    data.get_mut(key)
                        .ok_or("Unknown inherited ability")?
                        .get_mut(reverse)
                        .unwrap()
                        .as_array_mut()
                        .unwrap()
                        .push(json!(id));
                }
            }
            let kit = if list.is_empty() && !track.keep_empty {
                "none"
            } else {
                &track.kit
            };
            let summary = if lines.is_empty() {
                "No new abilities".into()
            } else {
                lines.join("\n")
            };
            data.insert(
                id.clone(),
                BTreeMap::from([
                    (
                        "Branch".into(),
                        json!(name(track.ancestors.first().unwrap_or(id))),
                    ),
                    (KIT.into(), json!(kit)),
                    (SUMMARY.into(), json!(summary)),
                    (INHERITED.into(), json!(inherited)),
                ]),
            );
        }
        for id in self.members.keys() {
            let text = summaries
                .get(id)
                .map(|v| v.join("\n"))
                .unwrap_or_else(|| "No direct class unlock".into());
            let fields = data.get_mut(id).unwrap();
            fields.insert(SUMMARY.into(), json!(text));
            fields.insert(FIRST.into(), json!(first.get(id).map(u32::to_string)));
        }
        Ok(data)
    }

    pub fn refresh(&self, parts: &mut Parts) -> Result<(), String> {
        for (id, values) in self.project(parts)? {
            parts
                .get_mut(&id)
                .ok_or("Missing progression record")?
                .values
                .extend(values);
        }
        Ok(())
    }

    pub fn validate(&self, parts: &Parts) -> Result<(), String> {
        for (id, values) in self.project(parts)? {
            for (key, value) in values {
                if parts.get(&id).and_then(|p| p.values.get(&key)) != Some(&value) {
                    return Err(format!("Stale progression link on {id} / {key}"));
                }
            }
        }
        Ok(())
    }
}
