//! Optional, skippable gamewright ident. Render straight to the surface
//! before the game has a camera, a scene or any of its own assets.
use super::{Renderer, pipeline, w};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

static ASKED: AtomicBool = AtomicBool::new(false);

/// Show "Made with Gamewright" for 2.4 seconds when the game's window opens.
/// Any key or click skips it. Call it first in `main`. A game that doesn't
/// call it opens straight away.
pub fn opening_page() {
    ASKED.store(true, Ordering::Relaxed);
}

pub const DURATION: Duration = Duration::from_millis(2400);
pub struct Splash {
    start: Option<Instant>,
    pipeline: w::RenderPipeline,
    globals: w::Buffer,
    bind: w::BindGroup,
}

impl Splash {
    pub fn new(r: &Renderer, format: w::TextureFormat) -> Self {
        let device = r.device();
        let pipeline = pipeline(device, w::include_wgsl!("splash.wgsl"), format, &[]);
        let pixels = image::load_from_memory(include_bytes!("brand.png"))
            .expect("embedded gamewright mark")
            .into_rgba8();
        let size = w::Extent3d {
            width: pixels.width(),
            height: pixels.height(),
            depth_or_array_layers: 1,
        };
        let logo = device.create_texture(&w::TextureDescriptor {
            label: Some("gamewright"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: w::TextureDimension::D2,
            format: super::COLOR,
            usage: w::TextureUsages::COPY_DST | w::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        r.queue().write_texture(
            logo.as_image_copy(),
            &pixels,
            w::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * size.width),
                rows_per_image: None,
            },
            size,
        );
        let globals = device.create_buffer(&w::BufferDescriptor {
            label: Some("Splash clock"),
            size: 16,
            usage: w::BufferUsages::UNIFORM | w::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = device.create_bind_group(&w::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                w::BindGroupEntry {
                    binding: 0,
                    resource: w::BindingResource::TextureView(
                        &logo.create_view(&Default::default()),
                    ),
                },
                w::BindGroupEntry {
                    binding: 1,
                    resource: w::BindingResource::Sampler(&device.create_sampler(
                        &w::SamplerDescriptor {
                            min_filter: w::FilterMode::Linear,
                            mag_filter: w::FilterMode::Linear,
                            ..Default::default()
                        },
                    )),
                },
                w::BindGroupEntry {
                    binding: 2,
                    resource: globals.as_entire_binding(),
                },
            ],
        });
        Self {
            start: None,
            pipeline,
            globals,
            bind,
        }
    }

    /// The page, if this game asked for it. A window gets it once.
    pub fn asked(r: &Renderer, format: w::TextureFormat) -> Option<Self> {
        let agent = std::env::args_os().any(|a| a == "--mcp");
        (ASKED.swap(false, Ordering::Relaxed) && !agent).then(|| Self::new(r, format))
    }

    /// Return false once the caller can switch to the game. Dropping this
    /// object early skips the remainder without touching the world's targets.
    pub fn draw(&mut self, r: &Renderer, target: &w::Texture) -> bool {
        let elapsed = self.start.get_or_insert_with(Instant::now).elapsed();
        if elapsed >= DURATION {
            return false;
        }
        self.frame(r, target, elapsed);
        true
    }
    pub(crate) fn frame(&self, r: &Renderer, target: &w::Texture, elapsed: Duration) {
        let t = elapsed.as_secs_f32() / DURATION.as_secs_f32();
        let params = [target.width() as f32, target.height() as f32, t, 0.];
        r.queue()
            .write_buffer(&self.globals, 0, bytemuck::cast_slice(&params));
        let view = target.create_view(&Default::default());
        let mut encoder = r.device().create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                label: Some("Made with gamewright"),
                color_attachments: &[super::attachment(&view)],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind, &[]);
            pass.draw(0..3, 0..1);
        }
        r.queue().submit([encoder.finish()]);
    }
}
#[test]
fn splash_phases() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(1920, 1080);
    let splash = Splash::new(&r, super::COLOR);
    for ms in [0, 1250, 2400] {
        splash.frame(&r, &r.offscreen, Duration::from_millis(ms));
        let image = r.readback()?;
        let highlights = image.pixels().filter(|p| p[1] > 200).count();
        if ms == 1250 {
            assert!(highlights > 12000);
            if let Some(path) = std::env::var_os("GW_SPLASH_PNG") {
                image.save(path)?
            }
        } else {
            assert_eq!(highlights, 0)
        }
    }
    Ok(())
}
