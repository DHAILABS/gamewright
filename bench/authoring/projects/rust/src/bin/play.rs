//! `play [LEVEL.json]` – the game in a window, 60 ticks per second.
//! Arrow keys or WASD move, Space dashes, R restarts, Escape quits.

use lantern_run::game::{Game, Input, TICKS_PER_SECOND};
use lantern_run::level::Level;
use lantern_run::render::{draw, Frame};
use std::collections::HashSet;
use std::num::NonZeroU32;
use std::process::ExitCode;
use std::rc::Rc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

const TICK: Duration = Duration::from_nanos(1_000_000_000 / TICKS_PER_SECOND as u64);
/// After a stall, catch up at most this many ticks and drop the rest.
const MAX_CATCH_UP: u32 = 6;
/// Colour of the bars around the picture when the window has another shape.
const LETTERBOX: u32 = 0x000000;

struct Screen {
    window: Rc<Window>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
}

struct App {
    screen: Option<Screen>,
    game: Game,
    frame: Frame,
    held: HashSet<KeyCode>,
    next_tick: Instant,
    error: Option<String>,
}

impl App {
    fn input(&self) -> Input {
        let held = |a, b| self.held.contains(&a) || self.held.contains(&b);
        Input {
            left: held(KeyCode::ArrowLeft, KeyCode::KeyA),
            right: held(KeyCode::ArrowRight, KeyCode::KeyD),
            up: held(KeyCode::ArrowUp, KeyCode::KeyW),
            down: held(KeyCode::ArrowDown, KeyCode::KeyS),
            dash: self.held.contains(&KeyCode::Space),
        }
    }

    fn open(&mut self, event_loop: &ActiveEventLoop) -> Result<Screen, String> {
        let (w, h) = (self.frame.w as f64, self.frame.h as f64);
        let attributes = Window::default_attributes()
            .with_title("Lantern Run")
            .with_inner_size(LogicalSize::new(w, h))
            .with_min_inner_size(LogicalSize::new(w / 2.0, h / 2.0));
        let window = Rc::new(event_loop.create_window(attributes).map_err(|e| e.to_string())?);
        let context = softbuffer::Context::new(window.clone()).map_err(|e| e.to_string())?;
        let surface = softbuffer::Surface::new(&context, window.clone()).map_err(|e| e.to_string())?;
        Ok(Screen { window, surface })
    }

    /// Draw the game and stretch it over the window, keeping its shape.
    fn present(&mut self) -> Result<(), String> {
        let Some(screen) = self.screen.as_mut() else { return Ok(()) };
        let size = screen.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return Ok(()); // minimised
        };
        draw(&self.game, &mut self.frame);
        screen.surface.resize(w, h).map_err(|e| e.to_string())?;
        let mut buffer = screen.surface.buffer_mut().map_err(|e| e.to_string())?;
        self.frame.blit_scaled(&mut buffer, size.width as usize, size.height as usize, LETTERBOX);
        buffer.present().map_err(|e| e.to_string())
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, message: String) {
        self.error = Some(message);
        event_loop.exit();
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.screen.is_none() {
            match self.open(event_loop) {
                Ok(screen) => self.screen = Some(screen),
                Err(message) => return self.fail(event_loop, format!("cannot open a window: {message}")),
            }
            self.next_tick = Instant::now() + TICK;
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Focused(false) => self.held.clear(),
            WindowEvent::RedrawRequested => {
                if let Err(message) = self.present() {
                    self.fail(event_loop, format!("cannot draw: {message}"));
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let PhysicalKey::Code(code) = event.physical_key else { return };
                match event.state {
                    ElementState::Released => {
                        self.held.remove(&code);
                    }
                    ElementState::Pressed => {
                        self.held.insert(code);
                        match code {
                            KeyCode::Escape => event_loop.exit(),
                            KeyCode::KeyR if !event.repeat => self.game = Game::new(self.game.level.clone()),
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let mut ran = 0;
        while self.next_tick <= now {
            if ran < MAX_CATCH_UP {
                self.game.tick(self.input());
                self.next_tick += TICK;
                ran += 1;
            } else {
                self.next_tick = now + TICK;
            }
        }
        if ran > 0 {
            if let Some(screen) = &self.screen {
                screen.window.request_redraw();
            }
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(self.next_tick));
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() > 1 {
        eprintln!("usage: play [LEVEL.json]");
        return ExitCode::FAILURE;
    }
    let level = match Level::load(args.first().map(String::as_str)) {
        Ok(level) => level,
        Err(message) => {
            eprintln!("play: {message}");
            return ExitCode::FAILURE;
        }
    };
    let event_loop = match EventLoop::new() {
        Ok(event_loop) => event_loop,
        Err(e) => {
            eprintln!("play: cannot reach a display: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut app = App {
        screen: None,
        frame: Frame::new(&level),
        game: Game::new(level),
        held: HashSet::new(),
        next_tick: Instant::now(),
        error: None,
    };
    let result = event_loop.run_app(&mut app);
    // The window and its surface must go before the event loop does.
    app.screen = None;
    match (result, app.error) {
        (Ok(()), None) => ExitCode::SUCCESS,
        (Err(e), _) => {
            eprintln!("play: {e}");
            ExitCode::FAILURE
        }
        (_, Some(message)) => {
            eprintln!("play: {message}");
            ExitCode::FAILURE
        }
    }
}
