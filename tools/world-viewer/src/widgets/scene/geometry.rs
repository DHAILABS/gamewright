use super::*;

pub(super) fn intersect(a: Rect, b: Rect) -> Rect {
    let at = a.at.max(b.at);
    Rect {
        at,
        size: ((a.at + a.size).min(b.at + b.size) - at).max(Vec2::ZERO),
    }
}
impl Kind {
    pub(super) fn container(self) -> bool {
        !matches!(
            self,
            Self::Panel | Self::Control | Self::Icon | Self::Button | Self::Label
        )
    }
}
impl Align {
    pub(super) fn pos(self, reverse: bool) -> f32 {
        match self {
            Self::Centre => 0.5,
            Self::Right | Self::Bottom => 1.,
            Self::Left | Self::Top => 0.,
            Self::End => {
                if reverse {
                    0.
                } else {
                    1.
                }
            }
            _ => {
                if reverse {
                    1.
                } else {
                    0.
                }
            }
        }
    }
}
impl Node {
    pub(super) fn tab_height(&self) -> f32 {
        self.skin.font.height() * self.factor + 14. * self.scale
    }
    pub(super) fn padding(&self) -> (Vec2, Vec2) {
        let [l, t, r, b] = match self.s.kind {
            Kind::Panel | Kind::Margin => self.skin.margin,
            Kind::Button if self.s.checked.is_some() => {
                if self.rtl {
                    [12., 6., 41., 6.]
                } else {
                    [41., 6., 12., 6.]
                }
            }
            Kind::Button if self.empty_hit_target() => [0.; 4],
            Kind::Button => [12., 6., 12., 6.],
            _ => [0.; 4],
        };
        (vec2(l, t) * self.scale, vec2(r, b) * self.scale)
    }
    pub(super) fn content(&self) -> Rect {
        let (lo, hi) = self.padding();
        Rect {
            at: self.logical.at + lo,
            size: (self.logical.size - lo - hi).max(Vec2::ZERO),
        }
    }
    fn gap(&self) -> f32 {
        self.scale * self.skin.separation
    }
    pub(super) fn detached(&self) -> bool {
        self.floating || self.target.is_some() || self.s.modal
    }
    pub(super) fn mouse(&self) -> Mouse {
        self.s.mouse_filter.unwrap_or(match self.s.kind {
            Kind::Meter if self.s.step.is_some() => Mouse::Stop,
            Kind::Panel | Kind::Button | Kind::Scroll | Kind::Split | Kind::Tabs => Mouse::Stop,
            _ => Mouse::Pass,
        })
    }
    fn empty_hit_target(&self) -> bool {
        self.s.kind == Kind::Button
            && self.s.size.is_some()
            && self.s.text.is_empty()
            && self.s.key_cap.is_none()
    }
    pub(super) fn measure_text(&mut self, min_height: f32, wrap: bool) -> Vec2 {
        if self.empty_hit_target() {
            self.lines.clear();
            return Vec2::ZERO;
        }
        let font = self.skin.font;
        let floor = min_height / font.height();
        self.factor = self.scale.max(floor);
        let full = font.width(&self.s.text);
        let (lo, hi) = self.padding();
        let available = (self.logical.size.x - lo.x - hi.x).max(0.);
        let key = self
            .s
            .key_cap
            .as_ref()
            .map_or(0., |k| (font.width(k) + 20.) * self.factor);
        let width = (available - key).max(0.);
        let natural = full * self.factor;
        if wrap && self.s.overflow == Overflow::Shrink && full > 0. {
            self.factor = self.factor.min(width / full).max(floor);
        }
        let lines = if !wrap {
            vec![self.s.text.clone()]
        } else if self.s.overflow == Overflow::Wrap {
            font.wrap(&self.s.text, width / self.factor)
        } else {
            vec![font.fit(&self.s.text, width / self.factor)]
        };
        self.lines = lines
            .into_iter()
            .map(|s| {
                let w = font.width(&s) * self.factor;
                (s, w)
            })
            .collect();
        let w = if self.s.kind == Kind::Button && self.s.overflow == Overflow::Ellipsis {
            natural
        } else {
            (font.width("…") * self.factor).min(natural)
        };
        vec2(
            w + key,
            font.height() * self.factor * self.lines.len().max(1) as f32,
        )
    }
}
fn flags(n: &Node, slot: Rect) -> Rect {
    let mut r = slot;
    for (axis, f) in [n.s.size_x, n.s.size_y].into_iter().enumerate() {
        if !f.fill {
            r.size[axis] = n.minimum[axis];
            r.at[axis] += (slot.size[axis] - r.size[axis]) * f.shrink.pos(axis == 0 && n.rtl);
        }
    }
    r
}
fn fit(mut r: Rect, n: &Node) -> Rect {
    for (a, g) in [n.s.grow_x, n.s.grow_y].into_iter().enumerate() {
        let extra = (n.minimum[a] - r.size[a]).max(0.);
        r.at[a] -= extra
            * match g {
                Grow::Begin => 1.,
                Grow::End => 0.,
                Grow::Both => 0.5,
            };
        r.size[a] += extra;
    }
    r
}
fn lines(nodes: &[Node], children: &[usize], w: f32, gap: f32, cols: usize) -> Vec<Vec<usize>> {
    let mut rows: Vec<Vec<usize>> = vec![];
    let mut x = 0.;
    for &i in children {
        let width = nodes[i].minimum.x;
        if rows
            .last()
            .is_none_or(|row| row.len() >= cols || x + width > w)
        {
            rows.push(vec![]);
            x = 0.;
        }
        rows.last_mut().unwrap().push(i);
        x += width + gap;
    }
    rows
}
impl Scene {
    fn children(&self, i: usize) -> Vec<usize> {
        self.nodes[i]
            .children
            .iter()
            .copied()
            .filter(|&j| self.nodes[j].visible && !self.nodes[j].detached())
            .collect()
    }
    fn measure(&mut self, i: usize, l: Layout, wrap: bool) {
        let ids = self.children(i);
        let n = &self.nodes[i];
        let gap = n.gap();
        let widths = |i: &usize| self.nodes[*i].minimum;
        let max = ids.iter().map(widths).fold(Vec2::ZERO, Vec2::max);
        let sum = ids.iter().map(widths).sum::<Vec2>()
            + Vec2::splat(ids.len().saturating_sub(1) as f32 * gap);
        let min_height = self.text_floor_px / l.pixels_per_unit;
        let inner = match n.s.kind {
            Kind::Tabs => {
                let n = &mut self.nodes[i];
                n.factor = n.scale.max(min_height / n.skin.font.height());
                max + vec2(0., n.tab_height())
            }
            Kind::HBox | Kind::Split => vec2(sum.x, max.y),
            Kind::VBox => vec2(max.x, sum.y),
            Kind::Grid | Kind::Flow => {
                let grid = n.s.kind == Kind::Grid;
                let cols = if grid { n.s.columns } else { usize::MAX };
                let w = if grid || !wrap {
                    f32::INFINITY
                } else {
                    n.logical.size.x
                };
                let rows = lines(&self.nodes, &ids, w, gap, cols);
                let mut h = rows.len().saturating_sub(1) as f32 * gap;
                for row in &rows {
                    h += row.iter().map(|j| widths(j).y).fold(0., f32::max);
                }
                let mut x = max.x;
                if grid {
                    let count = cols.min(ids.len());
                    x = (0..count)
                        .map(|k| {
                            ids.iter()
                                .skip(k)
                                .step_by(cols)
                                .map(|j| widths(j).x)
                                .fold(0., f32::max)
                        })
                        .sum::<f32>()
                        + gap * count.saturating_sub(1) as f32;
                }
                vec2(x, h)
            }
            Kind::Scroll => vec2(max.x + 8., 0.),
            Kind::Diamond if n.s.size.is_none() => Vec2::splat(8. * n.scale),
            Kind::KeyCap if n.s.size.is_none() => {
                let font = n.skin.font;
                let scale = (14. / l.pixels_per_unit / font.height()).max(1.);
                vec2(font.width(&n.s.text) + 14., font.height() + 6.) * scale
            }
            Kind::Icon => Vec2::splat((24. * n.scale).max(20. / l.pixels_per_unit)),
            Kind::Label | Kind::Button => self.nodes[i].measure_text(min_height, wrap),
            Kind::Aspect => vec2(max.x.max(max.y * n.s.aspect), max.y.max(max.x / n.s.aspect)),
            _ => max,
        };
        let n = &mut self.nodes[i];
        let (a, b) = n.padding();
        n.minimum = (inner + a + b).max(n.s.custom_minimum * n.scale);
        if let Some(size) = n.s.size {
            n.minimum = n.minimum.max(size * n.scale);
        }
    }
    fn free_rect(&self, i: usize, parent: Rect) -> Rect {
        let n = &self.nodes[i];
        if let Some(mut a) = n.s.anchors {
            a.offset_min *= n.scale;
            a.offset_max *= n.scale;
            return fit(a.rect(parent), n);
        }
        if n.s.dock.is_some() {
            return Rect {
                at: parent.at,
                size: n.minimum,
            };
        }
        let mut p = n.s.place.unwrap_or_default();
        p.offset *= n.scale;
        if n.s.place.is_none()
            && n.s.baseline.is_none()
            && n.s.size.is_none()
            && n.target.is_none()
            && !n.s.movable
            && n.s.custom_minimum == Vec2::ZERO
        {
            return fit(parent, n);
        }
        let mut rect = p.inside(parent, n.minimum);
        if let Some(baseline) = n.s.baseline {
            rect.at.y = parent.at.y + baseline * n.scale - n.skin.font.height() * n.factor * ASCENT;
        }
        rect
    }
    fn slots(&self, i: usize, ids: &[usize], r: Rect) -> Vec<Rect> {
        let n = &self.nodes[i];
        let gap = n.gap();
        let kind = n.s.kind;
        let count = ids.len();
        if count == 0 {
            return vec![];
        }
        let align = vec2(n.s.horizontal.pos(n.rtl), n.s.vertical.pos(false));
        let mut result = Vec::with_capacity(count);
        match kind {
            Kind::HBox | Kind::VBox | Kind::Split => {
                let axis = usize::from(kind == Kind::VBox);
                let cross = 1 - axis;
                let main = if axis == 0 {
                    n.s.horizontal
                } else {
                    n.s.vertical
                };
                let side = if axis == 0 {
                    n.s.vertical
                } else {
                    n.s.horizontal
                };
                let flag = |j: usize| {
                    if axis == 0 {
                        self.nodes[j].s.size_x
                    } else {
                        self.nodes[j].s.size_y
                    }
                };
                let min = |j: usize| self.nodes[j].minimum[axis];
                let total = ids.iter().map(|&j| min(j)).sum::<f32>() + gap * (count - 1) as f32;
                let spare = (r.size[axis] - total).max(0.);
                let weight = |j: usize| if flag(j).expand { flag(j).ratio } else { 0. };
                let weights = ids.iter().map(|&j| weight(j)).sum::<f32>();
                let split = kind == Kind::Split && count == 2;
                let reverse = n.rtl && axis == 0;
                let mut cursor = if !split && weights == 0. && main != Align::Fill {
                    spare * main.pos(false)
                } else {
                    0.
                };
                for (k, &j) in ids.iter().enumerate() {
                    let mut slot = r;
                    let extra = if split {
                        spare * if k == 0 { n.s.ratio } else { 1. - n.s.ratio }
                    } else if weights > 0. {
                        spare * weight(j) / weights
                    } else if main == Align::Fill {
                        spare / count as f32
                    } else {
                        0.
                    };
                    slot.size[axis] = min(j) + extra;
                    slot.at[axis] += if reverse {
                        r.size[axis] - cursor - slot.size[axis]
                    } else {
                        cursor
                    };
                    cursor += slot.size[axis] + gap;
                    if side != Align::Fill && !matches!(side, Align::Begin) {
                        slot.size[cross] = self.nodes[j].minimum[cross];
                        slot.at[cross] += (r.size[cross] - slot.size[cross]) * align[cross];
                    }
                    result.push(flags(&self.nodes[j], slot));
                }
            }
            Kind::Grid | Kind::Flow => {
                let grid = kind == Kind::Grid;
                let rows = lines(
                    &self.nodes,
                    ids,
                    if grid { f32::INFINITY } else { r.size.x },
                    gap,
                    if grid { n.s.columns } else { usize::MAX },
                );
                let mut columns = vec![0f32; rows[0].len()];
                if grid {
                    for row in &rows {
                        for (k, &j) in row.iter().enumerate() {
                            columns[k] = columns[k].max(self.nodes[j].minimum.x);
                        }
                    }
                }
                let mut y = r.at.y;
                for row in rows {
                    let height = row
                        .iter()
                        .map(|&j| self.nodes[j].minimum.y)
                        .fold(0., f32::max);
                    let mut x = 0.;
                    for (k, j) in row.into_iter().enumerate() {
                        let width = if grid {
                            columns[k]
                        } else {
                            self.nodes[j].minimum.x
                        };
                        let left = if n.rtl { r.size.x - x - width } else { x };
                        result.push(flags(
                            &self.nodes[j],
                            Rect::new(r.at.x + left, y, width, height),
                        ));
                        x += width + gap;
                    }
                    y += height + gap;
                }
            }
            Kind::Scroll => {
                let height = r.size.y.max(self.nodes[ids[0]].minimum.y);
                result.push(Rect::new(
                    r.at.x,
                    r.at.y - n.scroll,
                    (r.size.x - 8.).max(0.),
                    height,
                ));
            }
            Kind::Aspect => {
                let width = r.size.x.min(r.size.y * n.s.aspect);
                let size = vec2(width, width / n.s.aspect);
                result.push(Rect {
                    at: r.at + (r.size - size) * align,
                    size,
                });
            }
            Kind::Tabs => {
                let mut tab = r;
                tab.at.y += n.tab_height();
                tab.size.y = (tab.size.y - n.tab_height()).max(0.);
                result.push(flags(&self.nodes[ids[0]], tab))
            }
            Kind::Margin => result.push(flags(&self.nodes[ids[0]], r)),
            _ => result.extend(ids.iter().map(|&j| self.free_rect(j, r))),
        }
        result
    }
    fn arrange(&mut self, i: usize, r: Rect, clip: Rect, origin: Vec2, zoom: f32) {
        let n = &mut self.nodes[i];
        n.logical = r;
        let pivot = r.at + r.size * n.s.pivot;
        let origin = origin + zoom * pivot * (1. - n.s.paint_scale);
        let zoom = zoom * n.s.paint_scale;
        n.rect = Rect {
            at: origin + r.at * zoom,
            size: r.size * zoom,
        };
        n.clip = intersect(n.rect, clip);
        n.enabled &= zoom >= 0.999;
        let clip = if n.s.clip_contents || n.s.kind == Kind::Scroll {
            n.clip
        } else {
            clip
        };
        n.paint_clip = clip;
        let content = n.content();
        self.order.push(i);
        let ids = self.children(i);
        if self.nodes[i].s.kind == Kind::Scroll {
            let limit = ids
                .first()
                .map_or(0., |&j| (self.nodes[j].minimum.y - content.size.y).max(0.));
            self.nodes[i].limit = limit;
            self.nodes[i].scroll = self.nodes[i].scroll.clamp(0., limit);
        }
        let slots = self.slots(i, &ids, content);
        for (j, slot) in ids.into_iter().zip(slots) {
            self.arrange(j, fit(slot, &self.nodes[j]), clip, origin, zoom);
        }
    }
    pub fn layout(&mut self, l: Layout) {
        if !self.dirty && self.layout == Some(l) {
            return;
        }
        self.layout = Some(l);
        self.dirty = false;
        let frame = Rect {
            at: Vec2::ZERO,
            size: l.size,
        };
        for i in 0..self.nodes.len() {
            let n = &self.nodes[i];
            let (shown, enabled) = n.parent.map_or((true, true), |p| {
                let pn = &self.nodes[p];
                (
                    pn.visible && (pn.s.kind != Kind::Tabs || pn.children[pn.s.tab] == i),
                    pn.enabled,
                )
            });
            self.nodes[i].visible = shown && n.s.visible;
            self.nodes[i].enabled = enabled && self.nodes[i].s.enabled;
        }
        for wrap in [false, true] {
            self.order.clear();
            for i in (0..self.nodes.len()).rev() {
                if self.nodes[i].visible {
                    self.measure(i, l, wrap);
                }
            }
            if self.nodes[0].visible {
                let mut pending: Vec<_> = (0..self.nodes.len())
                    .filter(|&i| self.nodes[i].visible && (i == 0 || self.nodes[i].detached()))
                    .collect();
                pending.sort_by_key(|&i| self.nodes[i].s.modal);
                let mut ready = vec![false; self.nodes.len()];
                while !pending.is_empty() {
                    let before = pending.len();
                    pending.retain(|&i| {
                        if self.nodes[i].target.is_some_and(|j| !ready[j]) {
                            return true;
                        }
                        let mut r = self.free_rect(i, frame);
                        if let Some(j) = self.nodes[i].target {
                            let target = self.nodes[j].rect;
                            let n = &mut self.nodes[i];
                            if let Some(m) = &mut n.motion {
                                m.set_parent(target);
                                r = m.rect(l, r.size, n.s.title_height);
                            } else if let Some(d) = &n.s.dock {
                                r = Dock::new(d.target, d.own, d.offset).rect(l, target, r.size);
                            }
                        } else if self.nodes[i].floating {
                            let n = &self.nodes[i];
                            r = n.motion.as_ref().unwrap().rect(l, r.size, n.s.title_height);
                        }
                        let first = self.order.len();
                        self.arrange(i, r, frame, Vec2::ZERO, 1.);
                        for &j in &self.order[first..] {
                            ready[j] = true;
                        }
                        false
                    });
                    if before == pending.len() {
                        break;
                    }
                }
                for (n, ok) in self.nodes.iter_mut().zip(ready) {
                    if !ok {
                        n.visible = false;
                    }
                }
            }
        }
        self.reconcile();
    }
}
