//! Top-down, metre-based X/Z editing. Graph layout never changes world positions.
use super::canvas::{symbol, tint};
use super::*;
use serde_json::json;

fn at(part: &Part) -> Vec2 {
    let read = |key: &str| part.values.get(key).and_then(|v| v.as_f64()).unwrap_or(0.) as f32;
    vec2(read("X"), read("Z"))
}
fn size(part: &Part) -> Vec2 {
    if let Some(v) = part.values.get("Size") {
        vec2(
            v[0].as_f64().unwrap_or(0.) as f32,
            v[2].as_f64().unwrap_or(0.) as f32,
        )
    } else {
        Vec2::ZERO
    }
}
fn rank(p: &Part) -> u8 {
    match p.kind.as_str() {
        "room" => 0,
        "wall" | "hurdle" => 1,
        "spawn" => 3,
        _ => 2,
    }
}

struct Drag {
    start: Pos2,
    before: Draft,
    resize: bool,
    changed: bool,
}

pub struct ZoneView {
    center: Vec2,
    scale: f32,
    drag: Option<Drag>,
    snap: bool,
    links: bool,
}
impl Default for ZoneView {
    fn default() -> Self {
        Self {
            center: Vec2::ZERO,
            scale: 0.,
            drag: None,
            snap: true,
            links: true,
        }
    }
}

impl ZoneView {
    pub fn fit(&mut self) {
        self.scale = 0.;
        self.drag = None;
    }
    pub fn focus(&mut self, part: &Part) {
        if self.scale > 0. {
            self.center = at(part);
        }
    }

    fn grid(&self, p: &Painter, area: Rect, origin: Pos2) {
        let spacing = if self.scale < 6. {
            10.
        } else if self.scale < 20. {
            5.
        } else {
            1.
        };
        let pitch = spacing * self.scale;
        for axis in 0..2 {
            let first = ((area.min[axis] - origin[axis]) / pitch).ceil() as i32;
            let count = (area.size()[axis] / pitch).ceil() as i32;
            for i in first..=first.saturating_add(count) {
                let v = origin[axis] + i as f32 * pitch;
                let mut a = area.min;
                let mut b = area.max;
                a[axis] = v;
                b[axis] = v;
                let major = i % 5 == 0;
                let color = if i == 0 {
                    rgb(66, 85, 102)
                } else if major {
                    rgb(45, 57, 71)
                } else {
                    rgb(32, 41, 53)
                };
                p.line_segment([a, b], Stroke::new(1_f32, color));
                if major || pitch > 65. {
                    p.text(
                        a + vec2(5., 6.),
                        Align2::LEFT_TOP,
                        format!(
                            "{} {}",
                            if axis == 0 { "X" } else { "Z" },
                            i as f32 * spacing
                        ),
                        FontId::monospace(10.5),
                        MUTED,
                    );
                }
            }
        }
    }

    pub fn show(&mut self, ui: &mut Ui, doc: &mut Document) -> Option<Result<(), String>> {
        let mut reset = false;
        ui.horizontal(|ui| {
            ui.add_space(8.);
            ui.checkbox(&mut self.snap, "Snap 0.25 m");
            ui.checkbox(&mut self.links, "Links");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(8.);
                reset = ui.button("Fit").clicked();
                if ui.button("+").clicked() {
                    self.scale = (self.scale * 1.25).min(450.)
                }
                if ui.button("−").clicked() {
                    self.scale = (self.scale / 1.25).max(1.)
                }
            });
        });
        let area = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(area, Sense::click_and_drag());
        let p = ui.painter_at(area);
        if reset || self.scale == 0. {
            let mut bounds = Rect::NOTHING;
            for part in doc.draft.parts.values().filter(|p| doc.visible(p, true)) {
                bounds = bounds.union(Rect::from_center_size(at(part).to_pos2(), size(part)));
            }
            self.center = bounds.center().to_vec2();
            self.scale = ((area.width() - 104.) / bounds.width().max(6.))
                .min((area.height() - 125.) / bounds.height().max(4.))
                .clamp(1., 95.);
        }
        let mut origin = area.center() - self.center * self.scale;
        if let Some(pos) = response.hover_pos() {
            let delta = ui.input(|i| i.smooth_scroll_delta.y);
            if delta != 0. {
                let zoom = (self.scale * (delta * 0.004).exp()).clamp(1., 450.);
                self.center += (pos - area.center()) * (1. / self.scale - 1. / zoom);
                self.scale = zoom;
                origin = area.center() - self.center * self.scale;
            }
        }
        let xy = |part: &Part| origin + at(part) * self.scale;
        self.grid(&p, area, origin);
        let mut order: Vec<_> = doc
            .draft
            .parts
            .iter()
            .filter(|(_, p)| doc.visible(p, true))
            .collect();
        order.sort_by_key(|(_, part)| rank(part));
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let press = ui.input(|i| i.pointer.press_origin()).or(pointer);
        let mut hit = None;
        let mut handle = None;
        let mut occupied = vec![];
        let current = doc
            .draft
            .parts
            .get("@spawn")
            .and_then(|s| s.values.get("Finish ID"))
            .and_then(|v| v.as_str());
        for (key, part) in &order {
            let pos = xy(part);
            let rect = Rect::from_center_size(pos, size(part) * self.scale);
            if !rect.expand(50.).intersects(area) {
                continue;
            }
            let active = doc.selected == **key || doc.group.contains(*key);
            let color = part
                .values
                .get("Definition")
                .and_then(|v| v.as_str())
                .and_then(|key| doc.draft.parts.get(key))
                .unwrap_or(part)
                .values
                .get("Tint")
                .and_then(|v| serde_json::from_value::<[u8; 3]>(v.clone()).ok())
                .map(|[r, g, b]| rgb(r, g, b))
                .unwrap_or(MINT);
            let border = if active { ACCENT } else { color };
            if part.kind != "spawn" {
                let bg = match part.kind.as_str() {
                    "room" => rgb(43, 42, 43),
                    "wall" | "hurdle" => color,
                    _ => color.gamma_multiply(0.32),
                };
                p.rect(
                    rect,
                    2,
                    bg,
                    Stroke::new(if active { 2_f32 } else { 1_f32 }, border),
                    StrokeKind::Middle,
                );
            }
            let pick = if rank(part) >= 2 {
                rect.union(Rect::from_center_size(pos, Vec2::splat(31.)))
            } else {
                rect.expand(3.)
            };
            if press.is_some_and(|pt| pick.contains(pt)) {
                hit = Some((*key).clone());
            }
            if doc.selected == **key && part.values.contains_key("Size") {
                handle = Some(rect.right_bottom());
            }
            if part.kind == "room" {
                p.text(
                    rect.left_top() + vec2(11., 10.),
                    Align2::LEFT_TOP,
                    label(key).to_uppercase(),
                    FontId::proportional(12.),
                    MUTED,
                );
            }
        }
        if self.links {
            for (_, part) in &order {
                for key in &part.needs {
                    let a = xy(&doc.draft.parts[key]);
                    let b = xy(part);
                    if a.distance(b) < 32. {
                        continue;
                    }
                    let dir = (b - a).normalized();
                    let to = b - dir * 19.;
                    let stroke = Stroke::new(1.5_f32, rgb(95, 166, 151));
                    p.line_segment([a, to], stroke);
                    p.line_segment([to, to - dir * 6. + dir.rot90() * 4.], stroke);
                    p.line_segment([to, to - dir * 6. - dir.rot90() * 4.], stroke);
                }
            }
        }
        for (key, part) in &order {
            let pos = xy(part);
            if !area.expand(32.).contains(pos) {
                continue;
            }
            let active = doc.selected == **key || doc.group.contains(*key);
            let color = if active { ACCENT } else { tint(&part.kind) };
            if rank(part) >= 2 {
                p.circle(pos, 14., PANEL, Stroke::new(2_f32, color));
                if part.kind == "spawn" {
                    p.add(Shape::convex_polygon(
                        vec![
                            pos + vec2(7., 0.),
                            pos + vec2(-5., 6.),
                            pos + vec2(-5., -6.),
                        ],
                        MINT,
                        Stroke::NONE,
                    ));
                } else {
                    symbol(&p, pos, 9., &part.kind);
                }
            }
            if rank(part) >= 2 || active {
                let text = if current == Some(*key) {
                    format!("{}  ·  Goal", label(key))
                } else {
                    label(key)
                };
                let galley = p.layout_no_wrap(
                    text,
                    FontId::proportional(12.5),
                    if active { ACCENT } else { WHITE },
                );
                let mut rect = Rect::from_center_size(
                    pos + vec2(0., if part.kind == "guide" { -30. } else { 32. }),
                    galley.size() + vec2(12., 6.),
                );
                if occupied.iter().any(|r: &Rect| r.intersects(rect)) {
                    rect = rect.translate(vec2(0., 23.));
                }
                occupied.push(rect);
                p.rect_filled(rect, 5, PANEL);
                p.galley(rect.min + vec2(6., 3.), galley, WHITE);
            }
            if doc
                .draft
                .flags
                .iter()
                .any(|f| &f.part == *key && !f.resolved)
            {
                p.circle_filled(pos + vec2(12., -12.), 4., ACCENT);
            }
        }
        let resize = handle.is_some_and(|h| press.is_some_and(|pt| pt.distance(h) < 9.));
        if let Some(pt) = handle {
            p.rect(
                Rect::from_center_size(pt, Vec2::splat(10.)),
                2,
                ACCENT,
                Stroke::new(1_f32, PAGE),
                StrokeKind::Middle,
            );
            if resize {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeNwSe);
            }
        }
        let info = if let Some(pos) = response.hover_pos() {
            let v = (pos - origin) / self.scale;
            format!("X {:.2}    Z {:.2} m", v.x, v.y)
        } else {
            format!("{:.0} px / m", self.scale)
        };
        p.text(
            area.left_bottom() + vec2(14., -12.),
            Align2::LEFT_BOTTOM,
            info,
            FontId::monospace(11.),
            MUTED,
        );
        p.text(
            area.right_bottom() - vec2(14., 12.),
            Align2::RIGHT_BOTTOM,
            "Drag to move  ·  Corner to resize",
            FontId::proportional(12.),
            MUTED,
        );
        if response.clicked()
            && let Some(key) = &hit
        {
            doc.select(key, ui.input(|i| i.modifiers.shift));
        }
        if response.drag_started()
            && let Some(start) = press
        {
            if !resize
                && let Some(id) = &hit
                && !doc.group.contains(id)
                && doc.selected != *id
            {
                doc.select(id, ui.input(|i| i.modifiers.shift));
            }
            self.drag = (resize || hit.is_some()).then(|| Drag {
                start,
                before: doc.draft.clone(),
                resize,
                changed: false,
            });
        }
        if response.drag_stopped() {
            self.drag = None;
        }
        if response.dragged() {
            if let Some(drag) = &mut self.drag
                && let Some(pos) = pointer
            {
                let delta = (pos - drag.start) / self.scale;
                let snap = |v: f32| {
                    if self.snap {
                        (v * 4.).round() / 4.
                    } else {
                        (v * 1000.).round() / 1000.
                    }
                };
                let mut next = drag.before.clone();
                let selected = &doc.selected;
                if drag.resize {
                    let values = &mut next.parts.get_mut(selected).unwrap().values;
                    let old = size(&drag.before.parts[selected]);
                    let shape = values.get_mut("Size").unwrap();
                    shape[0] = json!(snap(old.x + delta.x * 2.).max(0.05));
                    shape[2] = json!(snap(old.y + delta.y * 2.).max(0.05));
                } else {
                    let anchor = at(&drag.before.parts[selected]);
                    let movement =
                        vec2(snap(anchor.x + delta.x), snap(anchor.y + delta.y)) - anchor;
                    for key in doc.group.iter().chain([selected]) {
                        let point = at(&drag.before.parts[key]) + movement;
                        let values = &mut next.parts.get_mut(key).unwrap().values;
                        values.insert("X".into(), json!((point.x as f64 * 1000.).round() / 1000.));
                        values.insert("Z".into(), json!((point.y as f64 * 1000.).round() / 1000.));
                    }
                }
                if next != doc.draft {
                    let result = doc.update(next, drag.changed);
                    drag.changed |= result.is_ok();
                    return Some(result);
                }
            } else {
                self.center -= response.drag_delta() / self.scale;
            }
        }
        None
    }
}
