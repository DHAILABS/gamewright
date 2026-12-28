//! Three-way merge by authored identity. Only graph node lists have identity
//! semantics. Coordinates, arbitrary component arrays and order stay atomic.
use super::{Result, parse};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

fn graph(doc: &mut Value) -> &mut Value {
    if doc.get("graph").is_some() {
        &mut doc["graph"]
    } else {
        doc
    }
}
fn index(list: &mut Value, nested: bool) -> Result<()> {
    let items = list.as_array_mut().ok_or("expected an array of nodes")?;
    let mut order = vec![];
    let mut keyed = Map::new();
    for mut item in std::mem::take(items) {
        let id = item["id"].as_str().ok_or("missing id")?.to_owned();
        if nested && let Some(children) = item.get_mut("children") {
            index(children, true)?;
        }
        order.push(id.clone());
        if keyed.insert(id, item).is_some() {
            return Err("duplicate node".into());
        }
    }
    *list = json!({"order":order,"by_id":keyed});
    Ok(())
}
fn unindex(list: &mut Value, nested: bool) -> Result<()> {
    let order = list["order"].take();
    let keyed = list["by_id"].as_object_mut().ok_or("missing node map")?;
    let mut items = vec![];
    for id in order.as_array().ok_or("missing node order")? {
        let mut item = keyed
            .remove(id.as_str().ok_or("invalid id")?)
            .ok_or("ordering references deleted node")?;
        if nested && let Some(children) = item.get_mut("children") {
            unindex(children, true)?;
        }
        items.push(item)
    }
    if !keyed.is_empty() {
        return Err("ordering omits nodes".into());
    }
    *list = Value::Array(items);
    Ok(())
}
fn convert(doc: &mut Value, op: fn(&mut Value, bool) -> Result<()>) -> Result<()> {
    let g = graph(doc);
    op(&mut g["instances"], false)?;
    for list in g["prefabs"]
        .as_object_mut()
        .ok_or("missing prefabs")?
        .values_mut()
    {
        op(list, true)?;
    }
    Ok(())
}
fn child(path: &str, key: &str) -> String {
    format!("{path}/{}", key.replace('~', "~0").replace('/', "~1"))
}
fn reconcile(
    path: &str,
    base: Option<&Value>,
    left: Option<&Value>,
    right: Option<&Value>,
    conflicts: &mut Vec<String>,
) -> Option<Value> {
    if left == right || base == right {
        return left.cloned();
    }
    if base == left {
        return right.cloned();
    }
    if let (Some(Value::Object(l)), Some(Value::Object(r))) = (left, right)
        && let Some(Value::Object(b)) = base
    {
        let mut result = Map::new();
        for k in b
            .keys()
            .chain(l.keys())
            .chain(r.keys())
            .collect::<BTreeSet<_>>()
        {
            if let Some(value) = reconcile(&child(path, k), b.get(k), l.get(k), r.get(k), conflicts)
            {
                result.insert(k.clone(), value);
            }
        }
        return Some(Value::Object(result));
    }
    conflicts.push(path.to_owned());
    None
}

pub(super) fn merge(mut base: Value, mut left: Value, mut right: Value) -> Result<Value> {
    if [&left, &right]
        .iter()
        .any(|v| v.get("graph").is_some() != base.get("graph").is_some())
    {
        return Err("scene wrapper changed".into());
    }
    for doc in [&mut base, &mut left, &mut right] {
        parse(doc)?;
        convert(doc, index)?;
    }
    let mut conflicts = vec![];
    let merged = reconcile("", Some(&base), Some(&left), Some(&right), &mut conflicts);
    if !conflicts.is_empty() {
        return Err(json!({"version":1,"conflicts":conflicts})
            .to_string()
            .into());
    }
    let mut out = merged.ok_or("scene deleted")?;
    convert(&mut out, unindex)?;
    parse(&out)?;
    Ok(out)
}
fn entities(doc: &Value) -> Result<BTreeMap<String, Value>> {
    let scene = parse(doc)?;
    let mut out = BTreeMap::new();
    for i in &scene.instances {
        out.insert(i.id.clone(), json!({"prefab":i.prefab,"world":i.local}));
    }
    for e in scene.resolve()? {
        out.insert(e.path.clone(), serde_json::to_value(e)?);
    }
    Ok(out)
}
fn differences(a: Option<&Value>, b: Option<&Value>, path: &str, out: &mut Vec<String>) {
    if a == b {
        return;
    }
    if let (Some(Value::Object(l)), Some(Value::Object(r))) = (a, b) {
        for k in l.keys().chain(r.keys()).collect::<BTreeSet<_>>() {
            differences(l.get(k), r.get(k), &child(path, k), out);
        }
    } else {
        out.push(path.to_owned())
    }
}
pub(super) fn diff(mut before: Value, mut after: Value) -> Result<Value> {
    let a = entities(&before)?;
    let b = entities(&after)?;
    let mut changes = vec![];
    for path in a.keys().chain(b.keys()).collect::<BTreeSet<_>>() {
        let (old, new) = (a.get(path), b.get(path));
        if old != new {
            changes.push(json!({"path":path,"before":old,"after":new}));
        }
    }
    convert(&mut before, index)?;
    convert(&mut after, index)?;
    let mut authored = vec![];
    differences(Some(&before), Some(&after), "", &mut authored);
    Ok(json!({"version":1,"authored":authored,"resolved":changes}))
}
#[cfg(test)]
mod tests {
    use super::*;
    fn room() -> Value {
        serde_json::from_str(include_str!("../../../../games/room/instances.json")).unwrap()
    }
    #[test]
    fn parent_motion_reports_every_moved_descendant() -> Result<()> {
        let base = room();
        let mut next = base.clone();
        next["graph"]["instances"][0]["local"] = json!({"position":[1,0,0]});
        let report = diff(base, next)?;
        assert_eq!(
            report["authored"],
            json!(["/graph/instances/by_id/entrance/local"])
        );
        let items = report["resolved"].as_array().unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!(items[2]["path"], "entrance/frame/gate");
        assert_eq!(items[2]["after"]["world"]["position"], json!([1., 0., 0.]));
        Ok(())
    }
    #[test]
    fn order_does_not_retarget_updates() -> Result<()> {
        let base = room();
        let mut left = base.clone();
        let mut right = base.clone();
        left["graph"]["instances"].as_array_mut().unwrap().reverse();
        left["graph"]["prefabs"]["passage"][0]["children"][0]["component"]["width"] = json!(9);
        right["graph"]["instances"][0]["local"] = json!({"position":[1,0,0]});
        right["spawn"]["note"] = Value::Null;
        let out = merge(base.clone(), left.clone(), right.clone())?;
        assert_eq!(merge(base, right, left)?, out);
        assert_eq!(out["graph"]["instances"][1]["id"], "entrance");
        assert_eq!(out["graph"]["instances"][1]["local"]["position"][0], 1);
        assert!(out["spawn"].get("note").is_some());
        let entities = entities(&out)?;
        assert_eq!(entities["entrance/frame/gate"]["component"]["width"], 9);
        assert_eq!(entities["east/frame/gate"]["component"]["width"], 5);
        Ok(())
    }
    #[test]
    fn conflicts_include_deleted_ids_and_atomic_vectors() {
        let base = room()["graph"].take();
        let mut left = base.clone();
        let mut right = base.clone();
        left["instances"].as_array_mut().unwrap().remove(0);
        right["instances"][0]["local"] = json!({"position":[2,0,0]});
        left["instances"][0]["local"]["position"][1] = json!(4);
        right["instances"][1]["local"]["position"][0] = json!(3);
        let err = merge(base, left, right).unwrap_err().to_string();
        let value: Value = serde_json::from_str(&err).unwrap();
        assert_eq!(
            value["conflicts"],
            json!([
                "/instances/by_id/east/local/position",
                "/instances/by_id/entrance"
            ])
        );
    }
    #[test]
    fn independently_valid_branches_may_leave_stale_overrides() {
        let mut base = room();
        base["graph"]["instances"].as_array_mut().unwrap().pop();
        let mut left = base.clone();
        left["graph"]["prefabs"]["passage"][0]["children"] = json!([]);
        let right = room();
        assert!(
            merge(base, left, right)
                .unwrap_err()
                .to_string()
                .contains("override has no target")
        );
    }
}
