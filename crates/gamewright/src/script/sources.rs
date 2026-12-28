//! Load a complete set of named scripts on a worker. Callers decide when to
//! adopt a new program so a running frame always retains its own instructions.
use super::{Module, Program};
use std::{
    fs::File,
    io::{self, Read},
    path::PathBuf,
    sync::mpsc,
    thread,
    time::Duration,
};

type Snapshot = Result<Vec<Vec<u8>>, String>;
fn snapshot(paths: &[PathBuf]) -> Snapshot {
    if paths.is_empty() || paths.len() > 64 {
        return Err("expected 1..64 module paths".into());
    }
    let mut total = 0;
    paths
        .iter()
        .map(|path| {
            let mut bytes = vec![];
            File::open(path)
                .and_then(|f| f.take(262145).read_to_end(&mut bytes))
                .map_err(|e| format!("{}: {e}", path.display()))?;
            total += bytes.len();
            if bytes.len() > 262144 || total > 4 * 1024 * 1024 {
                return Err(format!("{}: script budget exceeded", path.display()));
            }
            Ok(bytes)
        })
        .collect()
}
fn compile(paths: &[PathBuf], snapshot: &Snapshot) -> Result<Program, String> {
    let bytes = snapshot.as_ref().map_err(Clone::clone)?;
    let modules = paths
        .iter()
        .zip(bytes)
        .map(|(path, b)| {
            serde_json::from_slice::<Module>(b)
                .map_err(|e| format!("{}:{}:{}: {e}", path.display(), e.line(), e.column()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Program::link(modules).map_err(|e| {
        format!(
            "{}: {e}",
            paths
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        )
    })
}

pub fn from_files(paths: &[PathBuf]) -> Result<Program, String> {
    compile(paths, &snapshot(paths))
}

pub struct Watcher {
    changes: mpsc::Receiver<Result<Program, String>>,
    stop: mpsc::Sender<()>,
    handle: Option<thread::JoinHandle<()>>,
}

impl Watcher {
    /// Reads on startup and whenever the file contents change. Coalesce bursts
    /// of writes while the consumer is busy. No filesystem calls in poll().
    pub fn start(paths: Vec<PathBuf>, interval: Duration) -> io::Result<Self> {
        if interval.is_zero() {
            return Err(io::Error::other("zero polling interval"));
        }
        let (post, changes) = mpsc::sync_channel(1);
        let (stop, rx) = mpsc::channel();
        let task = thread::Builder::new()
            .name("quest-reload".into())
            .spawn(move || {
                let mut last = None;
                loop {
                    let current = snapshot(&paths);
                    if last.as_ref() != Some(&current) {
                        match post.try_send(compile(&paths, &current)) {
                            Ok(()) => last = Some(current),
                            Err(mpsc::TrySendError::Full(_)) => {}
                            Err(_) => break,
                        }
                    }
                    if !matches!(
                        rx.recv_timeout(interval),
                        Err(mpsc::RecvTimeoutError::Timeout)
                    ) {
                        break;
                    }
                }
            })?;
        Ok(Self {
            changes,
            stop,
            handle: Some(task),
        })
    }
    pub fn poll(&self) -> Option<Result<Program, String>> {
        self.changes.try_recv().ok()
    }
}
impl Drop for Watcher {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(task) = self.handle.take() {
            let _ = task.join();
        }
    }
}

#[test]
fn reload_after_invalid_edit() {
    let dir = std::env::temp_dir().join(format!("gw-live-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("demo.json");
    let write = |n| {
        std::fs::write(&path,format!(r#"{{"name":"demo","version":1,"requires":{{}},"events":{{"win":[{{"add":["coins",{n}]}},"return"]}}}}"#)).unwrap()
    };
    write(1);
    let watcher = Watcher::start(vec![path.clone()], Duration::from_millis(15)).unwrap();
    let wait = || {
        watcher
            .changes
            .recv_timeout(Duration::from_secs(3))
            .unwrap()
    };
    let old = wait().unwrap();
    std::fs::write(&path, "{\n?").unwrap();
    assert!(matches!(wait(),Err(s) if s.contains("demo.json:2:")));
    let mut state = super::State::new();
    old.fire("win", &mut state).unwrap();
    write(5);
    wait().unwrap().fire("win", &mut state).unwrap();
    assert_eq!(state["coins"], 6);
    drop(watcher);
    std::fs::remove_dir_all(dir).unwrap();
}
