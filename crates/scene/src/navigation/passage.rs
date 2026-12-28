//! Single-file traversal for a constrained navigation link.
//!
//! Supply a centre line from a staging point on one side to an exit on
//! the other. Waiting agents stay outside the swept lane. Enqueue them
//! in simulation order after reaching their staging points.
use super::{Failure, Follower, Progress};
use glam::Vec2;
use std::collections::VecDeque;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Forward,
    Reverse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Waiting(usize),
    Inside,
    Full,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step<K> {
    Idle,
    Waiting(K),
    Moving(K, Vec2),
    Blocked(K, Vec2),
    Exited(K, Vec2),
}

pub struct Passage<K> {
    path: Vec<Vec2>,
    capacity: usize,
    waiting: VecDeque<(K, Direction)>,
    active: Option<(K, Follower)>,
}
impl<K: Copy + Eq> Passage<K> {
    pub fn new(path: Vec<Vec2>, capacity: usize) -> Result<Self, Failure> {
        if capacity == 0
            || path.len() < 2
            || path.first() == path.last()
            || path.windows(2).any(|p| !p[0].distance(p[1]).is_finite())
        {
            return Err(Failure::Invalid);
        }
        Ok(Self {
            path,
            capacity,
            waiting: VecDeque::new(),
            active: None,
        })
    }
    pub fn occupied(&self) -> Option<K> {
        self.active.as_ref().map(|a| a.0)
    }
    /// A duplicate does not change priority or reverse an existing trip.
    /// Capacity includes an actor already inside.
    pub fn request(&mut self, id: K, direction: Direction) -> Place {
        if self.occupied() == Some(id) {
            return Place::Inside;
        }
        if let Some(i) = self.waiting.iter().position(|v| v.0 == id) {
            return Place::Waiting(i);
        }
        let n = self.waiting.len();
        if n + usize::from(self.active.is_some()) >= self.capacity {
            return Place::Full;
        }
        self.waiting.push_back((id, direction));
        Place::Waiting(n)
    }
    /// Only use this for actors removed from the world. An occupant
    /// changing goals must clear the lane before another actor enters.
    pub fn despawn(&mut self, id: K) {
        if self.occupied() == Some(id) {
            self.active = None;
        }
        self.cancel_wait(id);
    }
    pub fn cancel_wait(&mut self, id: K) -> bool {
        let n = self.waiting.len();
        self.waiting.retain(|&(other, _)| other != id);
        n != self.waiting.len()
    }
    /// Closing stops new admissions immediately but allows the current
    /// occupant to leave. A physical obstruction stops even the occupant.
    /// A complete path sweep precedes admission. Every step rechecks its
    /// own segment. Never admit two actors in the same simulation step.
    pub fn advance(
        &mut self,
        open: bool,
        distance: f32,
        mut clear: impl FnMut(Vec2, Vec2) -> bool,
    ) -> Result<Step<K>, Failure> {
        if !distance.is_finite() || distance < 0. {
            return Err(Failure::Invalid);
        }
        if self.active.is_none() {
            let Some(&(id, direction)) = self.waiting.front() else {
                return Ok(Step::Idle);
            };
            if !open || distance == 0. {
                return Ok(Step::Waiting(id));
            }
            let mut line = self.path.clone();
            if direction == Direction::Reverse {
                line.reverse();
            }
            if !line.windows(2).all(|p| clear(p[0], p[1])) {
                return Ok(Step::Waiting(id));
            }
            self.active = Some((id, Follower::new(line)?));
            self.waiting.pop_front();
        }
        let (id, path) = self.active.as_mut().unwrap();
        let id = *id;
        let state = path.advance(distance, clear);
        let p = path.position();
        Ok(match state {
            Progress::Moving => Step::Moving(id, p),
            Progress::Replan => Step::Blocked(id, p),
            Progress::Arrived => {
                self.active = None;
                Step::Exited(id, p)
            }
        })
    }
}
#[cfg(test)]
mod tests {
    use super::{Direction::*, Place::*, *};
    #[test]
    fn closure_drains_the_occupant_and_waiters_keep_their_order() {
        let mut lane = Passage::new(vec![Vec2::ZERO, Vec2::X, Vec2::ONE], 3).unwrap();
        assert_eq!(lane.request(4, Forward), Waiting(0));
        assert_eq!(lane.request(8, Reverse), Waiting(1));
        assert_eq!(lane.request(1, Forward), Waiting(2));
        assert_eq!(lane.request(8, Forward), Waiting(1));
        assert_eq!(lane.request(5, Reverse), Full);
        assert_eq!(
            lane.advance(true, 1., |_, p| p != Vec2::ONE),
            Ok(Step::Waiting(4))
        );
        assert_eq!(lane.occupied(), None);
        assert_eq!(
            lane.advance(true, 1., |_, _| true),
            Ok(Step::Moving(4, Vec2::X))
        );
        assert!(!lane.cancel_wait(4));
        assert_eq!(lane.request(4, Reverse), Inside);
        assert_eq!(
            lane.advance(false, 2., |_, _| false),
            Ok(Step::Blocked(4, Vec2::X))
        );
        assert_eq!(
            lane.advance(false, 2., |_, _| true),
            Ok(Step::Exited(4, Vec2::ONE))
        );
        assert_eq!(lane.advance(false, 2., |_, _| true), Ok(Step::Waiting(8)));
        assert_eq!(
            lane.advance(true, 200., |_, _| true),
            Ok(Step::Exited(8, Vec2::ZERO))
        );
        assert_eq!(
            lane.advance(true, 2., |_, _| true),
            Ok(Step::Exited(1, Vec2::ONE))
        );
        assert_eq!(lane.advance(true, 2., |_, _| true), Ok(Step::Idle));
    }
    #[test]
    fn cancellation_and_invalid_inputs_never_grant_a_turn() {
        assert!(Passage::<i32>::new(vec![Vec2::ZERO, Vec2::NAN], 3).is_err());
        let mut lane = Passage::new(vec![Vec2::ZERO, Vec2::X], 2).unwrap();
        lane.request(2, Forward);
        lane.request(1, Reverse);
        assert!(lane.cancel_wait(2));
        assert_eq!(
            lane.advance(true, f32::NAN, |_, _| true),
            Err(Failure::Invalid)
        );
        assert_eq!(lane.advance(true, 0., |_, _| true), Ok(Step::Waiting(1)));
        assert_eq!(
            lane.advance(true, 0.5, |_, _| true),
            Ok(Step::Moving(1, Vec2::X * 0.5))
        );
        lane.despawn(1);
        assert_eq!(lane.occupied(), None);
    }
}
