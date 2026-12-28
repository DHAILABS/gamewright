//! Encrypted datagrams for a trusted party with a pre-shared high-entropy secret.
//! A sender derives a new key on each start. The game still authenticates the
//! session epoch, peer and command sequence to reject stale datagrams.
use ring::{
    aead, hkdf,
    rand::{SecureRandom, SystemRandom},
};
use std::time::Instant;
pub const OVERHEAD: usize = 16 + 8 + 16;
const LIMIT: usize = super::transport::LIMIT;
#[derive(Clone, Copy)]
pub enum Direction {
    Commands,
    Snapshot,
}
impl Direction {
    fn info(self) -> &'static [u8] {
        match self {
            Self::Commands => b"GW3 inputs",
            Self::Snapshot => b"GW3 snapshots",
        }
    }
    fn reverse(self) -> Self {
        match self {
            Self::Commands => Self::Snapshot,
            Self::Snapshot => Self::Commands,
        }
    }
}
pub struct Channel {
    root: hkdf::Prk,
    id: [u8; 16],
    outbound: aead::LessSafeKey,
    kind: Direction,
    next: u64,
}
fn derive(root: &hkdf::Prk, id: &[u8], kind: Direction) -> Option<aead::LessSafeKey> {
    let info = [kind.info(), id];
    let key: aead::UnboundKey = root.expand(&info, &aead::CHACHA20_POLY1305).ok()?.into();
    Some(aead::LessSafeKey::new(key))
}
fn nonce(seq: u64) -> aead::Nonce {
    let mut bytes = [0; 12];
    bytes[4..].copy_from_slice(&seq.to_be_bytes());
    aead::Nonce::assume_unique_for_key(bytes)
}
impl Channel {
    pub fn new(secret: &[u8], kind: Direction) -> Option<Self> {
        if secret.len() < 32 {
            return None;
        }
        let mut id = [0; 16];
        SystemRandom::new().fill(&mut id).ok()?;
        let root =
            hkdf::Salt::new(hkdf::HKDF_SHA256, b"Gamewright private party v3").extract(secret);
        let outbound = derive(&root, &id, kind)?;
        Some(Self {
            root,
            id,
            outbound,
            kind,
            next: 1,
        })
    }
    pub fn seal(&mut self, data: &[u8]) -> Option<Vec<u8>> {
        if data.len() > LIMIT - OVERHEAD || data.is_empty() {
            return None;
        }
        let seq = self.next;
        self.next = self.next.checked_add(1)?;
        let mut packet = Vec::with_capacity(data.len() + OVERHEAD);
        packet.extend(self.id);
        packet.extend(seq.to_be_bytes());
        packet.extend(data);
        let (header, body) = packet.split_at_mut(24);
        let tag = self
            .outbound
            .seal_in_place_separate_tag(nonce(seq), aead::Aad::from(header), body)
            .ok()?;
        packet.extend(tag.as_ref());
        Some(packet)
    }
    pub fn open(&self, data: &[u8]) -> Option<Vec<u8>> {
        if data.len() <= OVERHEAD || data.len() > LIMIT {
            return None;
        }
        let key = derive(&self.root, &data[..16], self.kind.reverse())?;
        let seq = u64::from_be_bytes(data[16..24].try_into().ok()?);
        let mut body = data[24..].to_vec();
        let len = key
            .open_in_place(nonce(seq), aead::Aad::from(&data[..24]), &mut body)
            .ok()?
            .len();
        body.truncate(len);
        Some(body)
    }
}
/// An independent allowance for each sender. Charge the complete datagram.
pub struct Bandwidth {
    rate: u32,
    capacity: u32,
    available: f64,
    last: Instant,
}
impl Bandwidth {
    pub fn new(bytes_per_second: u32, burst: u32, now: Instant) -> Self {
        Self {
            rate: bytes_per_second,
            capacity: burst,
            available: burst.into(),
            last: now,
        }
    }
    pub fn admit(&mut self, bytes: usize, now: Instant) -> bool {
        let delta = now.saturating_duration_since(self.last);
        self.last = self.last.max(now);
        self.available = (self.available + delta.as_secs_f64() * f64::from(self.rate))
            .min(f64::from(self.capacity));
        if self.available < bytes as f64 {
            return false;
        }
        self.available -= bytes as f64;
        true
    }
}
#[test]
fn independent_channels_and_limits() {
    let mut a = Channel::new(&[7; 32], Direction::Commands).unwrap();
    let b = Channel::new(&[7; 32], Direction::Snapshot).unwrap();
    let c = Channel::new(&[6; 32], Direction::Snapshot).unwrap();
    let mut msg = a.seal(b"bell").unwrap();
    assert_ne!(msg, a.seal(b"bell").unwrap());
    assert_eq!(b.open(&msg).unwrap(), b"bell");
    assert!(a.open(&msg).is_none() && c.open(&msg).is_none());
    for i in 0..msg.len() {
        msg[i] ^= 1;
        assert!(b.open(&msg).is_none());
        msg[i] ^= 1;
    }
    assert!(a.seal(&[0; LIMIT]).is_none());
    let t = Instant::now();
    let mut limit = Bandwidth::new(1000, 100, t);
    assert!(limit.admit(100, t));
    assert!(!limit.admit(1, t));
    assert!(limit.admit(50, t + std::time::Duration::from_millis(50)));
    assert!(!limit.admit(1, t));
}
