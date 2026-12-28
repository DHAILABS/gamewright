use super::*;
use serde_json::Value;
use std::{collections::HashSet, path::PathBuf};

struct Loader {
    root: PathBuf,
    active: HashSet<PathBuf>,
    files: HashMap<PathBuf, Value>,
    remaining: usize,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    version: u32,
    root: Option<Value>,
    extends: Option<String>,
    #[serde(default)]
    overrides: HashMap<String, Value>,
}
fn patch(node: &mut Value, delta: Value) -> Result<()> {
    for (k, v) in delta.as_object().context("expected override object")? {
        ensure!(
            !matches!(
                k.as_str(),
                "type" | "children" | "id" | "instance" | "overrides"
            ),
            "cannot override {k}"
        );
        if let (Some(old), Some(fields)) = (node[k].as_object_mut(), v.as_object()) {
            old.extend(fields.clone());
        } else {
            node[k] = v.clone();
        }
    }
    Ok(())
}
fn apply(node: &mut Value, edits: HashMap<String, Value>) -> Result<()> {
    for (path, delta) in edits {
        let mut current = &mut *node;
        if path != "." {
            for key in path.split('/') {
                current = current
                    .get_mut("children")
                    .and_then(Value::as_array_mut)
                    .and_then(|c| c.iter_mut().find(|x| x["id"] == key))
                    .with_context(|| format!("unknown override {path}"))?;
            }
        }
        patch(current, delta).with_context(|| format!("override {path}"))?;
    }
    Ok(())
}
impl Loader {
    fn new(root: &Path) -> Result<Self> {
        Ok(Self {
            root: root.canonicalize()?,
            files: HashMap::new(),
            active: HashSet::new(),
            remaining: 32768,
        })
    }
    fn file(&mut self, file: &str, depth: usize) -> Result<Value> {
        let path = self
            .root
            .join(file)
            .canonicalize()
            .with_context(|| file.to_owned())?;
        ensure!(
            path.starts_with(&self.root) && path.is_file(),
            "invalid UI asset {file}"
        );
        ensure!(
            depth < 64 && self.active.insert(path.clone()),
            "cyclic or deep scene {file}"
        );
        if !self.files.contains_key(&path) {
            self.files.insert(
                path.clone(),
                serde_json::from_slice(&std::fs::read(&path)?)?,
            );
        }
        let doc: Document =
            serde_json::from_value(self.files[&path].clone()).with_context(|| file.to_owned())?;
        ensure!(doc.version == 1, "unsupported UI version in {file}");
        let mut node = match (doc.root, doc.extends) {
            (Some(node), None) => self.expand(node, depth + 1)?,
            (None, Some(base)) => self.file(&base, depth + 1)?,
            _ => bail!("{file} must declare one root or extends"),
        };
        apply(&mut node, doc.overrides).with_context(|| file.to_owned())?;
        self.active.remove(&path);
        Ok(node)
    }
    fn expand(&mut self, mut node: Value, depth: usize) -> Result<Value> {
        ensure!(
            depth < 64 && self.remaining > 0,
            "UI tree too deep or large"
        );
        self.remaining -= 1;
        let obj = node.as_object_mut().context("expected node")?;
        if let Some(file) = obj.remove("instance") {
            let mut base = self.file(file.as_str().context("invalid instance")?, depth + 1)?;
            base["id"] = obj.remove("id").context("missing instance id")?;
            if let Some(edits) = obj.remove("overrides") {
                apply(&mut base, serde_json::from_value(edits)?)?;
            }
            patch(&mut base, node)?;
            return Ok(base);
        }
        if let Some(children) = obj.get_mut("children") {
            for child in children.as_array_mut().context("expected children array")? {
                *child = self.expand(child.take(), depth + 1)?;
            }
        }
        Ok(node)
    }
}
impl ButtonLook {
    fn merge(&mut self, layer: Self) -> Result<()> {
        for alpha in [layer.surface_alpha, layer.border_alpha]
            .into_iter()
            .flatten()
        {
            ensure!((0.0..=1.).contains(&alpha), "invalid button alpha");
        }
        self.fill = layer.fill.or(self.fill);
        self.border = layer.border.or(self.border);
        self.surface_alpha = layer.surface_alpha.or(self.surface_alpha);
        self.border_alpha = layer.border_alpha.or(self.border_alpha);
        Ok(())
    }
}
impl Skin {
    fn merge(&mut self, s: &Style, a: &Assets) -> Result<()> {
        let mut chain = vec![s];
        while let Some(k) = chain.last().and_then(|v| v.extends.as_ref()) {
            let base = a
                .variations
                .get(k)
                .with_context(|| format!("unknown base variation {k}"))?;
            ensure!(
                !chain.iter().any(|v| std::ptr::eq(*v, base)),
                "cyclic variation {k}"
            );
            chain.push(base);
        }
        for item in chain.into_iter().rev() {
            self.apply(item, a)?;
        }
        Ok(())
    }
    fn apply(&mut self, s: &Style, a: &Assets) -> Result<()> {
        if let Some(k) = &s.font {
            self.font = *a
                .fonts
                .get(k)
                .with_context(|| format!("unknown font {k}"))?;
        }
        if let Some(k) = &s.frame {
            self.frame = Some(
                *a.frames
                    .get(k)
                    .with_context(|| format!("unknown frame {k}"))?,
            );
        }
        macro_rules! inherit{($($name:ident),*)=>{$(if let Some(v)=s.$name{self.$name=v;})*}}
        inherit!(text, surface, button, border, accent, separation, margin);
        if let Some(width) = s.border_width {
            ensure!(width.is_finite() && width >= 0., "invalid border width");
            self.border_width = Some(width);
        }
        if let Some(alpha) = s.border_alpha {
            ensure!((0.0..=1.).contains(&alpha), "invalid border alpha");
            self.border_alpha = alpha;
        }
        self.hover.merge(s.hover)?;
        self.pressed.merge(s.pressed)?;
        self.disabled.merge(s.disabled)?;
        if let Some(alpha) = s.surface_alpha {
            ensure!((0.0..=1.).contains(&alpha), "invalid surface alpha");
            self.surface_alpha = Some(alpha);
        }
        self.shade = s.shade.or(self.shade);
        self.bevel = s.bevel.or(self.bevel);
        ensure!(
            self.font.height() > 0.
                && self.separation >= 0.
                && self.margin.iter().all(|v| *v >= 0.),
            "invalid theme dimensions"
        );
        Ok(())
    }
}
impl Template {
    pub fn load(root: impl AsRef<Path>, file: &str, a: &Assets) -> Result<Self> {
        let mut loader = Loader::new(root.as_ref())?;
        let value = loader
            .file(file, 0)
            .with_context(|| format!("loading {file}"))?;
        Self::compile(value, a).with_context(|| file.to_owned())
    }
    /// Expand file instances in a game-generated root, then validate the complete tree.
    pub fn from_root(root: impl AsRef<Path>, value: Value, a: &Assets) -> Result<Self> {
        Self::compile(Loader::new(root.as_ref())?.expand(value, 0)?, a)
    }
    /// Compile an expanded root node. Games can supply generated rows without filesystem access.
    pub fn compile(value: Value, a: &Assets) -> Result<Self> {
        let text_floor_px = a.text_floor_px.unwrap_or(16.);
        ensure!(
            text_floor_px.is_finite() && text_floor_px > 0.,
            "invalid text floor"
        );
        let mut scene = Scene {
            text_floor_px,
            nodes: vec![],
            paths: HashMap::new(),
            layout: None,
            dirty: true,
            order: vec![],
            hover: None,
            focus: None,
            capture: None,
            events: VecDeque::new(),
            modal: None,
            previous_focus: vec![],
        };
        scene.add(value, None, a, 0)?;
        for i in 0..scene.nodes.len() {
            let n = &scene.nodes[i];
            for (key, path) in &n.s.focus {
                ensure!(
                    matches!(
                        key.as_str(),
                        "up" | "down" | "left" | "right" | "next" | "previous"
                    ),
                    "bad focus direction {key}"
                );
                scene.id(path)?;
            }
            if let Some(d) = &n.s.dock {
                scene.nodes[i].target = Some(scene.id(&d.path)?);
            }
        }
        // A parent or dock dependency must finish before this node is arranged.
        let mut done = vec![false; scene.nodes.len()];
        let mut active = vec![false; scene.nodes.len()];
        for i in 0..scene.nodes.len() {
            scene.check_links(i, &mut done, &mut active, 0)?;
        }
        Ok(Self(Arc::new(scene)))
    }
}
impl Scene {
    fn check_links(
        &self,
        i: usize,
        done: &mut [bool],
        active: &mut [bool],
        depth: usize,
    ) -> Result<()> {
        if done[i] {
            return Ok(());
        }
        ensure!(
            !active[i] && depth < 128,
            "cyclic or deep dock at {}",
            self.nodes[i].path
        );
        active[i] = true;
        for j in [self.nodes[i].parent, self.nodes[i].target]
            .into_iter()
            .flatten()
        {
            self.check_links(j, done, active, depth + 1)?;
        }
        active[i] = false;
        done[i] = true;
        Ok(())
    }
    fn add(
        &mut self,
        mut value: Value,
        parent: Option<usize>,
        assets: &Assets,
        depth: usize,
    ) -> Result<usize> {
        ensure!(
            depth < 64 && self.nodes.len() < 32768,
            "UI tree too deep or large"
        );
        let children = value
            .as_object_mut()
            .context("node object")?
            .remove("children")
            .unwrap_or(Value::Array(vec![]));
        let id = value["id"].as_str().context("missing node id")?;
        ensure!(
            !id.is_empty() && !id.contains('/') && id != "." && id != "..",
            "invalid id {id}"
        );
        let path = parent.map_or_else(|| id.to_owned(), |p| format!("{}/{id}", self.nodes[p].path));
        let i = self.nodes.len();
        ensure!(
            self.paths.insert(path.clone(), i).is_none(),
            "duplicate node {path}"
        );
        let mut s: Spec = serde_json::from_value(value).with_context(|| path.clone())?;
        for link in s
            .focus
            .values_mut()
            .chain(s.dock.iter_mut().map(|d| &mut d.path))
        {
            if link.starts_with("./") || link.starts_with("../") {
                let mut parts: Vec<_> = path.split('/').collect();
                for part in link.split('/') {
                    match part {
                        "." => {}
                        ".." => {
                            ensure!(parts.len() > 1, "link escapes UI root at {path}");
                            parts.pop();
                        }
                        _ => parts.push(part),
                    }
                }
                *link = parts.join("/");
            }
        }
        let mut skin = parent.map(|p| self.nodes[p].skin).unwrap_or_default();
        if let Some(k) = &s.theme {
            skin.merge(
                assets
                    .themes
                    .get(k)
                    .with_context(|| format!("{path}: unknown theme {k}"))?,
                assets,
            )?;
        }
        if let Some(k) = &s.variation {
            skin.merge(
                assets
                    .variations
                    .get(k)
                    .with_context(|| format!("{path}: unknown variation {k}"))?,
                assets,
            )?;
        }
        skin.merge(&s.style, assets).with_context(|| path.clone())?;
        let icon = s
            .image
            .as_ref()
            .map(|k| {
                assets
                    .icons
                    .get(k)
                    .copied()
                    .with_context(|| format!("{path}: unknown image {k}"))
            })
            .transpose()?;
        ensure!(
            s.kind != Kind::Icon || icon.is_some(),
            "missing icon at {path}"
        );
        let rtl = s.direction.map_or_else(
            || parent.is_some_and(|p| self.nodes[p].rtl),
            |d| d == Direction::Rtl,
        );
        let scale = s.scale * parent.map_or(1., |p| self.nodes[p].scale);
        ensure!(
            (0.01..=100.).contains(&scale)
                && (0.0..=8.).contains(&s.paint_scale)
                && s.title_height >= 0.
                && s.aspect > 0.
                && s.columns > 0
                && s.columns <= 32768
                && (0.0..=1.).contains(&s.ratio)
                && s.custom_minimum.min_element() >= 0.
                && s.size.is_none_or(|v| v.min_element() >= 0.)
                && s.size_x.ratio > 0.
                && s.size_y.ratio > 0.,
            "invalid geometry at {path}"
        );
        ensure!(
            [s.anchors.is_some(), s.preset.is_some(), s.place.is_some()]
                .into_iter()
                .filter(|x| *x)
                .count()
                <= 1,
            "conflicting anchors at {path}"
        );
        ensure!(
            s.value.is_finite()
                && s.cap.is_finite()
                && s.cap >= 0.
                && s.fill_inset.is_finite()
                && s.fill_inset >= 0.,
            "invalid meter at {path}"
        );
        ensure!(
            !s.live || s.kind == Kind::Label,
            "live needs a label at {path}"
        );
        ensure!(
            s.checked.is_none() || s.kind == Kind::Button,
            "checked needs a button at {path}"
        );
        if let Some(step) = s.step {
            ensure!(
                s.kind == Kind::Meter && valid_scale(s.cap, step),
                "invalid slider step at {path}"
            );
            s.value = quantize(s.value, s.cap, step);
        }
        ensure!(
            s.baseline.is_none()
                || (s.kind == Kind::Label
                    && s.vertical == Align::Begin
                    && s.anchors.is_none()
                    && s.preset.is_none()
                    && s.dock.is_none()
                    && !s.movable
                    && parent.is_none_or(|p| !self.nodes[p].s.kind.container())),
            "baseline requires a free, top-aligned label at {path}"
        );
        ensure!(
            !s.themed_frame || s.kind == Kind::Panel,
            "expected a panel at {path}"
        );
        ensure!(
            s.use_button_art || s.kind == Kind::Button,
            "use_button_art requires a button at {path}"
        );
        ensure!(
            !s.hot || s.kind == Kind::KeyCap,
            "expected a key cap at {path}"
        );
        if let Some(p) = parent {
            ensure!(
                !self.nodes[p].s.kind.container()
                    || (s.anchors.is_none()
                        && s.preset.is_none()
                        && s.place.is_none()
                        && s.dock.is_none()),
                "container owns slot at {path}"
            );
        }
        if let Some(k) = s.preset.take() {
            s.anchors = Some(preset(&k, s.size.unwrap_or(s.custom_minimum))?);
        }
        if let Some(a) = s.anchors {
            ensure!(
                a.min.min_element() >= 0. && a.max.max_element() <= 1. && a.min.cmple(a.max).all(),
                "invalid anchors at {path}"
            );
        }
        let Value::Array(children) = children else {
            bail!("children must be array")
        };
        ensure!(
            match s.kind {
                Kind::Label
                | Kind::Button
                | Kind::Icon
                | Kind::Diamond
                | Kind::KeyCap
                | Kind::Meter => children.is_empty(),
                Kind::Scroll | Kind::Margin | Kind::Aspect => children.len() == 1,
                Kind::Tabs => s.tab < children.len(),
                Kind::Split => children.len() == 2,
                _ => true,
            },
            "wrong child count at {path}"
        );
        let mut motion = s.movable.then(|| Movable::new(s.place.unwrap_or_default()));
        if let (Some(m), Some(d)) = (&mut motion, &s.dock) {
            m.dock(Dock::new(d.target, d.own, d.offset), EMPTY);
        }
        validate_emphasis(&s.emphasis)?;
        self.nodes.push(Node {
            path,
            s,
            parent,
            children: vec![],
            skin,
            text_override: None,
            icon,
            rtl,
            scale,
            visible: false,
            enabled: false,
            minimum: Vec2::ZERO,
            rect: EMPTY,
            logical: EMPTY,
            clip: EMPTY,
            paint_clip: EMPTY,
            motion,
            target: None,
            floating: false,
            scroll: 0.,
            limit: 0.,
            lines: vec![],
            factor: 1.,
        });
        for c in children {
            let child = self.add(c, Some(i), assets, depth + 1)?;
            self.nodes[i].children.push(child);
        }
        Ok(i)
    }
}
fn preset(k: &str, size: Vec2) -> Result<Anchors> {
    let (x, y, w, h) = match k {
        "full_rect" => (0., 0., 1., 1.),
        "top_wide" => (0., 0., 1., 0.),
        "bottom_wide" => (0., 1., 1., 1.),
        "left_wide" => (0., 0., 0., 1.),
        "right_wide" => (1., 0., 1., 1.),
        "h_centre_wide" => (0.5, 0., 0.5, 1.),
        "v_centre_wide" => (0., 0.5, 1., 0.5),
        _ => {
            let a: Anchor = serde_json::from_value(Value::String(k.into()))?;
            return Ok(Dock::new(a, a, Vec2::ZERO).anchors(size));
        }
    };
    let min = vec2(x, y);
    let max = vec2(w, h);
    let fixed = size * (Vec2::ONE - (max - min));
    Ok(Anchors {
        min,
        max,
        offset_min: -min * fixed,
        offset_max: (Vec2::ONE - max) * fixed,
    })
}

impl Scene {
    /// Change a free control's anchors after layout. Wide presets stretch on their wide axes.
    pub fn set_preset(&mut self, path: &str, name: &str, mode: PresetMode) -> Result<()> {
        let i = self.id(path)?;
        let n = &self.nodes[i];
        ensure!(
            self.layout.is_some() && n.visible && !self.dirty,
            "layout required for {path}"
        );
        ensure!(
            !n.detached() && n.parent.is_none_or(|p| !self.nodes[p].s.kind.container()),
            "layout owns {path}"
        );
        let size = n.logical.size / n.scale;
        let mut a = preset(name, size)?;
        if mode == PresetMode::KeepOffsets {
            let p = n.s.place.unwrap_or_default();
            let old =
                n.s.anchors
                    .unwrap_or_else(|| Dock::new(p.anchor, p.anchor, p.offset).anchors(size));
            a.offset_min = old.offset_min;
            a.offset_max = old.offset_max;
        }
        self.nodes[i].s.anchors = Some(a);
        self.nodes[i].s.place = None;
        self.dirty = true;
        Ok(())
    }
}
