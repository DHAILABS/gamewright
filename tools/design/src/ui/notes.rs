//! Notes state, pins, right-click composer and thumbnail viewer for the place
//! view in Design Mode.
use super::*;
use glam::Vec3;
use gw_assets::blockout::notes::{self, Note, NoteState, NotesFile, Target};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::SystemTime,
};

/// Open note pin colour (amber) and done note pin colour (grey).
pub(super) const NOTE_OPEN: Color32 = rgb(245, 175, 65);
pub(super) const NOTE_DONE: Color32 = rgb(135, 145, 160);
/// Height of a note pin above its anchor point in the 3D view, in metres.
pub(super) const NOTE_STEM: f32 = 1.1;

/// What stood under the pointer when the user right-clicked the 3D view.
#[derive(Clone, Debug)]
pub(super) struct NoteContextHit {
    pub screen_pos: Pos2,
    pub surface_at: Option<Vec3>,
    /// `(display_name, tweak_path)` when a placed thing with an id is under the pointer.
    pub thing: Option<(String, String)>,
}

/// Active inline text box for adding a note in the 3D view.
#[derive(Clone, Debug)]
pub(super) struct NoteComposer {
    pub target: Target,
    pub label: String,
    pub text: String,
    pub pos: Pos2,
    pub focus: bool,
}

type ImageResult = Result<(TextureHandle, [u32; 2]), String>;

/// Per-place notes file state, watcher timestamp, composer and cached thumbnails.
#[derive(Default)]
pub(super) struct NotesState {
    pub path: Option<PathBuf>,
    pub stamp: Option<SystemTime>,
    pub file: NotesFile,
    pub error: Option<String>,
    /// `false` = Open only, `true` = All notes in the left panel list.
    pub show_all: bool,
    /// Scroll the selected note into view in the left panel on the next frame.
    pub reveal: bool,
    pub context_hit: Option<NoteContextHit>,
    pub composer: Option<NoteComposer>,
    thumbs: HashMap<PathBuf, ImageResult>,
    pending: HashMap<PathBuf, mpsc::Receiver<ImageResult>>,
    pub lightbox: Option<(PathBuf, String)>,
}

impl NotesState {
    /// Update the watched notes path from the loaded plan and read the file.
    pub fn sync_path(&mut self, plan_path: &Path, notes_rel: Option<&str>) {
        let dir = plan_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let next_path = notes_rel
            .filter(|s| !s.trim().is_empty())
            .map(|rel| dir.join(rel));
        if next_path != self.path {
            self.thumbs.clear();
            self.pending.clear();
            self.lightbox = None;
        }
        self.path = next_path;
        self.reload();
    }

    /// Re-read the notes file from disk without rebuilding the level.
    pub fn reload(&mut self) {
        self.stamp = self.path.as_deref().and_then(mtime);
        let Some(path) = self.path.as_deref() else {
            self.file = NotesFile::default();
            self.error = None;
            return;
        };
        match notes::read(path) {
            Ok(file) => {
                self.file = file;
                self.error = None;
            }
            Err(e) => {
                self.error = Some(e);
            }
        }
    }

    /// Check whether the notes file changed on disk; reload it if so.
    pub fn check_changed(&mut self) -> bool {
        let now = self.path.as_deref().and_then(mtime);
        if now != self.stamp {
            self.reload();
            return true;
        }
        false
    }

    /// Persist `updated` atomically and update in-memory state + mtime.
    pub fn save_file(&mut self, updated: NotesFile) -> Result<(), String> {
        let Some(path) = self.path.as_deref() else {
            return Err("no notes file configured".into());
        };
        notes::save(path, &updated)?;
        self.file = updated;
        self.stamp = mtime(path);
        self.error = None;
        Ok(())
    }

    /// Resolve a note's `picture` path relative to the notes file's directory.
    pub fn picture_path(&self, rel: &str) -> Option<PathBuf> {
        let path = self.path.as_deref()?;
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        Some(dir.join(rel))
    }

    /// Load and cache a note's picture as an egui texture.
    pub fn thumbnail(&mut self, ctx: &Context, full_path: &Path) -> Option<&ImageResult> {
        if !self.thumbs.contains_key(full_path) {
            let rx = self.pending.entry(full_path.to_owned()).or_insert_with(|| {
                let (tx, rx) = mpsc::channel();
                let path = full_path.to_owned();
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(load_image_texture(&ctx, &path));
                    ctx.request_repaint();
                });
                rx
            });
            let result = if std::env::var_os("GW_DESIGN_PICTURE").is_some() {
                rx.recv().ok()
            } else {
                match rx.try_recv() {
                    Err(mpsc::TryRecvError::Empty) => {
                        ctx.request_repaint_after(world_viewer::waiting::INTERVAL);
                        return None;
                    }
                    other => other.ok(),
                }
            };
            self.pending.remove(full_path);
            self.thumbs.insert(
                full_path.to_owned(),
                result.unwrap_or_else(|| Err("Image worker stopped".into())),
            );
        }
        self.thumbs.get(full_path)
    }

    /// Draw the enlarged picture modal when a thumbnail was clicked.
    pub fn draw_lightbox(&mut self, ctx: &Context) {
        let Some((path, title)) = self.lightbox.clone() else {
            return;
        };
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.lightbox = None;
            return;
        }
        let mut open = true;
        let screen = ctx.screen_rect();
        let max_size = vec2(
            (screen.width() * 0.8).max(320.),
            (screen.height() * 0.8).max(240.),
        );
        Window::new(title)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0., 0.))
            .show(ctx, |ui| match self.thumbnail(ctx, &path) {
                Some(Ok((tex, [w, h]))) => {
                    let scale = (max_size.x / (*w).max(1) as f32)
                        .min(max_size.y / (*h).max(1) as f32)
                        .min(1.0);
                    let size = vec2(*w as f32 * scale, *h as f32 * scale);
                    ui.image((tex.id(), size));
                }
                None => {
                    ui.label("Loading picture…");
                }
                Some(Err(e)) => {
                    ui.colored_label(ERROR, e);
                }
            });
        if !open {
            self.lightbox = None;
        }
    }
}

fn mtime(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn load_image_texture(ctx: &Context, path: &Path) -> Result<(TextureHandle, [u32; 2]), String> {
    let img = image::open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .to_rgba8();
    let size = [img.width(), img.height()];
    let color =
        ColorImage::from_rgba_unmultiplied([size[0] as usize, size[1] as usize], img.as_raw());
    let handle = ctx.load_texture(
        format!("note-pic:{}", path.display()),
        color,
        TextureOptions::LINEAR,
    );
    Ok((handle, size))
}

/// Colour of a note pin or badge by its state.
pub(super) fn note_colour(state: NoteState) -> Color32 {
    match state {
        NoteState::Open => NOTE_OPEN,
        NoteState::Done => NOTE_DONE,
    }
}

/// One-line label for a note in the left panel list: `n-4 · U03 · critic · text…`.
pub(super) fn row_label(note: &Note) -> String {
    let room = note.room.as_deref().unwrap_or("-");
    let snippet = truncate_chars(&note.text, 34);
    format!("{} · {room} · {} · {snippet}", note.id, note.by)
}

fn truncate_chars(s: &str, max: usize) -> String {
    let clean: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if clean.chars().count() <= max {
        clean
    } else {
        let mut out: String = clean.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

/// Draw a teardrop map-pin glyph for a note in either the 3D view or the plan.
pub(super) fn draw_pin(painter: &Painter, at: Pos2, state: NoteState, active: bool, dim: bool) {
    let base = note_colour(state);
    let fill = if dim { base.gamma_multiply(0.45) } else { base };
    let edge = if active {
        Stroke::new(2.4_f32, WHITE)
    } else {
        Stroke::new(1.5_f32, PAGE)
    };
    let r = if active { 9.5 } else { 7.0 };
    let head = at - vec2(0., r * 0.7);
    let tip = at + vec2(0., r * 0.9);
    // Lower pointer triangle into the circular head.
    painter.add(Shape::convex_polygon(
        vec![
            head + vec2(-r * 0.72, r * 0.25),
            head + vec2(r * 0.72, r * 0.25),
            tip,
        ],
        fill,
        Stroke::NONE,
    ));
    painter.circle(head, r, fill, edge);
    painter.circle_filled(head, r * 0.35, PAGE);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_label_formats_and_truncates_cleanly() {
        let note = Note {
            id: "n-4".into(),
            at: [1., 2., 3.],
            on: None,
            room: Some("U03".into()),
            text: "This boulder sits right in front of the doorway and blocks sightlines".into(),
            by: "critic".into(),
            picture: None,
            state: NoteState::Open,
        };
        let label = row_label(&note);
        assert!(label.starts_with("n-4 · U03 · critic · "));
        assert!(label.ends_with('…'));
    }

    #[test]
    fn notes_state_watches_and_reloads_on_disk_change() {
        let dir = tempfile::tempdir().unwrap();
        let plan_path = dir.path().join("p.plan.json");
        let notes_path = dir.path().join("p.notes.json");
        let mut state = NotesState::default();
        state.sync_path(&plan_path, Some("p.notes.json"));
        assert!(state.file.notes.is_empty());
        assert_eq!(state.path.as_deref(), Some(notes_path.as_path()));
        // Writing a notes file triggers check_changed and loads the note.
        let file = NotesFile {
            version: 1,
            next: 2,
            notes: vec![Note {
                id: "n-1".into(),
                at: [1., 0., 2.],
                on: None,
                room: Some("U01".into()),
                text: "check lamp".into(),
                by: "critic".into(),
                picture: None,
                state: NoteState::Open,
            }],
        };
        notes::save(&notes_path, &file).unwrap();
        assert!(state.check_changed());
        assert_eq!(state.file.notes.len(), 1);
        assert_eq!(state.file.notes[0].id, "n-1");
        assert!(!state.check_changed());
    }
}
