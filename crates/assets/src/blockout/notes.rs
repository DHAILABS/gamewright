//! Critique and designer notes pinned to a point or a placed thing in a
//! block-out plan, stored in the plan's companion notes file.
use super::{Level, Plan, RoomBox, rooms_at};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// A plan's companion notes file (`{"version": 1, "next": N, "notes": [...]}`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NotesFile {
    pub version: u32,
    /// Next numeric id for new notes (`n-N`), monotonically increasing and
    /// never reused after drop.
    pub next: u64,
    #[serde(default)]
    pub notes: Vec<Note>,
}

impl Default for NotesFile {
    fn default() -> Self {
        Self {
            version: 1,
            next: 1,
            notes: vec![],
        }
    }
}

/// Lifecycle state of one note.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NoteState {
    #[default]
    Open,
    Done,
}

impl NoteState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Done => "done",
        }
    }
}

/// One note pinned to a world position or a placed thing in a place.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Note {
    pub id: String,
    /// World coordinates `[x, y, z]` in metres.
    pub at: [f32; 3],
    /// Optional tweak path (`PART/ID` or `ID`) or room id this note is pinned to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
    /// Room or join holding `at`, when one exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<String>,
    pub text: String,
    pub by: String,
    /// Optional path to a picture, relative to the notes file's directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    #[serde(default)]
    pub state: NoteState,
}

/// Where a newly added note is pinned.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// A world position `[x, y, z]` in metres.
    At([f32; 3]),
    /// A placed mark's tweak path (`marker_sources` path) or a room id.
    On(String),
}

/// Filters for listing notes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Filter<'a> {
    pub state: Option<NoteState>,
    pub room: Option<&'a str>,
}

/// Error message used when a plan names no companion notes file.
pub fn no_notes_file_message(plan_path: &Path) -> String {
    let file = plan_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("plan");
    let stem = file
        .strip_suffix(".plan.json")
        .or_else(|| file.strip_suffix(".json"))
        .unwrap_or(file);
    format!(r#"the plan names no notes file; add "notes": "{stem}.notes.json" beside "tweaks""#)
}

/// Resolve the path to the plan's companion notes file, relative to the plan's
/// directory, or return the standard error if `"notes"` is absent.
pub fn file_path(plan_path: &Path, plan: &Plan) -> Result<PathBuf, String> {
    let Some(rel) = plan.notes.as_deref().filter(|s| !s.trim().is_empty()) else {
        return Err(no_notes_file_message(plan_path));
    };
    let dir = match plan_path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    Ok(dir.join(rel))
}

/// Read a notes file from disk. A missing file reads as an empty `NotesFile`.
pub fn read(path: &Path) -> Result<NotesFile, String> {
    let data = match fs::read(path) {
        Ok(data) => data,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(NotesFile::default()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    parse(path, &data)
}

fn parse(path: &Path, data: &[u8]) -> Result<NotesFile, String> {
    let file: NotesFile =
        serde_json::from_slice(data).map_err(|e| format!("{}: {e}", path.display()))?;
    if file.version != 1 {
        return Err(format!(
            "{}: unsupported notes version {} (expected 1)",
            path.display(),
            file.version
        ));
    }
    Ok(file)
}

/// Write a notes file atomically as pretty JSON with two-space indent and a
/// trailing newline.
pub fn save(path: &Path, file: &NotesFile) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let mut text = serde_json::to_string_pretty(file).map_err(|e| e.to_string())?;
    text.push('\n');
    crate::cache::publish(path, text.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))
}

/// Find the current world position of a tweak path (`marker_sources` path) or
/// room id in a built `Level` and its `RoomBox`es.
pub fn locate(level: &Level, rooms: &[RoomBox], path: &str) -> Option<[f32; 3]> {
    if let Some(idx) = level
        .marker_sources
        .iter()
        .position(|s| s.path.as_deref() == Some(path))
        && let Some(marker) = level.markers.get(idx)
    {
        return Some(marker.position);
    }
    if let Some(room) = rooms.iter().find(|r| r.room && r.id == path) {
        return Some(room.room_marker.unwrap_or_else(|| room.centre()));
    }
    None
}

/// Current world position of a note: where its `on` target stands now if it
/// still exists in the level, else the note's stored `at`.
pub fn resolve_position(note: &Note, level: &Level, rooms: &[RoomBox]) -> [f32; 3] {
    note.on
        .as_deref()
        .and_then(|path| locate(level, rooms, path))
        .unwrap_or(note.at)
}

/// Default author name from `$USER`, falling back to `"designer"`.
pub fn default_author() -> String {
    std::env::var("USER")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "designer".into())
}

fn round3(v: [f32; 3]) -> [f32; 3] {
    v.map(|c| {
        let r = (c * 1000.0).round() / 1000.0;
        if r == 0.0 { 0.0 } else { r }
    })
}

/// Append a new note to `file`, validating `target` against `level` and `rooms`
/// and filling `at` and `room`. Returns the updated file and the created note.
pub fn add(
    file: &NotesFile,
    level: &Level,
    rooms: &[RoomBox],
    target: Target,
    text: String,
    by: String,
    picture: Option<String>,
) -> Result<(NotesFile, Note), String> {
    add_with_level(file, Some(level), rooms, target, text, by, picture)
}

/// Like [`add`], taking an optional built `Level`: `Target::At` needs no
/// compiled `Level`, while `Target::On` uses it to locate placed marks.
pub fn add_with_level(
    file: &NotesFile,
    level: Option<&Level>,
    rooms: &[RoomBox],
    target: Target,
    text: String,
    by: String,
    picture: Option<String>,
) -> Result<(NotesFile, Note), String> {
    if text.trim().is_empty() {
        return Err("note text must not be empty".into());
    }
    if by.trim().is_empty() {
        return Err("note author must not be empty".into());
    }
    let picture = match picture {
        Some(p) if p.trim().is_empty() => return Err("picture path must not be empty".into()),
        other => other,
    };
    let (at, on) = match target {
        Target::At(pos) => {
            if !pos.iter().all(|v| v.is_finite()) {
                return Err("note position must be three finite numbers".into());
            }
            (round3(pos), None)
        }
        Target::On(path) => {
            let pos = level
                .and_then(|l| locate(l, rooms, &path))
                .or_else(|| {
                    rooms
                        .iter()
                        .find(|r| r.room && r.id == path)
                        .map(|r| r.room_marker.unwrap_or_else(|| r.centre()))
                })
                .ok_or_else(|| {
                    format!("unknown target {path:?}: expected a mark tweak path or room id")
                })?;
            (round3(pos), Some(path))
        }
    };
    let room = rooms_at(rooms, at).map(|r| r.id.clone());
    let mut updated = file.clone();
    let n = updated.next.max(1);
    updated.next = n + 1;
    let note = Note {
        id: format!("n-{n}"),
        at,
        on,
        room,
        text,
        by,
        picture,
        state: NoteState::Open,
    };
    updated.notes.push(note.clone());
    Ok((updated, note))
}

/// Filter notes in file order.
pub fn list<'a>(file: &'a NotesFile, filter: Filter<'_>) -> Vec<&'a Note> {
    file.notes
        .iter()
        .filter(|n| filter.state.is_none_or(|s| n.state == s))
        .filter(|n| filter.room.is_none_or(|r| n.room.as_deref() == Some(r)))
        .collect()
}

/// Update one note's state (`open` or `done`) by id.
pub fn set_state(file: &NotesFile, id: &str, state: NoteState) -> Result<NotesFile, String> {
    let mut updated = file.clone();
    let note = updated
        .notes
        .iter_mut()
        .find(|n| n.id == id)
        .ok_or_else(|| format!("no note {id}"))?;
    note.state = state;
    Ok(updated)
}

/// Remove a note by id without lowering `next`.
pub fn drop_note(file: &NotesFile, id: &str) -> Result<NotesFile, String> {
    let mut updated = file.clone();
    let idx = updated
        .notes
        .iter()
        .position(|n| n.id == id)
        .ok_or_else(|| format!("no note {id}"))?;
    updated.notes.remove(idx);
    Ok(updated)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blockout::{self, rooms};
    use std::sync::atomic::{AtomicU64, Ordering};

    fn sample_plan(with_notes: bool) -> Plan {
        let notes_line = if with_notes {
            r#""notes": "site.notes.json","#
        } else {
            ""
        };
        let json = format!(
            r#"{{
              "version": 1,
              "unit": 0.5,
              {notes_line}
              "palette": {{"stone": [0.4, 0.4, 0.4]}},
              "parts": {{
                "R01": [
                  {{"op": "add", "min": [0, -1, 0], "max": [20, 0, 20], "paint": "stone"}},
                  {{"op": "add", "min": [0, 0, 0], "max": [20, 8, 1], "paint": "stone"}},
                  {{"op": "mark", "id": "room-1", "kind": "room", "at": [10, 0, 10]}},
                  {{"op": "mark", "id": "boulder-1", "kind": "prop", "at": [6, 0, 8]}}
                ],
                "R02": [
                  {{"op": "add", "min": [0, -1, 0], "max": [16, 0, 16], "paint": "stone"}},
                  {{"op": "add", "min": [0, 0, 0], "max": [16, 8, 1], "paint": "stone"}},
                  {{"op": "mark", "id": "room-1", "kind": "room", "at": [8, 0, 8]}}
                ]
              }},
              "steps": [
                {{"op": "place", "part": "R01", "at": [0, 0, 0]}},
                {{"op": "place", "part": "R02", "at": [30, 0, 0]}}
              ]
            }}"#
        );
        serde_json::from_str(&json).unwrap()
    }

    fn temp_dir() -> PathBuf {
        static N: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "gw-notes-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn add_list_filters_done_open_drop_and_never_reuses_ids() {
        let plan = sample_plan(true);
        let level = plan.build().unwrap();
        let boxes = rooms(&plan);
        let file = NotesFile::default();

        // Add by --on mark tweak path: fills `at` from marker and `room` via rooms_at.
        let (file, n1) = add(
            &file,
            &level,
            &boxes,
            Target::On("R01/boulder-1".into()),
            "boulder clips the path".into(),
            "critic".into(),
            Some("tour/R01-1.png".into()),
        )
        .unwrap();
        assert_eq!(n1.id, "n-1");
        assert_eq!(n1.at, [3.0, 0.0, 4.0]);
        assert_eq!(n1.on.as_deref(), Some("R01/boulder-1"));
        assert_eq!(n1.room.as_deref(), Some("R01"));
        assert_eq!(n1.picture.as_deref(), Some("tour/R01-1.png"));
        assert_eq!(n1.state, NoteState::Open);

        // Add by --on room id.
        let (file, n2) = add(
            &file,
            &level,
            &boxes,
            Target::On("R02".into()),
            "dark corner".into(),
            "designer".into(),
            None,
        )
        .unwrap();
        assert_eq!(n2.id, "n-2");
        assert_eq!(n2.at, [19.0, 0.0, 4.0]);
        assert_eq!(n2.room.as_deref(), Some("R02"));

        // Add by --at point inside R01 and outside every room.
        let (file, n3) = add(
            &file,
            &level,
            &boxes,
            Target::At([5.0, 0.0, 5.0]),
            "check sightline".into(),
            "critic".into(),
            None,
        )
        .unwrap();
        assert_eq!(n3.id, "n-3");
        assert_eq!(n3.room.as_deref(), Some("R01"));
        assert_eq!(n3.on, None);

        let (file, n4) = add(
            &file,
            &level,
            &boxes,
            Target::At([99.0, 0.0, 99.0]),
            "outside note".into(),
            "critic".into(),
            None,
        )
        .unwrap();
        assert_eq!(n4.id, "n-4");
        assert_eq!(n4.room, None);

        // Mark n-2 done and verify every list filter combination.
        let file = set_state(&file, "n-2", NoteState::Done).unwrap();
        assert_eq!(list(&file, Filter::default()).len(), 4);
        assert_eq!(
            list(
                &file,
                Filter {
                    state: Some(NoteState::Open),
                    room: None,
                }
            )
            .iter()
            .map(|n| n.id.as_str())
            .collect::<Vec<_>>(),
            vec!["n-1", "n-3", "n-4"]
        );
        assert_eq!(
            list(
                &file,
                Filter {
                    state: Some(NoteState::Done),
                    room: None,
                }
            )
            .iter()
            .map(|n| n.id.as_str())
            .collect::<Vec<_>>(),
            vec!["n-2"]
        );
        assert_eq!(
            list(
                &file,
                Filter {
                    state: None,
                    room: Some("R01"),
                }
            )
            .iter()
            .map(|n| n.id.as_str())
            .collect::<Vec<_>>(),
            vec!["n-1", "n-3"]
        );
        assert_eq!(
            list(
                &file,
                Filter {
                    state: Some(NoteState::Done),
                    room: Some("R02"),
                }
            )
            .iter()
            .map(|n| n.id.as_str())
            .collect::<Vec<_>>(),
            vec!["n-2"]
        );
        assert!(
            list(
                &file,
                Filter {
                    state: Some(NoteState::Open),
                    room: Some("R02"),
                }
            )
            .is_empty()
        );

        // Reopen n-2.
        let file = set_state(&file, "n-2", NoteState::Open).unwrap();
        assert_eq!(
            list(
                &file,
                Filter {
                    state: Some(NoteState::Done),
                    room: None,
                }
            )
            .len(),
            0
        );

        // Drop n-4 and add again: id must be n-5, never reusing n-4.
        let file = drop_note(&file, "n-4").unwrap();
        assert_eq!(file.next, 5);
        let (file, n5) = add(
            &file,
            &level,
            &boxes,
            Target::At([5.0, 0.0, 5.0]),
            "after drop".into(),
            "critic".into(),
            None,
        )
        .unwrap();
        assert_eq!(n5.id, "n-5");
        assert_eq!(file.next, 6);
    }

    #[test]
    fn bad_path_unknown_field_and_missing_notes_field_refused() {
        let plan = sample_plan(false);
        let level = plan.build().unwrap();
        let boxes = rooms(&plan);

        // No `notes` field refused with the exact expected message.
        let err = file_path(Path::new("/tmp/old-mill.plan.json"), &plan).unwrap_err();
        assert_eq!(
            err,
            r#"the plan names no notes file; add "notes": "old-mill.notes.json" beside "tweaks""#
        );

        // Bad `--on` path refused.
        let err = add(
            &NotesFile::default(),
            &level,
            &boxes,
            Target::On("R01/no-such-mark".into()),
            "hello".into(),
            "critic".into(),
            None,
        )
        .unwrap_err();
        assert!(err.contains("unknown target"), "{err}");

        // Unknown field in notes JSON refused.
        let dir = temp_dir();
        let notes_path = dir.join("bad.notes.json");
        fs::write(
            &notes_path,
            r#"{"version": 1, "next": 2, "notes": [{"id":"n-1","at":[0,0,0],"text":"hi","by":"a","state":"open","extra":1}]}"#,
        )
        .unwrap();
        let err = read(&notes_path).unwrap_err();
        assert!(err.contains("unknown field"), "{err}");

        // Missing file tolerated as empty, then atomic save + roundtrip works.
        let missing = dir.join("missing.notes.json");
        assert_eq!(read(&missing).unwrap(), NotesFile::default());
        let (file, _) = add(
            &NotesFile::default(),
            &level,
            &boxes,
            Target::At([1.0, 0.0, 1.0]),
            "saved".into(),
            "critic".into(),
            None,
        )
        .unwrap();
        save(&missing, &file).unwrap();
        assert_eq!(read(&missing).unwrap(), file);

        // Plan without `notes` never serializes `"notes"`.
        let serialized = serde_json::to_string(&plan).unwrap();
        assert!(!serialized.contains("\"notes\""));
        let _ = blockout::read;
        let _ = fs::remove_dir_all(&dir);
    }
}
