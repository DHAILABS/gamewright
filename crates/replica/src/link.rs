//! Virtual time transport for deterministic multiplayer integration tests.
//! Use one link per direction. Delays are supplied by a test or a trace.
//! A stream preserves send order, including ties. A datagram can overtake,
//! disappear or arrive twice. There is no wall clock and no socket I/O.
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    Stream { channel: u8, delay_ms: u64 },
    Datagram { delay_ms: u64, copy_ms: Option<u64> },
    Drop,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Capacity,
    Overflow,
    Rewind,
}

pub struct Link<T> {
    now: u64,
    capacity: usize,
    next: u64,
    streams: BTreeMap<u8, u64>,
    pending: BTreeMap<(u64, u64), T>,
}

impl<T> Link<T> {
    pub fn new(capacity: usize) -> Self {
        Self {
            now: 0,
            capacity,
            next: 0,
            streams: Default::default(),
            pending: Default::default(),
        }
    }
    /// Discard every packet from the old session. Keep the clock monotonic.
    pub fn disconnect(&mut self) -> usize {
        self.streams.clear();
        self.next = 0;
        let n = self.pending.len();
        self.pending.clear();
        n
    }
    pub fn next_due(&self) -> Option<u64> {
        self.pending.first_key_value().map(|(&(t, _), _)| t)
    }
    /// Return all due packets with their original delivery times.
    pub fn advance(&mut self, ms: u64) -> Result<Vec<(u64, T)>, Error> {
        if ms < self.now {
            return Err(Error::Rewind);
        }
        self.now = ms;
        let mut out = Vec::new();
        while self.next_due().is_some_and(|t| t <= ms) {
            let ((t, _), packet) = self.pending.pop_first().unwrap();
            out.push((t, packet));
        }
        Ok(out)
    }
    /// Both delays are relative to the current virtual time. Rejection
    /// schedules neither copy and leaves channel order intact.
    pub fn send(&mut self, packet: T, delivery: Delivery) -> Result<(), Error>
    where
        T: Clone,
    {
        let due = |delay| self.now.checked_add(delay).ok_or(Error::Overflow);
        let (at, copy, stream) = match delivery {
            Delivery::Drop => return Ok(()),
            Delivery::Stream { channel, delay_ms } => (
                due(delay_ms)?.max(self.streams.get(&channel).copied().unwrap_or(0)),
                None,
                Some(channel),
            ),
            Delivery::Datagram { delay_ms, copy_ms } => {
                (due(delay_ms)?, copy_ms.map(due).transpose()?, None)
            }
        };
        let count = 1 + usize::from(copy.is_some());
        if count > self.capacity - self.pending.len() {
            return Err(Error::Capacity);
        }
        let next = self.next.checked_add(count as u64).ok_or(Error::Overflow)?;
        if let Some(channel) = stream {
            self.streams.insert(channel, at);
        }
        if let Some(t) = copy {
            self.pending.insert((t, self.next + 1), packet.clone());
        }
        self.pending.insert((at, self.next), packet);
        self.next = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Delivery::*, *};
    #[test]
    fn ordered_streams_are_independent() {
        let mut link = Link::new(6);
        for (id, channel, delay_ms) in [(1, 0, 40), (2, 0, 3), (3, 1, 10)] {
            link.send(id, Stream { channel, delay_ms }).unwrap();
        }
        link.send(
            4,
            Datagram {
                delay_ms: 5,
                copy_ms: Some(40),
            },
        )
        .unwrap();
        link.send(5, Drop).unwrap();
        assert_eq!(link.advance(39), Ok(vec![(5, 4), (10, 3)]));
        assert_eq!(link.advance(40), Ok(vec![(40, 1), (40, 2), (40, 4)]));
        assert_eq!(link.next_due(), None);
    }
    #[test]
    fn send_is_atomic_and_disconnect_resets_order() {
        let mut link = Link::new(1);
        let stream = |delay_ms| Stream {
            channel: 0,
            delay_ms,
        };
        assert_eq!(
            link.send(
                1,
                Datagram {
                    delay_ms: 1,
                    copy_ms: Some(0)
                }
            ),
            Err(Error::Capacity)
        );
        link.send(2, stream(100)).unwrap();
        assert_eq!(link.disconnect(), 1);
        link.advance(1).unwrap();
        assert_eq!(link.advance(0), Err(Error::Rewind));
        assert_eq!(link.send(3, stream(u64::MAX)), Err(Error::Overflow));
        link.send(4, stream(0)).unwrap();
        assert_eq!(link.advance(100), Ok(vec![(1, 4)]));
    }
}
