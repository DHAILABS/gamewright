//! Fault isolation for built zones. Keep the normal authoring checks and
//! always run the full geometry and travel checks on the surviving plan.
use super::*;
use serde_json::Value;
use std::{fs, path::Path};

/// Read a packaged scene, leaving out faulty visual declarations and their uses.
pub fn read_zone(path: &Path) -> Result<Read, String> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (source, skipped) = zone_source(path, &bytes)?;
    let mut read = tweak::apply_file(source, path, |file| fs::read(file))?;
    read.plan.prepare_art(skipped);
    Ok(read)
}

/// Play needs only the finished plan. Keep no separate editing copy of an
/// untweaked zone, and accept the bytes the host has already read.
pub fn read_zone_bytes(path: &Path, bytes: &[u8]) -> Result<(Plan, Vec<tweak::Status>), String> {
    let (source, skipped) = zone_source(path, bytes)?;
    let (mut plan, statuses) = if source.tweaks.is_some() {
        let read = tweak::apply_file(source, path, |file| fs::read(file))?;
        (read.plan, read.statuses)
    } else {
        (source, vec![])
    };
    plan.prepare_art(skipped);
    Ok((plan, statuses))
}

fn zone_source(path: &Path, bytes: &[u8]) -> Result<(Plan, HashSet<String>), String> {
    let mut skipped = HashSet::new();
    let source = serde_json::from_slice::<Plan>(bytes).or_else(|_| {
        // Only on a schema error, try the named art entries individually. A
        // missing or unreadable solid flag must never opt a model out of collision.
        let mut doc: Value = serde_json::from_slice(bytes)?;
        if let Some(models) = doc.get_mut("models").and_then(Value::as_object_mut) {
            for (id, item) in models.iter() {
                if let Err(e) = ModelFile::deserialize(item) {
                    if item.get("solid").and_then(Value::as_bool) != Some(false) {
                        return Err(serde::de::Error::custom(format!("Model {id}: {e}")));
                    }
                    eprintln!("Model {id}: {e}. Left out");
                    skipped.insert(id.clone());
                }
            }
            models.retain(|id, _| !skipped.contains(id));
        }
        discard_invalid::<Effect>(&mut doc, "effects");
        discard_invalid::<Light>(&mut doc, "lights");
        discard_invalid::<Surface>(&mut doc, "surfaces");
        discard_invalid::<CrackStyle>(&mut doc, "cracks");
        if let Some(rules) = doc.pointer_mut("/terrain/cover/rules").and_then(Value::as_array_mut) {
            rules.retain(|rule| match CoverRule::deserialize(rule) {
                Ok(_) => true,
                Err(e) => {
                    eprintln!("Cover rule {}: {e}. Left out", rule["id"]);
                    false
                }
            });
        }
        serde_json::from_value(doc)
    }).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((source, skipped))
}

fn discard_invalid<T: serde::de::DeserializeOwned>(doc: &mut Value, key: &str) {
    if let Some(items) = doc.get_mut(key).and_then(Value::as_object_mut) {
        items.retain(|id, item| match T::deserialize(&*item) {
            Ok(_) => true,
            Err(e) => {
                eprintln!("{key} {id}: {e}. Left out");
                false
            }
        });
    }
}

impl Plan {
    fn prepare_art(&mut self, mut skipped: HashSet<String>) {
        self.effects.retain(|id, effect| {
            if let Some(e) = effect.fault() {
                eprintln!("Effect {id}: {e}. Left out");
                return false;
            }
            !id.trim().is_empty()
        });
        let effects = &self.effects;
        let mut unknown = HashSet::new();
        let mut keep_light = |id: &str, light: &mut Light| {
            if let Some(e) = light.fault() {
                eprintln!("Light {id}: {e}. Left out");
                return false;
            }
            if let Some(fx) = &light.effect && !effects.contains_key(fx) {
                if unknown.insert(fx.clone()) { eprintln!("Missing effect {fx}"); }
                light.effect = None;
            }
            true
        };
        self.lights.retain(|id, light| !id.trim().is_empty() && keep_light(id, light));
        for (id, model) in &mut self.models {
            model.lights.retain_mut(|light| keep_light(id, light));
        }
        if let Some(e) = self.lantern.as_ref().and_then(Lantern::fault) {
            eprintln!("Lantern: {e}. Using the default");
            self.lantern = None;
        }
        for (id, model) in &self.models {
            if !model.solid && let Err(e) = self.validate_model(id, model) {
                eprintln!("{e}. Left out");
                skipped.insert(id.clone());
            }
        }
        self.models.retain(|id, _| !skipped.contains(id));
        for style in self.cracks.values_mut() {
            if let Some(plants) = &mut style.plants {
                plants.models.retain(|id| self.models.contains_key(id));
                if plants.models.is_empty() { style.plants = None; }
            }
        }
        let cracks = std::mem::take(&mut self.cracks);
        for (id, style) in cracks {
            if let Err(e) = style.validate(self) {
                eprintln!("Crack {id}: {e}. Left out");
            } else if !id.trim().is_empty() {
                self.cracks.insert(id, style);
            }
        }
        // Removing a coat can leave another surface without its pictures.
        while let Some((id, fault)) = self.surfaces.iter().find_map(|(id, s)| {
            self.validate_surface(id, s).err().map(|e| (id.clone(), e))
        }) {
            eprintln!("{fault}. Using the palette");
            self.surfaces.remove(&id);
        }
        for model in self.models.values_mut() {
            if model.surface.as_ref().is_some_and(|s| !self.surfaces.contains_key(s)) {
                model.surface = None;
            }
            if model.relief.as_ref().is_some_and(|s| !self.surfaces.contains_key(s)) {
                model.relief = None;
                model.relief_strength = None;
            }
        }
        if let Some(mut cover) = self.terrain.as_mut().and_then(|t| t.cover.take()) {
            let terrain = self.terrain.as_ref().unwrap();
            let mut seen = HashSet::new();
            cover.rules.retain_mut(|rule| {
                rule.models.retain(|id, _| self.models.contains_key(id));
                if rule.models.is_empty() { return false; }
                let one = Cover { seed: cover.seed, clear: None, rules: vec![rule.clone()] };
                if let Err(e) = one.validate(self, terrain) {
                    eprintln!("{e}. Left out");
                    return false;
                }
                if !seen.insert(rule.id.clone()) {
                    eprintln!("Duplicate cover rule {}. Left out", rule.id);
                    return false;
                }
                true
            });
            self.terrain.as_mut().unwrap().cover = Some(cover);
        }
        for steps in self.parts.values_mut().chain(std::iter::once(&mut self.steps)) {
            steps.retain_mut(|step| {
                let Step::Mark { id, kind, motion, width, rides, .. } = step else { return true };
                if !kind.starts_with(CRACK) { *width = None; }
                if !kind.starts_with(MODEL) { *motion = None; }
                if kind.starts_with(CRACK) {
                    *rides = None;
                    if id.is_none() || width.is_some_and(|v| !valid_width(v)) {
                        eprintln!("Mark {kind}: missing crack id or invalid width. Left out");
                        return false;
                    }
                }
                if let Some(id) = kind.strip_prefix(MODEL) {
                    if skipped.contains(id) { return false; }
                    if let Some(e) = motion.as_ref().and_then(Motion::fault) {
                        eprintln!("Mark {kind}: {e}. Motion left out");
                        *motion = None;
                    }
                }
                if let Some(id) = kind.strip_prefix(LIGHT) { return self.lights.contains_key(id); }
                if let Some(id) = kind.strip_prefix(EFFECT) { return self.effects.contains_key(id); }
                if let Some(id) = kind.strip_prefix(CRACK) {
                    return self.cracks.contains_key(id) || CRACK_STYLES.contains(&id);
                }
                true
            });
        }
    }
}
