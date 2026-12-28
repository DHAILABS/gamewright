//! Snapshot persistence and deterministic replay diagnostics.
use serde::Serialize;
use serde_json::Value;
use std::{
    fs::{self, File},
    io::{self, Write},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

/// Write in the destination directory. Never truncate the old checkpoint
/// during serialization. The caller owns version and compatibility policy.
pub fn publish(path: &Path, value: &impl Serialize) -> io::Result<()> {
    publish_with(path, |writer| Ok(serde_json::to_writer(writer, value)?))
}
fn publish_with(
    path: &Path,
    encode: impl FnOnce(&mut io::BufWriter<&mut File>) -> io::Result<()>,
) -> io::Result<()> {
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let (tmp, mut file) = loop {
        let id = SERIAL.fetch_add(1, Ordering::Relaxed);
        let tmp = dir.join(format!(".gw-{}-{id}.partial", std::process::id()));
        match File::create_new(&tmp) {
            Ok(file) => break (tmp, file),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    let write = || -> io::Result<()> {
        let mut buf = io::BufWriter::new(&mut file);
        encode(&mut buf)?;
        buf.flush()?;
        drop(buf);
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)?;
        #[cfg(unix)]
        File::open(dir)?.sync_all()?;
        Ok(())
    };
    let result = write();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

/// Ordered background writes for the game loop. Submission serializes the
/// snapshot while it is borrowed. The worker owns all subsequent filesystem
/// operations including sync and rename. Poll every frame and flush before
/// reporting a clean shutdown. Errors are returned in submission order.
pub struct Writer {
    send: Option<std::sync::mpsc::SyncSender<Job>>,
    done: std::sync::mpsc::Receiver<io::Result<()>>,
    worker: Option<std::thread::JoinHandle<()>>,
    capacity: usize,
    max_bytes: usize,
    pending: usize,
}

struct Limited {
    data: Vec<u8>,
    max: usize,
}
impl Write for Limited {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.max - self.data.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "snapshot exceeds byte budget",
            ));
        }
        self.data.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
type Job = (std::path::PathBuf, Vec<u8>);
fn stopped() -> io::Error {
    io::Error::new(io::ErrorKind::BrokenPipe, "save worker stopped")
}
impl Writer {
    pub fn new(capacity: usize, max_bytes: usize) -> io::Result<Self> {
        if !(1..=1024).contains(&capacity) || max_bytes == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected 1 to 1024 jobs with positive byte budget",
            ));
        }
        let (send, work) = std::sync::mpsc::sync_channel::<Job>(capacity);
        let (report, done) = std::sync::mpsc::channel();
        let worker = std::thread::Builder::new()
            .name("gamewright-save".into())
            .spawn(move || {
                for (path, data) in work {
                    let result = publish_with(&path, |file| file.write_all(&data))
                        .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())));
                    if report.send(result).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            send: Some(send),
            done,
            worker: Some(worker),
            capacity,
            max_bytes,
            pending: 0,
        })
    }
    /// Number of writes whose completion has not been collected.
    pub fn pending(&self) -> usize {
        self.pending
    }
    /// Return WouldBlock without serializing if the queue is full.
    pub fn submit(&mut self, path: &Path, value: &impl Serialize) -> io::Result<()> {
        if self.pending >= self.capacity {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "collect pending saves first",
            ));
        }
        let mut snapshot = Limited {
            data: Vec::new(),
            max: self.max_bytes,
        };
        serde_json::to_writer(&mut snapshot, value)?;
        self.send
            .as_ref()
            .ok_or_else(stopped)?
            .try_send((path.to_owned(), snapshot.data))
            .map_err(|_| stopped())?;
        self.pending += 1;
        Ok(())
    }
    pub fn poll(&mut self) -> io::Result<usize> {
        use std::sync::mpsc::TryRecvError;
        let start = self.pending;
        while self.pending != 0 {
            match self.done.try_recv() {
                Ok(result) => {
                    self.pending -= 1;
                    result?
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return Err(stopped()),
            }
        }
        Ok(start - self.pending)
    }
    /// Wait for all accepted snapshots, reporting the first failure.
    pub fn flush(&mut self) -> io::Result<()> {
        let mut outcome = Ok(());
        while self.pending != 0 {
            let result = self.done.recv().map_err(|_| stopped())?;
            self.pending -= 1;
            outcome = outcome.and(result);
        }
        outcome
    }
}
impl Drop for Writer {
    fn drop(&mut self) {
        self.send.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
#[cfg(test)]
mod writer_tests {
    use super::*;
    #[test]
    fn queue_bounds_order_and_shutdown() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("gw-writer-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let path = dir.join("slot");
        let mut w = Writer::new(2, 32)?;
        assert!(w.submit(&path, &"x".repeat(100)).is_err());
        assert_eq!(w.pending(), 0);
        w.submit(&path, &1)?;
        w.submit(&path, &2)?;
        assert_eq!(
            w.submit(&path, &3).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        w.flush()?;
        assert_eq!(fs::read(&path)?, b"2");
        w.submit(&dir.join("absent/slot"), &3)?;
        w.submit(&path, &4)?;
        assert_eq!(w.flush().unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(w.pending(), 0);
        assert_eq!(fs::read(&path)?, b"4");
        w.submit(&path, &5)?;
        drop(w);
        assert_eq!(fs::read(&path)?, b"5");
        fs::remove_file(path)?;
        fs::remove_dir(dir)
    }
}

/// RFC 6901 pointer to the first difference, in stable object-key order.
/// The empty string denotes the document root. Missing members and null differ.
pub fn first_difference(expected: &Value, actual: &Value) -> Option<String> {
    match (expected, actual) {
        (Value::Object(a), Value::Object(b)) => {
            for key in a
                .keys()
                .chain(b.keys())
                .collect::<std::collections::BTreeSet<_>>()
            {
                let suffix = match (a.get(key), b.get(key)) {
                    (Some(l), Some(r)) => first_difference(l, r),
                    _ => Some(String::new()),
                };
                if let Some(rest) = suffix {
                    return Some(format!(
                        "/{}{rest}",
                        key.replace('~', "~0").replace('/', "~1")
                    ));
                }
            }
            None
        }
        (Value::Array(a), Value::Array(b)) => {
            for (i, (l, r)) in a.iter().zip(b).enumerate() {
                if let Some(rest) = first_difference(l, r) {
                    return Some(format!("/{i}{rest}"));
                }
            }
            (a.len() != b.len()).then(|| format!("/{}", a.len().min(b.len())))
        }
        _ => (expected != actual).then(String::new),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn missing_null_and_nested_ids_are_distinct() {
        let a = json!({"a/b~":[0,null,3]});
        let b = json!({"a/b~":[0]});
        let path = first_difference(&a, &b).unwrap();
        assert_eq!(path, "/a~1b~0/1");
        assert_eq!(a.pointer(&path), Some(&Value::Null));
        assert_eq!(b.pointer(&path), None);
        assert_eq!(first_difference(&a, &a), None);
        assert_eq!(
            first_difference(&json!({}), &json!({"foo":null})),
            Some("/foo".to_owned())
        );
    }
    #[test]
    fn failed_serialization_keeps_old_save() {
        let dir = std::env::temp_dir().join(format!(
            "gw-save-test-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("slot");
        publish(&path, &json!({"tick":17})).unwrap();
        let invalid = std::collections::BTreeMap::from([((1, 2), 5)]);
        assert!(publish(&path, &invalid).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), r#"{"tick":17}"#);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        publish(&path, &json!(18)).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "18");
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}

/// Game schema revision is independent of the scene format.
#[derive(Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Checkpoint<T> {
    pub game: String,
    pub version: u32,
    pub data: T,
}
/// Each migration upgrades one revision, before deserializing into current types.
pub type Migration = fn(&mut Value) -> Result<(), String>;
pub fn read<T: serde::de::DeserializeOwned>(
    path: &Path,
    game: &str,
    migrations: &[Migration],
    max_bytes: usize,
) -> Result<T, String> {
    use std::io::Read;
    let mut bytes = vec![];
    File::open(path)
        .and_then(|f| {
            f.take((max_bytes as u64).saturating_add(1))
                .read_to_end(&mut bytes)
        })
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.len() > max_bytes {
        return Err("checkpoint exceeds byte budget".into());
    }
    let mut envelope: Checkpoint<Value> =
        serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if envelope.game != game || game.is_empty() {
        return Err("wrong game".into());
    }
    let from = envelope.version.checked_sub(1).ok_or("invalid version")? as usize;
    for (i, upgrade) in migrations
        .get(from..)
        .ok_or("newer save version")?
        .iter()
        .enumerate()
    {
        upgrade(&mut envelope.data)
            .map_err(|e| format!("migration from version {}: {e}", from + i + 1))?;
    }
    serde_json::from_value(envelope.data).map_err(|e| e.to_string())
}
