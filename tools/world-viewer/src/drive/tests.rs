//! Tiny CPU-only game. Window and socket input enter the same handler.
use super::*;
use crate::host::*;
use image::{Rgba, RgbaImage};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    io::{BufRead, BufReader, Write},
    os::unix::{fs::{symlink, PermissionsExt}, net::UnixStream},
    time::Duration,
};
use tempfile::TempDir;

#[derive(Default)]
struct Game {
    keys: HashSet<KeyCode>,
    buttons: HashSet<MouseButton>,
    cursor: (f64, f64),
    raw: (f64, f64),
    wheel: f32,
    text: String,
    x: usize,
}

impl Facts for Game {
    fn facts(&self) -> Value { json!({"player":{"x":self.x}}) }
    fn controls(&self) -> Option<panel::semantics::Tree> {
        Some(panel::semantics::Tree { size: [16, 12], controls: vec![] })
    }
}

impl Game {
    fn handle(&mut self, event: Event) {
        use WindowEvent::*;
        match event {
            Event::Window(KeyboardInput { event: key, is_synthetic: false, .. }) => {
                let PhysicalKey::Code(k) = key.physical_key else { return; };
                if key.state.is_pressed() {
                    self.keys.insert(k);
                    if let Some(text) = key.text { self.text.push_str(&text); }
                } else { self.keys.remove(&k); }
            }
            Event::Window(CursorMoved { position, .. }) => self.cursor = position.into(),
            Event::Window(MouseInput { state, button, .. }) => {
                if state.is_pressed() { self.buttons.insert(button); } else { self.buttons.remove(&button); }
            }
            Event::Window(MouseWheel { delta: MouseScrollDelta::LineDelta(_, y), .. }) => self.wheel += y,
            Event::Device(DeviceEvent::MouseMotion { delta }) => self.raw = delta,
            Event::Window(Focused(false)) => { self.keys.clear(); self.buttons.clear(); }
            _ => {}
        }
    }
}

enum Client {
    Socket(BufReader<UnixStream>),
    Stdio(std::sync::mpsc::SyncSender<Vec<u8>>, std::sync::mpsc::Receiver<Vec<u8>>),
    Closed,
}

impl Client {
    fn write(&mut self, bytes: &[u8]) {
        match self {
            Self::Socket(client) => client.get_mut().write_all(bytes).unwrap(),
            Self::Stdio(tx, _) => {
                for chunk in bytes.chunks(8192) { tx.try_send(chunk.to_vec()).unwrap(); }
            }
            Self::Closed => unreachable!(),
        }
    }

    fn line(&mut self) -> Vec<u8> {
        match self {
            Self::Socket(client) => {
                let mut line = Vec::new();
                client.read_until(b'\n', &mut line).unwrap();
                line
            }
            Self::Stdio(_, rx) => rx.try_recv().unwrap(),
            Self::Closed => unreachable!(),
        }
    }
}

struct Session {
    drive: Drive,
    dir: TempDir,
    game: Game,
    client: Client,
}

impl Session {
    fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (io, tx, rx) = transport::Transport::channels();
        let runtime = runtime::Runtime::new(io, Some(dir.path().to_owned()));
        Self { drive: Drive(Some(Box::new(runtime))), dir, game: Game::default(), client: Client::Stdio(tx, rx) }
    }

    fn listen() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("game.sock");
        let runtime = runtime::Runtime::open(path.clone(), Some(dir.path().to_owned())).unwrap();
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        let client = UnixStream::connect(path).unwrap();
        client.set_nonblocking(true).unwrap();
        Self { drive: Drive(Some(Box::new(runtime))), dir, game: Game::default(), client: Client::Socket(BufReader::new(client)) }
    }

    fn tick(&mut self) {
        for event in self.drive.poll(&self.game) { self.game.handle(event); }
        self.game.x += usize::from(self.game.keys.contains(&KeyCode::KeyW));
        let mut pixels = RgbaImage::new(8, 6);
        // Draw a HUD marker over the scene.
        pixels.put_pixel(3, 2, Rgba([240, 70, 20, 255]));
        self.drive.after_pixels(&pixels, PhysicalSize::new(16, 12));
    }

    fn send(&mut self, request: Value) {
        self.client.write(format!("{request}\n").as_bytes());
        self.tick();
    }

    fn reply(&mut self, ok: bool) -> Value {
        let reply: Value = serde_json::from_slice(&self.client.line()).unwrap();
        assert_eq!(reply["ok"], ok, "{reply}");
        assert_eq!(reply["v"], 1);
        reply
    }

    fn input(&mut self, input: Value) {
        self.send(json!({"v":1,"cmd":"input","id":"a","input":input}));
        assert_eq!(self.reply(true)["id"], "a");
    }
}

#[test]
fn shared_handler_picture_and_disconnect() {
    play(Session::start());
}

fn play(mut s: Session) {
    let real = winit::event::WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(), position: PhysicalPosition::new(6., 4.),
    };
    let mut player = Game::default();
    player.handle(Event::Window(real.into()));
    s.input(json!({"kind":"move","x":6,"y":4}));
    assert_eq!(s.game.cursor, player.cursor);
    s.input(json!({"kind":"relative","dx":-1,"dy":0.25}));
    s.input(json!({"kind":"wheel","x":0,"y":2}));
    s.input(json!({"kind":"key","key":"KeyE","action":"press"}));
    s.input(json!({"kind":"text","text":"Å猫"}));
    assert_eq!(s.game.raw, (-1., 0.25));
    assert_eq!(s.game.wheel, 2.);
    assert_eq!(s.game.text, "eÅ猫");
    assert!(s.game.keys.is_empty());
    s.send(json!({"v":1,"cmd":"look","id":6,"crop":[6,4,2,2],"width":4}));
    let picture = s.reply(true);
    assert_eq!(picture["frame"], 6);
    assert_eq!(picture["size"], json!([4,4]));
    let path = std::path::Path::new(picture["path"].as_str().unwrap());
    assert_eq!(path.parent().unwrap(), s.dir.path().canonicalize().unwrap());
    let png = image::open(path).unwrap().to_rgba8();
    assert_eq!(png.dimensions(), (4, 4));
    assert_eq!(png[(2,2)], Rgba([240,70,20,255]));
    s.input(json!({"kind":"key","key":"KeyW","action":"down"}));
    s.input(json!({"kind":"mouse","button":"Left","action":"down"}));
    assert!(s.game.keys.contains(&KeyCode::KeyW));
    assert!(s.game.buttons.contains(&MouseButton::Left));
    s.client = Client::Closed;
    s.tick();
    assert!(s.game.keys.is_empty() && s.game.buttons.is_empty());
}

#[test]
fn listener_permissions_and_reconnect() {
    play(Session::listen());
    timed(Session::listen());
    condition(Session::listen());
    let mut s = Session::listen();
    s.input(json!({"kind":"key","key":"KeyW","action":"down"}));
    s.client = Client::Closed;
    s.tick();
    assert!(s.game.keys.is_empty());
    let client = UnixStream::connect(s.dir.path().join("game.sock")).unwrap();
    client.set_nonblocking(true).unwrap();
    s.client = Client::Socket(BufReader::new(client));
    s.input(json!({"kind":"key","key":"KeyW","action":"up"}));
}

#[test]
fn timeout_replace_stop_and_repeat() {
    timed(Session::start());
}

fn timed(mut s: Session) {
    let walk = json!({"kind":"key","key":"KeyW","action":"down"});
    s.send(json!({"v":1,"id":1,"cmd":"do","steps":[walk,{"kind":"wait","ms":999}],"max_ms":10}));
    assert!(s.game.keys.contains(&KeyCode::KeyW));
    std::thread::sleep(Duration::from_millis(12));
    s.tick();
    let result = s.reply(true);
    assert_eq!(result["reason"], "timeout");
    assert_eq!(result["facts"]["player"]["x"], 1);
    assert!(result["elapsed_ms"].as_u64().unwrap() >= 10);
    assert!(s.game.keys.is_empty());
    s.send(json!({"v":1,"id":2,"cmd":"do","steps":[walk],"max_ms":10000,"every_ms":50}));
    s.send(json!({"v":1,"id":3,"cmd":"do","steps":[{"kind":"text","text":"!"}],"max_ms":10000,"every_ms":1}));
    assert_eq!(s.reply(true)["reason"], "replaced");
    assert!(s.game.keys.is_empty());
    std::thread::sleep(Duration::from_millis(2));
    s.tick();
    assert!(s.game.text.ends_with("!!"));
    s.send(json!({"v":1,"id":4,"cmd":"stop"}));
    assert_eq!(s.reply(true)["reason"], "stopped");
    assert_eq!(s.reply(true)["id"], 4);
}

#[test]
fn refuse_and_resynchronize() {
    let mut s = Session::start();
    let outside = tempfile::tempdir().unwrap();
    let target = outside.path().join("sentinel");
    symlink(&target, s.dir.path().join("link.png")).unwrap();
    for mut req in [
        json!({"cmd":"unknown"}), json!({"cmd":"input","input":{"kind":"warp"}}),
        json!({"cmd":"input","input":{"kind":"key","key":"Unknown","action":"down"}}),
        json!({"cmd":"look","name":"../x.png"}), json!({"cmd":"look","name":"/tmp/x.png"}),
        json!({"cmd":"look","name":"link.png"}), json!({"cmd":"look","width":0}),
        json!({"cmd":"look","crop":[4294967295u32,0,3,4]}),
        json!({"cmd":"do","steps":[{"kind":"wait","ms":1}]}),
        json!({"cmd":"do","max_ms":2,"steps":[]}), json!({"cmd":"stop","typo":true}),
    ] {
        req["id"] = 7.into();
        req["v"] = 1.into();
        s.send(req);
        let err = s.reply(false);
        assert!(err["error"].is_string());
        assert_eq!(err["id"], 7);
    }
    assert!(!target.exists());
    s.send(json!({"cmd":"stop","id":1,"v":2}));
    s.reply(false);
    s.client.write(b"bad json\n");
    s.tick();
    s.reply(false);
    s.client.write(&vec![b'x'; 65537]);
    for _ in 0..10 { s.tick(); }
    assert!(s.reply(false)["error"].as_str().unwrap().contains("65536"));
    s.client.write(b"\n");
    s.tick();
    s.input(json!({"kind":"key","key":"Space","action":"press"}));
}

#[test]
fn stdio_session() {
    use std::process::{Command, Stdio};
    if std::env::var_os("GW_DRIVE_TEST_CHILD").is_some() {
        let mut drive = Drive::from_env().unwrap();
        let mut game = Game::default();
        let mut held = false;
        for _ in 0..2000 {
            for event in drive.poll(&game) { game.handle(event); }
            game.x += usize::from(game.keys.contains(&KeyCode::KeyW));
            let pixels = RgbaImage::from_pixel(4, 4, Rgba([30, 40, 50, 255]));
            drive.after_pixels(&pixels, PhysicalSize::new(4, 4));
            if held && game.buttons.is_empty() {
                assert!(game.keys.is_empty());
                return;
            }
            held |= !game.buttons.is_empty();
            std::thread::sleep(Duration::from_millis(3));
        }
        panic!("no disconnect");
    }
    let dir = tempfile::tempdir().unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "drive::tests::stdio_session", "--nocapture"])
        .env("GW_DRIVE_TEST_CHILD", "1")
        .env("GW_DRIVE", "stdio").env("GW_DRIVE_DIR", dir.path())
        .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let mut send = |mut request: Value| -> Value {
        request["v"] = 1.into();
        request["id"] = "stdio".into();
        writeln!(input, "{request}").unwrap();
        loop {
            let mut line = String::new();
            assert_ne!(output.read_line(&mut line).unwrap(), 0, "missing reply to {request}");
            if let Some((_, data)) = line.split_once('{') {
                let reply: Value = serde_json::from_str(&format!("{{{data}")).unwrap();
                assert_eq!(reply["id"], "stdio");
                return reply;
            }
        }
    };
    assert_eq!(send(json!({"cmd":"unknown"}))["ok"], false);
    assert_eq!(send(json!({"cmd":"look","name":"../escape.png"}))["ok"], false);
    let png = send(json!({"cmd":"look","width":8}));
    assert_eq!(image::open(png["path"].as_str().unwrap()).unwrap().width(), 8);
    let down = json!({"kind":"key","key":"KeyW","action":"down"});
    let done = send(json!({"cmd":"do","max_ms":25,"steps":[down,{"kind":"wait","ms":100}]}));
    assert_eq!(done["reason"], "timeout");
    assert!(done["facts"]["player"]["x"].as_u64().unwrap() > 0);
    assert_eq!(send(json!({"cmd":"input","input":down}))["ok"], true);
    assert_eq!(send(json!({"cmd":"input","input":{"kind":"mouse","button":"Left","action":"down"}}))["ok"], true);
    drop(input);
    assert!(child.wait().unwrap().success());
}

#[test]
fn condition_while_waiting_and_unfocused() {
    condition(Session::start());
}

fn condition(mut s: Session) {
    assert!(s.drive.allow_window_event(&WindowEvent::Focused(true)));
    let until = json!({"all":[{"path":"player","op":"exists"},
        {"any":[{"path":"unknown","op":"exists"},{"path":"player.x","op":">=","value":3}]}]});
    s.send(json!({"v":1,"id":1,"cmd":"do","steps":[
        {"kind":"key","key":"KeyW","action":"down"},{"kind":"wait","ms":9999}
    ],"until":until,"max_ms":30000}));
    let blur = WindowEvent::Focused(false);
    if s.drive.allow_window_event(&blur) { s.game.handle(Event::Window(blur.clone())); }
    assert!(s.game.keys.contains(&KeyCode::KeyW));
    s.tick();
    s.tick();
    s.tick();
    let reply = s.reply(true);
    assert_eq!(reply["reason"], "condition");
    assert_eq!(reply["facts"]["player"]["x"], 3);
    assert!(s.game.keys.is_empty());
    s.send(json!({"v":1,"id":2,"cmd":"read"}));
    let read = s.reply(true);
    assert_eq!(read["frame"], 4);
    assert_eq!(read["window"], json!([16,12]));
    assert_eq!(read["controls"]["size"], read["window"]);
    assert_eq!(read["focused"], false);
    assert_eq!(read["facts"], reply["facts"]);
    assert!(read["frame_ms"]["p95"].is_number());
    assert!(s.drive.allow_window_event(&blur));
}
