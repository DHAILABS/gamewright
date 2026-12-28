//! Connected UDP for trusted sessions. Payload framing and identity checks
//! live above this layer. No encryption, retries or Internet matchmaking.
use std::{io, net::UdpSocket};
pub const LIMIT: usize = 1200;
pub struct Peer(UdpSocket);
impl Peer {
    pub fn connected(socket: UdpSocket) -> io::Result<Self> {
        socket.peer_addr()?;
        socket.set_nonblocking(true)?;
        Ok(Self(socket))
    }
    pub fn send(&self, bytes: &[u8]) -> io::Result<()> {
        if bytes.is_empty() || bytes.len() > LIMIT {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        if self.0.send(bytes)? != bytes.len() {
            return Err(io::ErrorKind::WriteZero.into());
        }
        Ok(())
    }
    pub fn receive(&self) -> io::Result<Option<Vec<u8>>> {
        let mut buf = [0; LIMIT + 1];
        match self.0.recv(&mut buf) {
            Ok(n @ 1..=LIMIT) => Ok(Some(buf[..n].to_vec())),
            Ok(_) => Err(io::ErrorKind::InvalidData.into()),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(None),
            Err(e) => Err(e),
        }
    }
}
/// Apply contiguous inputs for a single owner. Reassignment starts a fresh
/// sequence space and advances the server revision.
pub struct Authority<K, T> {
    owner: K,
    state: T,
    through: u64,
    revision: u64,
}
impl<K: Eq, T> Authority<K, T> {
    pub fn new(owner: K, state: T) -> Self {
        Self {
            owner,
            state,
            through: 0,
            revision: 0,
        }
    }
    pub fn transfer(&mut self, owner: K) -> bool {
        let Some(next) = self.revision.checked_add(1) else {
            return false;
        };
        self.owner = owner;
        self.through = 0;
        self.revision = next;
        true
    }
    pub fn input(&mut self, sender: &K, sequence: u64, step: impl FnOnce(&T) -> Option<T>) -> bool {
        if sender != &self.owner || self.through.checked_add(1) != Some(sequence) {
            return false;
        }
        let Some(next) = self.revision.checked_add(1) else {
            return false;
        };
        let Some(result) = step(&self.state) else {
            return false;
        };
        self.state = result;
        self.revision = next;
        self.through = sequence;
        true
    }
    pub fn snapshot(&self) -> (u64, u64, &T) {
        (self.revision, self.through, &self.state)
    }
}
#[test]
fn owner_predicts_receives_correction_and_remote_interpolates() -> io::Result<()> {
    use crate::{motion::Track, prediction::Prediction};
    use std::time::{Duration, Instant};
    let a = UdpSocket::bind("127.0.0.1:0")?;
    let b = UdpSocket::bind("127.0.0.1:0")?;
    a.connect(b.local_addr()?)?;
    b.connect(a.local_addr()?)?;
    let (a, b) = (Peer::connected(a)?, Peer::connected(b)?);
    let get = |peer: &Peer| -> io::Result<Vec<u8>> {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(2) {
            if let Some(p) = peer.receive()? {
                return Ok(p);
            }
            std::thread::yield_now();
        }
        Err(io::ErrorKind::TimedOut.into())
    };
    let mut server = Authority::new(7, 0u8);
    let mut local = Prediction::new(0u8, 0, 0, 8);
    let step = |x: &mut u8, v: &u8| *x += *v;
    let seq = local.predict(8, step).unwrap();
    a.send(&[seq as u8, 8])?;
    local.predict(2, step);
    let packet = get(&b)?;
    assert!(!server.input(&9, seq, |_| Some(22)));
    assert!(server.input(&7, packet[0] as u64, |_| Some(packet[1].min(6))));
    assert!(!server.input(&7, seq, |_| Some(10)));
    let (revision, ack, state) = server.snapshot();
    b.send(&[revision as u8, ack as u8, *state])?;
    let response = get(&a)?;
    assert!(local.reconcile(response[0] as u64, response[1] as u64, response[2], step));
    assert_eq!(*local.state(), 8);
    let mut remote = Track::new(0, 0, [0.]).unwrap();
    remote.push(revision, 100, [*state as f32], 20., 1.);
    assert!((remote.advance(0.05)[0] - 3.).abs() < 0.001);
    assert!(server.transfer(9));
    assert!(!server.input(&7, 1, |_| Some(0)));
    assert!(a.send(&[0; LIMIT + 1]).is_err());
    Ok(())
}
