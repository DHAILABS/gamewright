use super::*;

/// A display-format target for a screenshot or a driven client. It keeps
/// the native HUD and window projection even without a surface texture.
pub struct DriveFrame {
    pub texture: w::Texture,
    image: w::BindGroup,
}

impl DriveFrame {
    pub fn new(display: &Display) -> Self {
        let r = &display.renderer;
        let texture = r.device.create_texture(&w::TextureDescriptor {
            label: Some("Driven frame"),
            size: w::Extent3d {
                width: display.config.width,
                height: display.config.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: w::TextureDimension::D2,
            format: display.config.format,
            usage: w::TextureUsages::RENDER_ATTACHMENT
                | w::TextureUsages::TEXTURE_BINDING
                | w::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let image = r.device.create_bind_group(&w::BindGroupDescriptor {
            label: Some("Driven frame presenter"),
            layout: &r.present.get_bind_group_layout(0),
            entries: &[
                w::BindGroupEntry {
                    binding: 0,
                    resource: w::BindingResource::TextureView(
                        &texture.create_view(&Default::default()),
                    ),
                },
                w::BindGroupEntry {
                    binding: 1,
                    resource: w::BindingResource::Sampler(&r.sampler),
                },
            ],
        });
        Self { texture, image }
    }

    pub fn present(&self, r: &Renderer, target: &w::Texture) {
        let mut encoder = r.device.create_command_encoder(&Default::default());
        r.blit_image(&mut encoder, target, None, false, &self.image);
        r.queue.submit([encoder.finish()]);
    }

    pub fn read(&self, r: &Renderer) -> Result<image::RgbaImage> {
        self.picture(r)()
    }

    /// Queue the copy before the next frame, then read it on the caller's worker.
    pub fn picture(&self, r: &Renderer) -> impl FnOnce() -> Result<image::RgbaImage> + Send + 'static + use<> {
        let device = r.device.clone();
        let format = self.texture.format();
        let copy = copy_rgba(&device, &self.texture, |cmd| { r.queue.submit([cmd]); });
        move || {
            device.poll(w::Maintain::Wait);
            Ok(display_pixels(copy.wait(std::time::Duration::ZERO)?, format))
        }
    }
}

pub(crate) fn display_pixels(mut pixels: image::RgbaImage, format: w::TextureFormat) -> image::RgbaImage {
    if matches!(format, w::TextureFormat::Bgra8UnormSrgb | w::TextureFormat::Bgra8Unorm) {
        for pixel in pixels.pixels_mut() {
            pixel.0.swap(0, 2);
        }
    }
    pixels
}
