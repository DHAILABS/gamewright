//! Nonblocking Unix stream, or bounded queues to blocking stdio workers.
//! Limit work per tick even for a peer that never sends a newline.
use anyhow::{Result, ensure};
use std::{
    collections::VecDeque,
    io::{self, Read, Write},
    path::PathBuf,
    sync::mpsc::{self, Receiver, SyncSender, TryRecvError},
};
#[cfg(unix)]
use std::os::unix::{fs::{MetadataExt, PermissionsExt}, net::{UnixListener, UnixStream}};

const MAX_LINE: usize = 65536;
const MAX_REPLY: usize = 1024 * 1024;
const CHUNK: usize = 8192;

pub enum Message {
    Line(Vec<u8>),
    TooLong,
    Closed,
}

pub struct Transport {
    io: Io,
    bytes: VecDeque<u8>,
    skipping: bool,
    failed: bool,
}

enum Io {
    Stdio { input: Receiver<Vec<u8>>, output: SyncSender<Vec<u8>> },
    #[cfg(unix)]
    Socket {
        listener: Listener,
        peer: Option<UnixStream>,
        output: VecDeque<u8>,
    },
}

#[cfg(unix)]
struct Listener {
    socket: UnixListener,
    path: PathBuf,
    identity: (u64, u64),
}

#[cfg(unix)]
impl Drop for Listener {
    fn drop(&mut self) {
        if let Ok(meta) = self.path.symlink_metadata()
            && self.identity == (meta.dev(), meta.ino())
        {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

impl Transport {
    pub fn open(endpoint: PathBuf) -> Result<Self> {
        let io = if endpoint.as_os_str() == "stdio" {
            let (tx, input) = mpsc::sync_channel(8);
            let (output, rx) = mpsc::sync_channel::<Vec<u8>>(4);
            std::thread::Builder::new().name("drive-in".into()).spawn(move || {
                let mut buf = [0; CHUNK];
                let mut stdin = io::stdin().lock();
                while let Ok(n) = stdin.read(&mut buf) {
                    if n == 0 || tx.send(buf[..n].to_vec()).is_err() { break; }
                }
            })?;
            std::thread::Builder::new().name("drive-out".into()).spawn(move || {
                while let Ok(line) = rx.recv() {
                    let mut out = io::stdout().lock();
                    if out.write_all(&line).and_then(|_| out.flush()).is_err() { break; }
                }
            })?;
            Io::Stdio { input, output }
        } else {
            ensure!(endpoint.is_absolute(), "GW_DRIVE must be stdio or an absolute socket path");
            #[cfg(not(unix))]
            anyhow::bail!("use GW_DRIVE=stdio on this platform");
            #[cfg(unix)]
            {
                let listener = UnixListener::bind(&endpoint)?;
                let meta = endpoint.symlink_metadata()?;
                let listener = Listener {
                    socket: listener, path: endpoint.clone(), identity: (meta.dev(), meta.ino()),
                };
                std::fs::set_permissions(endpoint, std::fs::Permissions::from_mode(0o600))?;
                listener.socket.set_nonblocking(true)?;
                Io::Socket { listener, peer: None, output: VecDeque::new() }
            }
        };
        Ok(Self { io, bytes: VecDeque::new(), skipping: false, failed: false })
    }

    #[cfg(all(test, unix))]
    pub fn channels() -> (Self, SyncSender<Vec<u8>>, Receiver<Vec<u8>>) {
        let (tx, input) = mpsc::sync_channel(16);
        let (output, rx) = mpsc::sync_channel(4);
        let io = Io::Stdio { input, output };
        (Self { io, bytes: VecDeque::new(), skipping: false, failed: false }, tx, rx)
    }

    pub fn reply(&mut self, mut line: Vec<u8>) {
        line.push(b'\n');
        if self.failed { return; }
        self.failed = match &mut self.io {
            Io::Stdio { output, .. } => output.try_send(line).is_err(),
            #[cfg(unix)]
            Io::Socket { peer: Some(peer), output, .. } => {
                output.extend(line);
                output.len() > MAX_REPLY * 2 || !flush(peer, output)
            }
            #[cfg(unix)]
            _ => true,
        }
    }

    pub fn receive(&mut self) -> Option<Message> {
        if !self.failed {
            match self.next() {
                Ok(msg) => return msg,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return None,
                Err(_) => {}
            }
        }
        #[cfg(unix)]
        if let Io::Socket { peer, output, .. } = &mut self.io {
            *peer = None;
            output.clear();
        }
        self.failed = false;
        self.bytes.clear();
        self.skipping = false;
        Some(Message::Closed)
    }

    fn next(&mut self) -> io::Result<Option<Message>> {
        let buffered = self.bytes.contains(&b'\n');
        match &mut self.io {
            Io::Stdio { input, .. } if !buffered => match input.try_recv() {
                Ok(chunk) => self.bytes.extend(chunk),
                Err(TryRecvError::Empty) => return Ok(None),
                Err(TryRecvError::Disconnected) => return Err(io::ErrorKind::BrokenPipe.into()),
            },
            Io::Stdio { .. } => {}
            #[cfg(unix)]
            Io::Socket { listener, peer, output, .. } => {
                if peer.is_none() {
                    let stream = listener.socket.accept()?.0;
                    stream.set_nonblocking(true)?;
                    *peer = Some(stream);
                }
                let stream = peer.as_mut().unwrap();
                if !flush(stream, output) { return Err(io::ErrorKind::BrokenPipe.into()); }
                if !buffered {
                    let mut buf = [0; CHUNK];
                    let n = stream.read(&mut buf)?;
                    if n == 0 { return Err(io::ErrorKind::UnexpectedEof.into()); }
                    self.bytes.extend(&buf[..n]);
                }
            }
        }
        if let Some(end) = self.bytes.iter().position(|&b| b == b'\n') {
            let mut line: Vec<_> = self.bytes.drain(..=end).collect();
            line.pop();
            if std::mem::take(&mut self.skipping) { return Ok(None); }
            return Ok(Some(if end > MAX_LINE { Message::TooLong } else { Message::Line(line) }));
        }
        if self.skipping || self.bytes.len() > MAX_LINE {
            self.bytes.clear();
            if !std::mem::replace(&mut self.skipping, true) { return Ok(Some(Message::TooLong)); }
        }
        Ok(None)
    }
}

#[cfg(unix)]
fn flush(stream: &mut UnixStream, output: &mut VecDeque<u8>) -> bool {
    if output.is_empty() { return true; }
    match stream.write(output.as_slices().0) {
        Ok(0) => false,
        Ok(n) => { output.drain(..n); true }
        Err(e) => e.kind() == io::ErrorKind::WouldBlock,
    }
}
