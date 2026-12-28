//! Editors for game-supplied content collections, separate from spatial instances.
use super::*;
use canvas::{symbol, tint};
use std::collections::BTreeSet;

pub(super) fn name(doc: &Document, id: &str) -> String {
    let Some(p) = doc.draft.parts.get(id) else {
        return label(id);
    };
    let d = p
        .values
        .get("Definition")
        .and_then(|v| v.as_str())
        .and_then(|k| doc.draft.parts.get(k))
        .unwrap_or(p);
    d.values
        .get("Name")
        .and_then(|v| v.as_str())
        .filter(|v| !v.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| label(id))
}
pub(super) fn collections(doc: &Document) -> Vec<(String, Collection)> {
    let mut list: Vec<_> = doc
        .project
        .kinds
        .iter()
        .filter_map(|(k, s)| Some((k.clone(), s.collection.clone()?)))
        .collect();
    list.sort_by_key(|(_, c)| (c.title != "Items", c.title.clone()));
    list
}
pub(super) fn current(doc: &Document) -> Option<String> {
    let kind = &doc.draft.parts[&doc.selected].kind;
    doc.project.kinds[kind]
        .collection
        .as_ref()
        .map(|_| kind.clone())
}
pub(super) fn first(doc: &Document) -> Option<String> {
    collections(doc).into_iter().next().map(|(k, _)| k)
}
fn icon(c: &Collection) -> &str {
    c.placement.as_deref().unwrap_or("")
}

impl Editor {
    pub(super) fn has_selection(&self, doc: &Document) -> bool {
        self.collection
            .as_ref()
            .is_none_or(|k| k == &doc.draft.parts[&doc.selected].kind)
    }
    pub(super) fn jump(&mut self, doc: &mut Document, key: &str) {
        if !doc.draft.parts.contains_key(key) {
            return;
        }
        doc.select(key, false);
        self.follow(doc);
        self.search.clear();
        self.reveal = true;
        if self.zone {
            self.map.focus(&doc.draft.parts[key]);
        }
    }
    pub(super) fn follow(&mut self, doc: &Document) {
        let p = &doc.draft.parts[&doc.selected];
        let collection = doc.project.kinds[&p.kind]
            .collection
            .as_ref()
            .map(|_| p.kind.clone());
        if self.collection != collection || !doc.visible(p, self.zone) {
            self.zone = collection.is_none() && doc.project.zone;
            self.collection = collection;
            self.search.clear();
        }
    }
    /// Open the place view on one of the project's places.
    pub(super) fn show_place(&mut self, doc: &Document, index: usize) {
        let place = &doc.project.places[index];
        if !self.place.as_ref().is_some_and(|v| v.matches(place)) {
            self.place = Some(super::place::PlaceView::open(place));
        }
        if self.has_selection(doc) {
            self.last_selection
                .insert(self.collection.clone(), doc.selected.clone());
        }
        self.collection = None;
        self.zone = false;
        self.placing = true;
        self.search.clear();
    }
    pub(super) fn switch(&mut self, doc: &mut Document, collection: Option<String>, zone: bool) {
        self.placing = false;
        if self.has_selection(doc) {
            self.last_selection
                .insert(self.collection.clone(), doc.selected.clone());
        }
        if let Some(key) = self.last_selection.get(&collection) {
            doc.select(key, false);
        } else if let Some(k) = &collection
            && doc.project.kinds[k].fields.contains_key("Tier")
            && let Some((key, _)) = doc
                .draft
                .parts
                .iter()
                .filter(|(_, p)| &p.kind == k)
                .min_by_key(|(_, p)| {
                    p.values["Tier"]
                        .as_str()
                        .and_then(|s| s.parse::<u32>().ok())
                })
        {
            doc.select(&key.clone(), false);
        }
        self.collection = collection;
        self.zone = zone;
        self.search.clear();
        doc.group.clear();
        self.repair_view(doc);
    }
    pub(super) fn repair_view(&self, doc: &mut Document) {
        let matches = |p: &Part| match &self.collection {
            Some(kind) => kind == &p.kind,
            None => doc.visible(p, self.zone),
        };
        if !matches(&doc.draft.parts[&doc.selected])
            && let Some(key) = doc
                .draft
                .parts
                .iter()
                .find(|(_, p)| matches(p))
                .map(|(id, _)| id.clone())
        {
            doc.select(&key, false);
        }
    }
    pub(super) fn place(&mut self, doc: &mut Document, key: &str) {
        let result = doc.place(key);
        if result.is_ok() {
            self.last_selection
                .insert(self.collection.clone(), key.into());
            self.collection = None;
            self.zone = true;
            self.search.clear();
            self.map.fit();
            self.canvas = Default::default();
        }
        self.edited(result);
    }
    pub(super) fn navigation(&mut self, ui: &mut Ui, doc: &mut Document) {
        ui.horizontal_centered(|ui| {
            for (kind, c) in collections(doc) {
                let n = doc.draft.parts.values().filter(|p| p.kind == kind).count();
                if button(
                    ui,
                    format!("{}   {n}", c.title),
                    self.collection.as_ref() == Some(&kind),
                )
                .clicked()
                {
                    self.switch(doc, Some(kind), false);
                }
            }
            if doc.project.zone && button(ui, "Zone", self.zone && !self.placing).clicked() {
                self.switch(doc, None, true);
            }
            for i in 0..doc.project.places.len() {
                let record = doc.project.places[i].record.clone();
                let title = if doc.draft.parts.contains_key(&record) {
                    name(doc, &record)
                } else {
                    record.clone()
                };
                let open = self.placing
                    && self.place.as_ref().is_some_and(|v| v.matches(&doc.project.places[i]));
                if button(ui, format!("Place · {title}"), open).clicked() {
                    self.show_place(doc, i);
                }
            }
            let spatial=doc.draft.parts.values().filter(|p|doc.visible(p,true)).count();
            if spatial>0 && button(ui, "Connections", self.collection.is_none() && !self.zone && !self.placing).clicked() {
                self.switch(doc, None, false);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if doc.project.can_pick && ui.button("Select from game").clicked() {
                    self.send(Request::Pick);
                }
                if doc.project.proposals {ui.label(RichText::new("Local proposals only").color(ACCENT)).on_hover_text("Saving records a proposal for review. The game source stays unchanged.");}
                else if spatial>0{ui.label(small(format!("{spatial} parts")));}
            });
        });
    }
    fn new_entry(&mut self, doc: &mut Document, kind: &str) {
        self.edited(doc.add(kind));
        self.search.clear();
    }
    pub(super) fn catalog_list(&mut self, ui: &mut Ui, doc: &mut Document, kind: &str) {
        let schema = &doc.project.kinds[kind];
        let c = schema.collection.as_ref().unwrap().clone();
        let create = schema.defaults.is_some();
        ui.horizontal(|ui| {
            ui.heading(&c.title);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if create
                    && ui
                        .button(format!("+ New {}", c.singular.to_lowercase()))
                        .clicked()
                {
                    self.new_entry(doc, kind);
                }
            });
        });
        ui.add_space(5.);
        ui.add(
            TextEdit::singleline(&mut self.search)
                .hint_text(format!("Search {}…", c.title.to_lowercase()))
                .margin(8)
                .desired_width(f32::INFINITY),
        );
        let order = catalog_order::Order::controls(ui, doc, kind, std::mem::take(&mut self.reveal));
        let needle = self.search.trim().to_lowercase();
        ui.add_space(4.);
        let mut pick = None;
        let mut matches = vec![];
        for (key, p) in &doc.draft.parts {
            if p.kind != kind || !order.includes(p) {
                continue;
            }
            let title = name(doc, key);
            let text = title.to_lowercase();
            let score = if needle.is_empty() || text == needle {
                0
            } else if text.starts_with(&needle) {
                1
            } else if text.contains(&needle) || key.to_lowercase().contains(&needle) {
                2
            } else if p.values.values().any(|v| {
                v.as_array()
                    .map_or(std::slice::from_ref(v), Vec::as_slice)
                    .iter()
                    .filter_map(|v| v.as_str())
                    .any(|s| {
                        s.to_lowercase().contains(&needle)
                            || s.replace('_', " ").to_lowercase().contains(&needle)
                            || doc
                                .draft
                                .parts
                                .get(s)
                                .and_then(|p| p.values.get("Name"))
                                .and_then(|n| n.as_str())
                                .is_some_and(|n| n.to_lowercase().contains(&needle))
                    })
            }) {
                3
            } else {
                continue;
            };
            matches.push((
                score,
                key,
                title,
                order.sort_key(p, &doc.project.kinds[kind]),
            ));
        }
        matches.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| order.compare(&a.3, &b.3))
                .then_with(|| a.2.cmp(&b.2))
        });
        if !matches.is_empty() {
            ui.label(small(if matches.len() == 1 {
                "1 result".into()
            } else {
                format!("{} results", matches.len())
            }));
        }
        if matches.is_empty() {
            ui.label(small("No matching records"));
        }
        let filter_id = ui.id().with(("filter", kind));
        let query = (needle.clone(), order.clone());
        if ui.data_mut(|d| {
            let changed = d
                .get_temp::<(String, catalog_order::Order)>(filter_id)
                .as_ref()
                != Some(&query);
            if changed {
                d.insert_temp(filter_id, query);
            }
            changed
        }) && !matches.iter().any(|(_, key, ..)| **key == doc.selected)
        {
            pick = matches.first().map(|(_, k, ..)| (*k).clone());
        }
        let salt = ui.id().with(("selection", kind, &order));
        let current = (doc.selected.clone(), needle.clone());
        let changed = ui.data_mut(|data| {
            let old = data.get_temp::<(String, String)>(salt);
            let changed = old.as_ref() != Some(&current);
            if changed {
                data.insert_temp(salt, current);
            }
            changed
        });
        ScrollArea::vertical()
            .id_salt((kind, &needle, &order))
            .show(ui, |ui| {
                for (_, key, title, _) in matches {
                    let (r, res) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 54.), Sense::click());
                    let active = *key == doc.selected;
                    if active && changed && needle.is_empty() {
                        ui.scroll_to_rect(r, Some(Align::Center));
                    }
                    if !ui.is_rect_visible(r) {
                        continue;
                    }
                    let painter = ui.painter_at(r);
                    if active || res.hovered() {
                        painter.rect_filled(r, 6, if active { rgb(48, 56, 69) } else { SURFACE });
                    }
                    let origin = r.left_center();
                    symbol(&painter, origin + vec2(21., 0.), 11., icon(&c));
                    painter.text(
                        origin + vec2(43., -10.),
                        Align2::LEFT_CENTER,
                        title,
                        FontId::proportional(15.),
                        WHITE,
                    );
                    painter.text(
                        origin + vec2(43., 11.),
                        Align2::LEFT_CENTER,
                        order.subtitle(doc, key, &doc.draft.parts[key]),
                        FontId::monospace(11.5),
                        MUTED,
                    );
                    if doc
                        .draft
                        .flags
                        .iter()
                        .any(|f| !f.resolved && f.part == *key)
                    {
                        painter.circle_filled(r.right_center() - vec2(9., 0.), 3., ACCENT);
                    }
                    if res
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text(format!("{}\n{key}", name(doc, key)))
                        .clicked()
                    {
                        pick = Some(key.clone());
                    }
                }
            });
        if let Some(key) = pick {
            doc.select(&key, false);
        }
    }
    pub(super) fn usage(&mut self, ui: &mut Ui, doc: &mut Document) {
        if !self.has_selection(doc) {
            return;
        }
        let id = doc.selected.clone();
        let part = doc.draft.parts[&id].clone();
        let collection = doc.project.kinds[&part.kind].collection.clone().unwrap();
        let c = &collection;
        let mut goto = None;
        let mut place = false;
        ScrollArea::vertical().id_salt("uses").show(ui, |ui| {
            heading(ui, "PREVIEW");
            Frame::new()
                .fill(PAGE)
                .inner_margin(16)
                .corner_radius(9)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.vertical_centered(|ui| {
                        let color = part
                            .values
                            .get("Tint")
                            .and_then(|v| serde_json::from_value::<[u8; 3]>(v.clone()).ok())
                            .map(|[r, g, b]| rgb(r, g, b))
                            .unwrap_or(tint(icon(c)));
                        if let Some(files) =
                            doc.project.art.links.get(&id).filter(|v| !v.is_empty())
                        {
                            if self.art.linked >= files.len() {
                                self.art.linked = 0;
                            }
                            let key = &files[self.art.linked];
                            if let Some(path) = doc.project.art.files.get(key) {
                                let (r, _) =
                                    ui.allocate_exact_size(Vec2::splat(203.), Sense::hover());
                                self.art
                                    .preview
                                    .get_or_insert_with(|| preview::Previews::new(ui.ctx()))
                                    .draw(ui, path, r, true);
                                if preview::mesh(path) {
                                    ui.label(small("Drag to turn"));
                                }
                                ui.horizontal(|ui| {
                                    if files.len() > 1 && ui.button("Next").clicked() {
                                        self.art.linked = (self.art.linked + 1) % files.len();
                                    }
                                    if ui
                                        .link("Review artwork")
                                        .on_hover_text(path.display().to_string())
                                        .clicked()
                                    {
                                        goto = Some(key.clone());
                                    }
                                });
                            }
                        } else if !doc.project.art.files.is_empty() || doc.project.proposals {
                            ui.label(small("No linked artwork"));
                        } else {
                            let (r, _) = ui.allocate_exact_size(vec2(84., 84.), Sense::hover());
                            ui.painter()
                                .circle_filled(r.center(), 39., color.gamma_multiply(0.25));
                            ui.painter()
                                .circle_stroke(r.center(), 38., Stroke::new(2_f32, color));
                            symbol(ui.painter(), r.center(), 22., icon(c));
                        }
                        ui.label(RichText::new(name(doc, &id)).strong().size(19.));
                        let mut stats = vec![];
                        for key in [
                            "Category", "Rarity", "Health", "Damage", "Value", "Level", "Slot",
                            "Range",
                        ] {
                            if let Some(v) = part.values.get(key).filter(|v| !v.is_null()) {
                                if key == "Level" && v.is_string() {
                                    stats.push(format!("Level {}", v.as_str().unwrap()));
                                    continue;
                                }
                                stats.push(if let Some(text) = v.as_str() {
                                    text.to_owned()
                                } else {
                                    format!("{key} {v}")
                                });
                            }
                        }
                        if !stats.is_empty() {
                            ui.colored_label(color.lerp_to_gamma(WHITE, 0.48), stats.join("  ·  "));
                        }
                        if let Some(text) = part
                            .values
                            .get("Description")
                            .and_then(|v| v.as_str())
                            .filter(|t| !t.is_empty())
                        {
                            ui.label(small(text));
                        }
                    });
                });
            ui.add_space(8.);
            if doc.project.zone && c.placement.is_some() {
                place = ui
                    .add_sized(
                        [ui.available_width(), 34.],
                        Button::new(RichText::new("+  Place in zone").strong().color(PAGE))
                            .fill(ACCENT),
                    )
                    .clicked();
            }
            let mut linked = BTreeSet::new();
            for (_, fields) in &c.sections {
                for key in fields {
                    if !matches!(
                        doc.project.kinds[&part.kind].fields[key],
                        Field::Links { .. }
                    ) {
                        continue;
                    }
                    let targets = part.values[key].as_array().unwrap();
                    linked.extend(targets.iter().filter_map(|v| v.as_str()));
                    if targets.is_empty() || targets.len() > 8 {
                        continue;
                    }
                    heading(ui, &key.to_uppercase());
                    for target in targets.iter().filter_map(|v| v.as_str()) {
                        if ui.link(name(doc, target)).on_hover_text(target).clicked() {
                            goto = Some(target.to_owned())
                        }
                    }
                }
            }
            let refs: BTreeSet<_> = doc
                .project
                .references(&part)
                .filter(|k| !linked.contains(k))
                .collect();
            if !refs.is_empty() {
                heading(ui, "REFERENCES");
                for key in refs {
                    if ui.link(name(doc, key)).on_hover_text(key).clicked() {
                        goto = Some(key.to_owned());
                    }
                }
            }
            heading(
                ui,
                if linked.is_empty() {
                    "USED BY"
                } else {
                    "OTHER USES"
                },
            );
            let mut count = 0;
            for (key, p) in &doc.draft.parts {
                if !linked.contains(key.as_str()) && doc.project.references(p).any(|k| k == id) {
                    count += 1;
                    let title = if doc.visible(p, true) {
                        format!("Zone  /  {}", label(key))
                    } else {
                        format!("{}  /  {}", name(doc, key), key)
                    };
                    if ui.link(title).clicked() {
                        goto = Some(key.clone());
                    }
                }
            }
            if count == 0 {
                ui.label(small("None found."));
            }
            ui.add_space(12.);
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Copy").clicked() {
                    self.copy(ui.ctx(), doc);
                }
                if doc.project.kinds[&part.kind].defaults.is_some()
                    && ui.button("Duplicate").clicked()
                {
                    self.edited(doc.duplicate());
                }
                if !doc.project.fixed.contains(&id)
                    && ui.button(RichText::new("Delete").color(ERROR)).clicked()
                {
                    self.edited(doc.delete());
                }
            });
        });
        if let Some(key) = goto {
            self.jump(doc, &key);
        } else if place {
            self.place(doc, &id);
        }
    }
    pub(super) fn sheet(&mut self, ui: &mut Ui, doc: &mut Document, kind: &str) {
        let schema = &doc.project.kinds[kind];
        let c = schema.collection.as_ref().unwrap();
        if !self.has_selection(doc) {
            let can_create = schema.defaults.is_some();
            let text = format!("Create your first {}", c.singular.to_lowercase());
            ui.vertical_centered(|ui| {
                ui.add_space(96.);
                if can_create {
                    if button(ui, text, true).clicked() {
                        self.new_entry(doc, kind);
                    }
                } else {
                    ui.label("No entries from this game.");
                }
            });
            return;
        }
        let id = doc.selected.clone();
        let current = &doc.draft.parts[&id];
        let mut next = current.clone();
        let mut goto = None;
        let mut edit = None;
        ScrollArea::vertical()
            .id_salt(("sheet", &id))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                Frame::new().inner_margin(22).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{} EDITOR", c.singular.to_uppercase()))
                                .size(12.)
                                .strong()
                                .color(tint(icon(c))),
                        );
                        ui.label(small(format!(" /  {id}")));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("+ Flag").clicked() {
                                self.drawer = Some(Drawer::Flags);
                            }
                        });
                    });
                    if !schema.fields.contains_key("Name source") {
                        ui.add(
                            Label::new(RichText::new(name(doc, &id)).strong().size(26.)).truncate(),
                        );
                        ui.add_space(6.);
                    }
                    let mut seen = BTreeSet::new();
                    for (group, fields) in c
                        .sections
                        .iter()
                        .cloned()
                        .chain([("Other".into(), schema.fields.keys().cloned().collect())])
                    {
                        let keys: Vec<_> = fields
                            .into_iter()
                            .filter(|key| {
                                schema.fields.contains_key(key)
                                    && !key.strip_suffix(" source").is_some_and(|name| {
                                        matches!(schema.fields.get(name), Some(Field::Text))
                                    })
                                    && (!next.values[key].is_null()
                                        || schema.fields[key]
                                            .branch(current)
                                            .is_some_and(|b| b.optional && !b.default.is_null()))
                                    && seen.insert(key.clone())
                            })
                            .collect();
                        if keys.is_empty() {
                            continue;
                        }
                        Frame::new()
                            .inner_margin(15)
                            .fill(PANEL)
                            .corner_radius(8)
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(RichText::new(group).size(16.).strong());
                                ui.separator();
                                for key in keys {
                                    if let Some(g) = &doc.project.progression
                                        && (g.tracks.contains_key(&id)
                                            || g.members.contains_key(&id))
                                    {
                                        if key == progression::SUMMARY {
                                            self.grant_editor(ui, doc, g, &mut goto);
                                            continue;
                                        }
                                        if matches!(
                                            key.as_str(),
                                            progression::FIRST
                                                | progression::DIRECT
                                                | progression::OWNERS
                                                | progression::INHERITED
                                        ) {
                                            continue;
                                        }
                                    }
                                    let field = &schema.fields[&key];
                                    let Some(active) = field.effective(current) else {
                                        continue;
                                    };
                                    let value = next.values.get_mut(&key).unwrap();
                                    if let Field::Links { .. } = active {
                                        let links = value.as_array().unwrap();
                                        let title = format!("{key}  ·  {}", links.len());
                                        let mut show = |ui: &mut Ui| {
                                            ui.horizontal_wrapped(|ui| {
                                                for target in
                                                    links.iter().filter_map(|v| v.as_str())
                                                {
                                                    if ui
                                                        .add(
                                                            Button::new(
                                                                RichText::new(name(doc, target))
                                                                    .color(MINT),
                                                            )
                                                            .fill(SURFACE),
                                                        )
                                                        .on_hover_text(target)
                                                        .clicked()
                                                    {
                                                        goto = Some(target.to_owned());
                                                    }
                                                }
                                            });
                                        };
                                        if links.len() > 6 {
                                            CollapsingHeader::new(title)
                                                .id_salt((&id, &key))
                                                .show(ui, show);
                                        } else if !links.is_empty() {
                                            ui.label(small(title));
                                            show(ui);
                                        }
                                        continue;
                                    }
                                    let branch = field
                                        .branch(current)
                                        .filter(|b| b.optional && !b.default.is_null());
                                    if let Some(b) = branch
                                        && value.is_null()
                                    {
                                        if ui.button(format!("+ {key}")).clicked() {
                                            *value = b.default.clone();
                                        }
                                        continue;
                                    }
                                    let r = ui
                                        .push_id((&id, &key), |ui| {
                                            if branch.is_some()
                                                && !matches!(active, Field::Entries(_))
                                            {
                                                ui.horizontal(|ui| {
                                                    let r = panels::field_widget(
                                                        ui, doc, &key, active, value,
                                                    );
                                                    if ui
                                                        .button("×")
                                                        .on_hover_text(format!("Remove {key}"))
                                                        .clicked()
                                                    {
                                                        *value = serde_json::Value::Null;
                                                    }
                                                    r
                                                })
                                                .inner
                                            } else {
                                                panels::field_widget(ui, doc, &key, active, value)
                                            }
                                        })
                                        .inner;
                                    if r.changed()
                                        && matches!(active, Field::Number { .. } | Field::Text)
                                    {
                                        edit = Some(r.id);
                                    }
                                    if r.lost_focus() || r.drag_stopped() {
                                        self.editing = None;
                                    }
                                }
                            });
                        ui.add_space(4.);
                    }
                });
            });
        if next != *current {
            let changed: Vec<_> = next
                .values
                .iter()
                .filter(|(key, v)| current.values[*key] != **v)
                .map(|(k, _)| k.clone())
                .collect();
            for key in &changed {
                schema.reconcile(&id, &mut next, key);
            }
            let adjusted = next
                .values
                .iter()
                .filter(|(key, v)| !changed.contains(key) && current.values[*key] != **v)
                .map(|(key, _)| key.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let mut draft = doc.draft.clone();
            draft.parts.insert(id, next);
            self.edited(doc.update(draft, edit.is_some() && self.editing == edit));
            self.editing = edit;
            if !self.problem && !adjusted.is_empty() {
                self.notice = format!("Adjusted {adjusted}. Undo restores the previous values.");
            }
        }
        if let Some(target) = goto {
            self.jump(doc, &target);
        }
    }
}
