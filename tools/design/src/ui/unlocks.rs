//! Both catalogs edit the same ordered grants. Changes are staged separately
//! until the designer has reviewed every displaced level.
use super::*;
use progression::{Change, Progression, grants};

fn picker<'a>(
    ui: &mut Ui,
    doc: &Document,
    label: &str,
    options: impl Iterator<Item = &'a String>,
) -> Option<String> {
    let id = ui.id().with(label);
    let mut chosen = None;
    let response = ComboBox::from_id_salt(label)
        .selected_text(label)
        .width(136.)
        .close_behavior(egui::popup::PopupCloseBehavior::CloseOnClickOutside)
        .show_ui(ui, |ui| {
            let mut query = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
            ui.add(
                TextEdit::singleline(&mut query)
                    .hint_text("Find…")
                    .desired_width(210.),
            );
            let needle = query.to_lowercase();
            ui.data_mut(|d| d.insert_temp(id, query));
            for key in options {
                let title = catalog::name(doc, key);
                if (title.to_lowercase().contains(&needle) || key.contains(&needle))
                    && ui
                        .selectable_label(false, title)
                        .on_hover_text(key)
                        .clicked()
                {
                    chosen = Some(key.clone());
                    ui.memory_mut(|m| m.close_popup());
                }
            }
        });
    if response.inner.is_none() {
        ui.data_mut(|d| d.remove::<String>(id));
    }
    chosen
}

pub(super) fn show_changes(ui: &mut Ui, g: &Progression, before: &Parts, after: &Parts) {
    for (id, track) in &g.tracks {
        let old = &before[id];
        let new = &after[id];
        if old.values[progression::DIRECT] == new.values[progression::DIRECT] {
            continue;
        }
        ui.strong(new.values["Name"].as_str().unwrap());
        let prior = grants(old);
        let next = grants(new);
        let text = |list: &[String], key: &str| {
            if !list.iter().any(|s| s == key) {
                "—".into()
            } else if let Some(n) = g.level(id, list, key) {
                format!("Level {n}")
            } else {
                "World".into()
            }
        };
        let mut seen = std::collections::BTreeSet::new();
        Grid::new(("level_changes", id))
            .num_columns(3)
            .spacing([18., 5.])
            .show(ui, |ui| {
                for label in ["Ability", "Before", "After"] {
                    ui.label(small(label));
                }
                ui.end_row();
                for key in next.iter().chain(&prior) {
                    if !seen.insert(key) {
                        continue;
                    }
                    let a = text(&prior, key);
                    let b = text(&next, key);
                    if a != b {
                        ui.label(after[key].values["Name"].as_str().unwrap());
                        ui.label(a);
                        ui.colored_label(MINT, b);
                        ui.end_row();
                    }
                }
            });
        let count = g
            .tracks
            .values()
            .filter(|t| t.ancestors.contains(id))
            .count();
        let verb = if new.values["Kit"] == "none" {
            "Detach kit"
        } else if old.values["Kit"] == "none" && !track.existing {
            "Create kit"
        } else {
            "Update kit"
        };
        ui.label(small(format!(
            "{verb} {}  ·  {count} descendant classes",
            track.kit
        )));
        if prior.iter().find(|k| g.members[*k]) != next.iter().find(|k| g.members[*k])
            && track.start == 1
        {
            ui.colored_label(ACCENT, "Review the starting ability and default loadout.");
        }
        ui.separator();
    }
}

impl Editor {
    pub(super) fn grant_editor(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        g: &Progression,
        goto: &mut Option<String>,
    ) {
        let id = &doc.selected;
        let part = &doc.draft.parts[id];
        let forward = g.tracks.contains_key(id);
        let owners = if forward {
            vec![id.as_str()]
        } else {
            part.values[progression::OWNERS]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|v| v.as_str())
                .collect()
        };
        if owners.is_empty() {
            ui.label(small("No direct class unlock"));
        }
        let mut action = None;
        for owner in owners {
            let track = &g.tracks[owner];
            let list = grants(&doc.draft.parts[owner]);
            let count = list.iter().filter(|key| g.members[*key]).count() as u32;
            if forward {
                let slots = track.end.map_or_else(
                    || format!("{count} combat abilities"),
                    |n| format!("{count} of {} levels used", n - track.start),
                );
                ui.label(small(format!(
                    "{slots}  ·  Combat abilities unlock in order from level {}",
                    track.start
                )));
            }
            for member in list.iter().filter(|m| forward || *m == id) {
                ui.push_id((owner, member), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if let Some(current) = g.level(owner, &list, member) {
                            ComboBox::from_id_salt("level")
                                .width(94.)
                                .selected_text(format!("Level {current}"))
                                .show_ui(ui, |ui| {
                                    for to in track.start..track.start + count {
                                        if ui
                                            .selectable_label(to == current, format!("Level {to}"))
                                            .clicked()
                                            && to != current
                                        {
                                            action = Some((
                                                owner.to_owned(),
                                                member.clone(),
                                                Change::Move(to),
                                            ));
                                        }
                                    }
                                    if count == 1 {
                                        ui.label(small(
                                            "Add another combat ability to reorder levels.",
                                        ));
                                    }
                                })
                                .response
                                .on_hover_text(
                                    "Moving this ability shifts the intervening levels.",
                                );
                        } else {
                            ui.add_sized([94., 28.], Label::new(small("World")))
                                .on_hover_text("World abilities take no combat level.");
                        }
                        let target = if forward { member.as_str() } else { owner };
                        if ui
                            .add_sized(
                                [158., 28.],
                                Button::new(RichText::new(catalog::name(doc, target)).color(MINT))
                                    .truncate(),
                            )
                            .on_hover_text(target)
                            .clicked()
                        {
                            *goto = Some(target.into());
                        }
                        if forward
                            && let Some(key) = picker(
                                ui,
                                doc,
                                "Replace",
                                g.members.keys().filter(|m| !list.contains(m)),
                            )
                        {
                            action = Some((owner.into(), member.clone(), Change::Replace(key)));
                        }
                        if ui
                            .button("Remove")
                            .on_hover_text("Remove this grant from its class kit")
                            .clicked()
                        {
                            action = Some((owner.into(), member.clone(), Change::Remove));
                        }
                    });
                });
            }
            if forward
                && let Some(key) = picker(
                    ui,
                    doc,
                    "+ Add ability",
                    g.members.keys().filter(|m| !list.contains(m)),
                )
            {
                action = Some((owner.into(), String::new(), Change::Add(key)));
            }
        }
        if forward {
            let track = &g.tracks[id];
            let count = part.values[progression::INHERITED]
                .as_array()
                .unwrap()
                .len();
            if count > 0 {
                CollapsingHeader::new(format!("Inherited  ·  {count}"))
                    .id_salt((id, "inherited_levels"))
                    .show(ui, |ui| {
                        for ancestor in &track.ancestors {
                            let list = grants(&doc.draft.parts[ancestor]);
                            if list.is_empty() {
                                continue;
                            }
                            ui.horizontal(|ui| {
                                ui.label(small("Granted by"));
                                if ui.link(catalog::name(doc, ancestor)).clicked() {
                                    *goto = Some(ancestor.clone());
                                }
                            });
                            ui.horizontal_wrapped(|ui| {
                                for key in &list {
                                    let at = g
                                        .level(ancestor, &list, key)
                                        .map_or_else(|| "World".into(), |n| format!("Lv. {n}"));
                                    if ui
                                        .button(format!("{at}  ·  {}", catalog::name(doc, key)))
                                        .on_hover_text("Edit this unlock at its source")
                                        .clicked()
                                    {
                                        *goto = Some(key.clone());
                                    }
                                }
                            });
                        }
                    });
            }
        }
        if !forward
            && let Some(owner) = picker(
                ui,
                doc,
                "+ Assign class",
                g.tracks
                    .keys()
                    .filter(|owner| !grants(&doc.draft.parts[*owner]).contains(id)),
            )
        {
            action = Some((owner, String::new(), Change::Add(id.clone())));
        }
        if let Some((owner, member, change)) = action {
            self.grant_plan = Some(g.plan(&doc.draft.parts, &owner, &member, change));
            self.dialog = Some(Dialog::Progression);
        }
    }

    pub(super) fn review_grants(&mut self, ctx: &Context, doc: &mut Document) {
        let mut apply = false;
        let mut close = ctx.input(|i| i.key_pressed(Key::Escape));
        Window::new("Review unlock changes")
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .collapsible(false)
            .resizable(false)
            .default_width(435.)
            .show(ctx, |ui| match self.grant_plan.as_ref().unwrap() {
                Ok(parts) => {
                    ScrollArea::vertical().max_height(330.).show(ui, |ui| {
                        show_changes(
                            ui,
                            doc.project.progression.as_ref().unwrap(),
                            &doc.draft.parts,
                            parts,
                        );
                    });
                    ui.horizontal(|ui| {
                        close |= button(ui, "Cancel", false).clicked();
                        apply = button(ui, "Apply to draft", true).clicked();
                    });
                }
                Err(reason) => {
                    ui.colored_label(ERROR, reason);
                    close |= button(ui, "Back", false).clicked();
                }
            });
        if apply || close {
            self.dialog = None;
            if let Some(Ok(parts)) = self.grant_plan.take()
                && apply
                && !close
            {
                self.edited(doc.update(
                    Draft {
                        parts,
                        flags: doc.draft.flags.clone(),
                    },
                    false,
                ));
                if !self.problem {
                    self.notice =
                        "Unlocks updated in draft. Undo reverses the whole change.".into();
                }
            }
        }
    }
}
