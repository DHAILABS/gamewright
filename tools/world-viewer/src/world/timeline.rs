//! Named clips bound to a live prefab. Keys are offsets from its captured local rest pose.
use super::*;
pub use gw_assets::animation::Marker;
use gw_assets::animation::Markers;
use std::{sync::Arc, time::Duration};

#[derive(Clone, Copy, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
enum Ease {
    Hold,
    #[default]
    Linear,
    Smooth,
    InQuad,
    OutQuad,
}
impl Ease {
    fn at(self, x: f32) -> f32 {
        match self {
            Self::Hold => 0.,
            Self::Linear => x,
            Self::Smooth => x * x * (3. - 2. * x),
            Self::InQuad => x * x,
            Self::OutQuad => x * (2. - x),
        }
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Key {
    at: f64,
    value: Transform,
    #[serde(default)]
    ease: Ease,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    duration: f64,
    #[serde(default)]
    repeat: bool,
    next: Option<String>,
    #[serde(default)]
    tracks: BTreeMap<String, Vec<Key>>,
    #[serde(default)]
    events: Vec<Marker>,
    #[serde(default)]
    on: BTreeMap<String, String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    version: u32,
    initial: String,
    states: BTreeMap<String, State>,
}
struct Clip {
    state: State,
    markers: Markers,
}
struct Library {
    initial: String,
    clips: BTreeMap<String, Clip>,
}
#[derive(Clone)]
pub struct Timeline(Arc<Library>);
fn mix(a: Transform, b: Transform, t: f32) -> Transform {
    Transform {
        position: a.position.lerp(b.position, t),
        yaw_deg: a.yaw_deg * (1. - t) + b.yaw_deg * t,
        scale: a.scale * (1. - t) + b.scale * t,
    }
}
fn sample(keys: &[Key], time: f64) -> Transform {
    let i = keys.partition_point(|k| k.at <= time);
    if i == 0 {
        return keys[0].value;
    }
    let a = &keys[i - 1];
    let Some(b) = keys.get(i) else { return a.value };
    mix(
        a.value,
        b.value,
        a.ease.at(((time - a.at) / (b.at - a.at)) as f32),
    )
}
impl Timeline {
    pub fn parse(json: &str) -> Result<Self> {
        let doc: Document = serde_json::from_str(json)?;
        ensure!(
            doc.version == 1 && doc.states.contains_key(&doc.initial),
            "unknown initial state or timeline version"
        );
        for (name, s) in &doc.states {
            ensure!(
                !name.is_empty()
                    && s.duration.is_finite()
                    && s.duration >= 0.000001
                    && !(s.repeat && s.next.is_some()),
                "invalid state {name}"
            );
            for target in s.on.values().chain(s.next.iter()) {
                ensure!(
                    doc.states.contains_key(target),
                    "unknown state {target} in {name}"
                )
            }
            for (path, keys) in &s.tracks {
                ensure!(
                    !keys.is_empty()
                        && keys
                            .iter()
                            .all(|k| k.value.valid() && (0. ..=s.duration).contains(&k.at))
                        && keys.windows(2).all(|k| k[0].at < k[1].at),
                    "invalid keys in {name}/{path}"
                );
            }
        }
        let mut clips = BTreeMap::new();
        for (name, mut state) in doc.states {
            let markers = Markers::new(state.duration, std::mem::take(&mut state.events))
                .map_err(anyhow::Error::msg)
                .with_context(|| name.clone())?;
            clips.insert(name, Clip { state, markers });
        }
        Ok(Self(Arc::new(Library {
            initial: doc.initial,
            clips,
        })))
    }
    /// Validate every state against this instance before applying the initial pose.
    pub fn bind(&self, world: &mut World, h: Handle) -> Result<Player> {
        let mut rest = BTreeMap::new();
        for clip in self.0.clips.values() {
            for path in clip.state.tracks.keys() {
                let node = world
                    .graph
                    .get(h, path)
                    .with_context(|| format!("missing timeline node {path}"))?;
                rest.insert(path.clone(), node.local());
            }
        }
        let p = Player {
            timeline: self.clone(),
            handle: h,
            rest,
            clock: Clock {
                state: self.0.initial.clone(),
                time: 0.,
                fade: None,
            },
            paused: false,
            speed: 1.,
        };
        p.apply(world, &p.clock)?;
        Ok(p)
    }
}
#[derive(Clone)]
struct Fade {
    from: Arc<Vec<Transform>>,
    length: f64,
}
#[derive(Clone)]
struct Clock {
    state: String,
    time: f64,
    fade: Option<Fade>,
}
pub struct Player {
    timeline: Timeline,
    handle: Handle,
    rest: BTreeMap<String, Transform>,
    clock: Clock,
    paused: bool,
    speed: f64,
}
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub handle: Handle,
    pub state: String,
    pub marker: Marker,
}
impl Player {
    #[cfg(feature = "gameplay")]
    pub(super) fn bound_to(&self, w: &World) -> bool {
        w.graph.get(self.handle, "").is_some()
    }
    pub fn state(&self) -> &str {
        &self.clock.state
    }
    pub fn seconds(&self) -> f64 {
        self.clock.time
    }
    pub fn finished(&self) -> bool {
        let s = &self.timeline.0.clips[self.state()].state;
        !s.repeat && self.clock.time >= s.duration
    }
    pub fn pause(&mut self, paused: bool) {
        self.paused = paused;
    }
    pub fn set_speed(&mut self, speed: f64) -> Result<()> {
        ensure!(speed.is_finite() && speed >= 0., "invalid playback speed");
        self.speed = speed;
        Ok(())
    }
    fn apply(&self, w: &mut World, clock: &Clock) -> Result<()> {
        let clip = &self.timeline.0.clips[&clock.state].state;
        let pose = self.rest.iter().enumerate().map(|(i, (path, rest))| {
            let mut t = clip
                .tracks
                .get(path)
                .map_or(*rest, |keys| rest.child(sample(keys, clock.time)));
            if let Some(f) = &clock.fade {
                let from = f.from[i];
                // Preserve authored revolutions in tracks, take the short arc between states.
                t.yaw_deg =
                    from.yaw_deg + (t.yaw_deg - from.yaw_deg + 180.).rem_euclid(360.) - 180.;
                t = mix(from, t, (clock.time / f.length) as f32);
            }
            (path.as_str(), t)
        });
        w.graph
            .set_pose(self.handle, pose)
            .map_err(anyhow::Error::msg)
    }
    /// Repeated play restarts a clip. An interruption captures the displayed local pose.
    pub fn play(&mut self, w: &mut World, name: &str, fade: Duration) -> Result<()> {
        let s = &self
            .timeline
            .0
            .clips
            .get(name)
            .context("unknown clip")?
            .state;
        ensure!(fade.as_secs_f64() <= s.duration, "fade exceeds clip");
        let fade = if fade.is_zero() {
            None
        } else {
            let from = self
                .rest
                .keys()
                .map(|path| {
                    w.graph
                        .get(self.handle, path)
                        .map(Object::local)
                        .context("stale timeline handle")
                })
                .collect::<Result<Vec<_>>>()?;
            Some(Fade {
                from: Arc::new(from),
                length: fade.as_secs_f64(),
            })
        };
        let clock = Clock {
            state: name.to_owned(),
            time: 0.,
            fade,
        };
        self.apply(w, &clock)?;
        self.clock = clock;
        Ok(())
    }
    pub fn signal(&mut self, w: &mut World, signal: &str, fade: Duration) -> Result<bool> {
        let Some(target) = self.timeline.0.clips[self.state()]
            .state
            .on
            .get(signal)
            .cloned()
        else {
            return Ok(false);
        };
        self.play(w, &target, fade)?;
        Ok(true)
    }
    pub fn seek(&mut self, w: &mut World, time: f64) -> Result<()> {
        let s = &self.timeline.0.clips[self.state()].state;
        ensure!((0. ..=s.duration).contains(&time), "seek outside clip");
        let clock = Clock {
            state: self.clock.state.clone(),
            time,
            fade: None,
        };
        self.apply(w, &clock)?;
        self.clock = clock;
        Ok(())
    }
    /// Apply the final pose before publishing events. A stale handle or invalid pose changes nothing.
    pub fn advance(
        &mut self,
        w: &mut World,
        dt: Duration,
        mut emit: impl FnMut(Event),
    ) -> Result<()> {
        ensure!(
            w.graph.get(self.handle, "").is_some(),
            "stale timeline handle"
        );
        if self.paused || self.speed == 0. || dt.is_zero() {
            return Ok(());
        }
        let mut clock = self.clock.clone();
        let mut remaining = dt.as_secs_f64() * self.speed;
        ensure!(remaining.is_finite(), "invalid time step");
        let mut events = vec![];
        let mut hops = 0;
        loop {
            let clip = &self.timeline.0.clips[&clock.state];
            let duration = clip.state.duration;
            let step = if clip.state.repeat {
                remaining
            } else {
                remaining.min(duration - clock.time)
            };
            let position = clip
                .markers
                .crossed(clock.time, step, clip.state.repeat, |m| {
                    events.push(Event {
                        handle: self.handle,
                        state: clock.state.clone(),
                        marker: m.clone(),
                    })
                })
                .map_err(anyhow::Error::msg)?;
            ensure!(events.len() <= 65536, "too many timeline events");
            clock.time += step;
            if clock.fade.as_ref().is_some_and(|f| clock.time >= f.length) {
                clock.fade = None
            }
            if clip.state.repeat {
                clock.time = position;
                break;
            }
            clock.time = position;
            if clock.time < duration {
                break;
            }
            clock.time = duration;
            let Some(next) = &clip.state.next else { break };
            hops += 1;
            ensure!(hops <= 1024, "too many transitions");
            clock = Clock {
                state: next.clone(),
                time: 0.,
                fade: None,
            };
            remaining -= step;
            if remaining <= 0. {
                break;
            }
        }
        self.apply(w, &clock)?;
        self.clock = clock;
        events.into_iter().for_each(&mut emit);
        Ok(())
    }
    pub fn reset(&self, w: &mut World) -> Result<()> {
        w.graph
            .set_pose(self.handle, self.rest.iter().map(|(p, t)| (p.as_str(), *t)))
            .map_err(anyhow::Error::msg)
    }
}

/// Save alongside the scene, including pre-animation offsets and an interrupted fade.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bookmark {
    owner: ObjectId,
    rest: BTreeMap<String, Transform>,
    state: String,
    time: f64,
    speed: f64,
    paused: bool,
    fade: Option<(f64, Vec<Transform>)>,
}
impl Player {
    pub fn bookmark(&self, w: &World) -> Result<Bookmark> {
        Ok(Bookmark {
            owner: w.graph.id(self.handle).context("stale timeline")?,
            rest: self.rest.clone(),
            state: self.state().into(),
            time: self.seconds(),
            speed: self.speed,
            paused: self.paused,
            fade: self
                .clock
                .fade
                .as_ref()
                .map(|f| (f.length, (*f.from).clone())),
        })
    }
}
impl Timeline {
    pub fn resume(&self, w: &mut World, b: Bookmark) -> Result<Player> {
        let handle = w.graph.resolve(b.owner).context("missing timeline owner")?;
        let clip = self.0.clips.get(&b.state).context("missing saved state")?;
        let paths: std::collections::BTreeSet<_> = self
            .0
            .clips
            .values()
            .flat_map(|c| c.state.tracks.keys())
            .collect();
        ensure!(
            paths.into_iter().eq(b.rest.keys()) && b.rest.values().all(|t| t.valid()),
            "incompatible timeline tracks"
        );
        ensure!(
            (0. ..=clip.state.duration).contains(&b.time),
            "invalid saved clock"
        );
        let fade = if let Some((length, from)) = b.fade {
            ensure!(
                length > b.time
                    && length <= clip.state.duration
                    && from.len() == b.rest.len()
                    && from.iter().all(|t| t.valid()),
                "invalid saved fade"
            );
            Some(Fade {
                length,
                from: Arc::new(from),
            })
        } else {
            None
        };
        let mut p = Player {
            timeline: self.clone(),
            handle,
            rest: b.rest,
            clock: Clock {
                state: b.state,
                time: b.time,
                fade,
            },
            speed: 1.,
            paused: b.paused,
        };
        p.set_speed(b.speed)?;
        p.apply(w, &p.clock)?;
        Ok(p)
    }
}
