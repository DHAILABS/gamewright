use super::*;
use std::path::PathBuf;

pub struct Browser {
    action: FileAction,
    folder: PathBuf,
    name: String,
    entries: Vec<(String, bool)>,
    pending: Option<mpsc::Receiver<std::io::Result<Vec<(String, bool)>>>>,
    error: String,
}
impl Browser {
    pub fn new(action: FileAction) -> Self {
        let mut view = Self {
            action,
            folder: std::env::current_dir().unwrap_or_default(),
            name: String::new(),
            entries: vec![],
            pending: None,
            error: String::new(),
        };
        view.list();
        view
    }
    fn list(&mut self) {
        self.entries.clear();
        self.error.clear();
        let folder = self.folder.clone();
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(Self::read(folder));
        });
    }
    fn read(folder: PathBuf) -> std::io::Result<Vec<(String, bool)>> {
        let list = folder.read_dir()?;
        let mut entries = vec![];
        for entry in list.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let folder = entry.path().is_dir();
            if folder || name.ends_with(".zone.json") || name == "world.json" {
                entries.push((name, folder));
            }
        }
        entries.sort_by(|(a, d), (b, e)| e.cmp(d).then(a.cmp(b)));
        Ok(entries)
    }
    pub fn show(&mut self, ctx: &Context) -> Option<Option<Request>> {
        if let Some(rx) = self.pending.take() {
            match rx.try_recv() {
                Ok(Ok(entries)) => self.entries = entries,
                Err(mpsc::TryRecvError::Empty) => {
                    self.pending = Some(rx);
                    ctx.request_repaint_after(world_viewer::waiting::INTERVAL);
                }
                _ => self.error = "Cannot read this directory".into(),
            }
        }
        let title = match self.action {
            FileAction::Open => "Open zone or world",
            FileAction::New => "New zone",
            FileAction::Export => "Export zone",
        };
        let mut answer = None;
        Window::new(title)
            .fixed_size(vec2(530., 385.))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .resizable(false)
            .collapsible(false)
            .show(ctx, |ui| {
                let mut go = None;
                ui.horizontal(|ui| {
                    if ui.button("Up").clicked() {
                        go = self.folder.parent().map(PathBuf::from);
                    }
                    if ui.button("Home").clicked() {
                        go = std::env::home_dir();
                    }
                    ui.add(Label::new(small(self.folder.display().to_string())).truncate());
                });
                ui.separator();
                ScrollArea::vertical()
                    .max_height(240.)
                    .min_scrolled_height(240.)
                    .auto_shrink([false, false])
                    .show_rows(ui, 26., self.entries.len(), |ui, range| {
                        for (name, folder) in &self.entries[range] {
                            if *folder {
                                if ui
                                    .selectable_label(
                                        false,
                                        RichText::new(format!("{name}/")).color(ACCENT),
                                    )
                                    .clicked()
                                {
                                    go = Some(self.folder.join(name));
                                }
                            } else if ui.selectable_label(self.name == *name, name).clicked() {
                                self.name = name.clone();
                            }
                        }
                    });
                if let Some(path) = go {
                    self.folder = path;
                    self.name.clear();
                    self.list();
                }
                let r = ui.add(
                    TextEdit::singleline(&mut self.name)
                        .hint_text("Name or full path")
                        .desired_width(f32::INFINITY),
                );
                if !self.error.is_empty() {
                    ui.colored_label(ERROR, &self.error);
                }
                ui.horizontal(|ui| {
                    if button(ui, "Cancel", false).clicked()
                        || ctx.input(|i| i.key_pressed(Key::Escape))
                    {
                        answer = Some(None);
                    }
                    if button(ui, title, true).clicked()
                        || r.lost_focus() && ctx.input(|i| i.key_pressed(Key::Enter))
                    {
                        let mut path = self.folder.join(self.name.trim());
                        if self.action != FileAction::Open && !self.name.ends_with(".zone.json") {
                            path.as_mut_os_string().push(".zone.json");
                        }
                        if self.name.trim().is_empty() {
                            self.error = "Choose a file".into();
                        } else if self.action != FileAction::Open && path.exists() {
                            self.error = "Choose a new name".into();
                        } else {
                            answer = Some(Some(Request::File {
                                action: self.action,
                                path: path.display().to_string(),
                            }));
                        }
                    }
                });
            });
        answer
    }
}
