use super::canvas::{symbol, tint};
use super::*;
use serde_json::json;

fn item(ui: &mut Ui, id: &str, kind: &str, selected: bool, flagged: bool) -> Response {
    let (r, res) = ui.allocate_exact_size(vec2(ui.available_width(), 36.), Sense::click());
    let p = ui.painter();
    if selected || res.hovered() {
        p.rect_filled(r, 6, if selected { rgb(46, 56, 67) } else { SURFACE });
    }
    let pos = r.left_center();
    symbol(p, pos + vec2(18., 0.), 8., kind);
    p.with_clip_rect(r.intersect(ui.clip_rect())).text(
        pos + vec2(37., 0.),
        Align2::LEFT_CENTER,
        label(id),
        FontId::proportional(14.5),
        if selected { WHITE } else { rgb(197, 206, 219) },
    );
    if flagged {
        p.circle_filled(r.right_center() - vec2(11., 0.), 3.5, ACCENT);
    }
    res.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(format!("{id} · {kind}"))
}

impl Editor {
    pub(super) fn header(&mut self, ui: &mut Ui, doc: &mut Document) {
        ui.horizontal_centered(|ui| {
            let (logo, _) = ui.allocate_exact_size(vec2(32., 32.), Sense::hover());
            let p = ui.painter();
            for (y, c) in [
                (6., rgb(149, 91, 63)),
                (0., rgb(211, 132, 74)),
                (-6., ACCENT),
            ] {
                let ctr = logo.center() + vec2(0., y);
                p.add(Shape::convex_polygon(
                    [vec2(-15., 0.), vec2(0., -8.), vec2(15., 0.), vec2(0., 8.)]
                        .map(|v| ctr + v)
                        .to_vec(),
                    c,
                    Stroke::new(1_f32, PANEL),
                ));
            }
            ui.label(RichText::new("Gamewright").size(19.).strong());
            if doc.project.files {
                ui.menu_button("File", |ui| {
                    if self.unsaved(doc) {
                        ui.label(small("Save or reload before switching files."));
                    }
                    ui.add_enabled_ui(!doc.dirty(), |ui| {
                        for (name, action) in [
                            ("New zone", FileAction::New),
                            ("Open zone or world", FileAction::Open),
                            ("Export zone", FileAction::Export),
                        ] {
                            if ui.button(name).clicked() {
                                self.browser = Some(files::Browser::new(action));
                                ui.close_menu();
                            }
                        }
                    });
                });
            }
            ui.label(small(" / "));
            ui.add_sized(
                [ui.available_width().min(215.) - 15., 24.],
                Label::new(RichText::new(&doc.project.title).size(16.))
                    .truncate()
                    .halign(Align::Min),
            )
            .on_hover_text(&doc.project.source);
            if self.unsaved(doc) {
                ui.label(RichText::new("Draft").size(12.).color(ACCENT));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button(
                    ui,
                    if doc.project.proposals {
                        "Save proposal"
                    } else {
                        "Save version"
                    },
                    true,
                )
                .on_hover_text("Review changes and save  ·  Ctrl+S")
                .clicked()
                {
                    self.prepare_save(doc);
                }
                ui.add_space(4.);
                if (!self.case.is_empty() || doc.project.walk)
                    && button(
                        ui,
                        if self.case.is_empty() && doc.project.walk {
                            "▶  Walk zone"
                        } else {
                            "▶  Playtest"
                        },
                        false,
                    )
                    .on_hover_text("Try the current draft  ·  F5")
                    .clicked()
                {
                    self.test(doc);
                }
                if !self.case.is_empty() {
                    ComboBox::from_id_salt("case")
                        .width(100.)
                        .selected_text(label(&self.case))
                        .show_ui(ui, |ui| {
                            for key in &doc.project.cases {
                                if ui
                                    .selectable_value(&mut self.case, key.clone(), label(key))
                                    .changed()
                                {
                                    self.results.clear();
                                }
                            }
                        });
                }
                ui.add_space(7.);
                if ui
                    .add_enabled(doc.can_redo(), Button::new("Redo").frame(false))
                    .on_hover_text("Ctrl+Shift+Z")
                    .clicked()
                {
                    self.history(doc, true);
                }
                if ui
                    .add_enabled(doc.can_undo(), Button::new("Undo").frame(false))
                    .on_hover_text("Ctrl+Z")
                    .clicked()
                {
                    self.history(doc, false);
                }
            });
        });
    }
    pub(super) fn status(&mut self, ui: &mut Ui, doc: &Document) {
        ui.horizontal_centered(|ui| {
            if self.busy.is_some() {
                ui.spinner();
            } else {
                let (box_, _) = ui.allocate_exact_size(vec2(10., 10.), Sense::hover());
                ui.painter().circle_filled(box_.center(), 4., MINT);
            }
            ui.label(small(if self.busy.is_some() {
                "Waiting for game"
            } else if doc.project.proposals {
                "Review mode"
            } else {
                "Game link"
            }))
            .on_hover_text(&doc.project.source);
            ui.separator();
            let version = doc
                .project
                .versions
                .last()
                .map(|v| format!("v{}", v.number))
                .unwrap_or_else(|| "Unversioned".into());
            let count = doc.draft.flags.iter().filter(|f| !f.resolved).count();
            for (tab, name) in [
                (Drawer::Versions, format!("History  ·  {version}")),
                (Drawer::Flags, format!("Flags  ·  {count}")),
                (Drawer::Tests, "Tests".into()),
            ] {
                if tab == Drawer::Tests && doc.project.cases.is_empty() {
                    continue;
                }
                if ui
                    .selectable_label(self.drawer == Some(tab), name)
                    .clicked()
                {
                    self.drawer = if self.drawer == Some(tab) {
                        None
                    } else {
                        Some(tab)
                    };
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .small_button("Reload")
                    .on_hover_text("Read the latest project from the game")
                    .clicked()
                {
                    if self.unsaved(doc) {
                        self.dialog = Some(Dialog::Reload)
                    } else {
                        self.send(Request::Open)
                    }
                }
                ui.add(
                    Label::new(
                        RichText::new(&self.notice)
                            .size(13.)
                            .color(if self.problem { ERROR } else { MUTED }),
                    )
                    .truncate(),
                )
                .on_hover_text(&self.notice);
            });
        });
    }
    pub(super) fn library(&mut self, ui: &mut Ui, doc: &mut Document) {
        ui.horizontal(|ui| {
            ui.heading(if self.zone { "Zone" } else { "Parts" });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.menu_button("+ Add", |ui| {
                    for (key, part) in &doc.draft.parts {
                        if let Some(c) = &doc.project.kinds[&part.kind].collection
                            && c.placement.is_some()
                            && ui
                                .button(format!("{}  ·  {}", catalog::name(doc, key), c.singular))
                                .clicked()
                        {
                            let id = key.clone();
                            self.place(doc, &id);
                            ui.close_menu();
                            return;
                        }
                    }
                    ui.separator();
                    for (k, kind) in &doc.project.kinds {
                        if kind.collection.is_some()
                            || doc.project.kinds.values().any(|s| {
                                s.collection.as_ref().and_then(|c| c.placement.as_ref()) == Some(k)
                            })
                        {
                            continue;
                        }
                        if !self.zone && doc.project.zone && kind.spatial_only {
                            continue;
                        }
                        if kind.defaults.is_some() && ui.button(label(k)).clicked() {
                            let name = k.clone();
                            self.edited(doc.add(&name));
                            self.map.fit();
                            self.search.clear();
                            self.canvas = Default::default();
                            ui.close_menu();
                            break;
                        }
                    }
                });
            });
        });
        ui.add_space(6.);
        ui.add(
            TextEdit::singleline(&mut self.search)
                .hint_text("Find a part…")
                .desired_width(f32::INFINITY)
                .margin(8),
        );
        heading(ui, "IN THIS GAME");
        let needle = self.search.to_lowercase();
        let mut pick = None;
        ScrollArea::vertical()
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let mut hits = 0;
                for (id, part) in &doc.draft.parts {
                    if !doc.visible(part, self.zone) {
                        continue;
                    }
                    if !format!("{} {} {}", label(id), part.kind, catalog::name(doc, id))
                        .to_lowercase()
                        .contains(&needle)
                    {
                        continue;
                    }
                    hits += 1;
                    if item(
                        ui,
                        id,
                        &part.kind,
                        *id == doc.selected || doc.group.contains(id),
                        doc.draft.flags.iter().any(|f| f.part == *id && !f.resolved),
                    )
                    .clicked()
                    {
                        pick = Some(id.clone());
                    }
                }
                if hits == 0 {
                    ui.label(small("No matching parts"));
                }
            });
        if let Some(id) = pick {
            doc.select(&id, ui.input(|i| i.modifiers.shift));
            if self.zone {
                self.map.focus(&doc.draft.parts[&id]);
            }
        }
    }
    pub(super) fn inspector(&mut self, ui: &mut Ui, doc: &mut Document) {
        let id = doc.selected.clone();
        let current = &doc.draft.parts[&id];
        let kind = current.kind.clone();
        let mut part = current.clone();
        let mut navigate = None;
        let mut edit_id = None;
        let mut duplicate = false;
        let mut delete = false;
        let mut add = None;
        ScrollArea::vertical()
            .id_salt("inspector")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.heading("Inspector");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .button("+ Flag")
                            .on_hover_text("Leave a task for the agent")
                            .clicked()
                        {
                            self.drawer = Some(Drawer::Flags);
                        }
                    });
                });
                ui.add_space(8.);
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(43., 43.), Sense::hover());
                    let color = tint(&kind);
                    ui.painter().rect_filled(r, 9, color.gamma_multiply(0.12));
                    symbol(ui.painter(), r.center(), 13., &kind);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.;
                        ui.label(RichText::new(kind.to_uppercase()).color(color).size(11.5));
                        ui.add(Label::new(RichText::new(label(&id)).size(20.)).truncate())
                            .on_hover_text(&id);
                    });
                });
                ui.add_space(6.);
                ui.separator();
                if !doc.group.is_empty() {
                    ui.colored_label(
                        ACCENT,
                        format!("{} selected · editing {}", doc.group.len() + 1, label(&id)),
                    );
                }
                let schema = &doc.project.kinds[&kind];
                if !schema.accepts.is_empty() {
                    heading(ui, "REQUIRES");
                    let mut remove = None;
                    for (i, key) in part.needs.iter().enumerate() {
                        ui.horizontal(|ui| {
                            let width = ui.available_width() - 35.;
                            ui.allocate_ui(vec2(width, 36.), |ui| {
                                if item(ui, key, &doc.draft.parts[key].kind, false, false).clicked()
                                {
                                    navigate = Some(key.clone());
                                }
                            });
                            if ui
                                .small_button("×")
                                .on_hover_text(format!("Disconnect {key}"))
                                .clicked()
                            {
                                remove = Some(i);
                            }
                        });
                    }
                    if let Some(i) = remove {
                        part.needs.remove(i);
                    }
                    ui.menu_button("+ Connect input", |ui| {
                        let mut eligible = 0;
                        for (key, p) in &doc.draft.parts {
                            if *key != id
                                && !part.needs.contains(key)
                                && schema.accepts.contains(&p.kind)
                            {
                                let mut stack = vec![key];
                                let mut visited = std::collections::BTreeSet::new();
                                while let Some(k) = stack.pop() {
                                    if visited.insert(k) {
                                        stack.extend(&doc.draft.parts[k].needs);
                                    }
                                }
                                if visited.contains(&id) {
                                    continue;
                                }
                                eligible += 1;
                                if ui
                                    .button(format!("{}  ·  {}", label(key), p.kind))
                                    .clicked()
                                {
                                    add = Some(key.clone());
                                    ui.close_menu();
                                }
                            }
                        }
                        if eligible == 0 {
                            ui.label(small("No compatible parts"));
                        }
                    });
                }
                let users: Vec<_> = doc
                    .draft
                    .parts
                    .iter()
                    .filter(|(_, p)| p.needs.contains(&id))
                    .collect();
                if !users.is_empty() {
                    heading(ui, "USED BY");
                    for (key, p) in users {
                        if item(ui, key, &p.kind, false, false).clicked() {
                            navigate = Some(key.clone());
                        }
                    }
                }
                ui.add_space(4.);
                ui.separator();
                heading(ui, "PROPERTIES");
                ui.push_id(&id, |ui| {
                    for (key, field) in &schema.fields {
                        let value = part.values.get_mut(key).unwrap();
                        ui.push_id(key, |ui| {
                            let res = field_widget(ui, doc, key, field, value);
                            if let Field::Reference { .. } = field
                                && let Some(target) = value.as_str().filter(|v| !v.is_empty())
                                && ui
                                    .link(format!("Edit {}", catalog::name(doc, target)))
                                    .clicked()
                            {
                                navigate = Some(target.to_owned());
                            }
                            if res.changed() {
                                edit_id = Some(res.id);
                            }
                            if res.lost_focus() || res.drag_stopped() {
                                self.editing = None;
                            }
                        });
                    }
                });
                ui.add_space(10.);
                ui.separator();
                ui.add_space(5.);
                ui.horizontal(|ui| {
                    if ui
                        .button("Copy")
                        .on_hover_text("Copy parts and connections · Ctrl+C")
                        .clicked()
                    {
                        self.copy(ui.ctx(), doc);
                    }
                    duplicate = ui
                        .button("Duplicate")
                        .on_hover_text("Ctrl+D · keep internal connections")
                        .clicked();
                    delete = ui.button(RichText::new("Delete").color(ERROR)).clicked();
                });
            });
        if &part != current {
            let mut draft = doc.draft.clone();
            draft.parts.insert(id.clone(), part);
            self.edited(doc.update(draft, edit_id.is_some() && self.editing == edit_id));
            self.editing = edit_id;
        }
        if let Some(key) = add {
            self.edited(doc.connect(&key, &id))
        }
        if let Some(key) = navigate {
            self.jump(doc, &key);
        }
        if duplicate {
            self.edited(doc.duplicate());
            self.canvas = Default::default();
        }
        if delete {
            self.edited(doc.delete());
        }
    }
    pub(super) fn activity(&mut self, ui: &mut Ui, doc: &mut Document, tab: Drawer) {
        ui.horizontal(|ui| {
            ui.heading(match tab {
                Drawer::Versions => "Version history",
                Drawer::Tests => "Playtest",
                Drawer::Flags => "Review flags",
            });
            if tab == Drawer::Tests && !self.results.is_empty() {
                let fail = self.results.iter().any(|r| r.failed);
                ui.colored_label(
                    if fail { ERROR } else { MINT },
                    if fail { "Failed" } else { "Passed" },
                );
                ui.label(small(label(&self.case)));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("×").clicked() {
                    self.drawer = None;
                }
            });
        });
        if tab == Drawer::Flags && self.has_selection(doc) {
            ui.horizontal(|ui| {
                ui.label(small(label(&doc.selected)));
                let r = ui.add(
                    TextEdit::singleline(&mut self.flag)
                        .hint_text("What should the agent check or change?")
                        .desired_width((ui.available_width() - 90.).max(50.)),
                );
                if (ui.button("Add flag").clicked()
                    || r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)))
                    && !self.flag.trim().is_empty()
                {
                    let mut next = doc.draft.clone();
                    next.flags.push(Flag {
                        part: doc.selected.clone(),
                        task: self.flag.trim().into(),
                        resolved: false,
                    });
                    self.edited(doc.update(next, false));
                    self.flag.clear();
                }
            });
        }
        ScrollArea::vertical()
            .id_salt("activity")
            .show(ui, |ui| match tab {
                Drawer::Flags => {
                    let mut pick = None;
                    let mut change = None;
                    for (i, flag) in doc.draft.flags.iter().enumerate() {
                        ui.horizontal_wrapped(|ui| {
                            let mut resolved = flag.resolved;
                            if ui
                                .checkbox(&mut resolved, "")
                                .on_hover_text("Mark resolved")
                                .changed()
                            {
                                change = Some((i, resolved));
                            }
                            if ui.link(label(&flag.part)).clicked() {
                                pick = Some(flag.part.clone())
                            }
                            ui.label(RichText::new(&flag.task).color(if resolved {
                                MUTED
                            } else {
                                WHITE
                            }));
                        });
                    }
                    if let Some(key) = pick {
                        self.jump(doc, &key);
                    }
                    if let Some((i, state)) = change {
                        let mut next = doc.draft.clone();
                        next.flags[i].resolved = state;
                        self.edited(doc.update(next, false));
                    }
                    if doc.draft.flags.is_empty() {
                        ui.label(small("Save a version to share flags with your agent."));
                    }
                }
                Drawer::Tests => {
                    if self.results.is_empty() {
                        ui.label(small(
                            "Choose a route and run Playtest to check this draft.",
                        ));
                    }
                    for r in &self.results {
                        ui.horizontal_wrapped(|ui| {
                            ui.colored_label(
                                if r.failed { ERROR } else { MINT },
                                format!("Tick {}", r.tick),
                            );
                            ui.label(&r.message);
                        });
                    }
                }
                Drawer::Versions => {
                    if doc.project.versions.is_empty() {
                        ui.label(small(
                            "Your first save will also keep the original version.",
                        ));
                    }
                    for v in doc.project.versions.iter().rev() {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(format!("v{}", v.number)).color(ACCENT));
                            if ui
                                .small_button("Restore draft")
                                .on_hover_text(
                                    "Load these parts and flags into the editor. Undo to return.",
                                )
                                .clicked()
                            {
                                self.send(Request::Restore { number: v.number });
                            }
                            ui.label(&v.summary);
                        });
                    }
                }
            });
    }
    pub(super) fn modal(&mut self, ctx: &Context, doc: &mut Document) {
        let Some(dialog) = self.dialog else { return };
        let (title, action) = match dialog {
            Dialog::Progression => return self.review_grants(ctx, doc),
            Dialog::Save if doc.project.proposals => ("Save a local proposal", "Save proposal"),
            Dialog::Save => ("Save a version", "Save version"),
            Dialog::Close => ("Discard unsaved changes?", "Discard and exit"),
            Dialog::Reload => (
                "Replace draft with the latest version?",
                "Discard and reload",
            ),
        };
        let mut cancel = ctx.input(|i| i.key_pressed(Key::Escape));
        let mut confirm = false;
        Window::new(title)
            .id(Id::new("modal"))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .collapsible(false)
            .resizable(false)
            .fixed_size(vec2(410., 230.))
            .show(ctx, |ui| {
                if dialog == Dialog::Save {
                    ui.label(small(&doc.project.source));
                    ui.add_space(4.);
                    let mut messages = vec![];
                    for (id, p) in &doc.draft.parts {
                        if let Some(old) = doc.project.parts.get(id) {
                            if old.needs != p.needs {
                                messages.push(format!(
                                    "{} inputs · {} to {}",
                                    label(id),
                                    old.needs.join(", "),
                                    p.needs.join(", ")
                                ));
                            }
                            for (k, v) in &p.values {
                                if doc.project.progression.as_ref().is_some_and(|g| {
                                    g.derived(id, k)
                                        || (g.tracks.contains_key(id) && k == progression::DIRECT)
                                }) {
                                    continue;
                                }
                                if old.values[k] != *v {
                                    let describe = |value: &serde_json::Value| {
                                        if value.is_null() || value.as_str() == Some("") {
                                            return "—".to_owned();
                                        }
                                        value
                                            .as_str()
                                            .map(str::to_owned)
                                            .unwrap_or_else(|| value.to_string())
                                    };
                                    messages.push(format!(
                                        "{} · {k}   {}  to  {}",
                                        catalog::name(doc, id),
                                        describe(&old.values[k]),
                                        describe(v)
                                    ));
                                }
                            }
                        } else {
                            messages.push(format!("Added {}  ·  {id}", catalog::name(doc, id)))
                        }
                    }
                    for id in doc.project.parts.keys() {
                        if !doc.draft.parts.contains_key(id) {
                            messages.push(format!("Removed {}", label(id)));
                        }
                    }
                    if doc.draft.flags != doc.project.flags {
                        for flag in doc
                            .draft
                            .flags
                            .iter()
                            .filter(|f| !doc.project.flags.contains(f))
                        {
                            let title = if flag.resolved { "Resolved" } else { "Remark" };
                            messages.push(format!(
                                "{title} · {} · {}",
                                flag.part.trim_start_matches("art:"),
                                flag.task
                            ));
                        }
                        if doc.draft.flags.len() < doc.project.flags.len() {
                            messages.push("Removed review flags".into());
                        }
                    }
                    let grants = doc.project.progression.as_ref().filter(|g| {
                        g.tracks.keys().any(|k| {
                            doc.project.parts[k].values[progression::DIRECT]
                                != doc.draft.parts[k].values[progression::DIRECT]
                        })
                    });
                    if messages.is_empty() && grants.is_none() {
                        ui.label("No pending changes");
                    }
                    ScrollArea::vertical().max_height(240.).show(ui, |ui| {
                        if let Some(g) = grants {
                            unlocks::show_changes(ui, g, &doc.project.parts, &doc.draft.parts);
                        }
                        for msg in &messages {
                            ui.label(msg);
                        }
                    });
                    ui.add(
                        TextEdit::singleline(&mut self.summary)
                            .hint_text("Describe the change for your agent")
                            .desired_width(390.),
                    );
                } else {
                    ui.label("Your saved versions will remain available.");
                }
                ui.add_space(9.);
                ui.horizontal(|ui| {
                    cancel |= button(ui, "Cancel", false).clicked();
                    ui.add_enabled_ui(dialog != Dialog::Save || doc.dirty(), |ui| {
                        confirm = button(ui, action, true).clicked();
                    });
                });
            });
        if cancel || confirm {
            self.dialog = None;
        }
        if confirm {
            match dialog {
                Dialog::Progression => unreachable!(),
                Dialog::Close => {
                    self.close = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                Dialog::Reload => self.send(Request::Open),
                Dialog::Save => self.send(Request::Save {
                    revision: doc.project.revision.clone(),
                    draft: doc.draft.clone(),
                    summary: self.summary.clone(),
                }),
            }
        }
    }
}

pub(super) fn field_widget(
    ui: &mut Ui,
    doc: &Document,
    key: &str,
    field: &Field,
    value: &mut serde_json::Value,
) -> Response {
    match field {
        Field::Present(inner) => {
            if value.is_null() {
                ui.allocate_response(Vec2::ZERO, Sense::hover())
            } else {
                field_widget(ui, doc, key, inner, value)
            }
        }
        Field::Conditional { .. } => match field.effective(&doc.draft.parts[&doc.selected]) {
            Some(f) if !value.is_null() => field_widget(ui, doc, key, f, value),
            _ => ui.allocate_response(Vec2::ZERO, Sense::hover()),
        },
        Field::Links { .. } => ui.label(small(key)),
        Field::Integers(options) => {
            let mut selected = value.as_u64().unwrap();
            let mut r = ui
                .horizontal(|ui| {
                    ui.add_sized([95., 24.], Label::new(small(key)).halign(Align::Min));
                    ComboBox::from_id_salt("integer")
                        .width(ui.available_width().min(235.))
                        .selected_text(selected.to_string())
                        .show_ui(ui, |ui| {
                            for n in options {
                                ui.selectable_value(&mut selected, u64::from(*n), n.to_string());
                            }
                        })
                        .response
                })
                .inner;
            if value.as_u64() != Some(selected) {
                *value = json!(selected);
                r.mark_changed();
            }
            r
        }
        Field::Entries(variants) => {
            let list = value.as_array_mut().unwrap();
            let mut remove = None;
            let mut changed = false;
            let mut r = ui
                .vertical(|ui| {
                    for (i, item) in list.iter_mut().enumerate() {
                        ui.push_id(i, |ui| {
                            let mut tag = item["kind"].as_str().unwrap().to_owned();
                            ui.horizontal(|ui| {
                                ui.add_sized(
                                    [95., 24.],
                                    Label::new(small(format!("Effect {}", i + 1)))
                                        .halign(Align::Min),
                                );
                                ComboBox::from_id_salt("variant")
                                    .width((ui.available_width() - 50.).min(205.))
                                    .selected_text(label(&tag))
                                    .show_ui(ui, |ui| {
                                        for k in variants.keys() {
                                            ui.selectable_value(&mut tag, k.clone(), label(k));
                                        }
                                    });
                                if ui.button("×").on_hover_text("Remove effect").clicked() {
                                    remove = Some(i);
                                }
                            });
                            let entry = &variants[&tag];
                            if item["kind"] != tag {
                                *item = entry.template.clone();
                                changed = true;
                            }
                            for (name, path, f) in &entry.fields {
                                changed |= ui
                                    .push_id(path, |ui| {
                                        field_widget(
                                            ui,
                                            doc,
                                            name,
                                            f,
                                            item.pointer_mut(path).unwrap(),
                                        )
                                    })
                                    .inner
                                    .changed();
                            }
                            ui.separator();
                        });
                    }
                    if ui.button("+ Add effect").clicked()
                        && let Some(entry) = variants.values().next()
                    {
                        list.push(entry.template.clone());
                        changed = true;
                    }
                })
                .response;
            if let Some(i) = remove {
                list.remove(i);
                changed = true;
            }
            if list.is_empty() {
                *value = serde_json::Value::Null;
            }
            if changed {
                r.mark_changed();
            }
            r
        }
        Field::Choice(_) | Field::Reference { .. } => {
            let mut selected = value.as_str().unwrap().to_owned();
            let title = |key: &str| {
                if key.is_empty() {
                    "None".to_owned()
                } else if matches!(field, Field::Reference { .. }) {
                    catalog::name(doc, key)
                } else {
                    key.to_owned()
                }
            };
            let mut r = ui
                .horizontal(|ui| {
                    ui.add_sized([95., 24.], Label::new(small(key)).halign(Align::Min));
                    ComboBox::from_id_salt("options")
                        .width(ui.available_width().min(235.))
                        .selected_text(title(&selected))
                        .show_ui(ui, |ui| match field {
                            Field::Choice(options) => {
                                for option in options {
                                    ui.selectable_value(&mut selected, option.clone(), option);
                                }
                            }
                            Field::Reference { kind, optional } => {
                                if *optional {
                                    ui.selectable_value(&mut selected, String::new(), "None");
                                }
                                for (id, p) in &doc.draft.parts {
                                    if &p.kind == kind {
                                        ui.selectable_value(
                                            &mut selected,
                                            id.clone(),
                                            format!("{}  ·  {id}", title(id)),
                                        );
                                    }
                                }
                            }
                            _ => unreachable!(),
                        })
                        .response
                })
                .inner;
            if *value != selected {
                *value = json!(selected);
                r.mark_changed();
            }
            r
        }
        Field::Display | Field::Source(_) => {
            ui.horizontal_top(|ui| {
                ui.add_sized([95., 20.], Label::new(small(key)).halign(Align::Min));
                ui.add(Label::new(value.as_str().unwrap()).wrap())
            })
            .inner
        }
        Field::Text => {
            let hint = doc
                .draft
                .parts
                .get(&doc.selected)
                .and_then(|p| p.values.get(&format!("{key} source")))
                .and_then(|v| v.as_str());
            let caption = if key == "Name" && hint.is_some() {
                "Display name"
            } else {
                key
            };
            ui.horizontal(|ui| {
                ui.label(small(caption));
                if let Some(origin) = hint {
                    ui.label(small(format!("·  Source  /  {origin}")))
                        .on_hover_text(
                            "Editing player text preserves the rule ID and its references.",
                        );
                }
            });
            // Name the record's own kind, so the hint suits any adapter's records.
            let describe = {
                let kind = doc.draft.parts.get(&doc.selected).map(|p| &p.kind);
                let singular = kind
                    .and_then(|k| doc.project.kinds.get(k))
                    .and_then(|k| k.collection.as_ref())
                    .map(|c| c.singular.to_lowercase());
                format!("Describe this {}", singular.as_deref().unwrap_or("part"))
            };
            let mut text = value.as_str().unwrap().to_string();
            let r = ui.add(
                (if key == "Name" {
                    let input = TextEdit::singleline(&mut text).hint_text("Enter a display name");
                    if hint.is_some() {
                        input.font(FontId::proportional(22.))
                    } else {
                        input
                    }
                } else {
                    TextEdit::multiline(&mut text).hint_text(if key == "Description" {
                        describe.as_str()
                    } else {
                        ""
                    })
                })
                .desired_width(f32::INFINITY)
                .desired_rows(if key == "Name" { 1 } else { 2 })
                .margin(8),
            );
            if key == "Name" && hint.is_some() && text.trim().is_empty() {
                ui.colored_label(ERROR, "Enter a display name before saving.");
            }
            if r.changed() {
                *value = json!(text);
            }
            r
        }
        Field::Number { min, max, step } => {
            let mut n = value.as_f64().unwrap();
            let r = ui
                .horizontal(|ui| {
                    ui.add_sized([95., 24.], Label::new(small(key)).halign(Align::Min));
                    ui.add_sized(
                        [112., 27.],
                        DragValue::new(&mut n)
                            .range(*min..=*max)
                            .speed(*step)
                            .max_decimals(if *step == 1. { 0 } else { 4 }),
                    )
                })
                .inner;
            if r.changed() {
                *value = if *step == 1. {
                    json!(n.round() as i64)
                } else {
                    json!(n)
                };
            }
            r
        }
        Field::Color => {
            let mut color: [u8; 3] = serde_json::from_value(value.clone()).unwrap();
            let r = ui
                .horizontal(|ui| {
                    ui.add_sized([95., 24.], Label::new(small(key)));
                    ui.color_edit_button_srgb(&mut color)
                })
                .inner;
            if r.changed() {
                *value = json!(color);
            }
            r
        }
        Field::Dimensions => {
            ui.label(small(format!("{key}  ·  X, Y, Z")));
            let r = ui.horizontal(|ui| {
                let mut response = None;
                for v in value.as_array_mut().unwrap() {
                    let mut n = v.as_f64().unwrap();
                    let r = ui.add_sized(
                        [69., 26.],
                        DragValue::new(&mut n).range(0.001..=9999.).speed(0.02),
                    );
                    if r.changed() {
                        *v = json!(n);
                    }
                    response = Some(if let Some(old) = response {
                        r.union(old)
                    } else {
                        r
                    });
                }
                response.unwrap()
            });
            r.inner
        }
        Field::Toggle => {
            let mut checked = value.as_bool().unwrap();
            let r = ui.checkbox(&mut checked, key);
            if r.changed() {
                *value = json!(checked)
            }
            r
        }
    }
}
