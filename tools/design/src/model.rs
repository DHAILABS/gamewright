use gw_design_link::*;
use std::collections::{BTreeMap, BTreeSet};

struct Snapshot {
    draft: Draft,
    selected: String,
    group: BTreeSet<String>,
}
pub struct Document {
    pub project: Project,
    pub draft: Draft,
    pub selected: String,
    pub group: BTreeSet<String>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
}
impl Document {
    pub fn new(project: Project) -> Result<Self, String> {
        project.validate(&project.parts)?;
        let draft = Draft {
            parts: project.parts.clone(),
            flags: project.flags.clone(),
        };
        let selected = if draft.parts.contains_key(&project.focus) {
            project.focus.clone()
        } else {
            draft.parts.keys().next().unwrap().clone()
        };
        Ok(Self {
            selected,
            group: BTreeSet::new(),
            project,
            draft,
            undo: vec![],
            redo: vec![],
        })
    }
    pub fn dirty(&self) -> bool {
        self.project.parts != self.draft.parts || self.project.flags != self.draft.flags
    }
    pub fn select(&mut self, id: &str, extend: bool) {
        if !self.draft.parts.contains_key(id) {
            return;
        }
        if extend {
            self.group.insert(self.selected.clone());
            self.group.remove(id);
        } else {
            self.group.clear()
        }
        self.selected = id.into();
    }
    pub fn repair_selection(&mut self) {
        if !self.draft.parts.contains_key(&self.selected) {
            self.selected = self.draft.parts.keys().next().unwrap().clone();
        }
        self.group
            .retain(|id| id != &self.selected && self.draft.parts.contains_key(id));
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            draft: self.draft.clone(),
            selected: self.selected.clone(),
            group: self.group.clone(),
        }
    }
    fn swap(&mut self, mut snapshot: Snapshot) -> Snapshot {
        std::mem::swap(&mut self.draft, &mut snapshot.draft);
        std::mem::swap(&mut self.selected, &mut snapshot.selected);
        std::mem::swap(&mut self.group, &mut snapshot.group);
        snapshot
    }
    pub fn undo(&mut self) {
        if let Some(d) = self.undo.pop() {
            let old = self.swap(d);
            self.redo.push(old);
        }
    }
    pub fn redo(&mut self) {
        if let Some(d) = self.redo.pop() {
            let old = self.swap(d);
            self.undo.push(old);
        }
    }
    pub fn update(&mut self, mut draft: Draft, merge: bool) -> Result<(), String> {
        if draft == self.draft {
            return Ok(());
        }
        // Names are labels. Refresh projected text without changing any IDs.
        if let Some(g) = &self.project.progression
            && g.members.keys().chain(g.tracks.keys()).any(|id| {
                draft.parts.get(id).and_then(|p| p.values.get("Name"))
                    != self.draft.parts[id].values.get("Name")
            })
        {
            g.refresh(&mut draft.parts)?;
        }
        self.project.validate(&draft.parts)?;
        if !merge || self.undo.is_empty() || !self.redo.is_empty() {
            if self.undo.len() >= 100 {
                self.undo.remove(0);
            }
            self.undo.push(self.snapshot());
        }
        self.redo.clear();
        self.draft = draft;
        self.repair_selection();
        Ok(())
    }
    pub fn connect(&mut self, from: &str, to: &str) -> Result<(), String> {
        let mut next = self.draft.clone();
        next.parts
            .get_mut(to)
            .ok_or("Missing destination")?
            .needs
            .push(from.into());
        self.update(next, false)?;
        self.select(to, false);
        Ok(())
    }
    fn fresh(&self, base: &str, parts: &Parts) -> String {
        let stem: String = base
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        (2..)
            .map(|n| format!("{stem}_{n}"))
            .find(|id| !parts.contains_key(id) && !self.project.parts.contains_key(id))
            .unwrap()
    }
    pub fn place(&mut self, key: &str) -> Result<(), String> {
        let kind = self.project.kinds[&self.draft.parts[key].kind]
            .collection
            .as_ref()
            .and_then(|c| c.placement.clone())
            .ok_or("No placement type")?;
        self.create(&kind, Some(key))
    }
    pub fn add(&mut self, kind: &str) -> Result<(), String> {
        self.create(kind, None)
    }
    fn create(&mut self, kind: &str, definition: Option<&str>) -> Result<(), String> {
        let mut values = self
            .project
            .kinds
            .get(kind)
            .ok_or("Unknown placement kind")?
            .defaults
            .clone()
            .ok_or("Game-owned kind")?;
        if let Some(key) = definition {
            values.insert("Definition".into(), serde_json::json!(key));
        }
        let id = self.fresh(definition.unwrap_or(kind), &self.draft.parts);
        let mut next = self.draft.clone();
        next.parts.insert(
            id.clone(),
            Part {
                kind: kind.to_string(),
                values,
                needs: vec![],
            },
        );
        self.update(next, false)?;
        self.select(&id, false);
        Ok(())
    }
    fn selection(&self) -> Parts {
        self.group
            .iter()
            .chain([&self.selected])
            .map(|id| (id.clone(), self.draft.parts[id].clone()))
            .collect()
    }
    pub fn copy(&self) -> String {
        let mut parts = self.selection();
        let mut stack: Vec<_> = parts.keys().cloned().collect();
        while let Some(id) = stack.pop() {
            for key in self.project.references(&self.draft.parts[&id]) {
                if !parts.contains_key(key) {
                    parts.insert(key.into(), self.draft.parts[key].clone());
                    stack.push(key.into());
                }
            }
        }
        let inputs: BTreeMap<_, _> = parts
            .values()
            .flat_map(|p| &p.needs)
            .filter(|k| !parts.contains_key(*k))
            .map(|key| (key, &self.draft.parts[key].kind))
            .collect();
        serde_json::json!({"gamewright_parts":1,"selected":self.selected,"parts":parts,"inputs":inputs}).to_string()
    }
    pub fn paste(&mut self, text: &str) -> Result<(), String> {
        let invalid = "Expected a Gamewright parts selection";
        let data: serde_json::Value = serde_json::from_str(text).map_err(|_| invalid)?;
        if data["gamewright_parts"] != 1 {
            return Err(invalid.into());
        }
        let selected = data["selected"].as_str().ok_or(invalid)?;
        let mut parts: Parts =
            serde_json::from_value(data["parts"].clone()).map_err(|_| invalid)?;
        if !parts.contains_key(selected) {
            return Err(invalid.into());
        }
        for source in parts
            .values()
            .flat_map(|p| &p.needs)
            .filter(|key| !parts.contains_key(*key))
        {
            if !self
                .draft
                .parts
                .get(source)
                .is_some_and(|p| data["inputs"][source] == p.kind)
            {
                return Err(format!(
                    "Missing compatible input {source}. Include it when copying."
                ));
            }
        }
        // Reuse an identical dependency only when its own references also match.
        let mut reuse: BTreeSet<String> = parts
            .iter()
            .filter(|(id, p)| {
                id.as_str() != selected
                    && self
                        .project
                        .kinds
                        .get(&p.kind)
                        .is_some_and(|k| k.collection.is_some())
                    && self.draft.parts.get(*id) == Some(p)
            })
            .map(|(id, _)| id.clone())
            .collect();
        loop {
            let before = reuse.clone();
            reuse.retain(|key| {
                self.project
                    .references(&parts[key])
                    .all(|id| before.contains(id))
            });
            if reuse == before {
                break;
            }
        }
        parts.retain(|id, _| !reuse.contains(id));
        self.insert_group(selected, parts)
    }
    pub fn duplicate(&mut self) -> Result<(), String> {
        self.insert_group(&self.selected.clone(), self.selection())
    }
    fn insert_group(&mut self, selected: &str, parts: Parts) -> Result<(), String> {
        let mut next = self.draft.clone();
        let mut ids = BTreeMap::new();
        for (key, part) in parts {
            let id = self.fresh(&key, &next.parts);
            next.parts.insert(id.clone(), part);
            ids.insert(key, id);
        }
        for id in ids.values() {
            let part = next.parts.get_mut(id).unwrap();
            if let Some(schema) = self.project.kinds.get(&part.kind) {
                for (key, v) in &mut part.values {
                    if matches!(schema.fields.get(key), Some(Field::Reference { .. }))
                        && let Some(remap) = v.as_str().and_then(|s| ids.get(s))
                    {
                        *v = serde_json::json!(remap);
                    }
                }
            }
            for key in &mut part.needs {
                if let Some(remap) = ids.get(key) {
                    *key = remap.clone();
                }
            }
        }
        self.update(next, false)?;
        self.selected = ids.remove(selected).unwrap();
        self.group = ids
            .into_values()
            .filter(|id| {
                self.project.kinds[&self.draft.parts[id].kind]
                    .collection
                    .is_none()
            })
            .collect();
        Ok(())
    }
    pub fn visible(&self, part: &Part, zone: bool) -> bool {
        self.project.kinds[&part.kind].collection.is_none()
            && (zone || !self.project.zone || !self.project.kinds[&part.kind].spatial_only)
    }
    pub fn delete(&mut self) -> Result<(), String> {
        let mut next = self.draft.clone();
        next.parts
            .retain(|id, _| id != &self.selected && !self.group.contains(id));
        for (id, p) in &next.parts {
            if let Some(key) = self
                .project
                .references(p)
                .find(|k| !next.parts.contains_key(*k))
            {
                return Err(format!("Remove the reference to {key} on {id} first"));
            }
        }
        if self.project.zone
            && let Some(start) = next.parts.get("@spawn")
            && let Some(goal) = start.values.get("Finish ID").and_then(|v| v.as_str())
            && !next.parts.contains_key(goal)
        {
            return Err("Choose another Finish ID on Spawn first".into());
        }
        if let Some((id, _)) = next
            .parts
            .iter()
            .find(|(_, p)| p.needs.iter().any(|s| !next.parts.contains_key(s)))
        {
            return Err(format!("Disconnect the input on {id} first"));
        }
        if next
            .flags
            .iter()
            .any(|f| !f.resolved && !next.parts.contains_key(&f.part))
        {
            return Err("Resolve the open flags first".into());
        }
        self.update(next, false)
    }
}
