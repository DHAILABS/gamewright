//! Fixed-step game rules, shared between the real window and recorded inputs.
use anyhow::{Context, Result, ensure};
use glam::{Vec3, vec3};
use gw_scene::{
    camera::Shot,
    character::{
        Root, articulate,
        performer::{Intent, Performer, Pose, Rig},
        social::*,
    },
    gait::rig::humanoid::performance::Mouth,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, f32::consts::PI, fs, path::Path};

pub const N: usize = 32;
pub const STEP: f32 = 1. / 60.;
pub const NAMES: [&str; 6] = ["hakon", "liv", "ivar", "signe", "birk", "runa"];
pub struct Actor {
    pub rig: Rig,
    pub deltas: Vec<Vec3>,
}
pub struct Assets {
    pub rigs: Vec<Actor>,
    pub text: Vec<(String, u32)>,
    pub lines: Vec<Line>,
    pub speech: Vec<Vec<Mouth>>,
}
impl Assets {
    pub fn load(root: &Path) -> Result<Self> {
        let mut data: BTreeMap<String, Rig> =
            serde_json::from_slice(&fs::read(root.join("rigs.json"))?)?;
        let mut rigs = vec![];
        for name in NAMES {
            let rig = data.remove(name).context("rig missing")?;
            ensure!(rig.valid(), "bad {name} rig");
            let bytes = fs::read(root.join(format!("{name}.face")))?;
            ensure!(
                bytes.len() == rig.targets.len() * rig.count * 12,
                "face file length"
            );
            let deltas = bytes
                .chunks_exact(12)
                .map(|v| {
                    Vec3::from_array(std::array::from_fn(|i| {
                        f32::from_le_bytes(v[4 * i..4 * i + 4].try_into().unwrap())
                    }))
                })
                .collect();
            rigs.push(Actor { rig, deltas });
        }
        let text: Vec<(String, u32)> = serde_json::from_slice(&fs::read(root.join("lines.json"))?)?;
        ensure!(text.len() >= 50, "dialogue missing");
        let mut lines = vec![];
        let mut speech = vec![];
        for (i, (_, duration)) in text.iter().enumerate() {
            let bytes = fs::read(root.join(format!("voice{i}.pcm")))?;
            let samples: Vec<_> = bytes
                .chunks_exact(4)
                .map(|p| i16::from_le_bytes([p[0], p[1]]))
                .collect();
            speech.push(articulate(&samples, 48000).context("bad voice")?);
            let speaker = match i {
                1 | 2 | 5 => 1,
                6 | 7 => 2,
                _ => 0,
            };
            let next = match i {
                0 => [Some(1), Some(2)],
                1 => [Some(3), None],
                2 => [Some(4), None],
                4 => [Some(5), None],
                5 => [Some(6), None],
                _ => [None, None],
            };
            lines.push(Line {
                speaker,
                voice: i as u32,
                duration: *duration,
                next,
            });
        }
        Ok(Self {
            rigs,
            text,
            lines,
            speech,
        })
    }
}

#[derive(Default, Serialize, Deserialize, Clone, Copy)]
pub struct Input {
    pub forward: f32,
    pub right: f32,
    pub turn: f32,
    pub pitch: f32,
    pub talk: bool,
    pub choice: Option<bool>,
    pub skip: bool,
    pub drop: bool,
    pub door: bool,
    pub chair: bool,
    pub serve: bool,
    pub direct: bool,
}
#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub struct Game {
    pub tick: u64,
    pub eye: Root,
    pub pitch: f32,
    pub director: bool,
    pub roots: Vec<Root>,
    pub talk: Conversation,
    pub jobs: Jobs,
    pub mug: Prop,
    pub serving: Option<u64>,
    pub holder: usize,
    pub received: Option<(u64, Vec3)>,
    pub door: f32,
    pub opened: bool,
    pub chair: bool,
    pub strikes: u64,
    pub camera: Shot,
    pub cut: u32,
    pub deliveries: u32,
    pub sounds: u32,
}
pub fn home(i: usize) -> Root {
    let (x, z, yaw) = match i {
        0 => (0., -2.085, 0.),
        1 => (0.02, -1.035, PI),
        2 => (1.53, -0.54, 0.36),
        3 => (-2.27, -0.28, -0.68),
        4 => (-1., 1., 0.),
        5 => (1., 1., PI),
        6 => (-2.83, 3.1, -1.2),
        7 => (2.83, 3.1, 1.2),
        _ => {
            let j = i - 8;
            let side = if j % 2 == 0 { 1. } else { -1. };
            let row = j / 8;
            let seat = (j % 8) / 2;
            let x = [3.32, 5.12, 5.55, 7.02][seat] * side;
            let z = [-2.1, 1.25, 3.86][row] + [-0.33, 0.37, -0.39, -0.12][seat];
            (x, z, side * if seat % 2 == 0 { -PI / 2. } else { PI / 2. })
        }
    };
    Root {
        at: vec3(x, 0., z),
        yaw,
    }
}
impl Default for Game {
    fn default() -> Self {
        let mut jobs = Jobs::default();
        for i in 0..N as u32 {
            jobs.residents.insert(i, Mind::new(Task::Work(i)));
        }
        let mut mug = Prop::default();
        mug.at = vec3(-0.196, 1.117, -1.64);
        Self {
            tick: 0,
            eye: Root {
                at: vec3(0.09, 1.61, 7.41),
                yaw: 0.,
            },
            pitch: -0.045,
            director: false,
            roots: (0..N).map(home).collect(),
            talk: Conversation::default(),
            jobs,
            mug,
            serving: None,
            holder: 0,
            received: None,
            door: 0.,
            opened: false,
            chair: false,
            strikes: 0,
            camera: Shot {
                eye: Vec3::ZERO,
                target: Vec3::NEG_Z,
                fov: 64.,
            },
            cut: 1,
            deliveries: 0,
            sounds: 0,
        }
    }
}
pub fn blocked(p: Vec3, open: bool) -> bool {
    let x = p.x.abs();
    x > 7.17
        || p.z < -5.
        || p.z > 9.25
        || ((5.43..6.40).contains(&p.z) && (!open || x > 0.72))
        || (p.z >= 6.4 && x > 3.19)
        || (x < 3.46 && (-2.14..-0.91).contains(&p.z))
        || [4.3, 6.15].iter().any(|&cx| (x - cx).abs() < 0.76)
            && [-2.1, 1.25, 4.2].iter().any(|&cz| (p.z - cz).abs() < 1.1)
}
impl Game {
    pub fn caption(&self, a: &Assets) -> String {
        let Some(i) = self.talk.line() else {
            return "E Talk   G Serve   F Drop   R Chair   O Door   C Camera   F5/F9 Save/Load"
                .into();
        };
        if self.talk.waiting() {
            return "1   Stew please      2   News from the pass?      Q   Leave".into();
        }
        format!(
            "{}    {}    [Q leave]",
            NAMES[a.lines[i as usize].speaker as usize], a.text[i as usize].0
        )
    }
    pub fn step(&mut self, a: &Assets, key: Input) -> Result<()> {
        self.tick += 1;
        let now = self.tick;
        let t = now as f32 * STEP;
        let old = self.talk.generation;
        if key.direct {
            self.director = !self.director;
            self.cut += 1;
        }
        if key.door && !(5.25..6.38).contains(&self.eye.at.z) {
            self.opened = !self.opened;
        }
        self.door += (if self.opened { 1. } else { 0. } - self.door).clamp(-0.024, 0.024);
        self.eye.yaw += key.turn;
        self.pitch = (self.pitch + key.pitch).clamp(-1.25, 1.25);
        let move_by = self.eye.rotation()
            * vec3(-key.right, 0., -key.forward).clamp_length_max(1.)
            * STEP
            * 2.42;
        for delta in [Vec3::X * move_by.x, Vec3::Z * move_by.z] {
            let p = self.eye.at + delta;
            if !blocked(p, self.door > 0.85)
                && self
                    .roots
                    .iter()
                    .all(|r| (r.at - p.with_y(0.)).length_squared() > 0.17)
            {
                self.eye.at = p;
            }
        }
        if key.chair {
            self.chair = !self.chair;
            self.jobs.residents.get_mut(&4).unwrap().duty =
                Task::Work(if self.chair { 7 } else { 4 });
        }
        if key.skip {
            self.talk.stop();
            self.serving = None;
            self.mug.cancel(self.holder as Id);
            self.received = Some((self.tick, self.mug.at));
        } else if key.talk {
            self.talk.start(&a.lines, 0);
        } else if self.talk.line().is_some() {
            self.talk.advance(&a.lines, key.choice.map(|c| (old, c)));
        }
        if key.drop {
            self.strikes += 1;
            if let Some(id) = self.mug.owner() {
                self.mug.release(id, vec3(0.36, 0.55, 1.85));
            }
            self.serving = None;
            self.talk.start(&a.lines, 7);
            for (id, m) in &mut self.jobs.residents {
                m.hear(
                    self.roots[*id as usize].at,
                    self.eye.at.with_y(0.),
                    now,
                    now,
                    7.2,
                );
            }
        }
        if self.talk.generation != old {
            self.cut += 1;
            if let Some(id) = self.talk.line() {
                self.sounds += 1;
                let speaker = a.lines[id as usize].speaker;
                for (who, m) in &mut self.jobs.residents {
                    if *who != speaker && *who < 5 {
                        m.interrupt(
                            now,
                            Task::Listen(speaker),
                            a.lines[id as usize].duration as u64,
                        );
                    }
                }
                if id == 3 {
                    self.jobs.residents.get_mut(&0).unwrap().remember(1, 3);
                }
            }
        }
        if key.serve || self.talk.line() == Some(3) && self.talk.elapsed() == 0 {
            if self.mug.owner().is_none() {
                self.holder = 0;
                self.received = None;
                self.mug.at = vec3(-0.196, 1.117, -1.64);
            }
            self.serving = Some(now);
        }
        self.jobs
            .step(now, |id, station| station != 4 || id != 4 || !self.chair);
        let floor = if self.mug.at.x.abs() < 3.2 && (-1.92..-1.11).contains(&self.mug.at.z) {
            1.117
        } else {
            0.095
        };
        self.mug.tick(now, STEP, floor);
        for i in 4..6 {
            let root = &mut self.roots[i];
            let direction = if i == 4 { 1. } else { -1. };
            let goal = match self.jobs.residents[&(i as Id)].current {
                Task::Work(_) => home(i)
                    .at
                    .with_z(2.37 + direction * 1.88 * (t * 0.57).sin()),
                Task::Seek(_) => home(7).at - Vec3::X,
                _ => root.at,
            };
            let d = goal - root.at;
            let step = d.clamp_length_max(STEP * 1.29);
            if step.length() > 0.001 {
                let diff = (-d.x).atan2(d.z) - root.yaw;
                root.yaw += diff.sin().atan2(diff.cos()).clamp(-0.075, 0.075);
                root.at += step;
            }
        }
        // A transfer is a fixed-tick rule. Draws, skipped frames and LOD
        // decisions never change the authoritative owner. Solve the stationary
        // pair in giver-first order to give the receiver the updated socket.
        if self.serving.is_some() || self.mug.owner().is_some() {
            let mut probes = [Performer::default(), Performer::default()];
            for i in [self.holder, 1 - self.holder] {
                let pose = self.solve(a, &mut probes, i, STEP)?;
                let socket = self.socket(a, i);
                let wrist = pose.wrists[usize::from(i == 0)] + socket;
                if self.mug.owner() == Some(i as Id) {
                    self.mug.follow(i as Id, wrist);
                }
                if let Some(start) = self.serving {
                    let age = self.tick - start;
                    if age >= 28 && self.holder == i && self.mug.owner().is_none() {
                        self.mug.pickup(i as Id, wrist);
                    }
                    if age >= 36 && self.holder == i && self.mug.pending().is_none() {
                        self.mug.offer(i as Id, 1 - i as Id, start + 92);
                    }
                    if age >= 68 && i != self.holder && self.mug.take(i as Id, wrist, self.tick) {
                        self.serving = None;
                        self.holder = i;
                        self.received = Some((self.tick, self.mug.at));
                        self.deliveries += 1;
                    }
                    if age > 96 {
                        self.serving = None;
                    }
                }
            }
        }
        self.camera = self.shot(a);
        Ok(())
    }
    // Keep third-person cameras outside the torso and the head, including
    // the offset of a hunched head from the character's ground position.
    pub fn camera_inside(&self, a: &Assets, eye: Vec3, skip: Option<usize>) -> bool {
        self.roots.iter().enumerate().any(|(i, root)| {
            if Some(i) == skip {
                return false;
            }
            let rig = &a.rigs[i % 6].rig;
            let crown = root.world(rig.pivots[53]);
            let local = root.local(eye);
            let radius = 0.28 + rig.height * 0.045;
            local.y < rig.height && local.with_y(0.).length_squared() < radius * radius
                || (eye - crown).length_squared() < radius * radius
        })
    }
    pub fn shot(&self, a: &Assets) -> Shot {
        if self.director
            && let Some(id) = self.talk.line()
        {
            let j = a.lines[id as usize].speaker as usize;
            let head = |i: usize| self.roots[i].world(a.rigs[i].rig.pivots[53]) - Vec3::Y * 0.046;
            let other = if j == 0 { 1 } else { 0 };
            let cam = gw_scene::direction::dialogue(
                head(j),
                head(other),
                if j == 0 { 0.57 } else { -0.53 },
                32.,
                |p, d| {
                    (1..=60)
                        .find(|&i| {
                            let v = p + d * (i as f32 / 60.);
                            v.x.abs() > 7.27
                                || v.z.abs() > 5.5
                                || v.y < 1.15
                                || v.y > 4.
                                || self.camera_inside(a, v, Some(j))
                        })
                        .map(|i| (i - 1) as f32 / 60.)
                },
            );
            if let Some(x) = cam {
                return x;
            }
        }
        let ray = self.eye.rotation() * vec3(0., self.pitch.sin(), -self.pitch.cos());
        Shot {
            eye: self.eye.at,
            target: self.eye.at + ray,
            fov: 62.,
        }
    }
    pub fn socket(&self, a: &Assets, i: usize) -> Vec3 {
        self.roots[i].rotation() * Vec3::Z * (0.074 + 0.11 * a.rigs[i % 6].rig.height / 1.8)
    }
    pub fn solve(&self, a: &Assets, actors: &mut [Performer], i: usize, dt: f32) -> Result<Pose> {
        let root = self.roots[i];
        let b = &a.rigs[i % 6].rig;
        let time = self.tick as f32 * STEP;
        let mind = &self.jobs.residents[&(i as u32)];
        let mut control = Intent {
            time,
            dt,
            phase: i as f32 * 0.431,
            root,
            wind: vec3(1.17 * (time * 1.4).sin(), 0., -1.7 - self.door * 5.),
            ..Intent::default()
        };
        control.look = match mind.current {
            Task::Watch(p) => Some(p + Vec3::Y * 1.21),
            Task::Listen(j) => Some(self.roots[j as usize].at + Vec3::Y * 1.52),
            _ if root.at.distance(self.eye.at) < 2.9 => Some(self.eye.at),
            _ => None,
        };
        if let Some(line) = self.talk.line() {
            if a.lines[line as usize].speaker == i as u32 {
                let idx = (self.talk.elapsed() * 100 / 60) as usize;
                control.mouth = a.speech[line as usize]
                    .get(idx)
                    .copied()
                    .unwrap_or_default();
                control.emotion = match line {
                    3 | 0 => vec3(0.64, 0., 0.),
                    4 | 5 => vec3(-0.55, 0., 0.),
                    6 => vec3(0., 0.73, 0.),
                    7 => vec3(0., 0., 0.87),
                    _ => vec3(0.28, 0., 0.),
                };
                control.look = Some(if i == 2 {
                    vec3(0.1, 1.51, 1.6)
                } else {
                    self.roots[usize::from(i == 0)].at + 1.57 * Vec3::Y
                });
            }
        }
        if i == 3 {
            control.hands = [
                Some(root.world(vec3(0.23, 1.38, 0.24))),
                Some(root.world(vec3(-0.07, 1.12 + 0.042 * (time * 15.).sin(), 0.35))),
            ];
            control.grip = [0.72, 0.4];
        }
        if i >= 8 {
            // Table neighbours take turns speaking, listening and gesturing.
            let pair = i ^ 2;
            let phase = time * 0.39 + (i / 8) as f32 * 0.7 + (i % 4) as f32;
            if matches!(mind.current, Task::Work(_)) {
                control.look = Some(self.roots[pair].world(a.rigs[pair % 6].rig.pivots[53]));
                let talking = (phase.floor() as usize % 2) == (i % 4) / 2;
                if talking {
                    control.mouth.jaw = 0.21
                        * (0.9 + 0.6 * (15. * time + i as f32).sin() + 0.3 * (31. * time).sin());
                    control.emotion.x = 0.31;
                    control.hands[0] =
                        Some(root.world(vec3(0.28, 1.04 + 0.09 * (time * 4. + phase).sin(), 0.41)));
                }
            }
        }
        if i == 7 {
            control.seated = !self.chair;
        }
        let socket = self.socket(a, i);
        if i <= 1 {
            let age = self.serving.map(|start| self.tick - start);
            let side = if i == 0 { 1 } else { 0 };
            let held = self.mug.owner() == Some(i as Id);
            if age.is_some() || held {
                let progress = age.unwrap_or(0) as f32;
                let home = vec3(-0.196, 1.117, -1.64);
                let toward = vec3(-0.196, 1.264, -1.525);
                let amount = ((progress - 32.) / 36.).clamp(0., 1.);
                let hold = if self.holder == 0 {
                    home.lerp(toward, amount)
                } else {
                    toward.lerp(vec3(-0.196, 1.244, -1.47), 1. - amount)
                };
                // Retain the actual contact transform on the transfer tick.
                let hold = if let Some((at, origin)) = self.received {
                    let u = (self.tick.saturating_sub(at) as f32 / 26.).min(1.);
                    origin.lerp(hold, u * u * (3. - 2. * u))
                } else {
                    hold
                };
                let grip = if held { hold } else { self.mug.at } - socket;
                let start = if held { 1. } else { (progress / 28.).min(1.) };
                let rest = root.world(b.pivots[if i == 0 { 33 } else { 10 }]);
                control.hands[side] = Some(rest.lerp(grip, start * start * (3. - 2. * start)));
                control.grip[side] = if held { 0.83 } else { 0.21 * start };
            } else if let Some((at, origin)) = self.received {
                // The giver releases the cup before lowering their hand.
                let u = self.tick.saturating_sub(at) as f32 / 24.;
                if u < 1. && self.holder != i {
                    let rest = root.world(b.pivots[if i == 0 { 33 } else { 10 }]);
                    control.hands[side] = Some((origin - socket).lerp(rest, u * u * (3. - 2. * u)));
                    control.grip[side] = 0.45 * (1. - u);
                }
            }
        }
        let pose = actors[i]
            .sample(b, control, |_| Some(0.))
            .with_context(|| format!("character {i} at {} dt {dt}", self.tick))?;
        Ok(pose)
    }
}
