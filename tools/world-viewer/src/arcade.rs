//! Small 2D desktop host. The game owns its simulation, pause semantics and audio.
pub mod scenario;
pub mod tape;
use crate::{
    controller::{Command, Controller},
    landscape::Canvas,
    overlay::Overlay,
    renderer::{Display, design_pointer, splash::Splash},
};
use anyhow::{Result, anyhow};
use gamewright::clock::Fixed;
use glam::{Vec2, vec2};
use image::RgbaImage;
use std::{collections::HashSet, sync::Arc, time::Instant};
use winit::{
    application::ApplicationHandler,
    event::{ElementState, MouseButton, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowId},
};

/// Fit the arcade playfield to its input coordinates independently of the HUD.
pub fn draw_board(ui: &mut Overlay, paint: impl FnOnce(&mut Overlay)) {
    let [w,h]=ui.frame();
    let size=crate::renderer::SIZE;
    let ratio=(w as f32 / size.width as f32).min(h as f32 / size.height as f32);
    let saved=ui.layout();
    ui.layout=crate::widgets::Layout {
        size:vec2(size.width as f32,size.height as f32),
        pixels_per_unit:ratio,
    };
    let scale = crate::renderer::design_scale(w, h);
    let saved_scale = std::mem::replace(&mut ui.board_scale, scale);
    let first=ui.vertices.len();
    paint(ui);
    ui.layout=saved;
    ui.board_scale = saved_scale;
    for v in &mut ui.vertices[first..] {
        v[0]*=scale.x;
        v[1]*=scale.y;
    }
}

#[derive(Default)]
pub struct Input {
    held: HashSet<KeyCode>,
    pub stick: Vec2,
    pub pointer: Option<Vec2>,
}
impl Input {
    /// Input with these keys down, for scripted runs without a window.
    pub fn holding(keys: impl IntoIterator<Item = KeyCode>) -> Self {
        Self {
            held: keys.into_iter().collect(),
            ..Default::default()
        }
    }
    pub fn held(&self, key: KeyCode) -> bool {
        self.held.contains(&key)
    }
    /// WASD, arrows, or the left analog stick. Down is positive Y.
    pub fn direction(&self) -> Vec2 {
        use KeyCode::*;
        let axis = |keys: [KeyCode; 2]| u8::from(keys.iter().any(|k| self.held(*k))) as f32;
        let keys = vec2(
            axis([ArrowRight, KeyD]) - axis([ArrowLeft, KeyA]),
            axis([ArrowDown, KeyS]) - axis([ArrowUp, KeyW]),
        );
        if keys == Vec2::ZERO {
            self.stick
        } else {
            keys.normalize()
        }
    }
}
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy)]
pub enum Action {
    Key(KeyCode),
    Button(Command),
    Click(MouseButton, Vec2),
}
pub trait Game {
    fn images(&self) -> Vec<RgbaImage>;
    fn action(&mut self, action: Action);
    fn step(&mut self, input: &Input);
    fn draw(&self, ui: &mut Overlay);
}
struct Live {
    opening: Option<Splash>,
    trace: Option<crate::timing::FrameTrace>,
    display: Display,
    canvas: Canvas,
    window: Arc<Window>,
    input: Input,
    controller: Controller,
    active: bool,
    last: Instant,
    next: Instant,
}
struct App<G> {
    game: G,
    title: String,
    clock: Fixed,
    live: Option<Live>,
    error: Option<anyhow::Error>,
}
impl<G: Game> App<G> {
    fn open(&mut self, el: &ActiveEventLoop) -> Result<()> {
        let window = Arc::new(
            el.create_window(
                Window::default_attributes()
                    .with_title(&self.title)
                    .with_inner_size(winit::dpi::LogicalSize::new(1200, 750)),
            )?,
        );
        let mut display = pollster::block_on(Display::synced(window.clone()))?;
        let size = window.inner_size();
        display.renderer.resize_frame(size.width, size.height);
        let canvas = Canvas::new(&display.renderer, &self.game.images(), true)?;
        let now = Instant::now();
        let opening = Splash::asked(&display.renderer, display.config.format);
        self.live = Some(Live {
            opening,
            trace: crate::timing::FrameTrace::from_env()?,
            window,
            display,
            canvas,
            active: true,
            last: now,
            next: now,
            input: Input::default(),
            controller: Controller::default(),
        });
        Ok(())
    }
    fn handle(&mut self, el: &ActiveEventLoop, event: WindowEvent) -> Result<()> {
        let Some(l) = &mut self.live else {
            return Ok(());
        };
        if let Some(page) = &mut l.opening {
            let skip = match &event {
                WindowEvent::KeyboardInput { event, is_synthetic: false, .. } => event.state.is_pressed(),
                WindowEvent::MouseInput { state, .. } => state.is_pressed(),
                _ => false,
            };
            let drawing = matches!(event, WindowEvent::RedrawRequested);
            let mut done = skip;
            if drawing && let Some(frame) = l.display.acquire()? {
                done = !page.draw(&l.display.renderer, &frame.texture);
                if !done {
                    l.window.pre_present_notify();
                    frame.present();
                }
            }
            if done {
                l.opening = None;
                self.clock.reset();
            }
            if skip || drawing {
                l.last = Instant::now();
                l.next = l.last + std::time::Duration::from_millis(if done { 0 } else { 16 });
                return Ok(());
            }
        }
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(size) => {
                l.display.resize(size)?;
                if size.width > 0 && size.height > 0 {
                    l.display.renderer.resize_frame(size.width, size.height);
                }
                l.input.pointer = None;
            }
            WindowEvent::Focused(focused) => {
                if !focused && let Some(trace) = &mut l.trace {
                    trace.suspend();
                }
                l.active = focused;
                l.input = Input::default();
                l.controller.poll(false);
                l.controller.decoder.sticks(false);
                self.clock.reset();
                l.last = Instant::now();
                l.next = l.last;
            }
            WindowEvent::CursorMoved { position, .. } => {
                l.input.pointer = Some(design_pointer(l.window.inner_size(), position))
            }
            WindowEvent::CursorLeft { .. } => l.input.pointer = None,
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button,
                ..
            } if l.active => {
                if let Some(p) = l.input.pointer {
                    if let Some(trace) = &mut l.trace {
                        trace.input();
                    }
                    self.game.action(Action::Click(button, p));
                }
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } if l.active => {
                if let PhysicalKey::Code(k) = event.physical_key {
                    if event.state.is_pressed() {
                        if k == KeyCode::Escape {
                            el.exit();
                        } else if !event.repeat && l.input.held.insert(k) {
                            if let Some(trace) = &mut l.trace {
                                trace.input();
                            }
                            self.game.action(Action::Key(k));
                        }
                    } else {
                        l.input.held.remove(&k);
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                let now = Instant::now();
                if l.active {
                    if let Some(trace) = &mut l.trace {
                        trace.begin(now);
                    }
                    let frame = self.clock.advance(now.duration_since(l.last));
                    l.last = now;
                    l.next = now + frame.until_next;
                    if let Some(command) = l.controller.poll(true).0 {
                        self.game.action(Action::Button(command));
                    }
                    l.input.stick = l.controller.decoder.sticks(true)[0] * vec2(1., -1.);
                    if let Some(trace) = &mut l.trace {
                        trace.stage("input");
                        trace.counter("steps", frame.steps as usize);
                        trace.counter("discarded_intervals", frame.discarded_intervals as usize);
                    }
                    for _ in 0..frame.steps {
                        self.game.step(&l.input);
                    }
                }
                if l.active
                    && let Some(trace) = &mut l.trace
                {
                    trace.stage("simulation");
                }
                let acquire = Instant::now();
                let Some(frame) = l.display.acquire()? else {
                    return Ok(());
                };
                let draw = Instant::now();
                let before = l.canvas.stream_totals();
                l.canvas
                    .draw(&l.display.renderer, Some(&frame.texture), |ui| {
                        draw_board(ui, |ui| self.game.draw(ui))
                    });
                l.window.pre_present_notify();
                let present = Instant::now();
                frame.present();
                if l.active
                    && let Some(trace) = &mut l.trace
                {
                    let r = &l.display.renderer;
                    r.trace_gpu(trace);
                    let after = l.canvas.stream_totals();
                    trace.counter("stream_allocations", (after.0 - before.0) as usize);
                    trace.counter("stream_bytes_written", (after.1 - before.1) as usize);
                    trace.presented([now, acquire, draw, present], r.extent(), "arcade");
                }
            }
            _ => {}
        }
        Ok(())
    }
}
impl<G: Game> ApplicationHandler for App<G> {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.live.is_none()
            && let Err(e) = self.open(el)
        {
            self.error = Some(e);
            el.exit();
        }
    }
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if let Some(l) = &self.live
            && l.active
        {
            if Instant::now() >= l.next {
                l.window.request_redraw();
            }
            el.set_control_flow(ControlFlow::WaitUntil(l.next));
        } else {
            el.set_control_flow(ControlFlow::Wait);
        }
    }
    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        if let Err(e) = self.handle(el, event) {
            self.error = Some(e);
            el.exit();
        }
        if el.exiting() {
            self.live.take();
        }
    }
}
/// Escape closes the window. Losing focus clears input and suspends simulation.
/// Draw the game offscreen at this size in pixels, as the window would show it.
/// Needs no display server.
pub fn frame(game: &impl Game, size: [u32; 2]) -> Result<RgbaImage> {
    let mut renderer = crate::renderer::Renderer::headless()?;
    renderer.resize_frame(size[0].max(1), size[1].max(1));
    let mut canvas = Canvas::new(&renderer, &game.images(), true)?;
    canvas.draw(&renderer, None, |ui| draw_board(ui, |ui| game.draw(ui)));
    renderer.readback()
}
pub fn run(title: &str, hz: u32, game: impl Game) -> Result<()> {
    let mut app = App {
        title: title.to_owned(),
        clock: Fixed::new(hz, 8).map_err(|e| anyhow!(e))?,
        game,
        live: None,
        error: None,
    };
    EventLoop::new()?.run_app(&mut app)?;
    app.error.map_or(Ok(()), Err)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn manual_diagonals_are_normalized_and_release_restores_analog() {
        let mut input = Input {
            stick: vec2(-0.4, 0.),
            ..Default::default()
        };
        input
            .held
            .extend([KeyCode::KeyW, KeyCode::ArrowRight, KeyCode::KeyD]);
        assert_eq!(input.direction(), vec2(1., -1.).normalize());
        input.held.clear();
        assert_eq!(input.direction(), input.stick);
    }
}
