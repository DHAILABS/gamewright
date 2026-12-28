use super::*;
use glam::{Vec2, vec2};
/// Physical display pixels occupied by the fitted 1008×630 design. The
/// full-window HUD uses pointer_scaled and may draw outside this rectangle.
#[derive(Clone, Copy, Debug)]
pub struct ContentRect {
    pub origin: Vec2,
    pub size: Vec2,
}
impl ContentRect {
    pub fn fitted(width: u32, height: u32) -> Self {
        let frame = vec2(width.max(1) as f32, height.max(1) as f32);
        let size = frame * design_scale(width, height);
        Self {
            origin: (frame - size) * 0.5,
            size,
        }
    }
    pub fn physical(self, design: Vec2) -> Vec2 {
        self.origin + design * self.size / vec2(SIZE.width as f32, SIZE.height as f32)
    }
    pub fn design(self, physical: Vec2) -> Vec2 {
        (physical - self.origin) / self.size * vec2(SIZE.width as f32, SIZE.height as f32)
    }
    pub fn pick(self, physical: Vec2) -> Option<Vec2> {
        (physical.cmpge(self.origin).all() && physical.cmplt(self.origin + self.size).all())
            .then(|| self.design(physical))
    }
}
impl Renderer {
    pub fn set_native_hud(&mut self, enabled: bool) {
        self.native_hud = enabled;
    }
    pub fn native_hud(&self) -> bool {
        self.native_hud
    }
    pub(crate) fn native_for(&self, target: Option<&w::Texture>) -> bool {
        self.native_hud && target.is_some_and(|t| t.format() == self.surface_format)
    }
    pub(crate) fn hud_extent(&self, target: Option<&w::Texture>) -> w::Extent3d {
        if self.native_for(target) {
            target.unwrap().size()
        } else {
            self.extent()
        }
    }
    pub(crate) fn canvas_pipeline<'a>(
        &'a self,
        target: Option<&w::Texture>,
        fallback: &'a w::RenderPipeline,
    ) -> &'a w::RenderPipeline {
        if !self.native_for(target) {
            return fallback;
        }
        self.hud_pipeline
            .get_or_init(|| crate::landscape::canvas::native(&self.device, self.surface_format))
    }
    pub(super) fn compose(
        &self,
        encoder: &mut w::CommandEncoder,
        target: &w::Texture,
        timer: Option<&Timer>,
        draw: impl FnOnce(&mut w::RenderPass),
    ) {
        let view = target.create_view(&Default::default());
        let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
            label: Some("native HUD"),
            timestamp_writes: timer.and_then(|t| t.pass(GpuPass::Hud)),
            color_attachments: &[Some(w::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: w::Operations {
                    load: w::LoadOp::Load,
                    store: w::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        draw(&mut pass);
    }
}

#[test]
fn fitted_content_coordinates_round_trip_and_reject_bars() {
    for [w, h] in [[1920, 1080], [600, 1300], [2016, 1260], [1001, 603]] {
        let rect = ContentRect::fitted(w, h);
        for p in [vec2(0., 0.), vec2(504., 315.), vec2(1007.9, 629.9)] {
            let physical = rect.physical(p);
            assert!(rect.pick(physical).unwrap().abs_diff_eq(p, 0.001));
        }
        assert!(rect.pick(rect.origin - Vec2::ONE).is_none());
        assert!(rect.pick(rect.origin + rect.size).is_none());
        assert!(rect.pick(Vec2::NAN).is_none());
    }
}
#[test]
fn native_canvas_is_independent_of_world_scale() {
    let mut r = Renderer::headless_compact().unwrap();
    r.set_native_hud(true);
    let mut canvas = crate::landscape::Canvas::new(&r, &[], true).unwrap();
    let size = w::Extent3d {
        width: 512,
        height: 320,
        ..SIZE
    };
    let texture = r.device.create_texture(&w::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: w::TextureDimension::D2,
        format: COLOR,
        usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let read = |r: &Renderer| {
        let buf = r.device.create_buffer(&w::BufferDescriptor {
            label: None,
            size: 2048 * 320,
            usage: w::BufferUsages::MAP_READ | w::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut e = r.device.create_command_encoder(&Default::default());
        e.copy_texture_to_buffer(
            texture.as_image_copy(),
            w::TexelCopyBufferInfo {
                buffer: &buf,
                layout: w::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(2048),
                    rows_per_image: None,
                },
            },
            size,
        );
        r.submit(e.finish());
        buf.slice(..).map_async(w::MapMode::Read, |v| v.unwrap());
        r.device.poll(w::Maintain::Wait);
        buf.slice(..).get_mapped_range().to_vec()
    };
    let draw = |ui: &mut crate::overlay::Overlay| {
        ui.rect(vec2(100., 80.), vec2(5., 100.), [1., 1., 1.], 1.)
    };
    let mut previous = None;
    for (w, h) in [(320, 200), (246, 154), (512, 320)] {
        r.resize_frame(w, h);
        canvas.draw(&r, Some(&texture), draw);
        let data = read(&r);
        assert!(data.chunks(4).any(|p| p[0] == 255));
        if let Some(last) = previous {
            assert!(data == last);
        }
        previous = Some(data);
    }
}
