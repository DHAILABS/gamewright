use super::*;
use egui::epaint::CubicBezierShape;
use std::collections::BTreeMap;

pub fn tint(k: &str) -> Color32 {
    match k {
        "spawn" => rgb(140, 225, 150),
        "room" | "wall" => rgb(137, 158, 183),
        "hurdle" | "crate" => rgb(210, 151, 103),
        "item" => ACCENT,
        "foe" => ERROR,
        "gate" => MINT,
        "beacon" => rgb(188, 158, 255),
        _ => rgb(119, 180, 247),
    }
}

pub fn symbol(p: &Painter, c: Pos2, r: f32, k: &str) {
    let stroke = Stroke::new((r * 0.17).max(1.), tint(k));
    let at = |x: f32, y: f32| c + vec2(x, y) * r;
    let line = |a, b| {
        p.line_segment([a, b], stroke);
    };
    match k {
        "guide" => {
            p.circle_stroke(at(0., -0.44), r * 0.38, stroke);
            p.add(Shape::line(
                vec![
                    at(-0.74, 0.77),
                    at(-0.6, 0.36),
                    at(0., 0.16),
                    at(0.6, 0.36),
                    at(0.74, 0.77),
                ],
                stroke,
            ));
        }
        "gate" => {
            p.add(Shape::line(
                vec![
                    at(-0.7, 0.8),
                    at(-0.7, -0.4),
                    at(-0.42, -0.75),
                    at(0., -0.9),
                    at(0.42, -0.75),
                    at(0.7, -0.4),
                    at(0.7, 0.8),
                ],
                stroke,
            ));
            line(at(-0.9, 0.8), at(0.9, 0.8));
            line(at(0., -0.9), at(0., 0.8));
        }
        "foe" => {
            p.add(Shape::closed_line(
                vec![
                    at(0., -0.86),
                    at(0.72, -0.62),
                    at(0.58, 0.35),
                    at(0., 0.92),
                    at(-0.58, 0.35),
                    at(-0.72, -0.62),
                ],
                stroke,
            ));
            line(at(0., -0.42), at(0., 0.39));
        }
        "beacon" => {
            p.circle_filled(c, r * 0.41, tint(k));
            for i in 0..8 {
                let v = Vec2::angled(i as f32 * std::f32::consts::FRAC_PI_4);
                line(c + v * r * 0.62, c + v * r);
            }
        }
        _ => {
            p.add(Shape::closed_line(
                vec![at(0., -0.91), at(0.77, 0.), at(0., 0.91), at(-0.77, 0.)],
                stroke,
            ));
            line(at(-0.65, 0.), at(0.65, 0.));
        }
    }
}

#[derive(Default)]
pub struct Canvas {
    pan: Vec2,
    zoom: Option<f32>,
    moved: BTreeMap<String, Vec2>,
    wire: Option<String>,
}
fn curve(p: &Painter, start: Pos2, end: Pos2, color: Color32, width: f32) {
    let offset = vec2(((end.x - start.x).abs() * 0.53).max(28.), 0.);
    p.add(CubicBezierShape::from_points_stroke(
        [start, start + offset, end - offset, end],
        false,
        Color32::TRANSPARENT,
        Stroke::new(width, color),
    ));
}

fn layout(parts: &Parts) -> (BTreeMap<String, Vec2>, Vec2) {
    let mut depth = layers(parts).unwrap_or_default();
    let columns = depth.values().max().copied().unwrap_or(0) + 1;
    // Align prerequisite leaves with the first part that consumes them.
    let mut first_use = BTreeMap::new();
    for (key, p) in parts {
        for source in &p.needs {
            let col = depth[key.as_str()] - 1;
            first_use
                .entry(source.as_str())
                .and_modify(|v: &mut usize| *v = (*v).min(col))
                .or_insert(col);
        }
    }
    for (key, col) in first_use {
        if parts[key].needs.is_empty() {
            depth.insert(key, col);
        }
    }
    let mut groups = vec![vec![]; columns];
    for (key, col) in depth {
        groups[col].push(key);
    }
    let height = groups.iter().map(Vec::len).max().unwrap_or(1);
    let mut positions = BTreeMap::new();
    for (x, ids) in groups.iter_mut().enumerate() {
        ids.sort_by_key(|k| parts[*k].needs.is_empty());
        for (i, id) in ids.iter().enumerate() {
            let y = i as f32 - (ids.len() as f32 - 1.) / 2.;
            positions.insert(
                id.to_string(),
                vec2((x as f32 - (columns as f32 - 1.) / 2.) * 222., y * 166.),
            );
        }
    }
    (
        positions,
        vec2(
            (columns - 1) as f32 * 222. + 166.,
            (height - 1) as f32 * 166. + 98.,
        ),
    )
}

impl Canvas {
    pub fn show(&mut self, ui: &mut Ui, doc: &mut Document) -> Option<Result<(), String>> {
        let area = ui.available_rect_before_wrap();
        let flow: Parts = doc
            .draft
            .parts
            .iter()
            .filter(|(_, p)| doc.visible(p, false))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let (layout, size) = layout(&flow);
        let scale = ((area.width() - 64.) / size.x)
            .min((area.height() - 140.) / size.y)
            .clamp(0.48, 1.1);
        let zoom = self.zoom.unwrap_or(scale);
        let center = area.center() + self.pan;
        let canvas = ui.allocate_rect(area, Sense::click_and_drag());
        let p = ui.painter_at(area);
        let spacing = 25. * zoom.max(0.65);
        let mut x = area.left() + (center.x - area.left()).rem_euclid(spacing);
        while x < area.right() {
            let mut y = area.top() + (center.y - area.top()).rem_euclid(spacing);
            while y < area.bottom() {
                p.circle_filled(pos2(x, y), 1., rgb(44, 50, 61));
                y += spacing
            }
            x += spacing;
        }
        if area.contains(ui.input(|i| i.pointer.hover_pos().unwrap_or_default())) && ui.is_enabled()
        {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0. {
                let next = (zoom * (scroll * 0.004).exp()).clamp(0.35, 2.25);
                let anchor = ui.input(|i| i.pointer.hover_pos()).unwrap_or(center);
                self.pan += (anchor - center) * (1. - next / zoom);
                self.zoom = Some(next);
            }
        }
        if canvas.dragged() {
            self.pan += canvas.drag_delta();
        }
        let boxes: BTreeMap<_, _> = layout
            .into_iter()
            .map(|(id, at)| {
                let offset = self.moved.get(&id).copied().unwrap_or_default();
                (
                    id,
                    Rect::from_center_size(center + (at + offset) * zoom, vec2(164., 94.) * zoom),
                )
            })
            .collect();
        for (id, part) in &flow {
            for key in &part.needs {
                let active = doc.selected == *key || doc.selected == *id;
                let color = if active { MINT } else { rgb(101, 120, 147) };
                curve(
                    &p,
                    boxes[key].right_center(),
                    boxes[id].left_center(),
                    color,
                    if active { 2.4 } else { 1.9 },
                );
            }
        }
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let mut picked = None;
        let mut dest = None;
        let mut result = None;
        for (id, rect) in &boxes {
            if !area.intersects(*rect) {
                continue;
            }
            let part = &doc.draft.parts[id];
            let color = tint(&part.kind);
            let selected = doc.selected == *id || doc.group.contains(id);
            let socket = rect.right_center();
            let body = ui
                .interact(
                    rect.shrink2(vec2(7., 0.)),
                    ui.id().with(("card", id)),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(CursorIcon::Grab);
            if body.clicked() {
                picked = Some(id.clone());
            }
            if body.dragged() {
                *self.moved.entry(id.clone()).or_default() += body.drag_delta() / zoom;
            }
            let port = ui
                .interact(
                    Rect::from_center_size(socket, vec2(22., 28.)),
                    ui.id().with(("out", id)),
                    Sense::drag(),
                )
                .on_hover_cursor(CursorIcon::Crosshair);
            if port.drag_started() {
                self.wire = Some(id.clone());
            }
            let accepting = self.wire.as_ref().is_some_and(|source| source != id)
                && pointer.is_some_and(|xy| rect.expand(9.).contains(xy));
            if accepting {
                dest = Some(id.clone())
            }
            let border = if accepting {
                ACCENT
            } else if selected {
                color
            } else if body.hovered() {
                MUTED
            } else {
                rgb(66, 75, 92)
            };
            p.rect_filled(
                rect.translate(vec2(0., 5.)),
                11,
                Color32::from_black_alpha(52),
            );
            if selected {
                p.rect_filled(rect.expand(5.), 15, color.gamma_multiply(0.10));
            }
            p.rect(
                *rect,
                10,
                if selected {
                    rgb(30, 49, 49)
                } else {
                    rgb(33, 39, 50)
                },
                Stroke::new(if selected || accepting { 2_f32 } else { 1_f32 }, border),
                StrokeKind::Inside,
            );
            let icon = rect.left_top() + vec2(27., 26.) * zoom;
            p.rect_filled(
                Rect::from_center_size(icon, Vec2::splat(27. * zoom)),
                6,
                color.gamma_multiply(0.12),
            );
            symbol(&p, icon, 9. * zoom, &part.kind);
            p.with_clip_rect(rect.intersect(area)).text(
                icon + vec2(22. * zoom, 0.),
                Align2::LEFT_CENTER,
                part.kind.to_uppercase(),
                FontId::proportional((12. * zoom).max(9.)),
                color,
            );
            p.with_clip_rect(rect.intersect(area)).text(
                rect.left_bottom() + vec2(16., -27.) * zoom,
                Align2::LEFT_CENTER,
                label(id),
                FontId::proportional((20. * zoom).max(12.)),
                WHITE,
            );
            if doc.draft.flags.iter().any(|f| f.part == *id && !f.resolved) {
                p.circle_filled(rect.right_top() + vec2(-13., 13.), 4., ACCENT);
            }
            for (point, on) in [
                (rect.left_center(), !part.needs.is_empty()),
                (socket, port.hovered() || selected),
            ] {
                p.circle(
                    point,
                    5.5,
                    if on { color } else { PAGE },
                    Stroke::new(1.7_f32, color),
                );
            }
        }
        if let Some(id) = picked {
            doc.select(&id, ui.input(|i| i.modifiers.shift));
        }
        if let Some(from) = self.wire.clone() {
            if let Some(xy) = pointer
                && let Some(rect) = boxes.get(&from)
            {
                curve(&p, rect.right_center(), xy, ACCENT, 2.);
            }
            if ui.input(|i| i.pointer.any_released() || i.key_pressed(Key::Escape)) {
                self.wire = None;
                if let Some(to) = dest
                    && !ui.input(|i| i.key_pressed(Key::Escape))
                {
                    result = Some(doc.connect(&from, &to));
                }
            }
        }
        let bottom = area.center_bottom() - vec2(0., 28.);
        let msg = if self.wire.is_some() {
            "Drop on the part that needs this one"
        } else {
            "Drag an output to connect   ·   Shift-click to group"
        };
        p.text(
            bottom - vec2(0., 39.),
            Align2::CENTER_CENTER,
            msg,
            FontId::proportional(12.5),
            MUTED,
        );
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(Rect::from_center_size(bottom, vec2(212., 32.)))
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                if ui.button("−").clicked() {
                    self.zoom = Some((zoom / 1.2).max(0.35))
                }
                ui.label(small(format!("{:.0}%", zoom * 100.)));
                if ui.button("+").clicked() {
                    self.zoom = Some((zoom * 1.2).min(2.25))
                }
                if ui
                    .button("Arrange")
                    .on_hover_text("Fit and arrange all parts")
                    .clicked()
                {
                    *self = Self::default();
                }
            },
        );
        result
    }
}
