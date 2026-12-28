//! The Lantern Archive. An offline exercise of the player path.
use gamewright::Game;
mod layout;
use glam::{Vec2, Vec3};
pub use gw_scene::Pose;
use gw_scene::{
    Body, Ray,
    triggers::{Change, Contacts},
};
pub use layout::{DOOR, Layout, Partition};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const DEMO_TICKS: u32 = 420;
pub const HZ: u32 = 60;
pub const EYE: f32 = 1.52;
const RADIUS: f32 = 0.21;
const REACH: f32 = 2.45;

#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Controls {
    pub forward: i8,
    pub strafe: i8,
    /// Thousandths of a radian, applied once per simulation step.
    pub yaw: i16,
    pub pitch: i16,
    pub interact: bool,
    pub reset: bool,
    /// Test responder refuses this request.
    pub refuse: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    RequestOpen,
    RequestClose,
    Refused,
    Accepted,
    Blocked,
    Miss,
    Busy,
    Collected,
    Reset,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Door(String),
    Relic,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    #[serde(default)]
    pub proximity: Vec<Change<String>>,
    pub x_mm: i32,
    pub z_mm: i32,
    pub yaw_mrad: i32,
    pub pitch_mrad: i32,
    pub doors: BTreeMap<String, DoorState>,
    pub blocked: bool,
    pub aimed: Option<Target>,
    pub collected: bool,
    pub events: Vec<Event>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DoorState {
    pub open: bool,
    pub angle_deg: u16,
    pub pending: Option<Response>,
    pub events: Vec<Event>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Room {
    nearby: Contacts<String>,
    proximity: Vec<Change<String>>,
    layout: Layout,
    doors: BTreeMap<String, DoorState>,
    pub position: Vec2,
    yaw: i32,
    pitch: i32,
    collected: bool,
    blocked: bool,
    controls: Controls,
    events: Vec<Event>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Response {
    want: bool,
    refuse: bool,
    remaining: u8,
}

impl Default for Room {
    fn default() -> Self {
        Self::new(Layout::default()).expect("valid archive")
    }
}
impl Room {
    pub fn new(layout: Layout) -> Result<Self, String> {
        layout.validate()?;
        let room = Self {
            nearby: Default::default(),
            proximity: vec![],
            position: layout.spawn.xz,
            yaw: ((layout.spawn.yaw_deg.to_radians() * 1000.).round() as i32).rem_euclid(6283),
            pitch: -125,
            doors: layout
                .partitions
                .iter()
                .map(|p| (p.id.clone(), DoorState::default()))
                .collect(),
            layout,
            collected: false,
            blocked: false,
            controls: Controls::default(),
            events: vec![],
        };
        if !room.can_stand(room.position) {
            return Err("spawn intersects a collider".into());
        }
        Ok(room)
    }
    pub fn layout(&self) -> &Layout {
        &self.layout
    }
    pub fn relocate(&mut self, layout: Layout) -> Result<(), String> {
        let fresh = Self::new(layout)?;
        if !self.doors.keys().eq(fresh.doors.keys()) {
            return Err("scene changed the saved door IDs".into());
        }
        let previous = std::mem::replace(&mut self.layout, fresh.layout);
        if !self.snapshot_valid() {
            self.layout = previous;
            return Err("scene obstructs saved player".into());
        }
        Ok(())
    }
    pub fn snapshot_valid(&self) -> bool {
        self.layout.validate().is_ok()
            && self.doors.len() == self.layout.partitions.len()
            && self.layout.partitions.iter().all(|p| {
                self.doors.get(&p.id).is_some_and(|d| {
                    d.angle_deg <= DOOR.limit_deg
                        && d.pending
                            .as_ref()
                            .is_none_or(|r| (1..=12).contains(&r.remaining) && r.want != d.open)
                })
            })
            && (0..6283).contains(&self.yaw)
            && (-1350..=1350).contains(&self.pitch)
            && self.can_stand(self.position)
            && self.can_stand_at_spawn()
            && self.controls == Controls::default()
    }
    fn can_stand_at_spawn(&self) -> bool {
        Self::new(self.layout.clone()).is_ok()
    }
    pub fn observation(&self) -> Observation {
        self.observe()
    }
    pub fn yaw(&self) -> f32 {
        self.yaw as f32 / 1000.
    }
    pub fn pitch(&self) -> f32 {
        self.pitch as f32 / 1000.
    }
    fn forward(&self) -> Vec2 {
        Vec2::from_angle(self.yaw()).perp() * -1.
    }
    pub fn aimed(&self) -> Option<Target> {
        let dir = self.forward();
        let slope = self.pitch().tan();
        let ray = Ray {
            origin: Vec3::new(self.position.x, EYE, self.position.y),
            direction: Vec3::new(dir.x, slope, dir.y).normalize(),
            reach: REACH,
        };
        let partitions = self.layout.partitions.iter().flat_map(|p| {
            let [left, right] = p.sides();
            let wall = |r| Body {
                footprint: r,
                heights: [0., 3.6],
                target: None,
            };
            [
                wall(left),
                wall(right),
                Body {
                    footprint: p
                        .pose
                        .rectangle(Vec2::ZERO, Vec2::new(DOOR.opening, DOOR.depth)),
                    heights: [DOOR.lintel, 3.6],
                    target: None,
                },
                Body {
                    footprint: p.leaf(self.doors[&p.id].angle_deg),
                    heights: [DOOR.slab_min.y, DOOR.slab_max.y],
                    target: Some(Target::Door(p.id.clone())),
                },
            ]
        });
        let pedestal = Body {
            footprint: self.layout.pedestal(),
            heights: [0., 0.92],
            target: None,
        };
        let item = (!self.collected).then(|| Body {
            footprint: Pose {
                xz: self.layout.altar,
                yaw_deg: 0.,
            }
            .rectangle(Vec2::ZERO, Vec2::splat(0.46)),
            heights: [1.03, 1.79],
            target: Some(Target::Relic),
        });
        ray.pick(partitions.chain([pedestal]).chain(item))
    }
    fn obstacles(&self) -> impl Clone + Iterator<Item = gw_scene::Rect> + '_ {
        self.layout
            .partitions
            .iter()
            .flat_map(|part| {
                let [left, right] = part.sides();
                [left, right, part.leaf(self.doors[&part.id].angle_deg)]
            })
            .chain([self.layout.pedestal()])
    }
    /// Sample the currently visible door leaves, including pending swings.
    pub fn route(&self, goal: Vec2) -> Result<Vec<Vec2>, gw_scene::navigation::Failure> {
        let obstacles = self.obstacles().collect::<Vec<_>>();
        let planner = gw_scene::navigation::Navigator {
            obstacles: &obstacles,
            radius: RADIUS,
            spacing: 0.2,
            range: 2. * self.layout.half_size.length(),
            max_expansions: 30_000,
        };
        planner.route(self.position, goal, |p| {
            (p.abs() + Vec2::splat(RADIUS))
                .cmple(self.layout.half_size)
                .all()
        })
    }
    fn can_stand(&self, p: Vec2) -> bool {
        (p.abs() + Vec2::splat(RADIUS))
            .cmple(self.layout.half_size)
            .all()
            && !self.layout.pedestal().touches(p, RADIUS)
            && self.layout.partitions.iter().all(|part| {
                !part.sides().iter().any(|r| r.touches(p, RADIUS))
                    && !part.leaf(self.doors[&part.id].angle_deg).touches(p, RADIUS)
            })
    }
    fn action(&mut self, refuse: bool) {
        match self.aimed() {
            None => self.events.push(Event::Miss),
            Some(Target::Relic) => {
                self.collected = true;
                self.events.push(Event::Collected);
            }
            Some(Target::Door(id)) => {
                let d = self.doors.get_mut(&id).unwrap();
                let event = if d.pending.is_some() {
                    Event::Busy
                } else {
                    d.pending = Some(Response {
                        want: !d.open,
                        refuse,
                        remaining: 12,
                    });
                    if d.open {
                        Event::RequestClose
                    } else {
                        Event::RequestOpen
                    }
                };
                d.events.push(event);
                self.events.push(event);
            }
        }
    }
    pub fn advance(&mut self, controls: Controls) -> Observation {
        self.apply(&controls);
        self.step(&mut |_| {});
        self.observe()
    }
}

impl Game for Room {
    type Command = Controls;
    type Event = Event;
    type Observation = Observation;
    fn apply(&mut self, c: &Controls) {
        self.controls = *c;
    }
    fn step(&mut self, emit: &mut dyn FnMut(Event)) {
        let input = std::mem::take(&mut self.controls);
        self.events.clear();
        if input.reset {
            *self = Self::new(self.layout.clone()).expect("validated scene");
            self.events.push(Event::Reset);
        } else {
            for d in self.doors.values_mut() {
                d.events.clear();
                if let Some(p) = &mut d.pending {
                    p.remaining -= 1;
                    if p.remaining == 0 {
                        let event = if p.refuse {
                            Event::Refused
                        } else {
                            d.open = p.want;
                            Event::Accepted
                        };
                        d.events.push(event);
                        self.events.push(event);
                        d.pending = None;
                    }
                }
            }
            self.yaw = (self.yaw + i32::from(input.yaw)).rem_euclid(6283);
            self.pitch = (self.pitch + i32::from(input.pitch)).clamp(-1350, 1350);
            let f = self.forward();
            let motion = (f * input.forward as f32 + f.perp() * input.strafe as f32)
                .normalize_or_zero()
                * 0.045;
            let limit = self.layout.half_size - Vec2::splat(RADIUS);
            let position = gw_scene::move_disk(self.position, motion, RADIUS, self.obstacles())
                .clamp(-limit, limit);
            self.blocked = !position.abs_diff_eq(self.position + motion, 1e-6);
            if self.can_stand(position) {
                self.position = position;
            }
            if input.interact {
                self.action(input.refuse);
            }
            for part in &self.layout.partitions {
                let d = self.doors.get_mut(&part.id).unwrap();
                let opening = d.pending.as_ref().map_or(d.open, |p| p.want);
                let next = if opening {
                    (d.angle_deg + 4).min(DOOR.limit_deg)
                } else {
                    d.angle_deg.saturating_sub(4)
                };
                if part.leaf(next).touches(self.position, RADIUS) {
                    d.events.push(Event::Blocked);
                    self.events.push(Event::Blocked);
                } else {
                    d.angle_deg = next;
                }
            }
        }
        self.proximity.clear();
        self.nearby.distances(
            self.layout
                .partitions
                .iter()
                .map(|p| (p.id.clone(), self.position.distance(p.pose.xz))),
            REACH,
            REACH + 0.1,
            |e| self.proximity.push(e),
        );
        for &event in &self.events {
            emit(event);
        }
    }
    fn observe(&self) -> Observation {
        Observation {
            x_mm: (self.position.x * 1000.).round() as i32,
            z_mm: (self.position.y * 1000.).round() as i32,
            yaw_mrad: self.yaw,
            pitch_mrad: self.pitch,
            doors: self.doors.clone(),
            blocked: self.blocked,
            aimed: self.aimed(),
            collected: self.collected,
            events: self.events.clone(),
            proximity: self.proximity.clone(),
        }
    }
}

/// Automated playthrough uses only movement and interaction. No state injection.
pub fn demo(tick: u32) -> Controls {
    Controls {
        forward: i8::from(matches!(tick,1..=40 | 132..=228 | 366..=405)),
        interact: matches!(tick, 45 | 95 | 249 | 325),
        yaw: match tick {
            281..=319 => 40,
            320 => 11,
            _ => 0,
        },
        refuse: tick == 45,
        ..Controls::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn playthrough() {
        let mut room = Room::default();
        for tick in 1..=DEMO_TICKS {
            let state = room.advance(demo(tick));
            match tick {
                40 => assert_eq!(state.aimed, Some(Target::Door("entrance".into()))),
                57 => assert_eq!(state.events, [Event::Refused]),
                80 => assert_eq!(state.doors["entrance"].angle_deg, 0),
                125 => assert_eq!(state.doors["entrance"].angle_deg, 100),
                249 => assert!(state.collected, "{state:?}"),
                320 => assert_eq!(state.aimed, Some(Target::Door("east".into()))),
                331 => {
                    assert!(state.doors["east"].pending.is_some());
                    assert!(state.doors["entrance"].open);
                    assert!(state.doors["entrance"].pending.is_none());
                }
                DEMO_TICKS => {
                    assert!(state.x_mm > 1700);
                    assert!(
                        state
                            .doors
                            .values()
                            .all(|d| d.open && d.angle_deg == DOOR.limit_deg)
                    );
                }
                _ => {}
            }
        }
    }
    #[test]
    fn moving_a_rotated_partition_moves_collision_and_reach() {
        let mut room = Room::default();
        for tick in 1..=320 {
            room.advance(demo(tick));
        }
        let mut layout = room.layout.clone();
        assert!(!room.can_stand(Vec2::new(1.5, -2.5)));
        layout.partitions[1].pose.xz.x = 2.6;
        room.relocate(layout).unwrap();
        assert!(room.can_stand(Vec2::new(1.5, -2.5)));
        assert!(!room.can_stand(Vec2::new(2.6, -2.5)));
        assert_eq!(room.aimed(), None);
        let mut bad = room.layout.clone();
        bad.partitions[1].pose.xz.x = 0.;
        bad.altar.x = -1.5;
        assert!(room.relocate(bad).is_err());
        assert_eq!(room.layout.partitions[1].pose.xz.x, 2.6);
    }
    #[test]
    fn walls_and_closed_leaf_block_movement() {
        for offset in [0., 1.5, -1.5] {
            let mut room = Room::default();
            room.position.x = offset;
            for _ in 0..200 {
                room.advance(Controls {
                    forward: 1,
                    ..Controls::default()
                });
            }
            assert!(room.position.y > 0. && room.blocked);
        }
    }
    #[test]
    fn no_interaction_through_wall_or_outside_reach() {
        let mut room = Room::default();
        assert_eq!(
            room.advance(Controls {
                interact: true,
                ..Controls::default()
            })
            .events,
            [Event::Miss]
        );
        room.position = Vec2::new(1., 1.);
        assert_eq!(room.aimed(), None);
    }
}

#[cfg(test)]
mod replay_tests {
    use super::*;
    use gamewright::{Input, Run};

    #[test]
    fn batch_and_interactive_match_including_pending_response() {
        let inputs: Vec<_> = (1..=280)
            .map(|tick| Input {
                tick: tick.into(),
                command: demo(tick),
            })
            .collect();
        let mut batch = Run::new(Room::default(), &inputs).unwrap();
        let mut interactive = Room::default();
        let mut events = vec![];
        let mut cursor = 0;
        for checkpoint in [1, 45, 57, 93, 125, 249, 280] {
            batch
                .advance(checkpoint, |record| {
                    events.push((record.tick, record.event))
                })
                .unwrap();
            while cursor < checkpoint as usize {
                interactive.advance(inputs[cursor].command);
                cursor += 1;
            }
            assert_eq!(interactive.observe(), batch.observe());
        }
        assert_eq!(
            events,
            vec![
                (45, Event::RequestOpen),
                (57, Event::Refused),
                (95, Event::RequestOpen),
                (107, Event::Accepted),
                (249, Event::Collected)
            ]
        );
    }

    #[test]
    fn route_tracks_pending_and_closed_leaves() {
        let mut room = Room {
            position: Vec2::Y * 1.6,
            ..Room::default()
        };
        let goal = -Vec2::Y;
        assert!(room.route(goal).is_err());
        let interact = Controls {
            interact: true,
            ..Default::default()
        };
        assert_eq!(room.advance(interact).events, [Event::RequestOpen]);
        assert!(room.route(goal).is_err());
        for _ in 0..30 {
            room.advance(Controls::default());
        }
        assert_eq!(room.route(goal).unwrap(), [room.position, goal]);
        let door = room.doors.get_mut("entrance").unwrap();
        door.open = false;
        for _ in 0..30 {
            room.advance(Controls::default());
        }
        assert_eq!(room.doors["entrance"].angle_deg, 0);
        assert!(room.route(goal).is_err());
    }
    #[test]
    fn swung_leaf_can_be_targeted_and_will_not_close_through_player() {
        let mut room = Room {
            position: Vec2::new(0., 0.5),

            yaw: 4712,
            ..Room::default()
        };
        let door = room.doors.get_mut("entrance").unwrap();
        door.angle_deg = 100;
        door.open = true;
        assert_eq!(room.aimed(), Some(Target::Door("entrance".into())));
        let use_key = Controls {
            interact: true,
            ..Controls::default()
        };
        assert_eq!(room.advance(use_key).events, [Event::RequestClose]);
        assert_eq!(room.advance(use_key).events, [Event::Busy]);
        for _ in 0..30 {
            room.advance(Controls::default());
            assert!(room.can_stand(room.position));
        }
        assert!(room.doors["entrance"].angle_deg > 0);
        assert_eq!(room.observe().events, [Event::Blocked]);
        for _ in 0..50 {
            room.advance(Controls {
                strafe: 1,
                ..Controls::default()
            });
        }
        assert_eq!(room.doors["entrance"].angle_deg, 0);
    }
}
