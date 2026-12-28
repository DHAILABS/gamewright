//! Optional local control of a running game. See docs/DRIVE.md.
use crate::{host::{Event, PhysicalSize, WindowEvent}, panel, renderer::Renderer};
use anyhow::Result;

pub trait Facts {
    fn facts(&self) -> serde_json::Value;
    fn controls(&self) -> Option<panel::semantics::Tree> { None }
    /// Show so much of the interface, by the game's own word for it.
    fn interface(&self, _show: &str) -> Result<()> { anyhow::bail!("this game can't hide its interface") }
}

#[cfg(not(feature = "drive"))]
#[derive(Default)]
pub struct Drive;

#[cfg(not(feature = "drive"))]
impl Drive {
    pub fn from_env() -> Result<Self> { Ok(Self::default()) }
    pub fn enabled(&self) -> bool { false }
    pub fn allow_window_event(&mut self, _event: &WindowEvent) -> bool { true }
    pub fn poll(&mut self, _facts: &dyn Facts) -> Vec<Event> { Vec::new() }
    pub fn after_frame(&mut self, _renderer: &Renderer, _size: PhysicalSize<u32>) {}
    pub fn film(&mut self, _device: &wgpu::Device, _queue: &wgpu::Queue, _picture: &wgpu::Texture) {}
    pub fn hear(&mut self, _output: &gw_audio::Output) {}
    pub fn after_pixels(&mut self, _pixels: &image::RgbaImage, _size: PhysicalSize<u32>) {}
}

#[cfg(feature = "drive")]
mod filming;
#[cfg(feature = "drive")]
mod input;
#[cfg(feature = "drive")]
mod observe;
#[cfg(feature = "drive")]
mod picture;
#[cfg(feature = "drive")]
mod transport;
#[cfg(feature = "drive")]
mod runtime;

#[cfg(feature = "drive")]
#[derive(Default)]
pub struct Drive(Option<Box<runtime::Runtime>>);

#[cfg(feature = "drive")]
impl Drive {
    pub fn from_env() -> Result<Self> {
        let Some(endpoint) = std::env::var_os("GW_DRIVE").filter(|s| !s.is_empty()) else {
            return Ok(Self::default());
        };
        let dir = std::env::var_os("GW_DRIVE_DIR").map(Into::into);
        Ok(Self(Some(Box::new(runtime::Runtime::open(endpoint.into(), dir)?))))
    }

    pub fn enabled(&self) -> bool { self.0.is_some() }

    /// Filter native events only, before forwarding to the shared handler.
    pub fn allow_window_event(&mut self, event: &WindowEvent) -> bool {
        self.0.as_mut().is_none_or(|runtime| runtime.allow(event))
    }

    pub fn poll(&mut self, facts: &dyn Facts) -> Vec<Event> {
        self.0.as_mut().map_or_else(Vec::new, |r| r.poll(facts))
    }

    pub fn after_frame(&mut self, renderer: &Renderer, size: PhysicalSize<u32>) {
        self.film(renderer.device(), renderer.queue(), renderer.shown());
        if let Some(runtime) = self.0.as_mut() {
            runtime.after(size, || renderer.readback());
        }
    }

    /// A picture that is shown, for the film if one runs. The texture needs TEXTURE_BINDING.
    pub fn film(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, picture: &wgpu::Texture) {
        if let Some(runtime) = self.0.as_mut() { runtime.film(device, queue, picture); }
    }

    /// The game's loudspeakers, for the sound of its films.
    pub fn hear(&mut self, output: &gw_audio::Output) {
        if let Some(runtime) = self.0.as_mut() { runtime.ear = Some(output.ear()); }
    }

    pub fn after_pixels(&mut self, pixels: &image::RgbaImage, size: PhysicalSize<u32>) {
        if let Some(runtime) = self.0.as_mut() {
            runtime.after(size, || Ok(pixels.clone()));
        }
    }

    /// Finish a composed frame whose presenter owns the pixels or GPU target.
    /// The read closure is called only when a picture is pending.
    pub fn after_capture(
        &mut self,
        size: PhysicalSize<u32>,
        read: impl FnOnce() -> Result<image::RgbaImage>,
    ) {
        if let Some(runtime) = self.0.as_mut() {
            runtime.after(size, read);
        }
    }

}

#[cfg(all(test, feature = "drive", unix))]
mod tests;

#[cfg(all(test, not(feature = "drive")))]
#[test]
fn drive_disabled() {
    assert_eq!(std::mem::size_of::<Drive>(), 0);
    assert!(!Drive::from_env().unwrap().enabled());
}
