//! Small authoritative snapshots over trusted datagrams. Identity comes from
//! the caller's connection, never from a packet. Rekey the connection on server
//! restart. This protocol does not provide authentication or encryption.
//!
//! Send Client::poll output through a connected Peer. Return Server::reply
//! to the same peer. Updates can be lost, duplicated or reordered. Reconnecting
//! drops local unconfirmed actions and fetches the server's complete state.
use super::transport::LIMIT;
use std::collections::{BTreeMap, VecDeque};

const HEADER: usize = 28;
pub const PAYLOAD: usize = LIMIT - HEADER;
const SYNC: u8 = 1;
const INPUT: u8 = 2;
const SNAPSHOT: u8 = 3;
struct Packet<'a> {
    kind: u8,
    epoch: u64,
    seq: u64,
    revision: u64,
    bytes: &'a [u8],
}
impl Packet<'_> {
    fn encode(&self) -> Vec<u8> {
        let mut out = vec![b'G', b'W', 1, self.kind];
        for n in [self.epoch, self.seq, self.revision] {
            out.extend(n.to_le_bytes());
        }
        out.extend(self.bytes);
        out
    }
    fn parse(data: &[u8]) -> Option<Packet<'_>> {
        if !(HEADER..=LIMIT).contains(&data.len()) || data[..3] != [b'G', b'W', 1] {
            return None;
        }
        let read = |i: usize| u64::from_le_bytes(data[i..i + 8].try_into().unwrap());
        Some(Packet {
            kind: data[3],
            epoch: read(4),
            seq: read(12),
            revision: read(20),
            bytes: &data[HEADER..],
        })
    }
}

#[derive(Default)]
struct Owner {
    epoch: u64,
    through: u64,
}
/// Register trusted owners up front. Session memory is bounded by that roster.
pub struct Server<K> {
    owners: BTreeMap<K, Owner>,
    revision: u64,
    state: Vec<u8>,
}
impl<K: Ord> Server<K> {
    pub fn new(owners: impl IntoIterator<Item = K>, state: Vec<u8>) -> Option<Self> {
        (state.len() <= PAYLOAD).then(|| Self {
            owners: owners.into_iter().map(|k| (k, Owner::default())).collect(),
            state,
            revision: 0,
        })
    }
    pub fn snapshot(&self) -> (u64, &[u8]) {
        (self.revision, &self.state)
    }
    /// Publish server-driven changes between player inputs.
    pub fn publish(&mut self, state: Vec<u8>) -> bool {
        let Some(next) = self.revision.checked_add(1) else {
            return false;
        };
        if state.len() > PAYLOAD {
            return false;
        }
        self.revision = next;
        self.state = state;
        true
    }
    /// Compute a new snapshot from current state and an ordered input. Return
    /// None to consume a refused command without changing the game. A future
    /// input receives the last contiguous acknowledgement, prompting retry.
    pub fn reply(
        &mut self,
        owner: &K,
        data: &[u8],
        step: impl FnOnce(&[u8], &[u8]) -> Option<Vec<u8>>,
    ) -> Option<Vec<u8>> {
        let p = Packet::parse(data)?;
        let slot = self.owners.get_mut(owner)?;
        if p.epoch == 0 || p.epoch < slot.epoch || p.revision != 0 {
            return None;
        }
        match p.kind {
            SYNC if p.seq == 0 && p.bytes.is_empty() => {
                if p.epoch > slot.epoch {
                    slot.epoch = p.epoch;
                    slot.through = 0;
                }
            }
            INPUT if p.epoch == slot.epoch && p.seq != 0 && !p.bytes.is_empty() => {
                if slot.through.checked_add(1) == Some(p.seq) {
                    let revision = self.revision.checked_add(1)?;
                    if let Some(next) = step(&self.state, p.bytes) {
                        if next.len() > PAYLOAD {
                            return None;
                        }
                        self.state = next;
                    }
                    self.revision = revision;
                    slot.through = p.seq;
                }
            }
            _ => return None,
        }
        Some(
            Packet {
                kind: SNAPSHOT,
                epoch: p.epoch,
                seq: slot.through,
                revision: self.revision,
                bytes: &self.state,
            }
            .encode(),
        )
    }
}

struct Pending {
    seq: u64,
    bytes: Vec<u8>,
}
/// Bounded FIFO for infrequent reliable actions. Use prediction and motion
/// tracks separately for continuous movement. Times are monotonic milliseconds.
pub struct Client {
    epoch: u64,
    issued: u64,
    through: u64,
    revision: u64,
    pending: VecDeque<Pending>,
    capacity: usize,
    snapshot: Option<Vec<u8>>,
    due: u64,
}
impl Client {
    pub fn new(epoch: u64, capacity: usize) -> Option<Self> {
        (epoch > 0 && capacity > 0).then(|| Self {
            epoch,
            issued: 0,
            through: 0,
            revision: 0,
            pending: VecDeque::new(),
            capacity,
            snapshot: None,
            due: 0,
        })
    }
    pub fn reconnect(&mut self) -> bool {
        let Some(next) = self.epoch.checked_add(1) else {
            return false;
        };
        self.epoch = next;
        self.snapshot = None;
        self.pending.clear();
        self.issued = 0;
        self.through = 0;
        self.due = 0;
        true
    }
    pub fn snapshot(&self) -> Option<(u64, &[u8])> {
        Some((self.revision, self.snapshot.as_deref()?))
    }
    pub fn pending(&self) -> usize {
        self.pending.len()
    }
    pub fn queue(&mut self, input: &[u8]) -> Option<u64> {
        if self.snapshot.is_none()
            || self.pending.len() >= self.capacity
            || !(1..=PAYLOAD).contains(&input.len())
        {
            return None;
        }
        self.issued = self.issued.checked_add(1)?;
        if self.pending.is_empty() {
            self.due = 0;
        }
        self.pending.push_back(Pending {
            seq: self.issued,
            bytes: input.to_vec(),
        });
        Some(self.issued)
    }
    /// Retransmit the oldest missing input or request a fresh snapshot while idle.
    pub fn poll(&mut self, now_ms: u64, retry_ms: u64) -> Option<Vec<u8>> {
        if now_ms < self.due {
            return None;
        }
        self.due = now_ms.saturating_add(retry_ms.max(1));
        let (kind, seq, bytes) = self
            .pending
            .front()
            .map_or((SYNC, 0, &[][..]), |p| (INPUT, p.seq, p.bytes.as_slice()));
        Some(
            Packet {
                kind,
                epoch: self.epoch,
                seq,
                revision: 0,
                bytes,
            }
            .encode(),
        )
    }
    pub fn accept(&mut self, data: &[u8]) -> bool {
        let Some(p) = Packet::parse(data) else {
            return false;
        };
        if p.kind != SNAPSHOT
            || p.epoch != self.epoch
            || p.revision < self.revision
            || p.seq < self.through
            || p.seq > self.issued
            || (p.revision == self.revision && self.snapshot.is_some())
        {
            return false;
        }
        if p.seq > self.through {
            while self.pending.front().is_some_and(|a| a.seq <= p.seq) {
                self.pending.pop_front();
            }
            self.due = 0;
        }
        self.through = p.seq;
        self.revision = p.revision;
        self.snapshot = Some(p.bytes.to_vec());
        true
    }
}

#[test]
fn two_owners_reorder_loss_refusal_and_epoch_fence() {
    let mut server = Server::new([1, 2], vec![0]).unwrap();
    let mut a = Client::new(1, 2).unwrap();
    let mut b = Client::new(1, 2).unwrap();
    let add = |x: &[u8], y: &[u8]| Some(vec![x[0].checked_add(y[0])?]);
    assert_eq!(a.queue(&[1]), None);
    let sync = a.poll(0, 50).unwrap();
    for n in 0..sync.len() {
        assert!(server.reply(&1, &sync[..n], add).is_none());
    }
    assert!(server.reply(&3, &sync, add).is_none());
    assert!(a.accept(&server.reply(&1, &sync, add).unwrap()));
    let join = b.poll(0, 50).unwrap();
    assert!(b.accept(&server.reply(&2, &join, add).unwrap()));
    assert_eq!(a.queue(&[2]), Some(1));
    assert_eq!(a.queue(&[255]), Some(2));
    assert_eq!(a.queue(&[1]), None);
    let first = a.poll(2, 50).unwrap();
    let delayed = server.reply(&1, &first, add).unwrap();
    assert!(a.poll(51, 50).is_none());
    b.queue(&[3]);
    let other = server.reply(&2, &b.poll(12, 50).unwrap(), add).unwrap();
    assert!(b.accept(&other));
    let retry = a.poll(52, 50).unwrap();
    assert!(a.accept(&server.reply(&1, &retry, add).unwrap()));
    assert!(!a.accept(&delayed));
    assert_eq!(a.pending(), 1);
    let refused = server.reply(&1, &a.poll(53, 50).unwrap(), add).unwrap();
    assert!(a.accept(&refused));
    assert_eq!(a.pending(), 0);
    assert_eq!(server.snapshot(), (3, &[5][..]));
    a.queue(&[6]);
    let abandoned = a.poll(54, 50).unwrap();
    assert!(a.reconnect());
    let fresh = server.reply(&1, &a.poll(60, 50).unwrap(), add).unwrap();
    assert!(a.accept(&fresh));
    assert!(server.reply(&1, &abandoned, add).is_none());
    assert!(!a.accept(&refused));
    assert_eq!(a.snapshot(), Some(server.snapshot()));
    assert!(!server.publish(vec![0; PAYLOAD + 1]));
}
