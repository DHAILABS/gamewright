//! Inspect a painted panel and replay pointer activation through its hit zones.
//! The caller supplies stable public labels. Never copy private field contents.
use super::{ButtonFeedback, Panel, Rect};
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Button,
    Toggle,
    TextField,
    Password,
    Step,
    Tab,
}

#[derive(Clone, Debug, Serialize)]
pub struct Control {
    pub id: String,
    pub role: Role,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}
impl Control {
    pub fn new(id: impl Into<String>, role: Role, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            role,
            value: None,
        }
    }
    pub fn value(mut self, value: impl ToString) -> Self {
        if !matches!(self.role, Role::TextField | Role::Password) {
            self.value = Some(value.to_string());
        }
        self
    }
}

#[derive(Debug, Serialize)]
pub struct Node {
    #[serde(flatten)]
    pub control: Control,
    pub bounds: Rect,
    pub pixels: Rect,
    pub focused: bool,
    pub pointer_reachable: bool,
}
#[derive(Debug, Serialize)]
pub struct Tree {
    pub size: [u32; 2],
    pub controls: Vec<Node>,
}

impl<A: Copy + Eq> Panel<A> {
    /// Enumerate current controls in declaration order. Unlabelled zones still
    /// participate in hit testing, including modal blockers.
    pub fn inspect(
        &self,
        focus: Option<A>,
        describe: impl Fn(A) -> Option<Control>,
    ) -> Result<Tree, String> {
        let mut ids = BTreeSet::new();
        let mut controls = vec![];
        let size: [u32; 2] = self.dimensions().into();
        for (i, &(bounds, a)) in self.zones.iter().enumerate() {
            let Some(mut control) = describe(a) else {
                continue;
            };
            if control.id.is_empty()
                || !ids.insert(control.id.clone())
                || control.name.trim().is_empty()
            {
                return Err(format!("invalid or duplicate control {}", control.id));
            }
            if matches!(control.role, Role::TextField | Role::Password) {
                control.value = None;
            }
            let [x, y, w, h] = bounds;
            x.checked_add(w).ok_or("invalid horizontal extent")?;
            y.checked_add(h).ok_or("invalid vertical extent")?;
            let px = x + w / 2;
            let py = y + h / 2;
            let pixels = self.physical(bounds);
            let [left, top, width, height] = pixels;
            let visible = width > 0
                && height > 0
                && left.saturating_add(width) <= size[0]
                && top.saturating_add(height) <= size[1];
            let covered = self.zones[i + 1..].iter().any(|&([x, y, w, h], _)| {
                (x..x.saturating_add(w)).contains(&px) && (y..y.saturating_add(h)).contains(&py)
            });
            controls.push(Node {
                control,
                bounds,
                pixels,
                focused: Some(a) == focus,
                pointer_reachable: visible && !covered,
            });
        }
        Ok(Tree { size, controls })
    }
    /// Resolve against the current paint, then use the normal press/release path.
    pub fn activate(
        &mut self,
        id: &str,
        describe: impl Fn(A) -> Option<Control>,
    ) -> Result<A, String> {
        let tree = self.inspect(None, describe)?;
        let node = tree
            .controls
            .iter()
            .find(|n| n.control.id == id)
            .ok_or("unknown control")?;
        if !node.pointer_reachable {
            return Err("control centre is covered or outside panel".into());
        }
        let [x, y, w, h] = node.bounds;
        self.cursor = [x + w / 2, y + h / 2];
        let mut feedback = ButtonFeedback::default();
        feedback.press(self);
        feedback
            .release(self)
            .ok_or_else(|| "control did not activate".into())
    }
}

#[test]
fn semantic_bounds_are_physical_and_replay_uses_hit_order() {
    let mut p = Panel::fitted(image::RgbaImage::new(240, 120), [0, 0], [100, 60]);
    let describe = |a| match a {
        1 => Some(Control::new("password", Role::Password, "Password").value("secret")),
        _ => None,
    };
    p.zone([5, 5, 40, 20], 1);
    let tree = p.inspect(Some(1), describe).unwrap();
    assert_eq!(tree.controls[0].pixels, [30, 10, 80, 40]);
    assert!(tree.controls[0].focused);
    assert!(!serde_json::to_string(&tree).unwrap().contains("secret"));
    assert_eq!(p.activate("password", describe), Ok(1));
    p.zone([15, 5, 20, 20], 2);
    assert!(p.activate("password", describe).is_err());
    p.zone([5, 35, 40, 20], 1);
    assert!(p.inspect(None, describe).is_err());
}

#[test]
fn malformed_zone_is_rejected_before_mapping_to_screen() {
    let mut panel = Panel::fitted(image::RgbaImage::new(180, 60), [0, 0], [80, 40]);
    panel.zone([u32::MAX - 6, 0, 10, 3], 1);
    assert!(panel.hit().is_none());
    assert!(
        panel
            .inspect(None, |_| Some(Control::new(
                "bad",
                Role::Button,
                "Bad zone"
            )))
            .is_err()
    );
}
