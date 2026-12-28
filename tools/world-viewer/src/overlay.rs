//! Screen-space primitives with projection for labels anchored to the world.
mod panel;
mod text;
pub use text::{Align, Anchor, TextLayout, TextLine, TextStyle, Wrap};
use crate::{
    font::{BODY, Glyph, Type},
    renderer::SIZE,
};
use glam::{Mat4, Vec2, Vec3};
/// Linear light, red green blue.
pub type Color = [f32; 3];
/// The colour a frame stores as this sRGB hex value, such as `0xF2C14E`.
pub fn srgb(hex: u32) -> Color {
    [16, 8, 0].map(|shift| {
        let c = ((hex >> shift) & 0xff) as f32 / 255.;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    })
}
/// The same of an sRGB colour in bytes. Its opacity is left out.
pub fn linear([r, g, b, _]: [u8; 4]) -> Color {
    srgb(u32::from_be_bytes([0, r, g, b]))
}
use crate::widgets::Layout;
pub(crate) const UV: [[f32; 2]; 6] = [[0., 0.], [1., 0.], [1., 1.], [0., 0.], [1., 1.], [0., 1.]];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ArtGrid {
    pub cols: u32,
    pub rows: u32,
    pub width: u32,
    pub height: u32,
}
impl Default for ArtGrid {
    fn default() -> Self {
        Self {
            cols: 1,
            rows: 1,
            width: 1,
            height: 1,
        }
    }
}
impl ArtGrid {
    pub fn tiled(self) -> bool {
        self.cols > 1 || self.rows > 1
    }
    pub fn map_uv(self, index: u32, uv: Vec2) -> Vec2 {
        if !self.tiled() {
            return uv;
        }
        let per = self.cols * self.rows;
        let within = index % per;
        let col = (within % self.cols) as f32;
        let row = (within / self.cols) as f32;
        Vec2::new(
            (col + uv.x) / self.cols as f32,
            (row + uv.y) / self.rows as f32,
        )
    }
}

pub struct Overlay {
    pub access: crate::accessibility::Preferences,
    pub buttons: Option<crate::widgets::Buttons>,
    pub pressed: bool,
    pub(crate) art: ArtGrid,
    pub(crate) glyphs: Vec<(usize, &'static Glyph)>,
    pub(crate) vertices: Vec<[f32; 9]>,
    pub(crate) layout: Layout,
    pub(crate) board_scale: Vec2,
    clips: Vec<(usize, (Vec2, Vec2))>,
    vp: Mat4,
    frame: [u32; 2],
}
/// How much of a frame's overlay was drawn at some moment (`Overlay::drawn`).
pub struct Drawn {
    vertices: usize,
    glyphs: usize,
    clips: Vec<(usize, (Vec2, Vec2))>,
}
/// An icon number holds its layer below this bit and its mark, one more than the mark's layer, above.
const MARK_SHIFT: u32 = 16;
const MARK_MASK: u32 = (1 << MARK_SHIFT) - 1;
impl Overlay {
    /// What is drawn so far, for `take_back`.
    pub fn drawn(&self) -> Drawn {
        Drawn { vertices: self.vertices.len(), glyphs: self.glyphs.len(), clips: self.clips.clone() }
    }
    /// Take back everything drawn since `to`, in the same `in_rect`.
    pub fn take_back(&mut self, to: Drawn) {
        self.vertices.truncate(to.vertices);
        self.glyphs.truncate(to.glyphs);
        self.clips = to.clips;
    }
    pub fn new(vp: Mat4) -> Self {
        Self::scaled(vp, SIZE.width, SIZE.height, 1080. / SIZE.height as f32)
    }
    /// An overlay for a frame of `width` by `height` pixels, as a scene sets one up for its
    /// render target (glyphs rasterised at that frame's density).
    pub fn for_frame(vp: Mat4, width: u32, height: u32) -> Self {
        Self::scaled(vp, width, height, 1.)
    }
    pub fn scaled(vp: Mat4, width: u32, height: u32, scale: f32) -> Self {
        let layout = Layout::new(width, height, scale);
        Self {
            access: Default::default(),
            buttons: None,
            pressed: false,
            art: ArtGrid::default(),
            vertices: vec![],
            glyphs: vec![],
            board_scale: Vec2::ONE,
            clips: vec![],
            layout,
            vp,
            frame: [width.max(1), height.max(1)],
        }
    }
    /// Start a clip range in normalised frame coordinates. Adjacent equal clips batch.
    pub(crate) fn clip(&mut self, lo: Vec2, hi: Vec2) {
        let map = |p: Vec2| (p / self.layout.size - 0.5) * self.board_scale + 0.5;
        let bounds = (map(lo), map(hi));
        self.set_clip(bounds);
    }
    pub(crate) fn reset_clip(&mut self) {
        self.set_clip((Vec2::ZERO, Vec2::ONE));
    }
    /// `clip` inside of the one in force. The old one, for `set_clip`.
    pub(crate) fn clip_within(&mut self, lo: Vec2, hi: Vec2) -> (Vec2, Vec2) {
        let old = self.clips.last().map_or((Vec2::ZERO, Vec2::ONE), |c| c.1);
        self.clip(lo, hi);
        let new = self.clips.last().map_or((Vec2::ZERO, Vec2::ONE), |c| c.1);
        self.set_clip((new.0.max(old.0), new.1.min(old.1)));
        old
    }
    pub(crate) fn set_clip(&mut self, bounds: (Vec2, Vec2)) {
        self.set_clip_at(self.vertices.len(), bounds);
    }
    fn set_clip_at(&mut self, at: usize, bounds: (Vec2, Vec2)) {
        if self.clips.last().is_some_and(|c| c.0 == at) {
            self.clips.pop();
        }
        if self
            .clips
            .last()
            .map(|c| c.1)
            .unwrap_or((Vec2::ZERO, Vec2::ONE))
            != bounds
        {
            self.clips.push((at, bounds));
        }
    }
    pub(crate) fn submit(&self, pass: &mut wgpu::RenderPass, size: wgpu::Extent3d) {
        if self.clips.is_empty() {
            pass.draw(0..self.vertices.len() as u32, 0..1);
            return;
        }
        let dim = Vec2::new(size.width as f32, size.height as f32);
        let mut first = 0;
        let mut bounds = (Vec2::ZERO, Vec2::ONE);
        for &(end, next) in self.clips.iter().chain(std::iter::once(&(
            self.vertices.len(),
            (Vec2::ZERO, Vec2::ONE),
        ))) {
            let lo = (dim * bounds.0).round().clamp(Vec2::ZERO, dim).as_uvec2();
            let hi = (dim * bounds.1).round().clamp(Vec2::ZERO, dim).as_uvec2();
            if end > first && hi.cmpgt(lo).all() {
                pass.set_scissor_rect(lo.x, lo.y, hi.x - lo.x, hi.y - lo.y);
                pass.draw(first as u32..end as u32, 0..1);
            }
            first = end;
            bounds = next;
        }
        pass.set_scissor_rect(0, 0, size.width, size.height);
    }
    /// The HUD vertices emitted so far in this frame.
    pub fn vertices(&self) -> &[[f32; 9]] {
        &self.vertices
    }
    /// The size in pixels of the frame being drawn.
    pub fn frame(&self) -> [u32; 2] {
        self.frame
    }
    /// Set before emitting geometry. Layout and hit testing always use window units.
    pub fn set_scale(&mut self, scale: f32) {
        self.layout = Layout::new(self.frame[0], self.frame[1], scale);
    }
    pub fn layout(&self) -> Layout {
        self.layout
    }
    pub fn pixel_size(&self) -> f32 {
        1. / self.layout.pixels_per_unit
    }
    pub fn pixel(&self, p: Vec2) -> Vec2 {
        self.layout.pixel(p - self.board_offset())
    }
    fn board_offset(&self) -> Vec2 {
        Vec2::new(self.frame[0] as f32, self.frame[1] as f32) * (Vec2::ONE - self.board_scale) * 0.5
    }
    pub fn icon_size(&self, size: f32) -> f32 {
        size.max(20. * self.pixel_size())
    }
    pub fn text_height(&self, font: &Type) -> f32 {
        font.height().max(14. * self.pixel_size())
    }
    pub fn text_width(&self, font: &Type, text: &str) -> f32 {
        font.width(text) * self.text_scale(font)
    }
    pub(crate) fn text_scale(&self, font: &Type) -> f32 {
        self.text_height(font) / font.height().max(f32::EPSILON)
    }
    /// Horizontal world-space clearance guide, drawn over the scene for
    /// inspection. Omit segments whose endpoints are behind the camera.
    pub fn world_ring(
        &mut self,
        center: Vec3,
        radius: f32,
        width: f32,
        color: Color,
        opacity: f32,
    ) {
        if !center.is_finite()
            || !(radius > 0. && radius.is_finite() && width > 0. && width.is_finite())
        {
            return;
        }
        let mut last = self.visible(center + Vec3::X * radius);
        for i in 1..=48 {
            let (z, x) = (std::f32::consts::TAU * i as f32 / 48.).sin_cos();
            let next = self.visible(center + Vec3::new(x, 0., z) * radius);
            if let (Some(a), Some(b)) = (last, next) {
                self.line(a, b, width, color, opacity);
            }
            last = next;
        }
    }
    /// Place points of the world by this projection from here on, for a picture the caller
    /// draws in place of the scene.
    pub fn set_projection(&mut self, vp: Mat4) {
        self.vp = vp;
    }
    pub fn visible(&self, p: Vec3) -> Option<Vec2> {
        let clip = self.vp * p.extend(1.);
        (clip.w > 0.
            && clip.x.abs() < clip.w
            && clip.y.abs() < clip.w
            && (0.0..=clip.w).contains(&clip.z))
        .then(|| self.project(p))
    }
    /// Top of a posed outline in screen coordinates. Compare y/w before
    /// division, projecting only the winning point into the UI.
    pub fn outline_top(&self, points: &[Vec3]) -> Option<f32> {
        let y = self.vp.row(1);
        let w = self.vp.row(3);
        let mut best = None;
        let (mut top, mut depth) = (0., 1.);
        for &p in points {
            let at = p.extend(1.);
            let d = w.dot(at);
            let h = y.dot(at);
            if d > 0.05 && (best.is_none() || h * depth > top * d) {
                best = Some(p);
                (top, depth) = (h, d);
            }
        }
        best.map(|p| self.project(p).y)
    }
    /// Whether `p` lies ahead of the eye, on screen or not: only then does `project` place it.
    pub fn ahead(&self, p: Vec3) -> bool {
        (self.vp * p.extend(1.)).w > 0.05
    }
    /// Near and far points on the picking ray, in the same coordinates as project.
    pub fn unproject_ray(&self, pixel: Vec2) -> (Vec3, Vec3) {
        let ndc = (pixel / (self.layout.size * 0.5) - Vec2::ONE) * Vec2::new(1., -1.);
        let inv = self.vp.inverse();
        (
            inv.project_point3(ndc.extend(0.)),
            inv.project_point3(ndc.extend(1.)),
        )
    }
    pub fn project(&self, p: Vec3) -> Vec2 {
        let ndc = self.vp.project_point3(p);
        (self.layout.size * 0.5) + (self.layout.size * 0.5) * Vec2::new(ndc.x, -ndc.y)
    }
    pub fn quad(&mut self, points: [Vec2; 4], color: Color, alpha: f32) {
        let verts = points.map(|p| {
            let q = p / (self.layout.size * 0.5) - Vec2::ONE;
            [q.x, -q.y, alpha, color[0], color[1], color[2], 0., 0., 0.]
        });
        self.vertices.extend([0, 1, 2, 0, 2, 3].map(|i| verts[i]));
    }
    fn sprite(
        &mut self,
        at: Vec2,
        size: Vec2,
        mode: f32,
        color: Color,
        layer: f32,
        uv_rect: [f32; 4],
    ) {
        for [u, v] in UV {
            let p = (at + size * Vec2::new(u, v)) / (self.layout.size * 0.5) - Vec2::ONE;
            self.vertices.push([
                p.x,
                -p.y,
                mode,
                color[0],
                color[1],
                color[2],
                uv_rect[0] + u * uv_rect[2],
                uv_rect[1] + v * uv_rect[3],
                layer,
            ]);
        }
    }
    pub fn icon(&mut self, at: Vec2, size: Vec2, layer: u32) {
        self.icon_tinted(at, size, layer, [1.; 3], 1.);
    }
    /// The icon `layer` with the icon `mark` small in its lower left corner, as one icon: every place
    /// that draws the one draws both.
    pub fn marked(layer: u32, mark: u32) -> u32 {
        layer & MARK_MASK | (mark + 1) << MARK_SHIFT
    }
    /// Multiply the icon by a linear RGB tint and opacity.
    pub fn icon_tinted(&mut self, at: Vec2, size: Vec2, layer: u32, color: Color, alpha: f32) {
        let alpha = alpha.clamp(0., 1.);
        if !alpha.is_finite() || alpha < 0.001 {
            return;
        }
        let mark = layer >> MARK_SHIFT;
        if mark > 0 {
            self.icon_tinted(at, size, layer & MARK_MASK, color, alpha);
            let small = size * 0.4;
            return self.icon_tinted(at + Vec2::new(0., size.y - small.y), small, mark - 1, color, alpha);
        }
        if !self.art.tiled() {
            return self.sprite(at, size, -alpha, color, layer as f32, [0., 0., 1., 1.]);
        }
        for [u, v] in UV {
            let p = (at + size * Vec2::new(u, v)) / (self.layout.size * 0.5) - Vec2::ONE;
            let uv = self.art.map_uv(layer, Vec2::new(u, v));
            self.vertices.push([
                p.x,
                -p.y,
                -alpha,
                color[0],
                color[1],
                color[2],
                uv.x,
                uv.y,
                layer as f32,
            ]);
        }
    }
    /// Paint an icon inside its convex frame, using the same outline as the rim.
    pub fn clipped_icon(&mut self, at: Vec2, size: Vec2, layer: u32, rim: &[Vec2], alpha: f32) {
        let layer = layer & MARK_MASK;
        for pair in rim[1..].windows(2) {
            for point in [rim[0], pair[0], pair[1]] {
                let uv = self.art.map_uv(layer, (point - at) / size);
                let p = point / (self.layout.size * 0.5) - Vec2::ONE;
                self.vertices.push([p.x, -p.y, -alpha, 1., 1., 1., uv.x, uv.y, layer as f32]);
            }
        }
    }
    /// Render the centre of a portrait in a round frame, on a tiled or array atlas.
    pub fn round_icon(&mut self, center:Vec2, radius:f32, layer:u32, rim:Color) {
        let layer = layer & MARK_MASK;
        let at=|n:usize|Vec2::from_angle(std::f32::consts::TAU*n as f32/32.);
        for n in 0..32 {
            let(a,b)=(at(n),at(n+1));
            let point=|v:Vec2|center+v*radius;
            self.quad([center,point(a),point(b),center], [0.018,0.045,0.054],1.);
            for v in [Vec2::ZERO,a,b]{
                let uv=Vec2::splat(0.5)+v*0.5;
                let uv=if self.art.tiled(){self.art.map_uv(layer,uv)}else{uv};
                let p=point(v)/(self.layout.size*0.5)-Vec2::ONE;
                self.vertices.push([p.x,-p.y,-1.,1.,1.,1.,uv.x,uv.y,layer as f32]);
            }
            self.line(point(a),point(b),1.,rim,1.);
        }
    }
    /// Draw a moving window of the cached overview. UV spans may be negative.
    pub fn overview(&mut self, center: Vec2, size: Vec2, uv_center: Vec2, span: Vec2, cut: f32) {
        self.overview_faded(center, size, uv_center, span, cut, 1.);
    }
    /// The same at `alpha`, over what is drawn already.
    pub fn overview_faded(&mut self, center: Vec2, size: Vec2, uv_center: Vec2, span: Vec2, cut: f32, alpha: f32) {
        for [u, v] in UV {
            let offset = Vec2::new(u - 0.5, v - 0.5);
            let local = offset * size;
            let p = (center + local) / (self.layout.size * 0.5) - Vec2::ONE;
            let uv = uv_center + offset * span;
            self.vertices.push([
                p.x,
                -p.y,
                -4.,
                local.x,
                local.y,
                (size.x + size.y) * 0.5 - cut,
                uv.x,
                uv.y,
                1. - alpha,
            ]);
        }
    }
    pub fn banner(&mut self, at: Vec2, size: Vec2, uv: [f32; 4]) {
        self.sprite(at, size, -3., [1.; 3], 0., uv)
    }
    pub fn diamond(&mut self, p: Vec2, r: f32, color: Color) {
        self.quad(
            [
                p - Vec2::X * r,
                p - Vec2::Y * r,
                p + Vec2::X * r,
                p + Vec2::Y * r,
            ],
            color,
            1.,
        );
    }
    pub fn rect(&mut self, p: Vec2, size: Vec2, color: Color, alpha: f32) {
        self.quad(
            [p, p + Vec2::X * size.x, p + size, p + Vec2::Y * size.y],
            color,
            alpha,
        )
    }
    pub fn text(&mut self, p: Vec2, text: &str, color: Color) {
        self.label(p, text, &BODY, color)
    }
    /// Place one line at its left baseline. Use label_top_left for a box corner.
    pub fn label(&mut self, p: Vec2, text: &str, font: &'static Type, color: Color) {
        self.label_scaled(p, text, font, color, self.text_scale(font));
    }
    /// Slant a single line around its baseline when a font has no italic face.
    pub fn oblique(&mut self, p:Vec2, text:&str, font:&'static Type, color:Color) {
        let start=self.vertices.len();
        self.label(p,text,font,color);
        let baseline=1.-2.*p.y/self.layout.size.y;
        for v in &mut self.vertices[start..] {
            v[0] += (v[1]-baseline)*0.2493*self.layout.size.y/self.layout.size.x;
        }
    }
    pub(crate) fn label_scaled(
        &mut self,
        mut p: Vec2,
        text: &str,
        font: &'static Type,
        color: Color,
        factor: f32,
    ) {
        let physical = self.layout.pixels_per_unit;
        p = (p * physical).round() / physical;
        let density = (factor * physical).ceil().clamp(1., 4.) as u32;
        let color = if self.access.contrast && !text.is_empty() {
            let fg = if color.iter().all(|c| *c < 0.08) {
                0.
            } else {
                1.
            };
            let h = font.height() * factor;
            self.rect(
                p - Vec2::new(1., (h * 0.79).ceil()),
                Vec2::new(font.width(text) * factor + 2., h),
                [1. - fg; 3],
                1.,
            );
            [fg; 3]
        } else {
            color
        };
        if let Some(line) = font.shape(text) {
            for glyph in &line.glyphs {
                self.glyph(
                    p + Vec2::new(glyph.x, glyph.y) * factor,
                    font.placed(glyph, density),
                    factor / density as f32,
                    color,
                );
            }
            return;
        }
        for ch in text.chars() {
            let g = font.raster(ch, density);
            self.glyph(p, g, factor / density as f32, color);
            p.x += g.advance * factor;
        }
    }
    /// One line with a dark outline and a soft shadow, readable over the open
    /// world. `spacing` widens the gap between letters.
    pub(crate) fn label_haloed(&mut self, mut p: Vec2, text: &str, font: &'static Type,
        color: Color, dark: Color, factor: f32, spacing: f32) {
        if self.access.contrast {
            return self.label_scaled(p, text, font, color, factor);
        }
        let physical = self.layout.pixels_per_unit;
        p = (p * physical).round() / physical;
        let density = (factor * physical).ceil().clamp(1., 4.) as u32;
        let line = font.shape(text);
        // All shadows first, so that none falls on the letter before it.
        for halo in [true, false] {
            let (pixel, color) = if halo { (factor, dark) } else { (factor / density as f32, color) };
            if let Some(line) = &line {
                for g in &line.glyphs {
                    let raster = if halo { font.placed_halo(g) } else { font.placed(g, density) };
                    self.glyph(p + Vec2::new(g.x, g.y) * factor, raster, pixel, color);
                }
                continue;
            }
            let mut at = p;
            for ch in text.chars() {
                let g = font.raster(ch, density);
                self.glyph(at, if halo { font.halo(ch) } else { g }, pixel, color);
                at.x += g.advance * factor + spacing;
            }
        }
    }
    fn glyph(&mut self, p: Vec2, g: &'static Glyph, pixel: f32, color: Color) {
        let p = self.pixel((self.layout.physical(p) + self.board_offset()).round());
        if !g.pixels.is_empty() {
            self.glyphs.push((self.vertices.len(), g));
            self.sprite(
                p + Vec2::from_array(g.origin) * pixel,
                Vec2::new(g.size[0] as f32, g.size[1] as f32) * pixel,
                -2.,
                color,
                0.,
                [0.; 4],
            );
        }
    }
}

impl Overlay {
    /// Screen-space stroke, in logical pixels regardless of render resolution.
    pub fn line(&mut self, a: Vec2, b: Vec2, width: f32, color: [f32; 3], opacity: f32) {
        let n = (b - a).normalize_or_zero().perp() * width * 0.5;
        self.quad([a - n, b - n, b + n, a + n], color, opacity);
    }
}

impl Overlay {
    /// Two triangles with per-corner tint and opacity, in logical UI pixels.
    pub fn gradient(&mut self, at: Vec2, size: Vec2, colors: [[f32; 4]; 4]) {
        let points = [at, at + Vec2::X * size.x, at + size, at + Vec2::Y * size.y];
        for i in [0, 1, 2, 0, 2, 3] {
            let p = points[i] / (self.layout.size * 0.5) - Vec2::ONE;
            let [r, g, b, a] = colors[i];
            self.vertices.push([p.x, -p.y, a, r, g, b, 0., 0., 0.]);
        }
    }
}

mod raster;

#[test]
fn ui_scale_and_projection_match_the_display() {
    for (w, h) in [(1024, 640), (1920, 1200), (3440, 1440), (3840, 2160)] {
        for s in [0.5, 1., 2.] {
            let mut ui = Overlay::scaled(Mat4::IDENTITY, w, h, s);
            let l = ui.layout();
            assert!((l.pixels_per_unit - s * h as f32 / 1080.).abs() < 1e-5);
            assert!(ui.text_height(&BODY) * l.pixels_per_unit >= 13.999);
            assert!(ui.icon_size(12.) * l.pixels_per_unit >= 19.999);
            let centre = ui.project(Vec3::ZERO);
            assert!((l.physical(centre) - Vec2::new(w as f32, h as f32) * 0.5).length() < 0.001);
            assert!(ui.unproject_ray(centre).0.length() < 1e-6);
            ui.rect(Vec2::ZERO, l.size, [1.; 3], 1.);
            assert_eq!(ui.vertices[0][..2], [-1., 1.]);
            assert_eq!(ui.vertices[2][..2], [1., -1.]);
        }
    }
}

#[test]
fn pointer_hits_the_drawn_hud_at_each_scale() {
    use crate::renderer::{pointer, pointer_scaled};
    use winit::dpi::{PhysicalPosition, PhysicalSize};
    for (w, h) in [
        (1911, 1184),
        (1920, 1200),
        (3440, 1440),
        (1280, 720),
        (900, 1200),
    ] {
        let size = PhysicalSize::new(w, h);
        let frame = Vec2::new(w as f32, h as f32);
        for scale in [0.5, 1., 1.35, 2.] {
            let mut ui = Overlay::for_frame(Mat4::IDENTITY, w, h);
            if scale != 1. {
                ui.set_scale(scale);
            }
            assert_eq!(
                ui.layout(),
                Overlay::scaled(Mat4::IDENTITY, w, h, scale).layout()
            );
            for point in [
                Vec2::ZERO,
                Vec2::new(217., 355.),
                ui.layout().size - Vec2::splat(25.),
            ] {
                ui.rect(point, Vec2::ONE, [1.; 3], 1.);
                let v = ui.vertices[ui.vertices.len() - 6];
                let px = (Vec2::new(v[0], -v[1]) + Vec2::ONE) * 0.5 * frame;
                let cursor = PhysicalPosition::new(px.x as f64, px.y as f64);
                let hit = pointer_scaled(size, cursor, scale);
                assert!(
                    point.distance(hit) < 0.002,
                    "{w}x{h} scale {scale} {point} -> {hit}"
                );
                if scale == 1. {
                    assert_eq!(pointer(size, cursor), hit);
                }
            }
        }
    }
}

#[test]
fn tinted_icons_keep_atlas_uv_and_clamp_opacity() {
    for cols in [1, 2] {
        let mut ui = Overlay::new(Mat4::IDENTITY);
        ui.art.cols = cols;
        let args = (Vec2::ZERO, Vec2::splat(24.), 1);
        ui.icon(args.0, args.1, args.2);
        for alpha in [2., 0.4, -1., 0.0009, f32::NAN] {
            ui.icon_tinted(args.0, args.1, args.2, [0.1, 0.3, 0.7], alpha);
        }
        let v = ui.vertices();
        assert_eq!(v.len(), 18);
        for i in 0..6 {
            assert_eq!(&v[i][2..6], &[-1., 1., 1., 1.]);
            for (offset, mode) in [(6, -1.), (12, -0.4)] {
                let a = v[i + offset];
                assert_eq!(&a[2..6], &[mode, 0.1, 0.3, 0.7]);
                assert_eq!(a[6..], v[i][6..]);
            }
        }
    }
}
