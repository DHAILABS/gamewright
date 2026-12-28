//! Integer-tick sequencing. All cue timestamps are local to their take.
//! Dispatch returned cues in order. Waiting for input consumes no story time.
use crate::{
    camera::{Rail, Shot},
    gait::rig::humanoid::performance::{Mouth, Speech},
};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Cue {
    Animation {
        actor: String,
        clip: String,
    },
    Effect {
        node: String,
        enabled: bool,
    },
    Sound {
        node: String,
        clip: String,
    },
    Line {
        actor: String,
        text: String,
        voice: String,
        visemes: Vec<(f32, Mouth)>,
    },
}
impl Cue {
    pub fn target(&self) -> &str {
        match self {
            Self::Animation { actor, .. } | Self::Line { actor, .. } => actor,
            Self::Sound { node, .. } | Self::Effect { node, .. } => node,
        }
    }
    fn valid(&self) -> bool {
        !self.target().is_empty()
            && match self {
                Self::Animation { clip, .. } | Self::Sound { clip, .. } => !clip.is_empty(),
                Self::Line {
                    text,
                    voice,
                    visemes,
                    ..
                } => {
                    !text.is_empty() && !voice.is_empty() && Speech::new(visemes.clone()).is_some()
                }
                Self::Effect { .. } => true,
            }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Take {
    pub ticks: u32,
    pub camera: Vec<(u32, Shot)>,
    #[serde(default)]
    pub cues: Vec<(u32, Cue)>,
    #[serde(default)]
    pub next: Option<String>,
    #[serde(default)]
    pub choices: BTreeMap<String, String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Script {
    pub hz: u16,
    pub start: String,
    pub takes: BTreeMap<String, Take>,
}
pub struct Timeline {
    script: Script,
    rails: BTreeMap<String, Rail>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cursor {
    take: String,
    tick: u32,
    emitted: bool,
}
impl Cursor {
    pub fn current(&self) -> (&str, u32) {
        (&self.take, self.tick)
    }
}
#[derive(Debug)]
pub struct Event<'a> {
    pub after: u32,
    pub cue: &'a Cue,
}
#[derive(Debug)]
pub struct Playback<'a> {
    pub events: Vec<Event<'a>>,
    pub camera: Shot,
    pub remaining: u32,
    pub choices: &'a BTreeMap<String, String>,
    pub done: bool,
}
impl Script {
    pub fn compile(self) -> Result<Timeline, String> {
        if self.hz == 0 || !self.takes.contains_key(&self.start) {
            return Err("invalid start or clock".into());
        }
        let mut rails = BTreeMap::new();
        for (name, t) in &self.takes {
            if name.is_empty()
                || t.ticks == 0
                || t.ticks > 1 << 24
                || t.camera.first().is_none_or(|k| k.0 != 0)
                || t.camera.iter().any(|k| k.0 > t.ticks)
                || t.cues.windows(2).any(|w| w[0].0 > w[1].0)
                || t.cues.iter().any(|(at, c)| *at > t.ticks || !c.valid())
                || t.choices.keys().any(String::is_empty)
                || t.next.is_some() && !t.choices.is_empty()
                || t.next
                    .iter()
                    .chain(t.choices.values())
                    .any(|target| !self.takes.contains_key(target))
            {
                return Err(format!("invalid timeline at {name}"));
            }
            let rail = Rail::new(t.camera.iter().map(|(at, s)| (*at as f32, *s)).collect())
                .ok_or_else(|| format!("invalid rail at {name}"))?;
            rails.insert(name.clone(), rail);
        }
        Ok(Timeline {
            script: self,
            rails,
        })
    }
}
impl Timeline {
    pub fn start(&self) -> Cursor {
        Cursor {
            take: self.script.start.clone(),
            tick: 0,
            emitted: false,
        }
    }
    pub fn hz(&self) -> u16 {
        self.script.hz
    }
    pub fn advance(
        &self,
        c: &mut Cursor,
        ticks: u32,
        choice: Option<&str>,
    ) -> Result<Playback<'_>, &'static str> {
        let mut p = c.clone();
        let t = self.script.takes.get(&p.take).ok_or("unknown take")?;
        if p.tick > t.ticks || (!p.emitted && p.tick != 0) {
            return Err("invalid cursor");
        }
        if let Some(answer) = choice {
            if p.tick != t.ticks || !p.emitted {
                return Err("early answer");
            }
            p = Cursor {
                take: t.choices.get(answer).ok_or("unknown answer")?.clone(),
                tick: 0,
                emitted: false,
            };
        }
        let mut events = Vec::new();
        let mut remaining = ticks;
        for _ in 0..4096 {
            let t = &self.script.takes[&p.take];
            let n = remaining.min(t.ticks - p.tick);
            for (at, cue) in &t.cues {
                if (*at > p.tick || !p.emitted && *at == 0) && *at <= p.tick + n {
                    events.push(Event {
                        after: (ticks - remaining) + (*at - p.tick),
                        cue,
                    });
                }
            }
            remaining -= n;
            p.tick += n;
            p.emitted = true;
            if p.tick == t.ticks {
                if let Some(next) = &t.next {
                    p = Cursor {
                        take: next.clone(),
                        tick: 0,
                        emitted: false,
                    };
                    continue;
                }
            }
            let camera = self.rails[&p.take].through(p.tick as f32);
            if camera
                .follow(camera, 0., 0., Vec3::ZERO, true, |_, _| None)
                .is_none()
            {
                return Err("degenerate camera");
            }
            let ended = p.tick == t.ticks;
            *c = p;
            static EMPTY: BTreeMap<String, String> = BTreeMap::new();
            return Ok(Playback {
                events,
                camera,
                remaining,
                choices: if ended { &t.choices } else { &EMPTY },
                done: ended && t.choices.is_empty(),
            });
        }
        Err("too many transitions in one update")
    }
}
/// Compose an over-the-shoulder reverse angle. Shoulder offset is signed.
pub fn dialogue(
    speaker: Vec3,
    listener: Vec3,
    shoulder: f32,
    fov: f32,
    sweep: impl FnMut(Vec3, Vec3) -> Option<f32>,
) -> Option<Shot> {
    let axis = (speaker - listener).try_normalize()?;
    let side = axis.cross(Vec3::Y).try_normalize()?;
    let shot = Shot {
        eye: listener - axis * 0.48 + side * shoulder + Vec3::Y * 0.07,
        target: speaker - side * shoulder * 0.25,
        fov,
    };
    shot.follow(shot, 0., 0., Vec3::ZERO, true, sweep)
}
#[test]
fn choices_and_boundaries() {
    let camera = dialogue(Vec3::X, Vec3::Z, 0.35, 35., |_, _| Some(0.8)).unwrap();
    let mut t = Take {
        ticks: 5,
        camera: vec![(0, camera)],
        cues: vec![
            (
                0,
                Cue::Effect {
                    node: "light".into(),
                    enabled: true,
                },
            ),
            (
                5,
                Cue::Sound {
                    node: "door".into(),
                    clip: "slam".into(),
                },
            ),
        ],
        next: Some("ask".into()),
        choices: BTreeMap::new(),
    };
    let mut takes = BTreeMap::from([("open".into(), t.clone())]);
    t.next = None;
    t.choices.insert("go".into(), "last".into());
    takes.insert("ask".into(), t.clone());
    t.choices.clear();
    takes.insert("last".into(), t);
    let time = Script {
        hz: 60,
        start: "open".into(),
        takes,
    }
    .compile()
    .unwrap();
    let mut c = time.start();
    let e = time.advance(&mut c, 12, None).unwrap();
    assert_eq!(
        e.events.iter().map(|x| x.after).collect::<Vec<_>>(),
        [0, 5, 5, 10]
    );
    assert_eq!(e.remaining, 2);
    assert_eq!(e.choices.len(), 1);
    assert!(time.advance(&mut c, 0, None).unwrap().events.is_empty());
    assert!(time.advance(&mut c, 2, Some("no")).is_err());
    let e = time.advance(&mut c, 5, Some("go")).unwrap();
    assert!(e.done);
    assert_eq!(e.events.len(), 2);
}
