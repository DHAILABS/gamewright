//! Bounded transport recovery. A fresh attempt gets a unique ticket. An
//! expired ticket can never bring a cancelled connection back into service.
//! No commands are retained or replayed here.
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ticket(u32);
impl Ticket {
    pub fn number(self) -> u32 {
        self.0
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Waiting(Instant),
    Connecting(Ticket),
    Restored,
    Cancelled,
    Exhausted,
}
pub struct Recovery {
    state: State,
    delays: std::vec::IntoIter<Duration>,
    issued: u32,
}
impl Recovery {
    /// Begin with one immediate attempt, followed by one retry per delay.
    pub fn new(now: Instant, delays: Vec<Duration>) -> Self {
        Self {
            state: State::Waiting(now),
            delays: delays.into_iter(),
            issued: 0,
        }
    }
    pub fn state(&self) -> State {
        self.state
    }
    pub fn poll(&mut self, now: Instant) -> Option<Ticket> {
        if !matches!(self.state,State::Waiting(due) if due<=now) {
            return None;
        }
        self.issued = self.issued.checked_add(1)?;
        let ticket = Ticket(self.issued);
        self.state = State::Connecting(ticket);
        Some(ticket)
    }
    pub fn cancel(&mut self) {
        if matches!(self.state, State::Waiting(_) | State::Connecting(_)) {
            self.state = State::Cancelled;
        }
    }
    /// Returns true only for the active attempt. The caller must also verify
    /// the remote identity before accepting the new connection.
    pub fn finish(&mut self, ticket: Ticket, result: Outcome, now: Instant) -> bool {
        if self.state != State::Connecting(ticket) {
            return false;
        }
        self.state = match result {
            Outcome::Accepted => State::Restored,
            Outcome::Rejected => State::Exhausted,
            Outcome::Temporary => self
                .delays
                .next()
                .and_then(|delay| now.checked_add(delay))
                .map_or(State::Exhausted, State::Waiting),
        };
        true
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Accepted,
    Temporary,
    Rejected,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retries_are_bounded_and_late_replies_are_inert() {
        let now = Instant::now();
        let delay = Duration::from_secs(2);
        let mut r = Recovery::new(now, vec![delay]);
        let first = r.poll(now).unwrap();
        assert!(r.poll(now + delay).is_none());
        assert!(r.finish(first, Outcome::Temporary, now));
        assert!(r.poll(now).is_none());
        let second = r.poll(now + delay).unwrap();
        assert_eq!(second.number(), 2);
        assert!(!r.finish(first, Outcome::Accepted, now));
        assert!(r.finish(second, Outcome::Temporary, now));
        assert_eq!(r.state(), State::Exhausted);
        assert!(r.poll(now + delay * 5).is_none());
    }
    #[test]
    fn cancel_refuse_and_accept_end_recovery() {
        let now = Instant::now();
        for outcome in [None, Some(Outcome::Rejected), Some(Outcome::Accepted)] {
            let mut r = Recovery::new(now, vec![Duration::ZERO]);
            let ticket = r.poll(now).unwrap();
            if let Some(outcome) = outcome {
                assert!(r.finish(ticket, outcome, now))
            } else {
                r.cancel()
            }
            assert!(!r.finish(ticket, Outcome::Temporary, now));
            assert!(r.poll(now).is_none());
        }
    }
}
