//! Persistent, deterministic neighbourhood simulation. A step takes a snapshot
//! of perception before agents move. Unique targets are leased in stable ID order.
use super::*;
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Station {
    pub position: Vec3,
    pub capacity: u32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resident {
    pub group: String,
    pub position: Vec3,
    pub facing: Vec3,
    pub speed: f32,
    pub range: f32,
    pub shifts: Vec<(u16, String)>,
    #[serde(default)]
    pub job: Option<String>,
    #[serde(default)]
    pub alert: Option<Alert>,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Alert {
    pub at: Vec3,
    pub expires: u64,
}
#[derive(Clone, Copy)]
pub struct Event {
    pub at: Vec3,
    pub audible: f32,
}
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Community {
    pub stations: BTreeMap<String, Station>,
    pub people: BTreeMap<String, Resident>,
    #[serde(default)]
    pub seconds: u64,
}
#[derive(Clone, Copy, PartialEq)]
enum Action {
    Work,
    Investigate,
    Wait,
}
impl Community {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self
            .stations
            .iter()
            .any(|(k, s)| k.is_empty() || !s.position.is_finite() || s.capacity == 0)
        {
            return Err("invalid station");
        }
        for (id, r) in &self.people {
            if id.is_empty()
                || id.contains('/')
                || !r.position.is_finite()
                || r.facing.try_normalize().is_none()
                || !r.speed.is_finite()
                || r.speed < 0.
                || !r.range.is_finite()
                || r.range < 0.
                || Schedule::new(r.shifts.clone()).is_none()
                || r.shifts.iter().any(|(_, s)| !self.stations.contains_key(s))
                || r.job
                    .as_ref()
                    .is_some_and(|s| !self.stations.contains_key(s))
                || r.alert.is_some_and(|a| !a.at.is_finite())
            {
                return Err("invalid resident or schedule");
            }
        }
        Ok(())
    }
    /// Advance one simulation second. Visibility and navigation are supplied by
    /// the host. Route returns the next reachable waypoint or None to wait.
    pub fn step(
        &mut self,
        events: &[Event],
        mut sight: impl FnMut(Vec3, Vec3) -> bool,
        mut route: impl FnMut(Vec3, Vec3) -> Option<Vec3>,
    ) -> Result<(), &'static str> {
        self.validate()?;
        let now = self.seconds;
        let expires = now.checked_add(12).ok_or("clock overflow")?;
        if events
            .iter()
            .any(|e| !e.at.is_finite() || !e.audible.is_finite() || e.audible < 0.)
        {
            return Err("invalid event");
        }
        let mut groups = BTreeMap::new();
        for r in self.people.values_mut() {
            if r.alert.is_some_and(|a| a.expires <= now) {
                r.alert = None;
            }
            let forward = r.facing.normalize();
            if let Some(e) = events
                .iter()
                .filter(|e| {
                    let delta = e.at - r.position;
                    let d = delta.length();
                    (e.audible > 0. && d <= e.audible)
                        || (d <= r.range
                            && forward.dot(delta) >= 0.5 * d
                            && sight(r.position, e.at))
                })
                .min_by(|a, b| {
                    a.at.distance_squared(r.position)
                        .total_cmp(&b.at.distance_squared(r.position))
                })
            {
                let a = Alert { at: e.at, expires };
                r.alert = Some(a);
                if !r.group.is_empty() {
                    groups.entry(r.group.clone()).or_insert(a);
                }
            }
        }
        let mut seats: BTreeMap<_, _> = self
            .stations
            .iter()
            .map(|(id, s)| (id, s.capacity))
            .collect();
        use Action::*;
        let tree = Behaviour::Utility(
            [Investigate, Work, Wait]
                .map(|x| (x, Behaviour::Action(x)))
                .into(),
        );
        for r in self.people.values_mut() {
            if let Some(&shared) = groups.get(&r.group) {
                if r.alert.is_none_or(|a| a.expires < expires) {
                    r.alert = Some(shared);
                }
            }
            let shift = Schedule::new(r.shifts.clone()).unwrap();
            let job = shift.at(now / 60);
            let free = seats[job] > 0;
            let mut decision = Wait;
            tree.tick(
                &mut decision,
                |_, k| match k {
                    Investigate if r.alert.is_some() => 3.,
                    Work if free => {
                        if r.job.as_ref() == Some(job) {
                            1.5
                        } else {
                            1.
                        }
                    }
                    Wait => 0.,
                    _ => -1.,
                },
                |a, k| {
                    *a = k;
                    Status::Success
                },
            );
            r.job = None;
            let goal = match decision {
                Investigate => r.alert.unwrap().at,
                Work => {
                    *seats.get_mut(job).unwrap() -= 1;
                    r.job = Some(job.clone());
                    self.stations[job].position
                }
                Wait => continue,
            };
            if let Some(p) = route(r.position, goal).filter(|p| p.is_finite()) {
                let d = p - r.position;
                if let Some(axis) = d.try_normalize() {
                    r.facing = axis;
                    r.position += axis * r.speed.min(d.length());
                }
            }
        }
        self.seconds += 1;
        Ok(())
    }
    /// Unloaded residents continue to simulate. Rebind by stable instance ID.
    pub fn apply<T>(&self, world: &mut crate::world::World<T>) -> Result<usize, String> {
        let mut count = 0;
        for (id, r) in &self.people {
            let Some(h) = world.handle(id) else { continue };
            let mut t = world.get(h, "").unwrap().local();
            t.position = r.position;
            t.yaw_deg = r.facing.z.atan2(r.facing.x).to_degrees();
            world.set_local(h, "", t)?;
            count += 1;
        }
        Ok(count)
    }
}
#[test]
fn group_remembers_then_resumes_after_midnight() {
    let mut c = Community {
        seconds: 86398,
        ..Default::default()
    };
    for (name, pos) in [("forge", 1.), ("bed", -1.)] {
        c.stations.insert(
            name.into(),
            Station {
                position: Vec3::X * pos,
                capacity: 1,
            },
        );
    }
    for (id, pos) in [("a", 0.), ("b", 10.)] {
        c.people.insert(
            id.into(),
            Resident {
                group: "smiths".into(),
                position: Vec3::X * pos,
                facing: Vec3::X,
                speed: 1.,
                range: 2.,
                shifts: vec![(0, "bed".into()), (600, "forge".into())],
                job: None,
                alert: None,
            },
        );
    }
    let step = |c: &mut Community, e: &[Event]| c.step(e, |_, _| false, |_, p| Some(p)).unwrap();
    step(
        &mut c,
        &[Event {
            at: Vec3::X,
            audible: 2.,
        }],
    );
    assert_eq!(c.people["b"].position.x, 9.);
    let mut save = c.clone();
    for _ in 0..14 {
        step(&mut c, &[]);
        step(&mut save, &[])
    }
    assert_eq!(c.people["a"].position, save.people["a"].position);
    assert_eq!(c.people["a"].job.as_deref(), Some("bed"));
    assert!(c.people["b"].job.is_none() && c.people["b"].alert.is_none());
}
