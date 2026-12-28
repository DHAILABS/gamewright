//! Map the play runtime's catalog into game-defined editor collections.
use super::*;

pub(super) const ITEM: &str = "item_type";
pub(super) const ENEMY: &str = "enemy_type";
pub(super) fn target(kind: &str) -> Option<&'static str> {
    match kind {
        "item" => Some(ITEM),
        "foe" => Some(ENEMY),
        _ => None,
    }
}

pub(super) fn register(kinds: &mut BTreeMap<String, Kind>) {
    for (kind, title, singular, placement) in [
        (ITEM, "Items", "Item", "item"),
        (ENEMY, "Enemies", "Enemy", "foe"),
    ] {
        let mut defaults = BTreeMap::new();
        let mut fields = BTreeMap::new();
        let mut sections: Vec<(String, Vec<String>)> = vec![];
        let mut field = |group: &str, key: &str, schema, default| {
            if sections.last().is_none_or(|(g, _)| g != group) {
                sections.push((group.to_owned(), vec![]));
            }
            sections.last_mut().unwrap().1.push(key.to_owned());
            defaults.insert(key.to_owned(), default);
            fields.insert(key.to_owned(), schema);
        };
        let choice =
            |options: &[&str]| Field::Choice(options.iter().map(|s| s.to_string()).collect());
        field(
            "Identity",
            "Name",
            Field::Text,
            json!(format!("New {}", singular.to_lowercase())),
        );
        field("Identity", "Description", Field::Text, json!(""));
        field(
            "Identity",
            "Tint",
            Field::Color,
            if kind == ITEM {
                json!([255, 189, 45])
            } else {
                json!([157, 52, 53])
            },
        );
        if kind == ITEM {
            field(
                "Inventory",
                "Category",
                choice(&[
                    "Material",
                    "Quest",
                    "Consumable",
                    "Weapon",
                    "Armour",
                    "Treasure",
                ]),
                json!("Material"),
            );
            field(
                "Inventory",
                "Rarity",
                choice(&["Common", "Uncommon", "Rare", "Epic", "Legendary"]),
                json!("Common"),
            );
            field("Inventory", "Value", number(0., 1e9, 1.), json!(1));
            field(
                "Interaction",
                "Pickup",
                Field::Text,
                json!("Item collected."),
            );
        } else {
            field("Combat", "Health", number(1., 65535., 1.), json!(2));
            field("Combat", "Damage", number(0., 65535., 1.), json!(1));
            field(
                "Rewards",
                "Drop",
                Field::Reference {
                    kind: ITEM.into(),
                    optional: true,
                },
                json!(""),
            );
            field("Rewards", "Defeat", Field::Text, json!("Enemy defeated."));
        }
        kinds.insert(
            kind.into(),
            Kind {
                collection: Some(Collection {
                    title: title.into(),
                    singular: singular.into(),
                    placement: Some(placement.into()),
                    sections,
                }),
                fields,
                defaults: Some(defaults),
                spatial_only: false,
                accepts: vec![],
            },
        );
    }
}

// Give legacy placements a stable definition on read. Opening a file never writes it.
pub(super) fn read(doc: &Value, parts: &mut Parts) -> Result<()> {
    let catalog = &doc["catalog"];
    if let Some(defs) = catalog["definitions"].as_object() {
        for (id, value) in defs {
            let kind = match value["kind"].as_str() {
                Some("item") => ITEM,
                Some("enemy") => ENEMY,
                _ => anyhow::bail!("Unknown definition {id}"),
            };
            let mut values = BTreeMap::new();
            for (key, v) in value.as_object().context("Invalid definition")? {
                if key != "kind" {
                    let mut name = key.clone();
                    name.get_mut(..1)
                        .context("Invalid field")?
                        .make_ascii_uppercase();
                    values.insert(name, v.clone());
                }
            }
            ensure!(
                parts
                    .insert(
                        id.clone(),
                        Part {
                            kind: kind.into(),
                            values,
                            needs: vec![]
                        }
                    )
                    .is_none(),
                "Duplicate ID {id}"
            );
        }
    }
    for (id, o) in doc["objects"].as_object().context("Missing objects")? {
        let Some(kind) = target(&parts[id].kind) else {
            continue;
        };
        let key = if let Some(key) = catalog["bindings"][id].as_str() {
            key.to_owned()
        } else {
            let mut key = format!("{}_{}", if kind == ITEM { "item" } else { "enemy" }, id);
            while parts.contains_key(&key) {
                key.push('_');
            }
            let mut name = id.replace('_', " ");
            if let Some(c) = name.get_mut(..1) {
                c.make_ascii_uppercase();
            }
            let line = o["line"].as_str().unwrap_or_default();
            let mut values = BTreeMap::from([
                ("Name".into(), json!(name)),
                ("Description".into(), json!("")),
                ("Tint".into(), o["color"].clone()),
            ]);
            if kind == ITEM {
                values.extend([
                    ("Category".into(), json!("Quest")),
                    ("Rarity".into(), json!("Common")),
                    ("Value".into(), json!(1)),
                    ("Pickup".into(), json!(line)),
                ]);
            } else {
                values.extend([
                    ("Health".into(), o["hp"].clone()),
                    ("Damage".into(), json!(1)),
                    ("Drop".into(), json!("")),
                    ("Defeat".into(), json!(line)),
                ]);
            }
            parts.insert(
                key.clone(),
                Part {
                    kind: kind.into(),
                    needs: vec![],
                    values,
                },
            );
            key
        };
        let values = &mut parts.get_mut(id).unwrap().values;
        values.remove("Dialogue");
        values.remove("Tint");
        values.insert("Definition".into(), json!(key));
    }
    Ok(())
}

pub(super) fn write(doc: &mut Value, old: &Parts, draft: &Parts) -> Result<()> {
    let related = |p: &Part| matches!(p.kind.as_str(), ITEM | ENEMY | "item" | "foe");
    if !draft
        .iter()
        .any(|(id, p)| related(p) && old.get(id) != Some(p))
        && !old
            .iter()
            .any(|(id, p)| related(p) && !draft.contains_key(id))
    {
        return Ok(());
    }
    let mut catalog = json!({"definitions":{},"bindings":{}});
    for (id, p) in draft {
        if matches!(p.kind.as_str(), ITEM | ENEMY) {
            let mut def = json!({"kind": if p.kind==ITEM {"item"} else {"enemy"}});
            for (k, v) in &p.values {
                def[k.to_ascii_lowercase()] = v.clone();
            }
            catalog["definitions"][id] = def;
        } else if target(&p.kind).is_some() {
            let key = p.values["Definition"]
                .as_str()
                .context("Missing definition")?;
            catalog["bindings"][id] = json!(key);
            let def = &draft[key].values;
            let obj = &mut doc["objects"][id];
            obj["color"] = def["Tint"].clone();
            if p.kind == "foe" {
                obj["hp"] = def["Health"].clone();
                obj["line"] = def["Defeat"].clone();
            } else {
                obj["line"] = def["Pickup"].clone();
            }
        }
    }
    doc["catalog"] = catalog;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Document;
    fn fixture() -> (tempfile::TempDir, WorldHost, Document) {
        let dir = tempfile::tempdir().unwrap();
        sample(dir.path()).unwrap();
        let host = WorldHost::open(dir.path()).unwrap();
        let doc = Document::new(host.project.clone()).unwrap();
        (dir, host, doc)
    }
    #[test]
    fn shared_enemy_loot_and_history() {
        let (dir, mut host, mut doc) = fixture();
        doc.add(ITEM).unwrap();
        let item = doc.selected.clone();
        doc.draft
            .parts
            .get_mut(&item)
            .unwrap()
            .values
            .insert("Name".into(), json!("Moonstone"));
        let enemy = "enemy_sentinel";
        let stats = &mut doc.draft.parts.get_mut(enemy).unwrap().values;
        stats.insert("Drop".into(), json!(item));
        stats.insert("Damage".into(), json!(2));
        doc.place(enemy).unwrap();
        let second = doc.selected.clone();
        let (_, mut game) = host.candidate(&doc.draft.parts).unwrap();
        let route: gw_cases::Scenario = world::parse(dir.path(), "route.json").unwrap();
        for frame in route.frames {
            for n in 0..frame.ticks {
                game.step(frame.stick.into(), n == 0 && frame.accept)
                    .unwrap();
            }
        }
        assert_eq!(game.state.hp, 3);
        assert_eq!(game.observe()["inventory"][&item], 1);
        assert_eq!(game.observe()["inventory"]["item_amber"], 1);
        doc.draft
            .parts
            .get_mut(enemy)
            .unwrap()
            .values
            .insert("Health".into(), json!(5));
        doc.draft.flags.push(Flag {
            part: enemy.into(),
            task: "Check difficulty".into(),
            resolved: false,
        });
        host.save(doc.draft.clone(), "Shared enemy".into()).unwrap();
        assert_eq!(host.project.parts, doc.draft.parts);
        for id in ["sentinel", &second] {
            assert_eq!(host.doc["objects"][id]["hp"], 5);
        }
        let report = changes(dir.path(), 1).unwrap();
        let edits = report["revisions"][0]["changes"].as_array().unwrap();
        let users = &edits.iter().find(|e| e["part"] == enemy).unwrap()["required_by"];
        assert_eq!(users, &json!([second, "sentinel"]));
        assert_eq!(report["open_tasks"][0]["part"], enemy);
        let path = dir.path().join("copy.zone.json");
        write_zone(&path, Some(dir.path())).unwrap();
        assert_eq!(
            WorldHost::open(&path).unwrap().project.parts,
            doc.draft.parts
        );
        let Reply::Restored(original) = host.handle(Request::Restore { number: 1 }) else {
            panic!()
        };
        assert!(!original.parts.contains_key(&item));
        host.save(original, "Original".into()).unwrap();
        assert_eq!(host.doc["objects"]["sentinel"]["hp"], 2);
        assert!(!host.project.parts.contains_key(&second));
    }

    #[test]
    fn copy_enemy_includes_loot_and_guards_references() {
        let (_a, _, mut doc) = fixture();
        let (_b, host, mut other) = fixture();
        doc.add(ITEM).unwrap();
        let loot = doc.selected.clone();
        doc.add(ENEMY).unwrap();
        let enemy = doc.selected.clone();
        doc.draft
            .parts
            .get_mut(&enemy)
            .unwrap()
            .values
            .insert("Drop".into(), json!(loot));
        other.paste(&doc.copy()).unwrap();
        let copied = other.draft.parts[&other.selected].values["Drop"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(other.draft.parts[&copied], doc.draft.parts[&loot]);
        other.select(&copied, false);
        assert!(other.delete().is_err());
        other.undo();
        assert!(!other.dirty());
        doc.draft
            .parts
            .get_mut(&enemy)
            .unwrap()
            .values
            .insert("Drop".into(), json!("enemy_sentinel"));
        assert!(host.candidate(&doc.draft.parts).is_err());
    }
}
