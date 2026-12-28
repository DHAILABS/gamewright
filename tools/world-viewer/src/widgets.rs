//! Resolution independent controls for a world overlay. Bounds double as hit targets.
//! Palettes, fonts and intent types belong to the game.
mod layout;
pub mod field;
pub mod scene;
pub use layout::{Anchor, Anchors, Dock, Layout, Movable, Place};
use crate::{
    font::{BODY, Type},
    overlay::Overlay,
};
use glam::{Vec2, vec2};
pub type Color = [f32; 3];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub at: Vec2,
    pub size: Vec2,
}
impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self {
            at: vec2(x, y),
            size: vec2(w, h),
        }
    }
    pub fn inset(self, margin: f32) -> Self {
        Self {
            at: self.at + Vec2::splat(margin),
            size: (self.size - Vec2::splat(2. * margin)).max(Vec2::ZERO),
        }
    }
    pub fn contains(self, p: Vec2) -> bool {
        p.cmpge(self.at).all() && p.cmplt(self.at + self.size).all()
    }
    pub fn center(self) -> Vec2 {
        self.at + self.size * 0.5
    }
    pub fn paint(self, ui: &mut Overlay, c: Color, opacity: f32) {
        ui.rect(self.at, self.size, c, opacity)
    }
    pub fn stroke(self, ui: &mut Overlay, c: Color, w: f32) {
        self.stroke_alpha(ui, c, w, 1.);
    }
    fn stroke_alpha(self, ui: &mut Overlay, c: Color, w: f32, alpha: f32) {
        if alpha <= 0. {
            return;
        }
        let a = self.at;
        let b = a + self.size;
        for x in [a.x, b.x - w] {
            ui.rect(vec2(x, a.y), vec2(w, self.size.y), c, alpha)
        }
        // Avoid double blending the corners of translucent rails.
        let inset = if alpha < 1. { w } else { 0. };
        for y in [a.y, b.y - w] {
            ui.rect(vec2(a.x + inset, y), vec2((self.size.x - 2. * inset).max(0.), w), c, alpha)
        }
    }
}
#[derive(Clone, Copy)]
pub struct Control<A> {
    pub bounds: Rect,
    pub action: A,
}
impl<A: Copy> Control<A> {
    pub fn hit(items: &[Self], p: Vec2) -> Option<A> {
        items
            .iter()
            .rev()
            .find(|c| c.bounds.contains(p))
            .map(|c| c.action)
    }
}
#[derive(Clone, Copy)]
pub struct Theme {
    pub surface: Color,
    pub raised: Color,
    pub border: Color,
    pub accent: Color,
    pub text: Color,
    pub muted: Color,
    pub positive: Color,
    pub heading: &'static Type,
    pub small: &'static Type,
}
/// A game's shared window treatment. All ordinary Theme controls remain
/// available through Deref. Custom split panes can reapply the same trim
/// after painting their contents. Plain themes retain their original style.
pub struct PanelTheme {
    pub theme: Theme,
    pub rim: Color,
    pub highlight: Color,
    pub corner: f32,
}
impl std::ops::Deref for PanelTheme {
    type Target = Theme;
    fn deref(&self) -> &Self::Target { &self.theme }
}
impl PanelTheme {
    /// Rounded panel control with a one-unit rim. Keep hit boxes rectangular.
    pub fn control(&self,ui:&mut Overlay,b:Rect,fill:Color,rim:Color){
        let w=b.size.x;
        let h=b.size.y;
        if w<6. || h<6. {return;}
        // Inset the end rows to approximate a three-pixel corner.
        for (d,c) in [(0.,rim),(1.,fill)] {
            let at=b.at+Vec2::splat(d);
            let s=b.size-Vec2::splat(2.*d);
            let inset=2.-d;
            ui.rect(at+vec2(inset,0.),vec2(s.x-2.*inset,s.y),c,1.);
            ui.rect(at+vec2(0.,inset),vec2(s.x,s.y-2.*inset),c,1.);
            if d==0. {ui.rect(at+Vec2::ONE,s-Vec2::splat(2.),c,1.);}
        }
    }
    /// Draw a raised action using the caller's palette and the panel's control corners.
    pub fn raised_action(&self, ui: &mut Overlay, b: Rect, edge: Color, inset: Color, top: Color, bottom: Color) {
        if b.size.x <= 6. || b.size.y <= 6. {
            return;
        }
        self.control(ui, b, top, edge);
        b.inset(1.).shade(ui, top, bottom);
        b.inset(1.).stroke_alpha(ui, inset, 2., 0.33);
    }
    pub fn keycap(&self,ui:&mut Overlay,b:Rect,word:&str,font:&'static Type){
        let dark=self.surface.map(|v|v*0.55);
        self.control(ui,b,dark,self.border);
        ui.rect(b.at+vec2(1.,b.size.y-2.),vec2(b.size.x-2.,1.),self.border,1.);
        let s=font.fit(word,b.size.x-3.);
        ui.label(b.center()+vec2(-font.width(&s)*0.5,3.5),&s,font,self.muted);
    }
    pub fn selection(&self,ui:&mut Overlay,b:Rect){
        let a=[self.rim[0],self.rim[1],self.rim[2],0.21];
        let z=[a[0],a[1],a[2],0.07];
        ui.gradient(b.at,b.size,[a,z,z,a]);
        ui.rect(b.at,vec2(3.,b.size.y),self.accent,1.);
    }
    pub fn heading_rule(&self,ui:&mut Overlay,at:Vec2,width:f32){
        let [r,g,b]=self.rim;
        let (a,z)=([r,g,b,0.63],[r,g,b,0.]);
        ui.gradient(at,vec2(width,1.),[a,z,z,a]);
    }
    pub fn trim(&self, ui: &mut Overlay, bounds: Rect) {
        let edge = bounds.inset(-4.);
        let a=edge.at;
        let b=edge.at+edge.size;
        for (from,to) in [(a,vec2(b.x,a.y)),(vec2(b.x,a.y),b),(b,vec2(a.x,b.y)),(vec2(a.x,b.y),a)] {
            ui.line(from,to,1.,self.rim,0.34);
        }
        bounds.stroke(ui,self.rim,1.);
        for c in [bounds.at, bounds.at+vec2(bounds.size.x,0.)] {
            ui.diamond(c,self.corner,self.accent);
            ui.diamond(c,(self.corner-1.4).max(0.),self.rim.map(|v| v*0.41));
        }
    }
    pub fn panel(&self,ui:&mut Overlay,bounds:Rect) {
        for (d,a) in [(8.,0.09),(4.,0.18),(1.,0.3)] {
            bounds.inset(-d).paint(ui,[0.;3],a)
        }
        bounds.shade(ui,self.highlight,self.surface);
        self.trim(ui,bounds);
    }
    pub fn frame(&self,ui:&mut Overlay,bounds:Rect) { self.panel(ui,bounds) }
}
impl Theme {
    pub fn panel(&self, ui: &mut Overlay, b: Rect) {
        for (d, a) in [(6., 0.12), (3., 0.25), (1., 0.45)] {
            b.inset(-d).paint(ui, [0.; 3], a)
        }
        b.paint(ui, self.surface, 0.97);
        b.stroke(ui, self.border, 1.);
        for x in [b.at.x, b.at.x + b.size.x] {
            for y in [b.at.y, b.at.y + b.size.y] {
                ui.diamond(vec2(x, y), 3., self.accent);
            }
        }
    }
    pub(crate) fn key_cap(&self, ui: &mut Overlay, b: Rect, text: &str, active: bool) {
        b.paint(ui, if active { self.accent } else { self.raised }, 1.);
        b.stroke(ui, if active { self.accent } else { self.border }, 1.);
        self.center(
            ui,
            b.center() + Vec2::Y * 4.,
            text,
            self.small,
            if active { self.surface } else { self.text },
        );
    }
    pub fn key(&self, ui: &mut Overlay, b: Rect, text: &str, active: bool) {
        if let Some(style) = ui.buttons {
            style.button(ui, b, text, self.small, State::from_hover(active, ui.pressed));
            return;
        }
        self.key_cap(ui, b, text, active);
    }
    pub fn tab(
        &self,
        ui: &mut Overlay,
        b: Rect,
        key: &str,
        title: &str,
        selected: bool,
        hovered: bool,
    ) {
        if let Some(style) = ui.buttons {
            let state = if hovered && ui.pressed {
                State::Pressed
            } else if selected || hovered {
                State::Hover
            } else {
                State::Normal
            };
            let shift = if state == State::Pressed { 1. } else { 0. };
            style.draw(ui, b, state);
            let x = (b.center().x - (BODY.width(title) + 32.) * 0.5).round();
            self.key_cap(
                ui,
                Rect::new(x, b.center().y - 10. + shift, 21., 20.),
                key,
                selected,
            );
            ui.text(
                vec2(x + 32., b.center().y + 5. + shift),
                title,
                style.face(state).text,
            );
            if selected {
                ui.rect(
                    b.at + Vec2::Y * (b.size.y - 2.),
                    vec2(b.size.x, 2.),
                    self.accent,
                    1.,
                );
                ui.diamond(
                    b.center() + Vec2::Y * (b.size.y * 0.5 - 1.),
                    4.,
                    self.accent,
                );
            }
            return;
        }
        b.paint(
            ui,
            if selected || hovered {
                self.raised
            } else {
                self.surface
            },
            1.,
        );
        let c = if selected || hovered {
            self.accent
        } else {
            self.muted
        };
        let x = (b.center().x - (BODY.width(title) + 32.) * 0.5).round();
        self.key(
            ui,
            Rect::new(x, b.center().y - 10., 21., 20.),
            key,
            selected,
        );
        ui.text(vec2(x + 32., b.center().y + 5.), title, c);
        if selected {
            ui.rect(
                b.at + Vec2::Y * (b.size.y - 2.),
                vec2(b.size.x, 2.),
                self.accent,
                1.,
            );
            ui.diamond(
                b.center() + Vec2::Y * (b.size.y * 0.5 - 1.),
                4.,
                self.accent,
            )
        }
    }
    pub fn center(&self, ui: &mut Overlay, p: Vec2, text: &str, font: &'static Type, color: Color) {
        ui.label(p - Vec2::X * ui.text_width(font, text) * 0.5, text, font, color)
    }
    pub fn right(&self, ui: &mut Overlay, p: Vec2, text: &str, font: &'static Type, color: Color) {
        ui.label(p - Vec2::X * ui.text_width(font, text), text, font, color)
    }
    pub fn meter(&self, ui: &mut Overlay, b: Rect, value: f32, max: f32, c: Color) {
        b.paint(ui, [0.002, 0.006, 0.007], 1.);
        b.stroke(ui, self.border, 1.);
        let f = if max > 0. && value.is_finite() {
            (value / max).clamp(0., 1.)
        } else {
            0.
        };
        let inner = b.inset(2.);
        if f > 0. {
            ui.rect(inner.at, inner.size * vec2(f, 1.), c, 1.);
        }
    }
    pub fn rule(&self, ui: &mut Overlay, p: Vec2, width: f32) {
        ui.rect(p, vec2(width, 1.), self.border, 1.);
        let mid = p + Vec2::X * width * 0.5;
        ui.diamond(mid, 5., self.surface);
        ui.diamond(mid, 3., self.accent);
    }
}
#[test]
fn controls_share_edges_and_respect_paint_order() {
    let c = [
        Control {
            bounds: Rect::new(0., 0., 10., 10.),
            action: 1,
        },
        Control {
            bounds: Rect::new(10., 0., 10., 10.),
            action: 2,
        },
        Control {
            bounds: Rect::new(12., 2., 2., 2.),
            action: 3,
        },
    ];
    assert_eq!(Control::hit(&c, vec2(10., 8.)), Some(2));
    assert_eq!(Control::hit(&c, vec2(12., 3.)), Some(3));
    assert_eq!(Control::hit(&c, vec2(20., 9.)), None);
}

/// One texture for several illustrations with unrelated aspect ratios.
pub struct ArtBook {
    pub pixels: image::RgbaImage,
    regions: Vec<Rect>,
}
impl ArtBook {
    pub fn new(images: &[image::RgbaImage]) -> Self {
        let width = images
            .iter()
            .map(|i| i.width())
            .max()
            .expect("need at least one illustration");
        let height = images.iter().map(|i| i.height()).sum();
        let mut pixels = image::RgbaImage::new(width, height);
        let mut y = 0;
        let mut regions = vec![];
        for img in images {
            image::imageops::replace(&mut pixels, img, 0, y);
            regions.push(Rect::new(
                0.,
                y as f32,
                img.width() as f32,
                img.height() as f32,
            ));
            y += i64::from(img.height());
        }
        Self { pixels, regions }
    }
    /// Full illustration bounds in atlas pixels, before sampler insets.
    pub fn region(&self, index: usize) -> Option<Rect> {
        self.regions.get(index).copied()
    }
    /// A scene frame with the same crop as `cover` for this destination size.
    pub fn cover_image(&self, index: usize, dst: Vec2, focus: Vec2) -> Option<Image> {
        let src = self.region(index)?;
        if !dst.is_finite()
            || dst.min_element() <= 0.
            || !focus.is_finite()
            || src.size.min_element() <= 0.
        {
            return None;
        }
        let size = dst * (src.size / dst).min_element();
        let at = src.at + (src.size - size) * focus.clamp(Vec2::ZERO, Vec2::ONE);
        let dim = vec2(self.pixels.width() as f32, self.pixels.height() as f32);
        let p = (at + Vec2::splat(0.5)) / dim;
        let wh = (size - Vec2::ONE) / dim;
        Some(Image {
            uv: [p.x, p.y, wh.x, wh.y],
            slice: [0.; 2],
            margin: 0.,
        })
    }
    pub fn cover(&self, ui: &mut Overlay, index: usize, dst: Rect, focus: Vec2) {
        if let Some(image) = self.cover_image(index, dst.size, focus) {
            ui.banner(dst.at, dst.size, image.uv);
        }
    }
}
impl Theme {
    pub fn prompt(&self, ui: &mut Overlay, rect: Rect, key: &str, name: &str, hover: bool) {
        if let Some(style) = ui.buttons {
            let state = State::from_hover(hover, ui.pressed);
            let shift = if state == State::Pressed { 1. } else { 0. };
            style.draw(ui, rect, state);
            let w = ui.text_width(self.small, key) + 14.;
            self.key_cap(
                ui,
                Rect::new(rect.at.x + 5., rect.center().y - 10. + shift, w, 20.),
                key,
                hover,
            );
            ui.label(
                vec2(rect.at.x + w + 12., rect.center().y + 4. + shift),
                name,
                self.small,
                style.face(state).text,
            );
            return;
        }
        if hover {
            rect.paint(ui, self.raised, 1.)
        }
        let w = ui.text_width(self.small, key) + 14.;
        self.key(
            ui,
            Rect::new(rect.at.x + 5., rect.center().y - 10., w, 20.),
            key,
            hover,
        );
        ui.label(
            vec2(rect.at.x + w + 12., rect.center().y + 4.),
            name,
            self.small,
            if hover { self.accent } else { self.text },
        )
    }
}

impl Rect {
    pub fn shade(self, ui: &mut Overlay, top: Color, bottom: Color) {
        let a = [top[0], top[1], top[2], 1.];
        let b = [bottom[0], bottom[1], bottom[2], 1.];
        ui.gradient(self.at, self.size, [a, a, b, b])
    }
    /// Highlight and lower lip for a raised control, reversed for an inset.
    pub fn bevel(self, ui: &mut Overlay, light: Color, dark: Color) {
        let end = self.at + self.size;
        let tr = vec2(end.x, self.at.y);
        let bl = vec2(self.at.x, end.y);
        ui.line(self.at, tr, 1., light, 1.);
        ui.line(self.at, bl, 1., light, 1.);
        ui.line(bl, end, 1.5, dark, 1.);
        ui.line(tr, end, 1.5, dark, 1.);
    }
}
impl Theme {
    /// Double rail with inset corners for themed strategy panels.
    pub fn frame(&self, ui: &mut Overlay, r: Rect) {
        let black = [0.001, 0.002, 0.003];
        self.panel(ui, r);
        r.shade(ui, self.raised, self.surface);
        r.inset(-1.).stroke(ui, black, 2.);
        r.stroke(ui, self.border, 2.);
        r.inset(1.).bevel(ui, self.accent, black);
        r.inset(4.).stroke(ui, self.border, 1.);
        for x in [-1., 1.] {
            for y in [-1., 1.] {
                let d = vec2(x, y);
                let p = r.center() - d * (r.size / 2. - Vec2::splat(4.));
                let a = vec2(x, 0.);
                let b = vec2(0., y);
                ui.line(p + 13. * a, p + 13. * b, 2., self.border, 1.);
                ui.line(p + 10. * a, p + 10. * b, 1., self.accent, 1.);
                ui.diamond(p, 5., self.border);
                ui.diamond(p, 3., self.accent);
                ui.diamond(p, 1.5, self.surface);
            }
        }
    }
}

impl Theme {
    /// Draw last, on the side of the pointer with room for a readable caption.
    pub fn tooltip(&self, ui: &mut Overlay, cursor: Vec2, title: &str, detail: &str) {
        self.tooltip_around(
            ui,
            cursor,
            Rect {
                at: cursor,
                size: Vec2::ZERO,
            },
            title,
            detail,
        );
    }
    /// Keep the entire control readable while its tooltip is visible.
    pub fn tooltip_around(
        &self,
        ui: &mut Overlay,
        cursor: Vec2,
        control: Rect,
        title: &str,
        detail: &str,
    ) {
        let view = ui.layout().size;
        let scale = ui.text_height(self.small) / self.small.height().max(f32::EPSILON);
        let pad = 14. * scale;
        let max_line = (292. * scale).min((view.x - 2. * pad - 16.).max(116. * scale));
        let lines = self.small.wrap(detail, max_line / scale);
        let width = lines
            .iter()
            .map(|s| ui.text_width(self.small, s))
            .fold(ui.text_width(self.small, title), f32::max)
            .clamp(116. * scale, max_line)
            + 2. * pad;
        let step = 20. * scale;
        let height = 40. * scale + lines.len() as f32 * step;
        // Keep the pointer as the horizontal reference and clear the full control vertically.
        let reference = Rect::new(cursor.x, control.at.y, 0., control.size.y);
        let above = cursor.y > view.y * (435. / 630.)
            || (control.at.y + control.size.y + 14. + height > view.y - 8.
                && control.at.y >= height + 27.);
        let dock = if above {
            Dock::new(Anchor::TopLeft, Anchor::BottomLeft, vec2(16., -19.))
        } else {
            Dock::new(Anchor::BottomLeft, Anchor::TopLeft, vec2(16., 14.))
        };
        let mut rect = dock.rect(ui.layout(), reference, vec2(width, height));
        rect.at = rect.at.min(view - rect.size - Vec2::splat(8.)).max(Vec2::splat(8.));
        self.panel(ui, rect);
        rect.inset(2.).bevel(ui, self.border, self.surface);
        ui.label(
            rect.at + vec2(pad, 24. * scale),
            &self.small.fit(title, max_line / scale),
            self.small,
            self.accent,
        );
        for (i, line) in lines.iter().enumerate() {
            ui.label(
                rect.at + vec2(pad, 45. * scale + step * i as f32),
                line,
                self.small,
                self.text,
            );
        }
    }
}

pub(crate) fn cuts(r: Rect, m: f32) -> [Vec2; 4] {
    let m = m.clamp(0., r.size.min_element() / 2.);
    [r.at, r.at + m, r.at + r.size - m, r.at + r.size]
}

pub(crate) fn nine_slice_grid(ui: &mut Overlay, a: [Vec2; 4], dst: Rect, margin: f32) {
    let b = cuts(dst, margin);
    for y in 0..3 {
        for x in 0..3 {
            let point = |v: &[Vec2; 4], i: usize| vec2(v[x + i].x, v[y + i].y);
            let at = point(&b, 0);
            let uv = point(&a, 0);
            let size = point(&a, 1) - uv;
            ui.banner(at, point(&b, 1) - at, [uv.x, uv.y, size.x, size.y]);
        }
    }
}

impl ArtBook {
    /// A nine-slice button picture from one illustration in this book.
    pub fn image(&self, index: usize, slice: f32, margin: f32) -> Image {
        let src = self.regions[index].inset(0.5);
        let px = vec2(self.pixels.width() as f32, self.pixels.height() as f32);
        let m = slice.clamp(0., src.size.min_element() / 2.);
        let at = src.at / px;
        let size = src.size / px;
        let s = Vec2::splat(m) / px;
        Image {
            uv: [at.x, at.y, size.x, size.y],
            slice: [s.x, s.y],
            margin,
        }
    }
    /// Stretch a frame while preserving its corners and edge widths.
    pub fn nine_slice(&self, ui: &mut Overlay, index: usize, dst: Rect, slice: f32, margin: f32) {
        let src = self.regions[index];
        let px = vec2(self.pixels.width() as f32, self.pixels.height() as f32);
        let a = cuts(src.inset(0.5), slice).map(|p| p / px);
        nine_slice_grid(ui, a, dst, margin);
    }
}

impl Theme {
    /// Affirmative action on a world-space annotation.
    pub fn check_button(&self, ui: &mut Overlay, b: Rect, hover: bool) {
        if let Some(style) = ui.buttons {
            let state = State::from_hover(hover, ui.pressed);
            let shift = if state == State::Pressed { 1. } else { 0. };
            style.draw(ui, b, state);
            let c = b.center() + Vec2::Y * shift;
            let p = |x, y| c + b.size * vec2(x, y);
            let mark = style.face(state).text;
            for (a, z) in [
                (p(-0.23, 0.), p(-0.07, 0.17)),
                (p(-0.10, 0.17), p(0.24, -0.19)),
            ] {
                ui.line(a, z, 4., mark, 1.);
            }
            return;
        }
        b.inset(-3.).paint(ui, [0.002, 0.01, 0.006], 0.82);
        b.paint(
            ui,
            if hover {
                [0.025, 0.48, 0.15]
            } else {
                [0.01, 0.21, 0.065]
            },
            1.,
        );
        b.bevel(ui, self.positive, [0.004, 0.045, 0.025]);
        b.inset(3.).stroke(ui, self.positive, 1.);
        let c = b.center();
        let p = |x, y| c + b.size * vec2(x, y);
        for (a, z) in [
            (p(-0.23, 0.), p(-0.07, 0.17)),
            (p(-0.10, 0.17), p(0.24, -0.19)),
        ] {
            ui.line(a, z, 4., [1.; 3], 1.);
        }
    }
}

pub mod button;
pub use button::{Buttons, Face, Image, State};
pub mod collection;
pub mod confirmation;
pub mod guide;
pub mod stats;

#[cfg(test)]
mod default_vertex_baseline {
    use super::*;
    use crate::{
        action_strip::{Slot, Strip},
        font::FONT,
    };
    use glam::Mat4;
    use std::sync::LazyLock;

    static HEADING: LazyLock<Type> = LazyLock::new(|| Type::new(FONT, 26.));
    static SMALL: LazyLock<Type> = LazyLock::new(|| Type::new(FONT, 15.));

    fn theme() -> Theme {
        Theme {
            surface: [0.02, 0.03, 0.05],
            raised: [0.06, 0.08, 0.12],
            border: [0.18, 0.22, 0.28],
            accent: [0.92, 0.72, 0.28],
            text: [0.91, 0.89, 0.84],
            muted: [0.42, 0.46, 0.52],
            positive: [0.22, 0.78, 0.42],
            heading: &HEADING,
            small: &SMALL,
        }
    }

    fn record(pressed: bool, paint: impl FnOnce(&mut Overlay, &Theme)) -> (usize, u64) {
        let mut ui = Overlay::new(Mat4::IDENTITY);
        ui.pressed = pressed;
        let t = theme();
        paint(&mut ui, &t);
        let bytes: &[u8] = bytemuck::cast_slice(&ui.vertices);
        let mut h = 0xcbf29ce484222325u64;
        for &b in bytes {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x100000001b3);
        }
        (ui.vertices.len(), h)
    }

    #[test]
    fn default_controls_emit_unchanged_overlay_vertices() {
        let slots = [
            Slot {
                action: 0u8,
                key: "1",
                title: "Strike",
                hint: "Close blow",
                available_at: 0,
                enabled: true,
            },
            Slot {
                action: 1,
                key: "2",
                title: "Ward",
                hint: "Hold shield",
                available_at: 250,
                enabled: true,
            },
            Slot {
                action: 2,
                key: "3",
                title: "Leap",
                hint: "Out of reach",
                available_at: 0,
                enabled: false,
            },
        ];
        let strip = Strip {
            bounds: Rect::new(200., 540., 360., 48.),
            slots: &slots,
            now: 100,
        };
        let dialog = confirmation::Dialog {
            bounds: Rect::new(294., 220., 420., 180.),
        };
        let [cancel, accept] = dialog.buttons();
        let guide = guide::Guide {
            title: "Controls",
            language: "English",
            close: "Close",
            footer: "Press F1 at any time",
            groups: [
                guide::Group {
                    title: "Movement",
                    rows: vec![("WASD", "Walk"), ("Space", "Jump")],
                },
                guide::Group {
                    title: "Panels",
                    rows: vec![("Tab", "Next"), ("Esc", "Back")],
                },
            ],
        };
        let rows = collection::Rows {
            first: Rect::new(80., 120., 260., 32.),
            gap: 4.,
        };
        let mut table = stats::Table::<4>::default();
        table.update(vec![
            stats::Stat::new("a", "Strength", 14, ""),
            stats::Stat::new("b", "Craft", 9, "").progress(5, Some(10)),
            stats::Stat::new("c", "Lore", 11, ""),
        ]);
        let book = ArtBook::new(&[image::RgbaImage::from_pixel(
            32,
            24,
            image::Rgba([200, 150, 80, 255]),
        )]);

        for pressed in [false, true] {
            let cases = [
                (
                    "key_inactive",
                    record(pressed, |ui, t| {
                        t.key(ui, Rect::new(40., 40., 80., 28.), "Esc", false)
                    }),
                    (48, 0xf4531aaf19f3c390),
                ),
                (
                    "key_active",
                    record(pressed, |ui, t| {
                        t.key(ui, Rect::new(40., 40., 80., 28.), "Esc", true)
                    }),
                    (48, 0xa214e4db708e72c0),
                ),
                (
                    "tab_idle",
                    record(pressed, |ui, t| {
                        t.tab(ui, Rect::new(40., 80., 160., 36.), "1", "Skills", false, false)
                    }),
                    (78, 0x804230c50baf2d45),
                ),
                (
                    "tab_hover",
                    record(pressed, |ui, t| {
                        t.tab(ui, Rect::new(40., 80., 160., 36.), "1", "Skills", false, true)
                    }),
                    (78, 0x7a7a548b45eb9a45),
                ),
                (
                    "tab_selected",
                    record(pressed, |ui, t| {
                        t.tab(ui, Rect::new(40., 80., 160., 36.), "1", "Skills", true, false)
                    }),
                    (90, 0x0174e3af9b3ad863),
                ),
                (
                    "tab_selected_hover",
                    record(pressed, |ui, t| {
                        t.tab(ui, Rect::new(40., 80., 160., 36.), "1", "Skills", true, true)
                    }),
                    (90, 0x0174e3af9b3ad863),
                ),
                (
                    "prompt_idle",
                    record(pressed, |ui, t| {
                        t.prompt(ui, Rect::new(40., 130., 150., 32.), "Enter", "Confirm", false)
                    }),
                    (102, 0xb6dd4a1724dba54f),
                ),
                (
                    "prompt_hover",
                    record(pressed, |ui, t| {
                        t.prompt(ui, Rect::new(40., 130., 150., 32.), "Enter", "Confirm", true)
                    }),
                    (108, 0x111330af11801f1a),
                ),
                (
                    "check_idle",
                    record(pressed, |ui, t| {
                        t.check_button(ui, Rect::new(40., 180., 40., 40.), false)
                    }),
                    (72, 0x606881e8719b51cc),
                ),
                (
                    "check_hover",
                    record(pressed, |ui, t| {
                        t.check_button(ui, Rect::new(40., 180., 40., 40.), true)
                    }),
                    (72, 0x9d3cf0f45c31bc7c),
                ),
                (
                    "strip_idle",
                    record(pressed, |ui, t| strip.draw(ui, t, None)),
                    (216, 0x4ba32bceba9a06a6),
                ),
                (
                    "strip_hover_ready",
                    record(pressed, |ui, t| {
                        strip.draw(ui, t, Some(strip.bounds_of(0).unwrap().center()))
                    }),
                    (402, 0x9c48de1131cfcd35),
                ),
                (
                    "strip_hover_cooling",
                    record(pressed, |ui, t| {
                        strip.draw(ui, t, Some(strip.bounds_of(1).unwrap().center()))
                    }),
                    (396, 0xf5b27f1272834373),
                ),
                (
                    "strip_hover_disabled",
                    record(pressed, |ui, t| {
                        strip.draw(ui, t, Some(strip.bounds_of(2).unwrap().center()))
                    }),
                    (396, 0x01b50c38dc44b1bf),
                ),
                (
                    "dialog_idle",
                    record(pressed, |ui, t| {
                        dialog.draw(ui, t, None, "Leave?", "Unsaved work", ["No", "Yes"])
                    }),
                    (486, 0x625f58efa6713b64),
                ),
                (
                    "dialog_hover_cancel",
                    record(pressed, |ui, t| {
                        dialog.draw(
                            ui,
                            t,
                            Some(cancel.center()),
                            "Leave?",
                            "Unsaved work",
                            ["No", "Yes"],
                        )
                    }),
                    (486, 0xe5b3da742c24d118),
                ),
                (
                    "dialog_hover_accept",
                    record(pressed, |ui, t| {
                        dialog.draw(
                            ui,
                            t,
                            Some(accept.center()),
                            "Leave?",
                            "Unsaved work",
                            ["No", "Yes"],
                        )
                    }),
                    (486, 0x9405374db72825f0),
                ),
                (
                    "guide_idle",
                    record(pressed, |ui, t| guide.draw(ui, t, 0, None)),
                    (894, 0xf6bb221ccc582cf8),
                ),
                (
                    "guide_hover_language",
                    record(pressed, |ui, t| guide.draw(ui, t, 0, Some(vec2(650., 126.)))),
                    (900, 0x48d7ada479a8ee1a),
                ),
                (
                    "guide_hover_close",
                    record(pressed, |ui, t| guide.draw(ui, t, 0, Some(vec2(820., 126.)))),
                    (900, 0xb56ab1b7e191bfc9),
                ),
                (
                    "stats_idle",
                    record(pressed, |ui, t| table.draw(ui, t, rows, None)),
                    (168, 0xbaae8afe9f869e3b),
                ),
                (
                    "stats_hover_selected",
                    record(pressed, |ui, t| table.draw(ui, t, rows, Some(rows.bounds(0).center()))),
                    (168, 0xbaae8afe9f869e3b),
                ),
                (
                    "stats_hover_unselected",
                    record(pressed, |ui, t| table.draw(ui, t, rows, Some(rows.bounds(1).center()))),
                    (168, 0x8fe05d48545322d3),
                ),
                (
                    "art_nine_slice",
                    record(pressed, |ui, _| {
                        book.nine_slice(ui, 0, Rect::new(40., 240., 160., 48.), 8., 8.)
                    }),
                    (54, 0x354da6954f8f096e),
                ),
            ];
            for (name, got, expected) in cases {
                assert_eq!(got, expected, "{name} changed at pressed={pressed}");
            }
        }
    }
}
