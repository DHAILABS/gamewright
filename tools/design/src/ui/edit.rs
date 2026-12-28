//! Editing state and frame conversions for hand-tweaking placed marks in the
//! place view.
use glam::Vec3;
use gw_assets::blockout::{
    MarkerSource, Plan, Read, Snap, Step,
    tweak::{self, Status, Tweak, TweakFile},
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

/// Notice shown in the inspector when a plan names no tweak file.
pub const NO_TWEAK_FILE: &str =
    r#"This place names no tweak file; its generator adds "tweaks": "NAME.tweaks.json"."#;
/// Notice shown in the inspector when a selected mark has no id.
pub const NO_ID: &str = "This mark has no id, so it cannot be tweaked.";

/// Which placed thing is being dragged.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DragTarget {
    Model(usize),
    Mark(usize),
}

/// A live drag of a placed thing before mouse release commits a tweak.
#[derive(Clone, Debug)]
pub struct Drag {
    pub target: DragTarget,
    pub path: String,
    pub source: MarkerSource,
    /// Marker's accumulated quarter turns (frame turn + step turn).
    pub marker_turn: u8,
    pub orig_pos: Vec3,
    pub orig_yaw: f32,
    pub cur_pos: Vec3,
    pub cur_yaw: f32,
    /// Model's local `hi.y` for `Snap::Ceiling`, or `0.0` for non-model marks.
    pub kind_hi_y: f32,
    pub moved: bool,
}

/// Session editing state for a place view: the plan as written, its tweak
/// file and statuses, undo/redo stacks of tweak-file states, and any drag in
/// progress.
pub struct EditState {
    pub read: Option<Read>,
    pub undo: Vec<TweakFile>,
    pub redo: Vec<TweakFile>,
    pub drag: Option<Drag>,
}

impl EditState {
    pub fn new(read: Option<Read>) -> Self {
        Self {
            read,
            undo: vec![],
            redo: vec![],
            drag: None,
        }
    }

    /// Update the read plan and statuses after a reload while keeping the
    /// session's undo and redo stacks.
    pub fn sync(&mut self, read: Option<Read>) {
        self.read = read;
        self.drag = None;
    }

    /// Whether the opened file is a plan (as opposed to a compiled GLB).
    pub fn is_plan(&self) -> bool {
        self.read.is_some()
    }

    /// Whether the plan names a tweak file and can be edited.
    pub fn can_edit(&self) -> bool {
        self.read.as_ref().is_some_and(|r| r.tweak_path.is_some())
    }

    /// Path to the plan's tweak file on disk, if named.
    pub fn tweak_path(&self) -> Option<&Path> {
        self.read.as_ref().and_then(|r| r.tweak_path.as_deref())
    }

    /// Write a `set` tweak updating `at` and/or `yaw` on `path` and save.
    /// Returns `Ok(true)` when a tweak was written, `Ok(false)` on a no-op.
    pub fn set_mark(
        &mut self,
        path: &str,
        at: Option<[f64; 3]>,
        yaw_deg: Option<f64>,
    ) -> Result<bool, String> {
        let mut fields = BTreeMap::new();
        if let Some(at) = at {
            let at = round_cells(at);
            fields.insert("at".into(), json!(at));
        }
        if let Some(yaw) = yaw_deg {
            fields.insert("yaw".into(), json!(round_deg(yaw as f32)));
        }
        if fields.is_empty() {
            return Ok(false);
        }
        let Some(read) = self.read.as_ref() else {
            return Err("A compiled GLB cannot be tweaked".into());
        };
        let Some(tweak_path) = read.tweak_path.as_deref() else {
            return Err(NO_TWEAK_FILE.into());
        };
        let current = read.tweaks.clone().unwrap_or_default();
        let next = tweak::set(&read.source, &current, path, fields)?;
        if next == current {
            return Ok(false);
        }
        tweak::save(tweak_path, &next)?;
        self.commit(current, next);
        Ok(true)
    }

    /// Write a `remove` tweak for `path` and save.
    pub fn remove_mark(&mut self, path: &str) -> Result<(), String> {
        let Some(read) = self.read.as_ref() else {
            return Err("A compiled GLB cannot be tweaked".into());
        };
        let Some(tweak_path) = read.tweak_path.as_deref() else {
            return Err(NO_TWEAK_FILE.into());
        };
        let current = read.tweaks.clone().unwrap_or_default();
        let next = tweak::remove(&read.source, &current, path)?;
        tweak::save(tweak_path, &next)?;
        self.commit(current, next);
        Ok(())
    }

    /// Duplicate a mark one cell east in its frame via an `add` tweak and save.
    /// Returns the new mark's tweak path.
    pub fn duplicate_mark(
        &mut self,
        path: &str,
        kind: &str,
        local_at: [f64; 3],
        yaw_deg: f32,
        snap: Snap,
    ) -> Result<String, String> {
        let Some(read) = self.read.as_ref() else {
            return Err("A compiled GLB cannot be tweaked".into());
        };
        let Some(tweak_path) = read.tweak_path.as_deref() else {
            return Err(NO_TWEAK_FILE.into());
        };
        let parent = parent_of(path);
        let step = Step::Mark {
            width: None,
            motion: None,
            heat: None,
            rides: None,
            id: None,
            kind: kind.to_owned(),
            at: round_cells([local_at[0] + 1.0, local_at[1], local_at[2]]),
            turn: 0,
            yaw: (round_deg(yaw_deg) as f32).rem_euclid(360.0),
            snap,
        };
        let current = read.tweaks.clone().unwrap_or_default();
        let (next, id) = tweak::add(&read.source, &current, parent, step)?;
        tweak::save(tweak_path, &next)?;
        self.commit(current, next);
        Ok(if parent == "steps" {
            id
        } else {
            format!("{parent}/{id}")
        })
    }

    /// Undo the last tweak in this session by writing the previous tweak-file state.
    pub fn undo(&mut self) -> Result<bool, String> {
        let Some(prev) = self.undo.pop() else {
            return Ok(false);
        };
        let Some(read) = self.read.as_ref() else {
            self.undo.push(prev);
            return Err("A compiled GLB cannot be tweaked".into());
        };
        let Some(tweak_path) = read.tweak_path.as_deref() else {
            self.undo.push(prev);
            return Err(NO_TWEAK_FILE.into());
        };
        let current = read.tweaks.clone().unwrap_or_default();
        if let Err(e) = tweak::save(tweak_path, &prev) {
            self.undo.push(prev);
            return Err(e);
        }
        self.redo.push(current);
        self.apply_in_memory(prev);
        Ok(true)
    }

    /// Redo the last undone tweak by writing the next tweak-file state.
    pub fn redo(&mut self) -> Result<bool, String> {
        let Some(next) = self.redo.pop() else {
            return Ok(false);
        };
        let Some(read) = self.read.as_ref() else {
            self.redo.push(next);
            return Err("A compiled GLB cannot be tweaked".into());
        };
        let Some(tweak_path) = read.tweak_path.as_deref() else {
            self.redo.push(next);
            return Err(NO_TWEAK_FILE.into());
        };
        let current = read.tweaks.clone().unwrap_or_default();
        if let Err(e) = tweak::save(tweak_path, &next) {
            self.redo.push(next);
            return Err(e);
        }
        self.undo.push(current);
        self.apply_in_memory(next);
        Ok(true)
    }

    fn commit(&mut self, previous: TweakFile, next: TweakFile) {
        self.undo.push(previous);
        self.redo.clear();
        self.apply_in_memory(next);
    }

    fn apply_in_memory(&mut self, file: TweakFile) {
        if let Some(read) = &mut self.read {
            let (plan, statuses) = tweak::apply(&read.source, &file);
            read.plan = plan;
            read.tweaks = Some(file);
            read.statuses = statuses;
        }
    }

    /// Human-readable tweak status for a mark at `path`, paired with whether it
    /// deserves warning emphasis (e.g. changed underneath).
    pub fn status_text(&self, path: &str) -> Option<(String, bool)> {
        let read = self.read.as_ref()?;
        let file = read.tweaks.as_ref()?;
        for (tweak, status) in file.tweaks.iter().zip(&read.statuses) {
            match tweak {
                Tweak::Add { .. } if tweak.added_step_path().as_deref() == Some(path) => {
                    return Some(match status {
                        Status::Applied => ("added by hand".into(), false),
                        Status::Changed(keys) => {
                            (changed_underneath(&read.source, path, keys), true)
                        }
                        Status::Gone(reason) => (format!("no longer applies: {reason}"), true),
                        Status::Pending => ("pending".into(), false),
                        Status::Absorbed => ("absorbed".into(), false),
                    });
                }
                Tweak::Set { at, .. } if at == path => {
                    return Some(match status {
                        Status::Applied => ("moved by hand".into(), false),
                        Status::Changed(keys) => {
                            (changed_underneath(&read.source, path, keys), true)
                        }
                        Status::Gone(reason) => (format!("no longer applies: {reason}"), true),
                        Status::Pending => ("pending".into(), false),
                        Status::Absorbed => ("absorbed".into(), false),
                    });
                }
                _ => {}
            }
        }
        None
    }
}

/// Convert a world position in metres into a mark's own frame in cells
/// (the inverse of its frame's pose: offset, then quarter turns).
pub fn world_to_frame(world: Vec3, unit: f32, frame_at: [i32; 3], frame_turn: u8) -> [f64; 3] {
    let inv_unit = 1.0 / unit as f64;
    let dx = world.x as f64 * inv_unit - frame_at[0] as f64;
    let dy = world.y as f64 * inv_unit - frame_at[1] as f64;
    let dz = world.z as f64 * inv_unit - frame_at[2] as f64;
    match frame_turn % 4 {
        0 => [dx, dy, dz],
        1 => [-dz, dy, dx],
        2 => [-dx, dy, -dz],
        _ => [dz, dy, -dx],
    }
}

/// Convert a position in a mark's own frame (cells) to world metres.
#[cfg(test)]
pub fn frame_to_world(local: [f64; 3], unit: f32, frame_at: [i32; 3], frame_turn: u8) -> Vec3 {
    let [x, y, z] = local;
    let turned = match frame_turn % 4 {
        0 => [x, y, z],
        1 => [z, y, -x],
        2 => [-x, y, -z],
        _ => [-z, y, x],
    };
    glam::vec3(
        ((frame_at[0] as f64 + turned[0]) * unit as f64) as f32,
        ((frame_at[1] as f64 + turned[1]) * unit as f64) as f32,
        ((frame_at[2] as f64 + turned[2]) * unit as f64) as f32,
    )
}

/// Convert a world yaw in degrees into the mark's own frame (0..360).
pub fn world_yaw_to_frame(world_yaw_deg: f32, frame_turn: u8) -> f32 {
    let y = (world_yaw_deg - (frame_turn % 4) as f32 * 90.0).rem_euclid(360.0);
    if y == 0.0 || (y - 360.0).abs() < 1e-4 {
        0.0
    } else {
        y
    }
}

/// Convert a local yaw in degrees plus frame quarter turns into world yaw (0..360).
#[cfg(test)]
pub fn frame_yaw_to_world(local_yaw_deg: f32, frame_turn: u8) -> f32 {
    let y = ((frame_turn % 4) as f32 * 90.0 + local_yaw_deg).rem_euclid(360.0);
    if y == 0.0 || (y - 360.0).abs() < 1e-4 {
        0.0
    } else {
        y
    }
}

/// Round cell coordinates to 4 decimal places and normalize `-0.0` to `0.0`.
pub fn round_cells(at: [f64; 3]) -> [f64; 3] {
    at.map(|v| {
        let r = (v * 10_000.0).round() / 10_000.0;
        if r == 0.0 { 0.0 } else { r }
    })
}

/// Round a yaw angle in degrees to 2 decimal places in `0..360`.
pub fn round_deg(deg: f32) -> f64 {
    let r = ((deg as f64).rem_euclid(360.0) * 100.0).round() / 100.0;
    if r >= 360.0 || r == 0.0 { 0.0 } else { r }
}

/// Smallest absolute difference between two angles in radians.
pub fn angle_diff(a: f32, b: f32) -> f32 {
    let d = (a - b).rem_euclid(std::f32::consts::TAU);
    d.min(std::f32::consts::TAU - d)
}

/// The parent name for `tweak::add`: the part before `/`, else `"steps"`.
pub fn parent_of(path: &str) -> &str {
    match path.rsplit_once('/') {
        Some((part, _)) => part,
        None => "steps",
    }
}

/// Display name of a `Snap` value.
pub fn snap_name(snap: Snap) -> &'static str {
    match snap {
        Snap::Floor => "floor",
        Snap::Wall => "wall",
        Snap::Ceiling => "ceiling",
    }
}

fn changed_underneath(source: &Plan, path: &str, keys: &[String]) -> String {
    let step = match path.split_once('/') {
        Some((part, id)) => source
            .parts
            .get(part)
            .and_then(|steps| steps.iter().find(|s| s.id() == Some(id))),
        None => source.steps.iter().find(|s| s.id() == Some(path)),
    };
    let obj = step
        .and_then(|s| serde_json::to_value(s).ok())
        .and_then(|v| v.as_object().cloned());
    let Some(obj) = obj else {
        return format!("changed underneath ({})", keys.join(", "));
    };
    let parts: Vec<String> = keys
        .iter()
        .map(|k| match obj.get(k) {
            None | Some(Value::Null) => format!("no {k}"),
            Some(v) => format!("{k} {}", format_json(v)),
        })
        .collect();
    format!(
        "changed underneath: the generator now has {}",
        parts.join(", ")
    )
}

fn format_json(v: &Value) -> String {
    match v {
        Value::Number(n) => match n.as_f64() {
            Some(f) if (f - f.round()).abs() < 1e-6 => format!("{}", f.round() as i64),
            Some(f) => format!("{f:.2}")
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_owned(),
            None => n.to_string(),
        },
        Value::Array(xs) => {
            let items: Vec<String> = xs.iter().map(format_json).collect();
            format!("[{}]", items.join(", "))
        }
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn frame_roundtrip_and_yaw_for_all_turns() {
        let unit = 0.5_f32;
        let frame_at = [12, -4, 7];
        let local = [3.25, 1.5, -2.75];
        for turn in 0..4u8 {
            let world = frame_to_world(local, unit, frame_at, turn);
            let back = world_to_frame(world, unit, frame_at, turn);
            for i in 0..3 {
                assert!(
                    (back[i] - local[i]).abs() < 1e-5,
                    "turn {turn} axis {i}: got {back:?}, want {local:?}"
                );
            }
            for yaw in [0.0_f32, 15.0, 90.0, 160.5, 270.0, 345.0] {
                let world_yaw = frame_yaw_to_world(yaw, turn);
                let back_yaw = world_yaw_to_frame(world_yaw, turn);
                assert!(
                    (back_yaw - yaw).abs() < 1e-4,
                    "turn {turn} yaw {yaw}: world {world_yaw}, back {back_yaw}"
                );
            }
        }
    }

    #[test]
    fn editing_state_set_remove_add_undo_redo_and_no_tweak_file() {
        let dir = tempfile::tempdir().unwrap();
        let plan_path = dir.path().join("p.plan.json");
        let tweak_path = dir.path().join("p.tweaks.json");
        let plan_json = json!({
            "version": 1,
            "unit": 0.5,
            "tweaks": "p.tweaks.json",
            "palette": {"stone": [0.4, 0.4, 0.4]},
            "lights": {"lamp": {"colour": [1, 0.8, 0.5], "strength": 4, "reach": 6}},
            "parts": {
                "R01": [
                    {"op": "add", "min": [0, 0, 0], "max": [10, 1, 10], "paint": "stone"},
                    {"op": "mark", "id": "l1", "kind": "light:lamp", "at": [4, 1, 4], "yaw": 30}
                ]
            },
            "steps": [{"op": "place", "part": "R01", "at": [0, 0, 0]}]
        });
        std::fs::write(&plan_path, plan_json.to_string()).unwrap();

        let read = gw_assets::blockout::read(&plan_path).unwrap();
        let mut edit = EditState::new(Some(read));
        assert!(edit.can_edit());

        // Set moves the mark and saves the tweak file.
        assert!(
            edit.set_mark("R01/l1", Some([5.25, 1.0, 6.5]), Some(45.0))
                .unwrap()
        );
        assert!(tweak_path.is_file());
        let after_set = gw_assets::blockout::read(&plan_path).unwrap();
        let f1 = after_set.tweaks.as_ref().unwrap();
        assert_eq!(f1.tweaks.len(), 1);
        assert_eq!(edit.status_text("R01/l1").unwrap().0, "moved by hand");

        // Duplicate adds edit-1 one cell east.
        let copy_path = edit
            .duplicate_mark("R01/l1", "light:lamp", [5.25, 1.0, 6.5], 45.0, Snap::Floor)
            .unwrap();
        assert_eq!(copy_path, "R01/edit-1");
        let after_add = gw_assets::blockout::read(&plan_path).unwrap();
        assert_eq!(after_add.tweaks.as_ref().unwrap().tweaks.len(), 2);
        assert_eq!(edit.status_text("R01/edit-1").unwrap().0, "added by hand");

        // Remove deletes the original mark.
        edit.remove_mark("R01/l1").unwrap();
        let after_rm = gw_assets::blockout::read(&plan_path).unwrap();
        assert!(matches!(
            after_rm.tweaks.as_ref().unwrap().tweaks[0],
            Tweak::Remove { .. }
        ));

        // Undo restores the pre-remove state, then pre-add, then empty.
        assert!(edit.undo().unwrap());
        let after_u1 = gw_assets::blockout::read(&plan_path).unwrap();
        assert!(matches!(
            after_u1.tweaks.as_ref().unwrap().tweaks[0],
            Tweak::Set { .. }
        ));
        assert_eq!(after_u1.tweaks.as_ref().unwrap().tweaks.len(), 2);

        assert!(edit.undo().unwrap());
        let after_u2 = gw_assets::blockout::read(&plan_path).unwrap();
        assert_eq!(after_u2.tweaks.as_ref().unwrap().tweaks.len(), 1);

        assert!(edit.undo().unwrap());
        let after_u3 = gw_assets::blockout::read(&plan_path).unwrap();
        assert!(after_u3.tweaks.as_ref().unwrap().tweaks.is_empty());
        assert!(!edit.undo().unwrap());

        // Redo replays the set.
        assert!(edit.redo().unwrap());
        let after_r1 = gw_assets::blockout::read(&plan_path).unwrap();
        assert_eq!(after_r1.tweaks.as_ref().unwrap().tweaks.len(), 1);

        // Changed underneath wording: simulate generator changing yaw to 200.
        let mut regen = plan_json.clone();
        regen["parts"]["R01"][1]["yaw"] = json!(200);
        std::fs::write(&plan_path, regen.to_string()).unwrap();
        edit.sync(Some(gw_assets::blockout::read(&plan_path).unwrap()));
        assert_eq!(
            edit.status_text("R01/l1"),
            Some((
                "changed underneath: the generator now has yaw 200".into(),
                true
            ))
        );

        // Plan without a tweak file has editing off.
        let plain_path = dir.path().join("plain.plan.json");
        let mut plain = plan_json;
        plain.as_object_mut().unwrap().remove("tweaks");
        std::fs::write(&plain_path, plain.to_string()).unwrap();
        let plain_edit = EditState::new(Some(gw_assets::blockout::read(&plain_path).unwrap()));
        assert!(!plain_edit.can_edit());
    }

    #[test]
    fn tweak_round_trip_keeps_relief_and_model_surface_keys() {
        let dir = tempfile::tempdir().unwrap();
        let plan_path = dir.path().join("relief.plan.json");
        let plan_json = json!({
            "version": 1,
            "unit": 0.5,
            "tweaks": "relief.tweaks.json",
            "parallax": false,
            "palette": {"basalt": [0.3, 0.3, 0.3]},
            "surfaces": {
                "basalt": {
                    "albedo": "b.png",
                    "normal": "b_n.png",
                    "orm": "b_o.png",
                    "height": "b_h.png",
                    "depth": 0.05,
                    "size": 2.0
                }
            },
            "models": {
                "pier": {"path": "pier.glb", "surface": "basalt"},
                "kiln": {"path": "kiln.glb", "relief": "basalt", "relief_strength": 0.7}
            },
            "parts": {
                "R01": [
                    {"op": "add", "min": [0, 0, 0], "max": [10, 1, 10], "paint": "basalt"},
                    {"op": "mark", "id": "m1", "kind": "model:pier", "at": [4, 1, 4], "yaw": 0},
                    {"op": "mark", "id": "m2", "kind": "model:kiln", "at": [6, 1, 6], "yaw": 0}
                ]
            },
            "steps": [{"op": "place", "part": "R01", "at": [0, 0, 0]}]
        });
        std::fs::write(&plan_path, plan_json.to_string()).unwrap();

        let read = gw_assets::blockout::read(&plan_path).unwrap();
        let mut edit = EditState::new(Some(read));
        assert!(
            edit.set_mark("R01/m1", Some([5.0, 1.0, 4.5]), Some(90.0))
                .unwrap()
        );
        let after = gw_assets::blockout::read(&plan_path).unwrap();
        assert_eq!(after.plan.parallax, Some(false));
        assert_eq!(
            after.plan.surfaces["basalt"].height.as_deref(),
            Some("b_h.png")
        );
        assert_eq!(after.plan.surfaces["basalt"].depth, Some(0.05));
        assert_eq!(after.plan.models["pier"].surface.as_deref(), Some("basalt"));
        assert_eq!(after.plan.models["kiln"].relief.as_deref(), Some("basalt"));
        assert_eq!(after.plan.models["kiln"].relief_strength, Some(0.7));
    }
}
