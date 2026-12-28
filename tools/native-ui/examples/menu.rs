//! Optional desktop adapter for a keyboard-driven, rendered pause menu.
use accesskit::{ActivationHandler, TreeUpdate};
use gw_native_ui::{Adapter, Bridge, Event, WindowEvent as Native};
use std::sync::{Arc, Mutex};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy},
    keyboard::{Key, NamedKey},
    window::{Window, WindowId},
};
use world_viewer::{
    landscape::Canvas,
    renderer::Display,
    widgets::{
        Layout,
        scene::{Navigation, Scene},
    },
};
// A native client can request the full tree synchronously, including while
// the window thread is drawing. Keep the most recent layout available.
#[derive(Clone)]
struct Snapshot(Arc<Mutex<TreeUpdate>>);
impl ActivationHandler for Snapshot {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        Some(self.0.lock().unwrap().clone())
    }
}
struct View {
    window: Arc<Window>,
    display: Display,
    canvas: Canvas,
    adapter: Adapter,
    snapshot: Snapshot,
    bridge: Bridge,
    scene: Scene,
}
struct App {
    proxy: EventLoopProxy<Event>,
    view: Option<View>,
    smoke: bool,
}
impl View {
    fn update(&mut self, el: &ActiveEventLoop) {
        let events: Vec<_> = self.scene.events().collect();
        for event in events {
            if event.path == "menu/quit" {
                el.exit();
                return;
            }
            let message = match (event.path.as_str(), event.value) {
                ("menu/motion", Some(value)) => {
                    if value > 0. {
                        "Reduced motion on".into()
                    } else {
                        "Reduced motion off".into()
                    }
                }
                ("menu/volume", Some(value)) => format!("Volume   /   {value:.0}%"),
                ("menu/resume", _) => "Gamewright   /   Running".into(),
                _ => continue,
            };
            self.scene.set_text("menu/status", message).unwrap();
        }
        let size = self.window.inner_size();
        let layout = Layout::new(size.width, size.height, self.canvas.interface_scale);
        self.scene.layout(layout);
        let tree = self.bridge.tree("Gamewright", &self.scene, layout);
        *self.snapshot.0.lock().unwrap() = tree.clone();
        self.adapter.update_if_active(|| tree);
        self.window.request_redraw();
    }
    fn draw(&mut self) {
        if let Some(frame) = self.display.acquire().unwrap() {
            self.canvas
                .draw(&self.display.renderer, Some(&frame.texture), |ui| {
                    self.scene.draw(ui)
                });
            self.window.pre_present_notify();
            frame.present();
        }
    }
}
impl ApplicationHandler<Event> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.view.is_some() {
            return;
        }
        let window = Arc::new(
            el.create_window(
                Window::default_attributes()
                    .with_title("Gamewright")
                    .with_visible(false),
            )
            .unwrap(),
        );
        let display = pollster::block_on(Display::synced(window.clone())).unwrap();
        let mut canvas = Canvas::new(&display.renderer, &[], false).unwrap();
        canvas.interface_scale = 1.5;
        let mut scene = Scene::load(
            env!("CARGO_MANIFEST_DIR"),
            "menu.ui.json",
            &Default::default(),
        )
        .unwrap();
        let size = window.inner_size();
        let layout = Layout::new(size.width, size.height, canvas.interface_scale);
        scene.layout(layout);
        scene.navigate(Navigation::Next);
        let mut bridge = Bridge::default();
        let snapshot = Snapshot(Arc::new(Mutex::new(bridge.tree(
            "Gamewright",
            &scene,
            layout,
        ))));
        let adapter =
            Adapter::with_mixed_handlers(el, &window, snapshot.clone(), self.proxy.clone());
        let mut v = View {
            window,
            display,
            canvas,
            adapter,
            snapshot,
            bridge,
            scene,
        };
        v.update(el);
        if self.smoke {
            v.draw();
            el.exit();
        } else {
            v.window.set_visible(true);
        }
        self.view = Some(v);
    }
    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, e: WindowEvent) {
        let Some(v) = &mut self.view else { return };
        if id != v.window.id() {
            return;
        }
        v.adapter.process_event(&v.window, &e);
        match e {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::RedrawRequested => v.draw(),
            WindowEvent::Resized(size) => {
                v.display.resize(size).unwrap();
                v.update(el);
            }
            WindowEvent::KeyboardInput { event, .. }
                if event.state.is_pressed() && !event.repeat =>
            {
                let key = match event.logical_key {
                    Key::Named(NamedKey::Tab | NamedKey::ArrowDown) => Navigation::Next,
                    Key::Named(NamedKey::ArrowLeft) => Navigation::Left,
                    Key::Named(NamedKey::ArrowRight) => Navigation::Right,
                    Key::Named(NamedKey::ArrowUp) => Navigation::Previous,
                    Key::Named(NamedKey::Space | NamedKey::Enter) => Navigation::Submit,
                    Key::Named(NamedKey::Escape) => return el.exit(),
                    _ => return,
                };
                v.scene.navigate(key);
                v.update(el);
            }
            _ => (),
        }
    }
    fn user_event(&mut self, el: &ActiveEventLoop, e: Event) {
        let Some(v) = &mut self.view else { return };
        if e.window_id != v.window.id() {
            return;
        }
        match e.window_event {
            Native::InitialTreeRequested => v.update(el),
            Native::ActionRequested(request) => {
                if v.bridge.dispatch(&mut v.scene, request) {
                    v.update(el)
                }
            }
            Native::AccessibilityDeactivated => (),
        }
    }
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let el = EventLoop::<Event>::with_user_event().build()?;
    let mut app = App {
        view: None,
        proxy: el.create_proxy(),
        smoke: std::env::args().any(|a| a == "--smoke"),
    };
    el.run_app(&mut app)?;
    Ok(())
}
