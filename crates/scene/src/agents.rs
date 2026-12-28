//! Deterministic perception, schedules and reactive behaviour trees.
pub mod community;
use glam::Vec3;
use std::collections::BTreeMap;
#[derive(Clone, Copy, Debug)]
pub struct Observation {
    pub position: Vec3,
    pub time: f64,
}
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub eye: Vec3,
    pub forward: Vec3,
    pub range: f32,
    pub half_angle: f32,
}
pub struct Memory<K> {
    seen: BTreeMap<K, Observation>,
    now: f64,
    retention: f64,
}
impl<K: Ord + Copy> Memory<K> {
    pub fn new(retention: f64) -> Option<Self> {
        (retention.is_finite() && retention >= 0.).then_some(Self {
            seen: BTreeMap::new(),
            now: 0.,
            retention,
        })
    }
    pub fn recall(&self, key: K) -> Option<Observation> {
        self.seen.get(&key).copied()
    }
    pub fn observe(
        &mut self,
        time: f64,
        view: View,
        candidates: impl IntoIterator<Item = (K, Vec3)>,
        mut visible: impl FnMut(Vec3, Vec3) -> bool,
    ) -> Result<usize, &'static str> {
        let Some(axis) = view.forward.try_normalize() else {
            return Err("invalid direction");
        };
        if !time.is_finite()
            || time < self.now
            || !view.eye.is_finite()
            || !view.range.is_finite()
            || view.range < 0.
            || !(0.0..=std::f32::consts::PI).contains(&view.half_angle)
        {
            return Err("invalid observation");
        }
        self.now = time;
        self.seen.retain(|_, o| time - o.time <= self.retention);
        let mut count = 0;
        let cosine = view.half_angle.cos();
        for (key, position) in candidates {
            let v = position - view.eye;
            let d = v.length();
            if d <= view.range && v.dot(axis) >= cosine * d && visible(view.eye, position) {
                self.seen.insert(key, Observation { position, time });
                count += 1;
            }
        }
        Ok(count)
    }
}
/// Sorted minutes after midnight. Before the first appointment, yesterday's
/// final activity is still active.
pub struct Schedule<A>(Vec<(u16, A)>);
impl<A> Schedule<A> {
    pub fn new(entries: Vec<(u16, A)>) -> Option<Self> {
        (!entries.is_empty()
            && entries.iter().all(|(m, _)| *m < 1440)
            && entries.windows(2).all(|p| p[0].0 < p[1].0))
        .then_some(Self(entries))
    }
    pub fn at(&self, minute: u64) -> &A {
        let end = self
            .0
            .partition_point(|(m, _)| u64::from(*m) <= minute % 1440);
        &self.0[if end == 0 { self.0.len() - 1 } else { end - 1 }].1
    }
}
#[derive(Debug, PartialEq, Eq)]
pub enum Status {
    Success,
    Running,
    Failure,
}
/// Reactive evaluation starts at the root each tick. Keep ongoing action
/// progress on the agent. Utility ties preserve author order.
pub enum Behaviour<K> {
    Action(K),
    Sequence(Vec<Self>),
    Selector(Vec<Self>),
    Utility(Vec<(K, Self)>),
}
impl<K: Copy> Behaviour<K> {
    pub fn tick<B>(
        &self,
        board: &mut B,
        score: impl Fn(&B, K) -> f32,
        mut act: impl FnMut(&mut B, K) -> Status,
    ) -> Status {
        self.visit(board, &score, &mut act)
    }
    fn visit<B>(
        &self,
        b: &mut B,
        score: &impl Fn(&B, K) -> f32,
        act: &mut impl FnMut(&mut B, K) -> Status,
    ) -> Status {
        match self {
            Self::Action(k) => act(b, *k),
            Self::Sequence(nodes) => {
                for n in nodes {
                    let s = n.visit(b, score, act);
                    if s != Status::Success {
                        return s;
                    }
                }
                Status::Success
            }
            Self::Selector(nodes) => {
                for n in nodes {
                    let s = n.visit(b, score, act);
                    if s != Status::Failure {
                        return s;
                    }
                }
                Status::Failure
            }
            Self::Utility(items) => {
                let mut best = None;
                let mut high = f32::NEG_INFINITY;
                for (key, node) in items {
                    let s = score(b, *key);
                    if s.is_finite() && s > high {
                        best = Some(node);
                        high = s;
                    }
                }
                best.map_or(Status::Failure, |n| n.visit(b, score, act))
            }
        }
    }
}
#[test]
fn remembers_behind_a_wall_then_resumes_schedule() {
    let mut m = Memory::new(2.).unwrap();
    let view = View {
        eye: Vec3::ZERO,
        forward: Vec3::X,
        range: 3.,
        half_angle: 0.8,
    };
    let actors = [(1, Vec3::X), (2, Vec3::NEG_X), (3, Vec3::X * 6.)];
    assert_eq!(m.observe(1., view, actors, |_, _| true), Ok(1));
    assert_eq!(m.observe(2., view, actors, |_, _| false), Ok(0));
    assert_eq!(m.recall(1).unwrap().time, 1.);
    let schedule = Schedule::new(vec![(480, "market"), (1200, "home")]).unwrap();
    assert_eq!(schedule.at(1441), &"home");
    assert_eq!(schedule.at(480), &"market");
    use Behaviour::*;
    let tree = Selector(vec![
        Sequence(vec![Action(0), Action(1)]),
        Utility(vec![(2, Action(2)), (3, Action(3))]),
    ]);
    for (time, expected) in [(2., 1), (3.1, 3)] {
        m.observe(time, view, [], |_, _| false).unwrap();
        let mut chosen = 0;
        tree.tick(
            &mut chosen,
            |_, k| k as f32,
            |slot, k| {
                if k == 0 {
                    return if m.recall(1).is_some() {
                        Status::Success
                    } else {
                        Status::Failure
                    };
                }
                *slot = k;
                Status::Running
            },
        );
        assert_eq!(chosen, expected);
    }
}
