use super::*;
impl Skin {
    fn plate(self, ui: &mut Overlay, rect: Rect, fill: Color, alpha: f32, width: f32) {
        if let Some([top, bottom]) = self.shade {
            let rgba = |[r, g, b]: Color| [r, g, b, alpha];
            let (a, b) = (rgba(top), rgba(bottom));
            ui.gradient(rect.at, rect.size, [a, a, b, b]);
        } else {
            rect.paint(ui, fill, alpha);
        }
        if width > 0. {
            rect.stroke_alpha(ui, self.border, width, self.border_alpha);
        }
        if let Some([light, dark]) = self.bevel {
            rect.bevel(ui, light, dark);
        }
    }
    fn theme(self) -> crate::widgets::Theme {
        crate::widgets::Theme {
            surface: self.surface,
            raised: self.button,
            border: self.border,
            accent: self.accent,
            text: self.text,
            muted: self.border,
            positive: self.accent,
            heading: self.font,
            small: self.font,
        }
    }
}
impl Scene {
    /// Draw after the game has registered its icon layers and nine-patch artwork.
    pub fn draw(&mut self, ui: &mut Overlay) {
        self.layout(ui.layout());
        for &i in &self.order {
            let n = &self.nodes[i];
            if n.clip.size.min_element() <= 0. {
                continue;
            }
            // Self-scissoring snaps fractional edges and cuts the outer half of bevels.
            // Keep explicit and scrolling clips, and leave hit geometry unchanged.
            ui.clip(n.paint_clip.at, n.paint_clip.at + n.paint_clip.size);
            let mut skin = n.skin;
            if let Some(ink) = n.text_override {
                skin.text = ink;
            }
            let r = n.rect;
            let zoom = r.size.x / n.logical.size.x.max(f32::EPSILON);
            let focus = self.focus == Some(i);
            let mut focus_rect = r;
            let hovered = self.hover == Some(i);
            let pressed = hovered && self.capture == Some(Capture::Press(i));
            let line = ui.pixel_size().max(1.);
            let width = skin.border_width.map_or(line, |w| {
                (w * n.scale * zoom).min(r.size.min_element() * 0.5)
            });
            match n.s.kind {
                Kind::Meter => {
                    let stroke = if skin.border_width.is_some() {
                        width
                    } else {
                        0.
                    };
                    skin.plate(
                        ui,
                        r,
                        skin.surface,
                        skin.surface_alpha.unwrap_or(1.),
                        stroke,
                    );
                    let inner = r.inset(n.s.fill_inset * n.scale * zoom);
                    if n.s.cap > 0. && n.s.value > 0. && inner.size.min_element() > 0. {
                        let fraction = (n.s.value / n.s.cap).min(1.);
                        let size = inner.size * vec2(fraction, 1.);
                        let at = if n.rtl {
                            inner.at + inner.size - size
                        } else {
                            inner.at
                        };
                        ui.rect(at, size, skin.accent, 1.);
                    }
                    if n.s.step.is_some() && inner.size.min_element() > 0. {
                        let width = (8. * n.scale * zoom).min(inner.size.x);
                        let t = n.s.value / n.s.cap;
                        let u = if n.rtl { 1. - t } else { t };
                        ui.rect(
                            inner.at + Vec2::X * u * (inner.size.x - width),
                            vec2(width, inner.size.y),
                            skin.text,
                            if n.enabled { 1. } else { 0.5 },
                        );
                    }
                }
                Kind::Diamond => ui.diamond(r.center(), r.size.min_element() * 0.5, skin.accent),
                Kind::KeyCap => skin.theme().key(ui, r, &n.s.text, n.s.hot && n.enabled),
                Kind::Panel if n.s.themed_frame => {
                    skin.theme().frame(ui, r);
                }
                Kind::Panel => {
                    if let Some(mut f) = skin.frame {
                        f.margin *= n.scale * zoom;
                        f.draw(ui, r);
                    } else {
                        let alpha = skin.surface_alpha.unwrap_or(if skin.shade.is_some() {
                            1.
                        } else {
                            0.98
                        });
                        skin.plate(ui, r, skin.surface, alpha, width);
                    }
                }
                Kind::Icon => {
                    if let Some(icon) = n.icon {
                        let size = Vec2::splat(r.size.min_element());
                        ui.icon(r.center() - size * 0.5, size, icon);
                    }
                }
                Kind::Tabs => {
                    let width = r.size.x / n.children.len() as f32;
                    let h = n.tab_height() * zoom;
                    let factor = n.factor * zoom;
                    for (index, &j) in n.children.iter().enumerate() {
                        let pos = if n.rtl {
                            n.children.len() - 1 - index
                        } else {
                            index
                        };
                        let rect = Rect::new(r.at.x + pos as f32 * width, r.at.y, width, h);
                        let child = &self.nodes[j].s;
                        let label = skin.font.fit(
                            child.tab_title.as_ref().unwrap_or(&child.id),
                            (width - 8.).max(0.) / factor,
                        );
                        let selected = index == n.s.tab;
                        rect.paint(ui, if selected { skin.button } else { skin.surface }, 1.);
                        ui.label_scaled(
                            rect.center()
                                + vec2(-skin.font.width(&label) * 0.5, skin.font.height() * 0.29)
                                    * factor,
                            &label,
                            skin.font,
                            if selected { skin.accent } else { skin.text },
                            factor,
                        );
                    }
                }
                Kind::Split if n.children.len() == 2 => {
                    let first = self.nodes[n.children[0]].rect;
                    let x = if n.rtl {
                        first.at.x - 2.
                    } else {
                        first.at.x + first.size.x
                    };
                    ui.rect(vec2(x, r.at.y), vec2(2., r.size.y), skin.border, 1.);
                }
                Kind::Scroll if n.limit > 0. => {
                    let len = r.size.y * r.size.y / (r.size.y + n.limit);
                    ui.rect(
                        r.at + vec2(r.size.x - 3., (r.size.y - len) * n.scroll / n.limit),
                        vec2(3., len),
                        skin.accent,
                        0.8,
                    );
                }
                Kind::Label | Kind::Button => {
                    let button = n.s.kind == Kind::Button;
                    if button {
                        if let Some(b) = ui.buttons.filter(|_| n.s.use_button_art) {
                            b.draw(
                                ui,
                                r,
                                if !n.enabled {
                                    super::super::State::Disabled
                                } else if pressed {
                                    super::super::State::Pressed
                                } else if hovered {
                                    super::super::State::Hover
                                } else {
                                    super::super::State::Normal
                                },
                            );
                        } else {
                            let (state, default_fill) = if !n.enabled {
                                (skin.disabled, skin.button)
                            } else if pressed {
                                (skin.pressed, skin.accent)
                            } else if hovered {
                                (skin.hover, skin.border)
                            } else {
                                (ButtonLook::default(), skin.button)
                            };
                            let fill = state.fill.unwrap_or(default_fill);
                            if pressed || hovered || state.fill.is_some() {
                                skin.shade = None;
                            }
                            let normal = skin.surface_alpha.unwrap_or(1.);
                            let alpha = state.surface_alpha.unwrap_or(if n.enabled {
                                normal
                            } else {
                                normal * 0.5
                            });
                            // Keep a custom state rail visible under keyboard focus.
                            if state.border.is_some() || state.border_alpha.is_some() {
                                focus_rect = r.inset(width);
                            }
                            skin.border = state.border.unwrap_or(skin.border);
                            skin.border_alpha = state.border_alpha.unwrap_or(skin.border_alpha);
                            skin.plate(ui, r, fill, alpha, width);
                        }
                    }
                    if let Some(checked) = n.s.checked {
                        let extent = (18. * n.scale * zoom).min(r.size.min_element() * 0.8);
                        let dx = (22. * n.scale * zoom).min(r.size.x * 0.5);
                        let x = if n.rtl {
                            r.at.x + r.size.x - dx
                        } else {
                            r.at.x + dx
                        };
                        let centre = vec2(x, r.center().y);
                        let alpha = if n.enabled { 1. } else { 0.55 };
                        for (size, fill) in [(extent, skin.text), (extent * 0.8, skin.surface)] {
                            ui.rect(
                                centre - Vec2::splat(size * 0.5),
                                Vec2::splat(size),
                                fill,
                                alpha,
                            );
                        }
                        if checked {
                            ui.diamond(centre, extent * 0.36, skin.accent);
                        }
                    }
                    let (lo, hi) = n.padding();
                    let mut at = r.at + lo * zoom;
                    let mut room = (r.size - (lo + hi) * zoom).max(Vec2::ZERO);
                    let font = skin.font;
                    let factor = n.factor * zoom;
                    let height = font.height() * factor;
                    if let Some(key) = &n.s.key_cap {
                        let w = (font.width(key) + 14.) * factor;
                        let x = if n.rtl { at.x + room.x - w } else { at.x };
                        let y = r.center().y - height * 0.5;
                        ui.rect(vec2(x, y), vec2(w, height), skin.surface, 1.);
                        ui.label_scaled(
                            vec2(x + 7. * factor, y + height * ASCENT),
                            key,
                            font,
                            skin.accent,
                            factor,
                        );
                        let gap = w + 6. * factor;
                        if !n.rtl {
                            at.x += gap;
                        }
                        room.x = (room.x - gap).max(0.);
                    }
                    let centre = button && n.s.vertical == Align::Begin;
                    let align = if centre { 0.5 } else { n.s.vertical.pos(false) };
                    let mut y =
                        at.y + (room.y - height * n.lines.len() as f32) * align + height * ASCENT;
                    let color = if let Some(ink) = n.text_override {
                        ink
                    } else if !n.enabled {
                        skin.border
                    } else if pressed {
                        skin.surface
                    } else {
                        skin.text
                    };
                    for (line, w) in &n.lines {
                        let extra = (room.x - w * zoom).max(0.);
                        let mut x = at.x + extra * n.s.horizontal.pos(n.rtl);
                        let words = line.split_whitespace().count();
                        if !n.s.emphasis.is_empty() && !n.rtl && n.enabled && !pressed {
                            let gap = if n.s.horizontal == Align::Fill && words > 1 {
                                extra / (words - 1) as f32
                            } else {
                                0.
                            };
                            for chunk in line.split_inclusive(char::is_whitespace) {
                                let word = chunk.trim_end();
                                let style = n.s.emphasis.iter().find(|r| r.word == word);
                                let ink = style.map_or(color, |s| s.color);
                                ui.label_scaled(vec2(x, y), word, font, ink, factor);
                                if style.is_some_and(|r| r.underline) {
                                    ui.rect(
                                        vec2(x, y + factor * 2.),
                                        vec2(font.width(word) * factor, ui.pixel_size().max(1.)),
                                        ink,
                                        1.,
                                    );
                                }
                                x += font.width(chunk) * factor
                                    + if word.is_empty() { 0. } else { gap };
                            }
                        } else if n.s.horizontal == Align::Fill && words > 1 && !n.rtl {
                            let gap = extra / (words - 1) as f32 + font.width(" ") * factor;
                            for word in line.split_whitespace() {
                                ui.label_scaled(vec2(x, y), word, font, color, factor);
                                x += font.width(word) * factor + gap;
                            }
                        } else {
                            ui.label_scaled(vec2(x, y), line, font, color, factor);
                        }
                        y += height;
                    }
                }
                _ => {}
            }
            if focus {
                focus_rect.stroke(ui, skin.accent, line * 2.);
            }
        }
        ui.reset_clip();
    }
    /// Read after layout. Entries use clipped screen rectangles and full logical labels.
    pub fn semantics(&self) -> serde_json::Value {
        let entries = self.order.iter().filter_map(|&i| {
            let n = &self.nodes[i];
            if !n.visible || n.clip.size.min_element() <= 0. { return None; }
            let role = match n.s.kind {
                Kind::Meter if n.s.step.is_some() => "slider",
                Kind::Meter => "meter",
                Kind::Label | Kind::KeyCap => "text",
                Kind::Button if n.s.checked.is_some() => "checkbox",
                Kind::Button => "button",
                Kind::Icon => "image",
                Kind::Tabs => "tabs",
                Kind::Scroll => "scroll",
                _ => return None,
            };
            let name = n.s.accessible_name.as_deref().unwrap_or(&n.s.text);
            let mut entry = serde_json::json!({
                "path":n.path, "role":role, "name":name, "enabled":n.enabled,
                "focused":self.focus==Some(i), "bounds":[n.clip.at,n.clip.size], "shortcut":n.s.key_cap
            });
            if n.s.live {
                entry["live"] = true.into();
            }
            if let Some(checked) = n.s.checked {
                entry["checked"] = checked.into();
            }
            if n.s.kind == Kind::Meter {
                entry["value"] = n.s.value.clamp(0., n.s.cap).into();
                entry["cap"] = n.s.cap.into();
                if let Some(step) = n.s.step { entry["step"] = step.into(); }
            }
            if n.s.kind == Kind::Tabs {
                let width = n.rect.size.x / n.children.len() as f32;
                let tabs: Vec<_> = n.children.iter().enumerate().filter_map(|(index,&j)| {
                    let child = &self.nodes[j];
                    let slot = if n.rtl { n.children.len() - 1 - index } else { index };
                    let at = n.rect.at + Vec2::X * slot as f32 * width;
                    let r = geometry::intersect(n.clip, Rect { at, size: vec2(width,n.tab_height()) });
                    if r.size.min_element() <= 0. { return None; }
                    Some(serde_json::json!({
                        "name":child.s.tab_title.as_ref().unwrap_or(&child.s.id),
                        "path":child.path, "index":index, "selected":index==n.s.tab, "bounds":[r.at,r.size]
                    }))
                }).collect();
                entry["tabs"] = tabs.into();
            }
            Some(entry)
        }).collect::<Vec<_>>();
        serde_json::json!({"version":1,"nodes":entries,"modal":self.modal.map(|i|&self.nodes[i].path)})
    }
    /// Stable, human-readable state for replay assertions and inspection.
    pub fn inspect(&self) -> serde_json::Value {
        serde_json::json!({"focus":self.focused(),"nodes":self.order.iter().map(|&i|{
            let n=&self.nodes[i];
            serde_json::json!({"id":n.s.id,"path":n.path,"at":n.rect.at,"size":n.rect.size,"clip":[n.clip.at,n.clip.size],
                "enabled":n.enabled,"minimum":n.minimum,"text":n.s.text,"scale":n.scale,"text_color":n.text_override.unwrap_or(n.skin.text),"scroll":n.scroll})
        }).collect::<Vec<_>>()})
    }
}
