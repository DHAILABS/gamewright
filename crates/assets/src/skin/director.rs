//! Validated named clip graphs with facial curves and procedural constraints.
use super::{
    actor::{Constraint, Graph},
    *,
};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    clip: String,
    #[serde(default)]
    repeat: bool,
    #[serde(default)]
    face: BTreeMap<String, Vec<(f32, f32)>>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edge {
    from: String,
    event: Option<String>,
    to: String,
    fade: f32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    initial: String,
    states: BTreeMap<String, State>,
    transitions: Vec<Edge>,
}
pub struct Director {
    graph: Graph<usize, usize>,
    states: Vec<(String, State)>,
    events: BTreeMap<String, usize>,
}
pub struct Performance {
    pub palette: Vec<Mat4>,
    pub weights: Vec<f32>,
}
impl Director {
    pub fn parse(
        json: &str,
        skin: &Skin,
        mut load: impl FnMut(&str) -> Result<Clip, String>,
    ) -> Result<Self, String> {
        let file: File = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let mut states: Vec<_> = file.states.into_iter().collect();
        let initial = states
            .iter()
            .position(|(s, _)| s == &file.initial)
            .ok_or("unknown initial state")?;
        states.swap(0, initial);
        let mut player = None;
        for (i, (name, s)) in states.iter().enumerate() {
            if name.trim().is_empty() || s.clip.trim().is_empty() {
                return Err("empty state or clip".into());
            }
            let clip = load(&s.clip)?;
            if clip.palette.len() != skin.joints.len() {
                return Err("wrong joint count".into());
            }
            skin.expression(&[], 0., &tracks(s))?;
            if s.face
                .values()
                .flatten()
                .any(|(t, _)| *t < 0. || *t > clip.duration)
            {
                return Err("face key outside clip".into());
            }
            let mode = if s.repeat {
                Playback::Loop
            } else {
                Playback::Once
            };
            match &mut player {
                None => player = Some(Player::new(i, clip, mode)),
                Some(p) => p.add(i, clip, mode)?,
            }
        }
        let mut graph = Graph::new(player.ok_or("empty graph")?);
        let mut events = BTreeMap::new();
        let id = |key: &str| {
            states
                .iter()
                .position(|(name, _)| name == key)
                .ok_or_else(|| format!("unknown state {key}"))
        };
        for edge in file.transitions {
            let from = id(&edge.from)?;
            if edge.event.is_none() && states[from].1.repeat {
                return Err("loop needs an event".into());
            }
            if edge.event.as_ref().is_some_and(|e| e.trim().is_empty()) {
                return Err("empty event".into());
            }
            let next = events.len();
            let event = edge.event.map(|name| *events.entry(name).or_insert(next));
            graph.connect(from, event, id(&edge.to)?, edge.fade)?;
        }
        Ok(Self {
            graph,
            events,
            states,
        })
    }
    pub fn state(&self) -> &str {
        &self.states[self.graph.player().state()].0
    }
    pub fn send(&mut self, event: &str) -> bool {
        self.events
            .get(event)
            .is_some_and(|&key| self.graph.send(key))
    }
    pub fn advance(&mut self, dt: f32) -> bool {
        self.graph.advance(dt)
    }
    /// Pass the returned weights to Skin::reshape before uploading the pose.
    pub fn sample(
        &self,
        skin: &Skin,
        base: &[f32],
        goals: &[Constraint<'_>],
    ) -> Result<Performance, String> {
        let p = self.graph.player();
        let mut palette = p.matrices();
        skin.solve(&mut palette, goals)?;
        let weights = skin.expression(base, p.seconds(), &tracks(&self.states[p.state()].1))?;
        Ok(Performance { palette, weights })
    }
}
type Curve<'a> = (&'a str, &'a [(f32, f32)]);
fn tracks(s: &State) -> Vec<Curve<'_>> {
    s.face
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_slice()))
        .collect()
}

/// Rigid motion of the selected root relative to its first key. Translation
/// is composed in the rotated frame on each loop, including partial loops.
pub struct RootPose {
    pub rotation: Quat,
    pub translation: Vec3,
    pub palette: Vec<Mat4>,
}
impl Clip {
    pub fn root_pose(
        &self,
        rig: &Skin,
        name: &str,
        seconds: f32,
        mode: Playback,
    ) -> Result<RootPose, String> {
        if !seconds.is_finite() || seconds < 0. || self.palette.len() != rig.joints.len() {
            return Err("invalid root sample".into());
        }
        let node = self.palette[rig.unique(name)?].0;
        let (time, cycles) = if mode == Playback::Loop && self.duration > 0. {
            (
                seconds.rem_euclid(self.duration),
                (seconds / self.duration).floor(),
            )
        } else {
            (seconds.min(self.duration), 0.)
        };
        if cycles > 16_777_216. {
            return Err("too many animation cycles".into());
        }
        let mut pose = self.at(time);
        let first = self.at(0.)[node];
        let relative = |(t, r, _): (Vec3, Quat, Vec3)| {
            (
                first.1.inverse() * (t - first.0),
                (first.1.inverse() * r).normalize(),
            )
        };
        let combine = |(t, r): (Vec3, Quat), (v, q): (Vec3, Quat)| (t + r * v, (r * q).normalize());
        let mut motion = relative(pose[node]);
        let mut count = cycles as u32;
        if count > 0 {
            let mut step = relative(self.at(self.duration)[node]);
            while count > 0 {
                if count & 1 == 1 {
                    motion = combine(step, motion)
                }
                step = combine(step, step);
                count >>= 1;
            }
        }
        if !motion.0.is_finite() || !motion.1.is_finite() {
            return Err("invalid root motion".into());
        }
        pose[node].0 = first.0;
        pose[node].1 = first.1;
        Ok(RootPose {
            translation: motion.0,
            rotation: motion.1,
            palette: self.transforms(&pose),
        })
    }
}

#[test]
fn turning_cycles_and_graph() {
    let mut rig = Skin::default();
    rig.joints.push(Joint {
        name: "root".into(),
        parent: None,
        pivot: Vec3::ZERO,
        bind: Mat4::IDENTITY,
    });
    let mut clip = Clip {
        duration: 1.,
        nodes: vec![(0, None)],
        rest: vec![(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE)],
        tracks: vec![],
        palette: vec![(0, Mat4::IDENTITY)],
    };
    for values in [
        Values::Translation(vec![Vec3::ZERO, Vec3::X]),
        Values::Rotation(vec![
            Quat::IDENTITY,
            Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
        ]),
    ] {
        clip.tracks.push(Track {
            node: 0,
            times: vec![0., 1.],
            values,
            linear: true,
        });
    }
    let turn = clip.root_pose(&rig, "root", 2., Playback::Loop).unwrap();
    assert!(turn.translation.distance(Vec3::X - Vec3::Z) < 1e-5);
    assert!((turn.rotation * Vec3::X).distance(-Vec3::X) < 1e-5);
    assert_eq!(turn.palette, [Mat4::IDENTITY]);
    let json = r#"{"initial":"wait","states":{"wait":{"clip":"still","repeat":true},"cast":{"clip":"turn"}},"transitions":[{"from":"wait","event":"use","to":"cast","fade":0.15},{"from":"cast","to":"wait","fade":0.1}]}"#;
    let mut graph = Director::parse(json, &rig, |_| Ok(clip.clone())).unwrap();
    assert!(graph.send("use"));
    assert!(!graph.send("use"));
    graph.advance(0.5);
    assert_eq!(graph.state(), "cast");
    assert!(graph.sample(&rig, &[], &[]).unwrap().palette[0].is_finite());
    assert!(graph.advance(0.5));
    assert_eq!(graph.state(), "wait");
    assert!(Director::parse(&json.replace("turn", ""), &rig, |_| Ok(clip.clone())).is_err());
}
