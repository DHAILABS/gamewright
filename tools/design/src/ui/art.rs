use super::*;
pub use gw_design_review::art::KIND;
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Browser {
    pub preview: Option<preview::Previews>,
    pub folder: String,
    pub filter: usize,
    pub notes: BTreeMap<String, String>,
    pub linked: usize,
}
fn folder(id: &str) -> &str {
    id.trim_start_matches("art:")
        .rsplit_once('/')
        .map_or("Root", |(dir, _)| dir)
}
impl Editor {
    pub(super) fn unsaved(&self, doc: &Document) -> bool {
        doc.dirty() || self.art.notes.values().any(|note| !note.trim().is_empty())
    }
    pub(super) fn prepare_save(&mut self, doc: &mut Document) {
        if !self.art.notes.is_empty() {
            let mut draft = doc.draft.clone();
            for (key, note) in &self.art.notes {
                if !note.trim().is_empty() {
                    draft.flags.push(Flag {
                        part: key.clone(),
                        task: note.trim().to_owned(),
                        resolved: false,
                    });
                }
            }
            self.edited(doc.update(draft, false));
            if self.problem {
                return;
            }
            self.art.notes.clear();
        }
        self.dialog = Some(Dialog::Save);
    }
    pub(super) fn art_library(&mut self, ui: &mut Ui, doc: &Document) {
        ui.heading("Art library");
        ui.add(
            TextEdit::singleline(&mut self.search)
                .hint_text("Search files…")
                .margin(8)
                .desired_width(f32::INFINITY),
        );
        for (i, title) in ["All assets", "Meshes", "Images", "Open remarks"]
            .iter()
            .enumerate()
        {
            ui.selectable_value(&mut self.art.filter, i, *title);
        }
        heading(ui, "FOLDERS");
        let mut folders = BTreeMap::<&str, usize>::new();
        for key in doc.project.art.files.keys() {
            *folders.entry(folder(key)).or_default() += 1;
        }
        ScrollArea::vertical().id_salt("folders").show(ui, |ui| {
            ui.selectable_value(&mut self.art.folder, String::new(), "All folders");
            for (dir, n) in folders {
                ui.selectable_value(&mut self.art.folder, dir.into(), format!("{dir}  ·  {n}"));
            }
        });
    }
    pub(super) fn gallery(&mut self, ui: &mut Ui, doc: &mut Document) {
        let needle = self.search.to_lowercase();
        let flagged: std::collections::BTreeSet<_> = doc
            .draft
            .flags
            .iter()
            .filter(|f| !f.resolved)
            .map(|f| &f.part)
            .collect();
        let files: Vec<_> = doc
            .project
            .art
            .files
            .iter()
            .filter(|(key, path)| {
                (self.art.folder.is_empty() || self.art.folder == folder(key))
                    && key
                        .to_lowercase()
                        .replace('_', " ")
                        .contains(&needle.replace('_', " "))
                    && match self.art.filter {
                        1 => preview::mesh(path),
                        2 => !preview::mesh(path),
                        3 => flagged.contains(key),
                        _ => true,
                    }
            })
            .collect();
        let mut pick = None;
        let previews = self
            .art
            .preview
            .get_or_insert_with(|| preview::Previews::new(ui.ctx()));
        Frame::new().inner_margin(12).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{} assets", files.len())).strong());
                ui.label(small("Select a file to inspect it and leave a remark."));
            });
            let cols = (ui.available_width() / 156.).floor().max(1.) as usize;
            let width = (ui.available_width() - 12.) / cols as f32 - 8.;
            ScrollArea::vertical()
                .id_salt(("gallery", &needle, &self.art.folder, self.art.filter))
                .show_rows(ui, 180., files.len().div_ceil(cols), |ui, rows| {
                    for row in rows {
                        ui.horizontal(|ui| {
                            for &(key, path) in files.iter().skip(row * cols).take(cols) {
                                let (rect, response) =
                                    ui.allocate_exact_size(vec2(width, 180.), Sense::click());
                                let p = ui.painter_at(rect);
                                p.rect_filled(
                                    rect,
                                    8,
                                    if response.hovered() { SURFACE } else { PANEL },
                                );
                                if key == &doc.selected {
                                    p.rect_stroke(
                                        rect,
                                        8,
                                        Stroke::new(2_f32, ACCENT),
                                        StrokeKind::Inside,
                                    );
                                }
                                let mut picture = rect.shrink(10.);
                                picture.max.y -= 42.;
                                previews.draw(ui, path, picture, false);
                                let title = path
                                    .file_stem()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .replace('_', " ");
                                p.text(
                                    rect.left_bottom() + vec2(10., -34.),
                                    Align2::LEFT_CENTER,
                                    title,
                                    FontId::proportional(14.),
                                    WHITE,
                                );
                                p.text(
                                    rect.left_bottom() + vec2(10., -15.),
                                    Align2::LEFT_CENTER,
                                    path.extension()
                                        .unwrap_or_default()
                                        .to_string_lossy()
                                        .to_uppercase(),
                                    FontId::monospace(11.),
                                    MUTED,
                                );
                                if flagged.contains(key) {
                                    p.circle_filled(rect.right_top() + vec2(-13., 13.), 4., ACCENT);
                                }
                                if response
                                    .on_hover_text(path.display().to_string())
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    pick = Some(key.clone());
                                }
                            }
                        });
                    }
                });
        });
        if let Some(id) = pick {
            doc.select(&id, false);
        }
    }
    pub(super) fn art_inspector(&mut self, ui: &mut Ui, doc: &mut Document) {
        let key = doc.selected.clone();
        let Some(path) = doc.project.art.files.get(&key) else {
            return;
        };
        let mut next = None;
        let mut goto = None;
        ScrollArea::vertical()
            .id_salt(("asset", &key))
            .show(ui, |ui| {
                ui.heading(catalog::name(doc, &key));
                ui.label(small(key.trim_start_matches("art:")))
                    .on_hover_text(path.display().to_string());
                let side = ui.available_width().min(340.);
                let (r, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
                ui.painter().rect_filled(r, 8, PAGE);
                self.art
                    .preview
                    .get_or_insert_with(|| preview::Previews::new(ui.ctx()))
                    .draw(ui, path, r.shrink(10.), true);
                if preview::mesh(path) {
                    ui.label(small(
                        "Drag to turn  ·  Double-click to reset  ·  Rest pose",
                    ));
                }
                heading(ui, "REMARKS FOR THE AGENT");
                let note = self.art.notes.entry(key.clone()).or_default();
                ui.add(
                    TextEdit::multiline(note)
                        .id_salt(&key)
                        .hint_text("What would you like changed?")
                        .desired_width(f32::INFINITY)
                        .desired_rows(3)
                        .margin(8),
                );
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!note.trim().is_empty(), Button::new("Add remark"))
                        .clicked()
                    {
                        let mut draft = doc.draft.clone();
                        draft.flags.push(Flag {
                            part: key.clone(),
                            task: note.trim().into(),
                            resolved: false,
                        });
                        next = Some(draft);
                        note.clear();
                    }
                    ui.label(small("Save to record remarks."));
                });
                for (i, f) in doc
                    .draft
                    .flags
                    .iter()
                    .enumerate()
                    .filter(|(_, f)| f.part == key)
                {
                    let mut done = f.resolved;
                    if ui
                        .checkbox(&mut done, &f.task)
                        .on_hover_text("Mark resolved")
                        .changed()
                    {
                        let mut draft = doc.draft.clone();
                        draft.flags[i].resolved = done;
                        next = Some(draft);
                    }
                }
                let mut heading_drawn = false;
                for (owner, assets) in &doc.project.art.links {
                    if assets.contains(&key) {
                        if !heading_drawn {
                            heading(ui, "USED BY");
                            heading_drawn = true;
                        }
                        if ui.link(catalog::name(doc, owner)).clicked() {
                            goto = Some(owner.clone());
                        }
                    }
                }
            });
        if let Some(d) = next {
            self.edited(doc.update(d, false));
        }
        if let Some(id) = goto {
            self.jump(doc, &id);
        }
    }
}
