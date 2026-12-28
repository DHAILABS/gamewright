use super::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Pressed,
    Submitted,
    Closed,
    Changed,
}
#[derive(Clone, Debug, Serialize)]
pub struct Event {
    pub path: String,
    pub action: Action,
    pub value: Option<f32>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Navigation {
    Next,
    Previous,
    Left,
    Right,
    Up,
    Down,
    Submit,
    Cancel,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Positions {
    version: u32,
    panels: HashMap<String, Option<Place>>,
}
impl Scene {
    pub fn events(&mut self) -> impl Iterator<Item = Event> + '_ {
        self.events.drain(..)
    }
    fn emit(&mut self, i: usize, action: Action, value: Option<f32>) {
        self.events.push_back(Event {
            path: self.nodes[i].path.clone(),
            action,
            value,
        });
    }
    fn belongs(&self, mut i: usize, parent: usize) -> bool {
        loop {
            if i == parent {
                return true;
            }
            let Some(p) = self.nodes[i].parent else {
                return false;
            };
            i = p;
        }
    }
    fn active(&self, i: usize) -> bool {
        self.nodes[i].visible
            && self.nodes[i].enabled
            && self.modal.is_none_or(|m| self.belongs(i, m))
    }
    fn focusable(&self, i: usize) -> bool {
        self.active(i)
            && (self.nodes[i].s.step.is_some()
                || matches!(
                    self.nodes[i].s.kind,
                    Kind::Button | Kind::Split | Kind::Tabs
                ))
    }
    pub(super) fn reconcile(&mut self) {
        let top = self
            .order
            .iter()
            .rev()
            .copied()
            .find(|&i| self.nodes[i].s.modal);
        if top != self.modal {
            while self
                .previous_focus
                .last()
                .is_some_and(|&(modal, _)| !self.nodes[modal].visible)
            {
                self.focus = self.previous_focus.pop().unwrap().1;
            }
            if let Some(m) = top {
                if self.previous_focus.last().is_none_or(|&(id, _)| id != m) {
                    self.previous_focus.push((m, self.focus));
                    self.focus = None;
                }
            }
            self.modal = top;
        }
        if self.focus.is_some_and(|i| !self.focusable(i)) {
            self.focus = None;
        }
        if self.modal.is_some() && self.focus.is_none() {
            self.focus = self.order.iter().copied().find(|&i| self.focusable(i));
        }
        if let Some(Capture::Press(i) | Capture::Drag(i, _) | Capture::Divider(i, _, _)) =
            self.capture
        {
            if !self.active(i) {
                self.cancel();
            }
        }
        if self.hover.is_some_and(|i| !self.active(i)) {
            self.hover = None;
        }
    }
    fn refresh(&mut self) {
        if let Some(l) = self.layout {
            self.layout(l);
        }
    }
    fn hits(&self, p: Vec2) -> impl Iterator<Item = usize> + '_ {
        self.order.iter().rev().copied().filter(move |&i| {
            let n = &self.nodes[i];
            n.clip.contains(p) && n.mouse() != Mouse::Ignore && self.active(i)
        })
    }
    /// All active, non-ignored nodes at a point, front to back, without dispatch.
    pub fn hit_test_all(&self, p: Vec2) -> impl Iterator<Item = &str> {
        self.hits(p).map(|i| self.nodes[i].path.as_str())
    }
    fn hit(&self, p: Vec2) -> Option<usize> {
        for i in self.hits(p) {
            let mut current = Some(i);
            while let Some(j) = current {
                let n = &self.nodes[j];
                if !self.active(j) {
                    break;
                }
                if n.mouse() != Mouse::Ignore
                    && (n.mouse() == Mouse::Stop
                        || n.s.kind == Kind::Button
                        || n.motion.is_some()
                        || self.modal == Some(j))
                {
                    return Some(j);
                }
                current = n.parent;
            }
        }
        None
    }
    pub fn hit_test(&self, p: Vec2) -> Option<&str> {
        self.hit(p).map(|i| self.nodes[i].path.as_str())
    }
    /// Focus a named control through the same visibility and modal checks
    /// as keyboard navigation. A native accessibility adapter may then submit.
    pub fn focus_path(&mut self, path: &str) -> bool {
        self.refresh();
        let Ok(i) = self.id(path) else { return false };
        if !self.focusable(i) {
            return false;
        }
        self.focus = Some(i);
        self.reveal(i);
        true
    }
    pub fn focused(&self) -> Option<&str> {
        self.focus.map(|i| self.nodes[i].path.as_str())
    }
    /// Path under the last pointer event, using the same hit as drawing.
    pub fn hovered(&self) -> Option<&str> {
        self.hover.map(|i| self.nodes[i].path.as_str())
    }
    /// Press capture persists while the pointer moves off the button.
    pub fn pressed(&self) -> Option<&str> {
        match self.capture {
            Some(Capture::Press(i)) => Some(&self.nodes[i].path),
            _ => None,
        }
    }
    fn activate(&mut self, i: usize, action: Action) {
        if let Some(old) = self.nodes[i].s.checked {
            self.nodes[i].s.checked = Some(!old);
            self.emit(i, Action::Changed, Some(if old { 0. } else { 1. }));
        } else {
            self.emit(i, action, None);
        }
    }
    fn change_range(&mut self, i: usize, value: f32) {
        let spec = &mut self.nodes[i].s;
        let next = quantize(value, spec.cap, spec.step.unwrap());
        if spec.value != next {
            spec.value = next;
            self.emit(i, Action::Changed, Some(next));
        }
    }
    fn adjust(&mut self, i: usize, up: bool) {
        let s = &self.nodes[i].s;
        let step = s.step.unwrap();
        let index = s.value / step;
        let value = if up {
            (index.round() + 1.) * step
        } else if s.value == s.cap {
            (index.ceil() - 1.) * step
        } else {
            (index.round() - 1.) * step
        };
        self.change_range(i, value);
    }
    /// Set an absolute slider value through the interactive path. Invalid or
    /// inactive targets cannot receive an accessibility action.
    pub fn slide_to(&mut self, path: &str, value: f32) -> bool {
        let Ok(i) = self.id(path) else { return false };
        if !value.is_finite() || self.nodes[i].s.step.is_none() || !self.focus_path(path) {
            return false;
        }
        self.change_range(i, value);
        true
    }
    pub fn slide_step(&mut self, path: &str, increase: bool) -> bool {
        let Ok(i) = self.id(path) else { return false };
        if self.nodes[i].s.step.is_none() || !self.focus_path(path) {
            return false;
        }
        self.adjust(i, increase);
        true
    }
    pub fn select_tab(&mut self, path: &str, tab: usize) -> bool {
        let Ok(i) = self.id(path) else { return false };
        let n = &self.nodes[i];
        if n.s.kind != Kind::Tabs || tab >= n.children.len() || !self.focus_path(path) {
            return false;
        }
        if self.nodes[i].s.tab != tab {
            self.nodes[i].s.tab = tab;
            self.emit(i, Action::Changed, Some(tab as f32));
            self.dirty = true;
            self.refresh();
        }
        true
    }
    fn drag_slider(&mut self, i: usize, x: f32) {
        let n = &self.nodes[i];
        let r = n.rect.inset(n.s.fill_inset * n.scale);
        if x.is_finite() && r.size.x > 0. {
            let t = ((x - r.at.x) / r.size.x).clamp(0., 1.);
            self.change_range(i, n.s.cap * if n.rtl { 1. - t } else { t });
        }
    }
    pub fn pointer_down(&mut self, p: Vec2) -> bool {
        self.refresh();
        if self.capture.is_some() {
            return true;
        }
        self.hover = self.hit(p);
        let Some(i) = self.hover else {
            return self.modal.is_some();
        };
        if self.focusable(i) {
            self.focus = Some(i);
        }
        let l = self.layout.unwrap();
        let n = &self.nodes[i];
        if n.s.step.is_some() {
            self.capture = Some(Capture::Press(i));
            self.drag_slider(i, p.x);
            return true;
        }
        if n.s.kind == Kind::Split {
            let first = &self.nodes[n.children[0]];
            let last = &self.nodes[n.children[1]];
            let (left, right) = if n.rtl { (last, first) } else { (first, last) };
            let edge = left.rect.at.x + left.rect.size.x;
            if first.visible && last.visible && p.x >= edge - 3. && p.x <= right.rect.at.x + 3. {
                self.capture = Some(Capture::Divider(i, n.s.ratio, p.x));
            }
            return true;
        }
        let n = &mut self.nodes[i];
        if let Some(m) = &mut n.motion {
            if n.rect.contains(p) && p.y < n.rect.at.y + n.s.title_height * n.scale {
                if n.target.is_none() {
                    m.place = Place::nearest(l, n.rect);
                }
                if m.press(l, n.rect.size, n.s.title_height * n.scale, p) {
                    self.capture = Some(Capture::Drag(i, n.floating));
                    return true;
                }
            }
        }
        if n.s.kind == Kind::Tabs && p.y < n.rect.at.y + n.tab_height() {
            let index = (((p.x - n.rect.at.x) / n.rect.size.x) * n.children.len() as f32) as usize;
            let index = index.min(n.children.len() - 1);
            n.s.tab = if n.rtl {
                n.children.len() - 1 - index
            } else {
                index
            };
            let value = n.s.tab as f32;
            self.emit(i, Action::Changed, Some(value));
            self.dirty = true;
            self.capture = Some(Capture::Press(i));
            self.refresh();
            return true;
        }
        self.capture = Some(Capture::Press(i));
        true
    }
    pub fn pointer_move(&mut self, p: Vec2) -> bool {
        self.refresh();
        self.hover = self.hit(p);
        match self.capture {
            Some(Capture::Press(i)) if self.nodes[i].s.step.is_some() && self.active(i) => {
                self.drag_slider(i, p.x);
            }
            Some(Capture::Drag(i, _)) => {
                let n = &mut self.nodes[i];
                let m = n.motion.as_mut().unwrap();
                let before = m.place;
                m.drag(
                    self.layout.unwrap(),
                    n.rect.size,
                    n.s.title_height * n.scale,
                    p,
                );
                if m.place != before || n.target.is_some() && m.docking().is_none() {
                    n.floating = true;
                    n.target = None;
                    self.dirty = true;
                }
            }
            Some(Capture::Divider(i, initial, start)) => {
                let n = &self.nodes[i];
                let spare = n
                    .children
                    .iter()
                    .map(|&j| self.nodes[j].logical.size.x - self.nodes[j].minimum.x)
                    .sum::<f32>();
                let direction = if n.rtl { -1. } else { 1. };
                if spare > 0. && p.x.is_finite() {
                    let scale = n.rect.size.x / n.logical.size.x;
                    self.nodes[i].s.ratio = (initial
                        + direction * (p.x - start) / (spare * scale).max(0.001))
                    .clamp(0., 1.);
                    self.dirty = true;
                }
            }
            _ => {}
        }
        self.refresh();
        self.capture.is_some() || self.hover.is_some() || self.modal.is_some()
    }
    pub fn pointer_up(&mut self, p: Vec2) -> bool {
        let consumed = self.pointer_move(p);
        match self.capture.take() {
            Some(Capture::Press(i))
                if self.hover == Some(i) && self.nodes[i].s.kind == Kind::Button =>
            {
                self.activate(i, Action::Pressed)
            }
            Some(Capture::Drag(i, _)) => {
                self.nodes[i].motion.as_mut().unwrap().release();
            }
            Some(Capture::Divider(i, _, _)) => {
                self.emit(i, Action::Changed, Some(self.nodes[i].s.ratio))
            }
            _ => {}
        }
        consumed
    }
    pub fn cancel(&mut self) {
        match self.capture.take() {
            Some(Capture::Drag(i, was)) => {
                let n = &mut self.nodes[i];
                n.motion.as_mut().unwrap().cancel();
                n.floating = was;
                if !was {
                    n.target = n.s.dock.as_ref().map(|d| self.paths[&d.path]);
                }
                self.dirty = true;
            }
            Some(Capture::Divider(i, ratio, _)) => {
                self.nodes[i].s.ratio = ratio;
                self.dirty = true;
            }
            _ => {}
        }
        self.hover = None;
    }
    pub fn scroll(&mut self, p: Vec2, mut delta: f32) -> bool {
        self.refresh();
        if !delta.is_finite() {
            return false;
        }
        let mut current = self.hit(p);
        let mut used = false;
        while let Some(i) = current {
            let n = &mut self.nodes[i];
            if n.s.kind == Kind::Scroll {
                let next = (n.scroll + delta).clamp(0., n.limit);
                delta -= next - n.scroll;
                used |= next != n.scroll;
                n.scroll = next;
            }
            if self.modal == Some(i) {
                break;
            }
            current = n.parent;
        }
        self.dirty |= used;
        self.refresh();
        self.hover = self.hit(p);
        used || self.modal.is_some()
    }
    fn reveal(&mut self, i: usize) {
        let mut current = self.nodes[i].parent;
        while let Some(j) = current {
            let r = self.nodes[i].rect;
            let n = &mut self.nodes[j];
            if n.s.kind == Kind::Scroll {
                let y = r.at.y - n.rect.at.y;
                let dy = if y < 0. {
                    y
                } else {
                    (y + r.size.y - n.rect.size.y).max(0.)
                };
                n.scroll = (n.scroll + dy).clamp(0., n.limit);
                self.dirty = true;
            }
            current = n.parent;
            self.refresh();
        }
    }
    pub fn navigate(&mut self, key: Navigation) -> bool {
        use Navigation::*;
        self.refresh();
        if key == Cancel {
            if self.capture.is_some() {
                self.cancel();
                self.refresh();
                return true;
            }
            if let Some(i) = self.modal {
                self.emit(i, Action::Closed, None);
                return true;
            }
            return false;
        }
        if key == Submit {
            if let Some(i) = self.focus {
                self.activate(i, Action::Submitted);
                return true;
            }
            return self.modal.is_some();
        }
        let mut choices: Vec<_> = self
            .order
            .iter()
            .copied()
            .filter(|&i| self.focusable(i))
            .collect();
        if choices.is_empty() {
            return self.modal.is_some();
        }
        let (name, dir) = match key {
            Left => ("left", -Vec2::X),
            Right => ("right", Vec2::X),
            Up => ("up", -Vec2::Y),
            Down => ("down", Vec2::Y),
            Previous => ("previous", Vec2::ZERO),
            _ => ("next", Vec2::ZERO),
        };
        if key == Previous {
            choices.reverse();
        }
        let target = if let Some(i) = self.focus {
            let n = &self.nodes[i];
            if let Some(&j) =
                n.s.focus
                    .get(name)
                    .and_then(|path| self.paths.get(path))
                    .filter(|&&j| self.focusable(j))
            {
                j
            } else if dir.x != 0. && n.s.step.is_some() {
                self.adjust(i, (dir.x > 0.) != n.rtl);
                return true;
            } else if dir.x != 0. && matches!(n.s.kind, Kind::Split | Kind::Tabs) {
                let step = if n.rtl { -dir.x } else { dir.x };
                let n = &mut self.nodes[i];
                let value = if n.s.kind == Kind::Split {
                    n.s.ratio = (n.s.ratio + step * 0.05).clamp(0., 1.);
                    n.s.ratio
                } else {
                    n.s.tab = (n.s.tab as isize + step as isize)
                        .rem_euclid(n.children.len() as isize)
                        as usize;
                    n.s.tab as f32
                };
                self.emit(i, Action::Changed, Some(value));
                self.dirty = true;
                self.refresh();
                return true;
            } else if dir == Vec2::ZERO {
                choices[(choices.iter().position(|&j| j == i).unwrap_or(0) + 1) % choices.len()]
            } else {
                let delta = |j: usize| self.nodes[j].rect.center() - n.rect.center();
                choices
                    .iter()
                    .copied()
                    .filter(|&j| delta(j).dot(dir) > 0.)
                    .min_by(|&a, &b| {
                        delta(a)
                            .length_squared()
                            .total_cmp(&delta(b).length_squared())
                    })
                    .unwrap_or(i)
            }
        } else {
            choices[0]
        };
        self.focus = Some(target);
        self.reveal(target);
        true
    }
    pub fn positions(&self) -> Positions {
        Positions {
            version: 1,
            panels: self
                .nodes
                .iter()
                .filter_map(|n| {
                    n.motion
                        .as_ref()
                        .map(|m| (n.path.clone(), n.floating.then_some(m.place)))
                })
                .collect(),
        }
    }
    pub fn restore(&mut self, saved: &Positions) -> Result<()> {
        ensure!(saved.version == 1, "unsupported UI state");
        self.cancel();
        for (path, place) in &saved.panels {
            if let Some(&i) = self.paths.get(path) {
                let n = &mut self.nodes[i];
                if n.motion.is_none() {
                    continue;
                }
                // Only free placements belong to a player. A dock follows the current scene definition.
                n.floating = place.is_some();
                n.target = None;
                let mut motion = Movable::new(place.or(n.s.place).unwrap_or_default());
                if !n.floating
                    && let Some(d) = &n.s.dock
                {
                    n.target = Some(self.paths[&d.path]);
                    motion.dock(Dock::new(d.target, d.own, d.offset), EMPTY);
                }
                n.motion = Some(motion);
            }
        }
        self.dirty = true;
        self.refresh();
        Ok(())
    }
}
