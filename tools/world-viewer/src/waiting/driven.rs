use super::{Display, Hud, Progress, Result};
use crate::{
    drive::Drive,
    host::PhysicalSize,
    renderer::{COLOR, read_rgba},
};
use std::sync::Arc;
use wgpu as w;
use winit::window::Window;

/// The host paints loading frames while the scene worker owns the renderer.
/// The surface is used only by this presenter until the worker returns.
pub struct DrivenHud {
    progress: Progress,
    offscreen: Hud,
    visible: Hud,
    window: Arc<Window>,
    surface: Arc<w::Surface<'static>>,
    config: w::SurfaceConfiguration,
    target: Option<w::Texture>,
}

impl DrivenHud {
    pub fn new(display: &Display, progress: Progress) -> Result<Self> {
        Ok(Self {
            progress,
            offscreen: Hud::get(&display.renderer, COLOR)?,
            visible: Hud::get(&display.renderer, display.config.format)?,
            window: display.window.clone(),
            surface: display.surface(),
            config: display.config.clone(),
            target: None,
        })
    }

    pub fn draw(&mut self, drive: &mut Drive, offscreen: bool) -> Result<()> {
        let size = self.window.inner_size();
        let last = PhysicalSize::new(self.config.width, self.config.height);
        let size = if size.width == 0 || size.height == 0 {
            last
        } else {
            size
        };
        let snapshot = self.progress.snapshot();
        if !offscreen {
            if size != last {
                self.config.width = size.width;
                self.config.height = size.height;
                self.surface.configure(&self.visible.device, &self.config);
            }
            match self.surface.get_current_texture() {
                Ok(frame) => {
                    self.visible.draw(&frame.texture, &snapshot);
                    self.window.pre_present_notify();
                    frame.present();
                }
                Err(w::SurfaceError::Lost | w::SurfaceError::Outdated) => {
                    self.surface.configure(&self.visible.device, &self.config);
                }
                Err(w::SurfaceError::Timeout) => {}
                Err(error) => return Err(error.into()),
            }
        }
        if self
            .target
            .as_ref()
            .is_none_or(|t| (t.width(), t.height()) != (size.width, size.height))
        {
            self.target = Some(self.offscreen.device.create_texture(&w::TextureDescriptor {
                label: Some("Driven progress"),
                size: w::Extent3d {
                    width: size.width,
                    height: size.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: w::TextureDimension::D2,
                format: COLOR,
                usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::COPY_SRC
                    | w::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            }));
        }
        let target = self.target.as_ref().unwrap();
        self.offscreen.draw(target, &snapshot);
        drive.film(&self.offscreen.device, &self.offscreen.queue, target);
        drive.after_capture(size, || {
            read_rgba(&self.offscreen.device, target, |cmd| {
                self.offscreen.queue.submit([cmd]);
            })
        });
        Ok(())
    }
}
