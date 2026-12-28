//! Sorting and exact-match filters for scalar fields and linked records.
use super::*;
use serde_json::Value;
use std::{cmp::Ordering, collections::BTreeSet};

#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub(super) struct Order {
    sort: String,
    descending: bool,
    filter: String,
    selected: Option<String>,
    query: String,
}

fn scalar(value: &Value) -> String {
    if value.is_null() {
        return String::new();
    }
    value
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| value.to_string())
}
fn values<'a>(p: &'a Part, key: &str) -> &'a [Value] {
    let Some(value) = p.values.get(key).filter(|v| !v.is_null()) else {
        return &[];
    };
    value
        .as_array()
        .map_or(std::slice::from_ref(value), Vec::as_slice)
}
fn title(doc: &Document, v: &str) -> String {
    if v.is_empty() {
        "None".into()
    } else if doc.draft.parts.contains_key(v) {
        catalog::name(doc, v)
    } else {
        label(v)
    }
}
fn compare(a: &str, b: &str) -> Ordering {
    match (a.parse::<f64>(), b.parse::<f64>()) {
        (Ok(n), Ok(m)) => n.total_cmp(&m),
        (Ok(_), Err(_)) => Ordering::Less,
        (Err(_), Ok(_)) => Ordering::Greater,
        _ => a.cmp(b),
    }
}
impl Order {
    pub fn controls(ui: &mut Ui, doc: &Document, kind: &str, reveal: bool) -> Self {
        let id = ui.id().with(("ordering", kind));
        let schema = &doc.project.kinds[kind];
        let keys: Vec<_> = schema
            .fields
            .iter()
            .filter(|(key, f)| {
                !matches!(
                    key.as_str(),
                    "Description" | "Effects" | "Unlocks" | "Input" | "Ground speed" | "Look"
                ) && !matches!(
                    f.inner(),
                    Field::Dimensions | Field::Color | Field::Entries(_)
                )
            })
            .map(|(k, _)| k.clone())
            .collect();
        let filters: Vec<_> = keys.iter().filter(|k| k.as_str() != "Name").collect();
        let mut order = ui.data(|d| d.get_temp::<Self>(id)).unwrap_or_default();
        if reveal && !order.includes(&doc.draft.parts[&doc.selected]) {
            order.reset_filter();
        }
        if !keys.contains(&order.sort) {
            order.sort = if schema.fields.contains_key("Tier") {
                "Tier"
            } else {
                "Name"
            }
            .into();
        }
        if !keys.contains(&order.filter) {
            order.filter = ["Classes", "Branch", "Slot", "Role", "Category"]
                .into_iter()
                .find(|key| schema.fields.contains_key(*key))
                .map(str::to_owned)
                .or_else(|| filters.first().cloned().cloned())
                .unwrap_or_default();
            order.selected = None;
        }
        ui.horizontal(|ui| {
            ui.label(small("Sort"));
            ComboBox::from_id_salt("order")
                .width(ui.available_width() - 64.)
                .selected_text(&order.sort)
                .show_ui(ui, |ui| {
                    for key in &keys {
                        ui.selectable_value(&mut order.sort, key.clone(), key);
                    }
                });
            if ui
                .button(if order.descending { "Desc" } else { "Asc" })
                .on_hover_text("Reverse sort order")
                .clicked()
            {
                order.descending = !order.descending;
            }
        });
        if !filters.is_empty() {
            ui.horizontal(|ui| {
                ui.label(small("Filter"));
                ComboBox::from_id_salt("by")
                    .width(ui.available_width())
                    .selected_text(&order.filter)
                    .show_ui(ui, |ui| {
                        for key in filters {
                            if ui
                                .selectable_value(&mut order.filter, key.clone(), key)
                                .changed()
                            {
                                order.selected = None;
                                order.query.clear();
                            }
                        }
                    });
            });
            let selected = order
                .selected
                .as_ref()
                .map_or_else(|| format!("All · {}", order.filter), |s| title(doc, s));
            ui.horizontal(|ui| {
                let width = ui.available_width() - if order.selected.is_some() { 42. } else { 0. };
                let response = ComboBox::from_id_salt("value")
                    .close_behavior(egui::popup::PopupCloseBehavior::CloseOnClickOutside)
                    .width(width)
                    .selected_text(selected)
                    .show_ui(ui, |ui| {
                        let mut options = BTreeSet::new();
                        for p in doc.draft.parts.values().filter(|p| p.kind == kind) {
                            let vals = values(p, &order.filter);
                            if vals.is_empty() {
                                options.insert(String::new());
                            }
                            for v in vals {
                                options.insert(scalar(v));
                            }
                        }
                        if options.len() > 12 {
                            ui.add(
                                TextEdit::singleline(&mut order.query)
                                    .hint_text("Find…")
                                    .desired_width(width - 16.),
                            );
                        }
                        if ui
                            .selectable_value(&mut order.selected, None, "All")
                            .clicked()
                        {
                            ui.memory_mut(|m| m.close_popup());
                        }
                        let mut options = options.into_iter().collect::<Vec<_>>();
                        options.sort_by(|a, b| compare(a, b));
                        for v in options {
                            let text = title(doc, &v);
                            if text.to_lowercase().contains(&order.query.to_lowercase())
                                && ui
                                    .selectable_value(&mut order.selected, Some(v), text)
                                    .clicked()
                            {
                                ui.memory_mut(|m| m.close_popup());
                            }
                        }
                    });
                if response.inner.is_none() {
                    order.query.clear();
                }
                if order.selected.is_some()
                    && ui.button("×").on_hover_text("Clear filter").clicked()
                {
                    order.selected = None;
                }
            });
        }
        ui.data_mut(|d| d.insert_temp(id, order.clone()));
        order
    }
    pub fn reset_filter(&mut self) {
        self.selected = None;
        self.query.clear();
    }
    pub fn includes(&self, p: &Part) -> bool {
        let Some(wanted) = &self.selected else {
            return true;
        };
        let list = values(p, &self.filter);
        (wanted.is_empty() && list.is_empty()) || list.iter().any(|v| scalar(v) == *wanted)
    }
    pub fn sort_key(&self, p: &Part, schema: &Kind) -> String {
        if let Some(Field::Choice(options)) = schema.fields.get(&self.sort).map(Field::inner)
            && let Some(n) = options.iter().position(|key| p.values[&self.sort] == *key)
        {
            return n.to_string();
        }
        values(p, &self.sort)
            .first()
            .map(scalar)
            .unwrap_or_default()
    }
    pub fn compare(&self, a: &str, b: &str) -> Ordering {
        if a.is_empty() || b.is_empty() {
            return a.is_empty().cmp(&b.is_empty());
        }
        if self.descending {
            compare(b, a)
        } else {
            compare(a, b)
        }
    }
    pub fn subtitle(&self, doc: &Document, key: &str, p: &Part) -> String {
        if let (Some(branch), Some(tier)) = (p.values.get("Branch"), p.values.get("Tier")) {
            return format!("{}  ·  Tier {}", scalar(branch), scalar(tier));
        }
        let field = if self.sort == "Name" {
            &self.filter
        } else {
            &self.sort
        };
        let list = values(p, field);
        if list.is_empty() {
            return if field == "Classes" {
                "No direct class".into()
            } else {
                key.split_once(':').map_or(key, |(_, id)| id).into()
            };
        }
        let first = title(doc, &scalar(&list[0]));
        if list.len() > 1 {
            format!("{first} +{}", list.len() - 1)
        } else {
            format!("{field}  ·  {first}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn numeric_order_missing_last_and_multiple_owners() {
        let mut order = Order {
            sort: "Level".into(),
            filter: "Classes".into(),
            selected: Some("class_node:hunter".into()),
            ..Default::default()
        };
        assert_eq!(order.compare("2", "10"), Ordering::Less);
        order.descending = true;
        assert_eq!(order.compare("2", "10"), Ordering::Greater);
        assert_eq!(order.compare("", "10"), Ordering::Greater);
        let mut p = Part {
            kind: "ability".into(),
            values: Default::default(),
            needs: vec![],
        };
        p.values.insert(
            "Classes".into(),
            json!(["class_node:warden", "class_node:hunter"]),
        );
        assert!(order.includes(&p));
        order.selected = Some("class_node:hunt".into());
        assert!(!order.includes(&p));
        order.selected = Some(String::new());
        assert!(!order.includes(&p));
        p.values.insert("Classes".into(), json!([]));
        assert!(order.includes(&p));
    }
}
