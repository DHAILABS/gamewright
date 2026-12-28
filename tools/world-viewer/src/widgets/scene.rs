//! Retained interface scenes over the immediate Overlay. See docs/UI-SCENE-RUNTIME.md.
use super::{Anchor, Anchors, Dock, Image, Layout, Movable, Place, Rect};
use crate::{
    font::{BODY, Type},
    overlay::{Color, Overlay},
};
use anyhow::{Context, Result, bail, ensure};
use glam::{Vec2, vec2};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, VecDeque},
    path::Path,
    sync::Arc,
};

mod geometry;
mod input;
mod load;
mod paint;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresetMode {
    KeepSize,
    KeepOffsets,
}
pub use input::{Action, Event, Navigation, Positions};

#[derive(Clone, Default)]
pub struct Assets {
    /// Physical pixels per line. None preserves the 16 px scene default.
    pub text_floor_px: Option<f32>,
    pub icons: HashMap<String, u32>,
    pub frames: HashMap<String, Image>,
    pub fonts: HashMap<String, &'static Type>,
    pub themes: HashMap<String, Style>,
    pub variations: HashMap<String, Style>,
}
/// Optional overrides for a plain button in one input state.
#[derive(Clone, Copy, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ButtonLook {
    pub fill: Option<Color>,
    pub border: Option<Color>,
    pub surface_alpha: Option<f32>,
    pub border_alpha: Option<f32>,
}
#[derive(Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Style {
    pub extends: Option<String>,
    pub font: Option<String>,
    pub frame: Option<String>,
    pub text: Option<Color>,
    pub surface: Option<Color>,
    pub surface_alpha: Option<f32>,
    pub shade: Option<[Color; 2]>,
    pub bevel: Option<[Color; 2]>,
    pub accent: Option<Color>,
    pub button: Option<Color>,
    pub border: Option<Color>,
    pub border_alpha: Option<f32>,
    /// Logical units. None keeps the one-physical-pixel minimum.
    pub border_width: Option<f32>,
    pub hover: ButtonLook,
    pub pressed: ButtonLook,
    pub disabled: ButtonLook,
    pub separation: Option<f32>,
    pub margin: Option<[f32; 4]>,
}
#[derive(Clone, Copy)]
struct Skin {
    font: &'static Type,
    frame: Option<Image>,
    text: Color,
    surface: Color,
    surface_alpha: Option<f32>,
    shade: Option<[Color; 2]>,
    bevel: Option<[Color; 2]>,
    accent: Color,
    button: Color,
    border: Color,
    border_alpha: f32,
    border_width: Option<f32>,
    hover: ButtonLook,
    pressed: ButtonLook,
    disabled: ButtonLook,
    separation: f32,
    margin: [f32; 4],
}
impl Default for Skin {
    fn default() -> Self {
        Self {
            font: &BODY,
            frame: None,
            text: [0.88, 0.91, 0.95],
            surface_alpha: None,
            shade: None,
            bevel: None,
            surface: [0.016, 0.028, 0.045],
            accent: [0.97, 0.59, 0.18],
            button: [0.075, 0.15, 0.2],
            border: [0.2, 0.32, 0.38],
            border_alpha: 1.,
            border_width: None,
            hover: ButtonLook::default(),
            pressed: ButtonLook::default(),
            disabled: ButtonLook::default(),
            separation: 8.,
            margin: [12.; 4],
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
enum Kind {
    Control,
    Panel,
    KeyCap,
    Diamond,
    Meter,
    Label,
    Icon,
    Button,
    VBox,
    HBox,
    Margin,
    Scroll,
    Grid,
    Flow,
    Tabs,
    Split,
    Aspect,
}
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Align {
    #[default]
    Begin,
    Centre,
    End,
    Fill,
    Left,
    Right,
    Top,
    Bottom,
}
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Overflow {
    #[default]
    Ellipsis,
    Wrap,
    Shrink,
}
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Mouse {
    #[default]
    Pass,
    Stop,
    Ignore,
}
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Direction {
    #[default]
    Ltr,
    Rtl,
}
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Grow {
    Begin,
    #[default]
    End,
    Both,
}
#[derive(Clone, Copy, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Flags {
    expand: bool,
    fill: bool,
    ratio: f32,
    shrink: Align,
}
impl Default for Flags {
    fn default() -> Self {
        Self {
            expand: false,
            fill: true,
            ratio: 1.,
            shrink: Align::Begin,
        }
    }
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Attachment {
    path: String,
    target: Anchor,
    own: Anchor,
    #[serde(default)]
    offset: Vec2,
}
fn yes() -> bool {
    true
}
fn one() -> f32 {
    1.
}
fn title() -> f32 {
    36.
}
fn half() -> f32 {
    0.5
}
fn pivot() -> Vec2 {
    Vec2::splat(0.5)
}
fn column() -> usize {
    1
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Emphasis {
    pub word: String,
    pub color: Color,
    #[serde(default)]
    pub underline: bool,
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Spec {
    id: String,
    #[serde(rename = "type")]
    kind: Kind,
    #[serde(default)]
    text: String,
    #[serde(default)]
    emphasis: Vec<Emphasis>,
    accessible_name: Option<String>,
    #[serde(default)]
    live: bool,
    checked: Option<bool>,
    step: Option<f32>,
    image: Option<String>,
    key_cap: Option<String>,
    baseline: Option<f32>,
    #[serde(default)]
    value: f32,
    #[serde(default = "one")]
    cap: f32,
    #[serde(default)]
    fill_inset: f32,
    #[serde(default)]
    hot: bool,
    #[serde(default)]
    themed_frame: bool,
    #[serde(default = "yes")]
    use_button_art: bool,
    theme: Option<String>,
    variation: Option<String>,
    #[serde(default)]
    style: Style,
    #[serde(default = "one")]
    scale: f32,
    #[serde(default = "yes")]
    visible: bool,
    #[serde(default = "yes")]
    enabled: bool,
    direction: Option<Direction>,
    #[serde(default)]
    horizontal: Align,
    #[serde(default)]
    vertical: Align,
    #[serde(default)]
    overflow: Overflow,
    #[serde(default)]
    clip_contents: bool,
    #[serde(default)]
    size_x: Flags,
    #[serde(default)]
    size_y: Flags,
    #[serde(default)]
    custom_minimum: Vec2,
    size: Option<Vec2>,
    place: Option<Place>,
    anchors: Option<Anchors>,
    preset: Option<String>,
    #[serde(default)]
    grow_x: Grow,
    #[serde(default)]
    grow_y: Grow,
    #[serde(default)]
    movable: bool,
    #[serde(default = "title")]
    title_height: f32,
    dock: Option<Attachment>,
    mouse_filter: Option<Mouse>,
    #[serde(default)]
    focus: HashMap<String, String>,
    #[serde(default)]
    modal: bool,
    #[serde(default = "pivot")]
    pivot: Vec2,
    #[serde(default = "one")]
    paint_scale: f32,
    #[serde(default = "column")]
    columns: usize,
    #[serde(default = "one")]
    aspect: f32,
    #[serde(default = "half")]
    ratio: f32,
    #[serde(default)]
    tab: usize,
    tab_title: Option<String>,
}
const ASCENT: f32 = 0.79;
const EMPTY: Rect = Rect::new(0., 0., 0., 0.);
#[derive(Clone)]
struct Node {
    path: String,
    s: Spec,
    parent: Option<usize>,
    children: Vec<usize>,
    skin: Skin,
    text_override: Option<Color>,
    icon: Option<u32>,
    rtl: bool,
    scale: f32,
    visible: bool,
    enabled: bool,
    minimum: Vec2,
    rect: Rect,
    clip: Rect,
    paint_clip: Rect,
    logical: Rect,
    motion: Option<Movable>,
    target: Option<usize>,
    floating: bool,
    scroll: f32,
    limit: f32,
    lines: Vec<(String, f32)>,
    factor: f32,
}
#[derive(Clone, Copy, PartialEq)]
enum Capture {
    Press(usize),
    Drag(usize, bool),
    Divider(usize, f32, f32),
}
#[derive(Clone)]
pub struct Scene {
    text_floor_px: f32,
    nodes: Vec<Node>,
    paths: HashMap<String, usize>,
    layout: Option<Layout>,
    dirty: bool,
    order: Vec<usize>,
    hover: Option<usize>,
    focus: Option<usize>,
    capture: Option<Capture>,
    events: VecDeque<Event>,
    modal: Option<usize>,
    previous_focus: Vec<(usize, Option<usize>)>,
}
/// Parsed once. Instances have independent mutable UI state.
#[derive(Clone)]
pub struct Template(Arc<Scene>);
impl Template {
    pub fn instantiate(&self) -> Scene {
        (*self.0).clone()
    }
}
impl Scene {
    pub fn load(root: impl AsRef<Path>, file: &str, assets: &Assets) -> Result<Self> {
        Ok(Template::load(root, file, assets)?.instantiate())
    }
    /// Reload after a file change. Retain focus, scroll and placement by stable path.
    pub fn reload(&mut self, root: impl AsRef<Path>, file: &str, assets: &Assets) -> Result<()> {
        let mut fresh = Self::load(root, file, assets)?;
        fresh.restore(&self.positions())?;
        for n in &mut fresh.nodes {
            if let Some(&old) = self.paths.get(&n.path) {
                let old = &self.nodes[old];
                if old.s.kind == n.s.kind {
                    n.scroll = old.scroll;
                    if n.s.kind == Kind::Tabs {
                        n.s.tab = old.s.tab.min(n.children.len() - 1);
                    }
                    if n.s.kind == Kind::Split {
                        n.s.ratio = old.s.ratio;
                    }
                }
            }
        }
        fresh.focus = self
            .focused()
            .and_then(|path| fresh.paths.get(path).copied());
        if let Some(l) = self.layout {
            fresh.layout(l);
        }
        fresh.events = std::mem::take(&mut self.events);
        *self = fresh;
        Ok(())
    }
    pub fn set_icon(&mut self, path: &str, icon: u32) -> Result<()> {
        let i = self.id(path)?;
        ensure!(self.nodes[i].s.kind == Kind::Icon, "expected an icon");
        self.nodes[i].icon = Some(icon);
        Ok(())
    }
    fn id(&self, path: &str) -> Result<usize> {
        self.paths
            .get(path)
            .copied()
            .with_context(|| format!("unknown UI node {path}"))
    }
    pub fn rect(&self, path: &str) -> Option<Rect> {
        let n = &self.nodes[*self.paths.get(path)?];
        n.visible.then_some(n.rect)
    }
    /// Style complete words without changing the text used by layout or accessibility.
    pub fn set_emphasis(&mut self, path: &str, runs: Vec<Emphasis>) -> Result<()> {
        let i = self.id(path)?;
        ensure!(
            matches!(self.nodes[i].s.kind, Kind::Label | Kind::Button),
            "expected a label or button"
        );
        validate_emphasis(&runs)?;
        self.nodes[i].s.emphasis = runs;
        Ok(())
    }
    /// Override this node only. Does not reflow text or restyle descendants.
    pub fn set_text_color(&mut self, path: &str, color: Color) -> Result<()> {
        let i = self.id(path)?;
        ensure!(color.iter().all(|v| v.is_finite()), "invalid text colour");
        self.nodes[i].text_override = Some(color);
        Ok(())
    }
    /// Set the solid fill, replacing a gradient on this node.
    pub fn set_surface(&mut self, path: &str, color: Color) -> Result<()> {
        let i = self.id(path)?;
        ensure!(color.iter().all(|v| v.is_finite()), "invalid surface");
        if self.nodes[i].s.kind == Kind::Button {
            self.nodes[i].skin.button = color;
        } else {
            self.nodes[i].skin.surface = color;
        }
        self.nodes[i].skin.shade = None;
        Ok(())
    }
    /// Update a meter without relayout. A zero cap leaves its track empty.
    pub fn set_value(&mut self, path: &str, value: f32, cap: f32) -> Result<()> {
        let i = self.id(path)?;
        let spec = &mut self.nodes[i].s;
        ensure!(spec.kind == Kind::Meter, "expected a meter at {path}");
        ensure!(
            value.is_finite() && cap.is_finite() && cap >= 0.,
            "invalid meter range"
        );
        if let Some(step) = spec.step {
            ensure!(valid_scale(cap, step), "invalid slider range");
            spec.value = quantize(value, cap, step);
        } else {
            spec.value = value;
        }
        spec.cap = cap;
        Ok(())
    }
    /// Synchronize a checkbox from game state without emitting an input event.
    pub fn set_checked(&mut self, path: &str, checked: bool) -> Result<()> {
        let i = self.id(path)?;
        let field = &mut self.nodes[i].s.checked;
        ensure!(field.is_some(), "expected a checkbox at {path}");
        *field = Some(checked);
        Ok(())
    }
    /// Replace the authored size. Layout still respects intrinsic minimums.
    pub fn set_size(&mut self, path: &str, size: Vec2) -> Result<()> {
        let i = self.id(path)?;
        ensure!(size.is_finite() && size.min_element() >= 0., "invalid size");
        if self.nodes[i].s.size != Some(size) {
            self.nodes[i].s.size = Some(size);
            self.dirty = true;
        }
        Ok(())
    }
    /// Replace a free node's placement offset, preserving its anchor.
    pub fn set_offset(&mut self, path: &str, offset: Vec2) -> Result<()> {
        let i = self.id(path)?;
        ensure!(offset.is_finite(), "invalid offset");
        let n = &self.nodes[i];
        ensure!(
            n.s.anchors.is_none()
                && n.s.dock.is_none()
                && !n.s.movable
                && n.s.baseline.is_none()
                && n.parent.is_none_or(|p| !self.nodes[p].s.kind.container()),
            "placement is controlled by layout at {path}"
        );
        if n.s.place.is_none_or(|place| place.offset != offset) {
            self.nodes[i]
                .s
                .place
                .get_or_insert_with(Place::default)
                .offset = offset;
            self.dirty = true;
        }
        Ok(())
    }
    pub fn set_hot(&mut self, path: &str, hot: bool) -> Result<()> {
        let i = self.id(path)?;
        ensure!(self.nodes[i].s.kind == Kind::KeyCap, "expected a key cap");
        self.nodes[i].s.hot = hot;
        Ok(())
    }
    pub fn set_text(&mut self, path: &str, text: impl Into<String>) -> Result<()> {
        let i = self.id(path)?;
        let text = text.into();
        if self.nodes[i].s.text != text {
            self.nodes[i].s.text = text;
            self.dirty = true;
        }
        Ok(())
    }
    pub fn set_visible(&mut self, path: &str, value: bool) -> Result<()> {
        let i = self.id(path)?;
        self.nodes[i].s.visible = value;
        self.dirty = true;
        Ok(())
    }
    pub fn set_enabled(&mut self, path: &str, value: bool) -> Result<()> {
        let i = self.id(path)?;
        self.nodes[i].s.enabled = value;
        self.dirty = true;
        Ok(())
    }
    pub fn set_paint_scale(&mut self, path: &str, value: f32) -> Result<()> {
        ensure!((0.0..=8.).contains(&value), "invalid paint scale");
        let i = self.id(path)?;
        self.nodes[i].s.paint_scale = value;
        self.dirty = true;
        Ok(())
    }
    pub fn set_tab(&mut self, path: &str, index: usize) -> Result<()> {
        let i = self.id(path)?;
        ensure!(
            self.nodes[i].s.kind == Kind::Tabs && index < self.nodes[i].children.len(),
            "invalid tab"
        );
        self.nodes[i].s.tab = index;
        self.dirty = true;
        Ok(())
    }
}

fn validate_emphasis(runs: &[Emphasis]) -> Result<()> {
    ensure!(
        runs.len() <= 64
            && runs.iter().all(|r| !r.word.is_empty()
                && !r.word.contains(char::is_whitespace)
                && r.color.iter().all(|v| (0. ..=1.).contains(v))),
        "invalid emphasis"
    );
    Ok(())
}

/// Smoothly retargetable scale for hover, selection and menu reveals.
#[derive(Default)]
pub struct Transitions(HashMap<String, (f32, f32, f32, f32)>);
impl Transitions {
    pub fn to(&mut self, s: &Scene, path: &str, target: f32, seconds: f32) -> Result<()> {
        ensure!(
            (0.0..=8.).contains(&target) && seconds.is_finite() && seconds > 0.,
            "invalid transition"
        );
        self.0.insert(
            path.into(),
            (s.nodes[s.id(path)?].s.paint_scale, target, seconds, 0.),
        );
        Ok(())
    }
    /// Advance before layout. Removed controls retire automatically on reload.
    pub fn advance(&mut self, s: &mut Scene, dt: f32, reduced_motion: bool) -> bool {
        if dt.is_finite() && dt >= 0. {
            self.0.retain(|path, (a, b, d, t)| {
                *t = if reduced_motion {
                    1.
                } else {
                    (*t + dt / *d).min(1.)
                };
                let f = *t * *t * (3. - 2. * *t);
                s.set_paint_scale(path, *a * (1. - f) + *b * f).is_ok() && *t < 1.
            });
        }
        !self.0.is_empty()
    }
}

/// Tracks focus and visible name changes across frames.
#[derive(Default)]
pub struct Reader(Option<(String, String)>);
impl Reader {
    /// Call after layout. Failed announcements will retry.
    pub fn update(
        &mut self,
        s: &Scene,
        mut speak: impl FnMut(&str) -> std::io::Result<()>,
    ) -> std::io::Result<bool> {
        let Some(i) = s.focus.filter(|&i| {
            s.nodes[i].visible && s.nodes[i].enabled && s.nodes[i].clip.size.min_element() > 0.
        }) else {
            self.0 = None;
            return Ok(false);
        };
        let n = &s.nodes[i];
        let name = n.s.accessible_name.as_deref().unwrap_or(&n.s.text);
        let label = if name.is_empty() { &n.s.id } else { name };
        let msg = match n.s.kind {
            Kind::Button if n.s.checked.is_some() => format!(
                "{label}, checkbox, {}",
                if n.s.checked == Some(true) { "checked" } else { "unchecked" }
            ),
            Kind::Meter if n.s.step.is_some() => {
                format!("{label}, slider, {} of {}", n.s.value, n.s.cap)
            }
            Kind::Tabs => format!("{label}, tab {} of {}", n.s.tab + 1, n.children.len()),
            Kind::Button => format!("{label}, button"),
            _ => label.to_string(),
        };
        if self
            .0
            .as_ref()
            .is_some_and(|(p, m)| p == &n.path && m == &msg)
        {
            return Ok(false);
        }
        speak(&msg)?;
        self.0 = Some((n.path.clone(), msg));
        Ok(true)
    }
    /// Optional Linux speech output via Speech Dispatcher. Run on an audio worker.
    #[cfg(target_os = "linux")]
    pub fn speech_dispatcher(text: &str) -> std::io::Result<()> {
        let status = std::process::Command::new("spd-say")
            .args(["--", text])
            .status()?;
        if status.success() {
            Ok(())
        } else {
            Err(std::io::Error::other("speech unavailable"))
        }
    }
}

fn valid_scale(cap: f32, step: f32) -> bool {
    cap.is_finite() && step.is_finite() && step > 0. && step <= cap && cap / step <= 1_000_000.
}
fn quantize(value: f32, cap: f32, step: f32) -> f32 {
    let clamped = value.clamp(0., cap);
    let snapped = ((clamped / step).round() * step).min(cap);
    if cap - clamped <= (snapped - clamped).abs() {
        cap
    } else {
        snapped
    }
}
