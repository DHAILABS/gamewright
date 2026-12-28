//! Fixed-step actor simulation. A renderer samples completed poses only.
//! The skin archive is the same vertex layout and palette as Cinema.
use crate::world::*;
use anyhow::{Context, Result, ensure};
use glam::{Vec2, Vec3, vec3};
use gw_scene::{
    character::{
        Root, articulate,
        locomotion::Player,
        performer::{BoxGrip, Intent, Performer, Pose, Rig},
    },
    gait::rig::humanoid::performance::Mouth,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io::Read};

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Look {
    pub materials: String,
    pub quality: String,
    pub scale: f32,
    #[serde(default)]
    pub target_ms: Option<f32>,
    pub size: [u32; 2],
    pub focal_mm: f32,
    pub distance: f32,
    pub elevation: f32,
    pub exposure: f32,
    pub fog: f32,
    pub bloom: f32,
    pub sun: Vec3,
    pub sky: Vec3,
    pub actors: BTreeMap<String, String>,
    #[serde(default)]
    pub speech: BTreeMap<String, String>,
    #[serde(default)]
    pub assets: Vec<String>,
    #[serde(default)]
    pub surfaces: BTreeMap<String, String>,
    #[serde(default)]
    pub lights: Vec<Light>,
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Light {
    pub position: Vec3,
    pub color: Vec3,
    pub range: f32,
    #[serde(default)]
    pub shadow: bool,
}
impl Look {
    pub fn validate(&self, w: &World) -> Result<()> {
        let [x, y] = self.size;
        ensure!(
            matches!(self.quality.as_str(), "full" | "economy")
                && (0.4..=1.).contains(&self.scale)
                && self.target_ms.is_none_or(|ms| (3.0..=100.).contains(&ms))
                && (320..=3840).contains(&x)
                && (180..=2160).contains(&y)
                && (x | y) & 1 == 0
                && (12.0..=120.).contains(&self.focal_mm)
                && (0.5..=60.).contains(&self.distance)
                && (-0.2..=1.5).contains(&self.elevation)
                && (-8.0..=8.).contains(&self.exposure)
                && (0.0..=1.).contains(&self.fog)
                && (0.0..=5.).contains(&self.bloom)
                && [self.sun, self.sky]
                    .iter()
                    .all(|v| v.is_finite() && v.min_element() >= 0.)
                && self.lights.len() <= 16
                && self.lights.iter().all(|l| l.position.is_finite()
                    && l.color.is_finite()
                    && l.color.min_element() >= 0.
                    && l.range > 0.
                    && l.range.is_finite()),
            "invalid Cinema lighting, output, lens or quality"
        );
        ensure!(
            self.actors.keys().all(|k| k == "player"
                || w.objects
                    .get(k)
                    .is_some_and(|o| matches!(o.kind, Kind::Guide | Kind::Foe)))
                && self.speech.keys().all(|id| self.actors.contains_key(id))
                && self.actors.contains_key("player"),
            "invalid character binding"
        );
        Ok(())
    }
}
/// Stable material order in the GWAC1 file format.
pub(crate) const ACTOR_MATERIALS: [&str; 9] = [
    "stone", "oak", "metal", "twill", "skin", "eye", "hair", "flame", "moon",
];

#[derive(Deserialize)]
pub struct Actor {
    pub rig: Rig,
    pub levels: Vec<usize>,
    vertices: usize,
    #[serde(skip)]
    pub mesh: Vec<u8>,
    #[serde(skip)]
    pub indices: Vec<u32>,
    #[serde(skip)]
    pub shapes: Vec<Vec3>,
}
impl Actor {
    pub fn load(bytes: &[u8]) -> Result<Self> {
        let mut raw = vec![];
        flate2::read::ZlibDecoder::new(bytes)
            .take(32 << 20)
            .read_to_end(&mut raw)?;
        ensure!(
            raw.starts_with(b"GWAC1") && raw.len() >= 9 && raw.len() < 32 << 20,
            "invalid actor header"
        );
        let end = 9 + u32::from_le_bytes(raw[5..9].try_into()?) as usize;
        let mut a: Self = serde_json::from_slice(raw.get(9..end).context("truncated rig")?)?;
        ensure!(
            a.rig.valid()
                && a.vertices > 0
                && a.vertices < 450000
                && (1..=10).contains(&a.levels.len())
                && a.levels
                    .iter()
                    .all(|&n| n > 0 && n <= 6_000_000 && n % 3 == 0),
            "bad rig or LOD"
        );
        let start = end + 68 * a.vertices;
        let face = start + a.levels.iter().sum::<usize>() * 4;
        ensure!(
            raw.len() == face + a.rig.targets.len() * a.rig.count * 12,
            "incorrect actor length"
        );
        a.mesh = raw[end..start].to_vec();
        for v in a.mesh.as_chunks::<68>().0 {
            let slot = f32::from_le_bytes(v[44..48].try_into()?);
            ensure!(
                slot.fract() == 0. && (0.0..ACTOR_MATERIALS.len() as f32).contains(&slot),
                "bad actor material slot"
            );
            let selector = f32::from_le_bytes(v[56..60].try_into()?);
            ensure!(
                v[60..64].iter().all(|&j| (j as usize) < a.rig.pivots.len())
                    && v[64..].iter().map(|&b| b as usize).sum::<usize>() == 255
                    && v[..60]
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .all(|b| f32::from_le_bytes(*b).is_finite())
                    && selector.fract() == 0.
                    && selector >= 0.
                    && selector <= a.rig.count as f32,
                "invalid skin weights or morph selector"
            );
        }
        a.indices = raw[start..face]
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(u32::from_le_bytes)
            .collect();
        ensure!(
            a.indices.iter().all(|&i| (i as usize) < a.vertices),
            "actor index out of range"
        );
        a.shapes = raw[face..]
            .as_chunks::<12>()
            .0
            .iter()
            .map(|v| {
                Vec3::from_array(std::array::from_fn(|i| {
                    f32::from_le_bytes(v.as_chunks::<4>().0[i])
                }))
            })
            .collect();
        ensure!(a.shapes.iter().all(|p| p.is_finite()), "bad face delta");
        Ok(a)
    }
}
#[derive(Default)]
pub struct Cast {
    pub actors: BTreeMap<String, Actor>,
    pub speech: BTreeMap<String, Vec<Mouth>>,
    pcm: BTreeMap<String, Vec<u8>>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Live {
    pub root: Root,
    pub pose: Option<Pose>,
    solver: Performer,
    player: Player,
    mouth: Mouth,
    grip: f32,
    reaction: Vec3,
}
fn facing(root: &mut Root, direction: Vec2, instant: bool) {
    if direction.length_squared() > 0.000001 {
        let delta = -direction.x.atan2(direction.y) - root.yaw;
        root.yaw += delta.sin().atan2(delta.cos()).clamp(
            if instant { -4. } else { -0.19 },
            if instant { 4. } else { 0.19 },
        );
    }
}
impl Cast {
    pub fn load(root: &std::path::Path, l: &Look) -> Result<Self> {
        let mut cast = Self::default();
        for file in l.actors.values() {
            if !cast.actors.contains_key(file) {
                cast.actors.insert(
                    file.clone(),
                    Actor::load(&read(root, file)?).with_context(|| file.clone())?,
                );
            }
        }
        for (id, path) in &l.speech {
            let pcm = read(root, path)?;
            ensure!(
                pcm.len() % 2 == 0 && pcm.len() <= 16000 * 2 * 60,
                "expected signed mono 16k PCM, up to a minute"
            );
            let data: Vec<_> = pcm
                .as_chunks::<2>()
                .0
                .iter()
                .copied()
                .map(i16::from_le_bytes)
                .collect();
            cast.pcm.insert(id.clone(), pcm);
            cast.speech.insert(
                id.clone(),
                articulate(&data, 16000).context("bad dialogue")?,
            );
        }
        Ok(cast)
    }
}
pub fn carry(root: Root, height: f32) -> Vec3 {
    root.world(vec3(0., height * 0.66, 0.456))
}
impl Game {
    pub(crate) fn animate(&mut self, hero: Root, reach: Option<Vec3>, wind: Vec3) -> Result<()> {
        let Some(look) = self.look.as_ref() else {
            return Ok(());
        };
        let s = &mut self.state;
        let now = s.tick;
        let target = s
            .carried
            .as_ref()
            .map(|n| (s.props[n].at, self.config.objects[n].size));
        let focus = self
            .config
            .objects
            .iter()
            .filter(|(id, o)| matches!(o.kind, Kind::Guide | Kind::Foe) && !s.flags.contains(*id))
            .map(|(_, o)| s.local(o.position(now)))
            .filter(|p| p.distance(hero.at) < 2.4)
            .min_by(|a, b| {
                a.distance_squared(hero.at)
                    .total_cmp(&b.distance_squared(hero.at))
            });
        for (n, (id, file)) in look.actors.iter().enumerate() {
            let actor = &self.cast.actors[file];
            let main = id == "player";
            let at = if main {
                hero.at
            } else {
                s.local(self.config.objects[id].position(now))
            };
            let line = s
                .speaking
                .as_ref()
                .filter(|(k, _)| k == id)
                .and_then(|(_, start)| {
                    self.cast
                        .speech
                        .get(id)?
                        .get((now.saturating_sub(*start) * 100 / 60) as usize)
                })
                .copied()
                .unwrap_or_default();
            let live = s.cast.entry(id.clone()).or_default();
            let old = live.root;
            let first = live.pose.is_none() || old.at.distance(at) > 1.5;
            if first {
                *live = Live::default();
            }
            live.root.at = at;
            let direction = hero.at - at;
            let track = if main {
                live.root = hero;
                s.body.performance
            } else {
                let delta = if first {
                    Vec3::ZERO
                } else {
                    (at - old.at) * 60.
                };
                let dir = if direction.length() < 3.0 {
                    direction
                } else {
                    delta
                };
                facing(&mut live.root, Vec2::new(dir.x, dir.z), first);
                let v = live.root.rotation().inverse() * delta;
                live.player
                    .step(
                        &self.motions,
                        live.root,
                        (0, Root::default()),
                        Vec2::new(v.x, v.z),
                        |_| 0.,
                    )
                    .context("resident motion")?
            };
            let mut hands = [None; 2];
            let mut grasp = None;
            let mut grip = 0.12;
            if main {
                if let Some((center, extent)) = target {
                    // Reach first. The crate is under both hands only after
                    // the lifting spring has brought it into range.
                    let item = BoxGrip {
                        center,
                        size: extent,
                    };
                    if center.distance(carry(hero, actor.rig.height)) < 0.30 {
                        grasp = Some(item);
                    } else {
                        hands = [true, false]
                            .map(|left| Some(center + hero.rotation() * item.socket(left)));
                    }
                    grip = 0.37;
                } else if let Some(lip) = reach {
                    hands = [1., -1.].map(|x| Some(lip + hero.rotation() * Vec3::X * (x * 0.16)));
                } else if s.attack > now {
                    let swing = (s.attack - now) as f32 / 18.;
                    hands[1] = Some(hero.world(vec3(
                        0.18 - swing * 0.64,
                        1.12 + 0.22 * swing,
                        0.2 + (swing * std::f32::consts::PI).sin() * 0.42,
                    )));
                    grip = 1.;
                }
            }
            let dt = 1. / 60.;
            live.grip += (grip - live.grip) * 0.3;
            let goal = if main && s.stun > now {
                (hero.rotation().inverse() * (s.body.joints[1] - hero.at - Vec3::Y * 1.36))
                    .clamp_length_max(0.3)
            } else {
                Vec3::ZERO
            };
            live.reaction = live.reaction.lerp(goal, 0.32);
            let smooth = |a: f32, b: f32| a + (b - a) * if b > a { 0.63 } else { 0.39 };
            live.mouth = Mouth {
                jaw: smooth(live.mouth.jaw, line.jaw),
                round: smooth(live.mouth.round, line.round),
                spread: smooth(live.mouth.spread, line.spread),
                seal: smooth(live.mouth.seal, line.seal),
            };
            let look = if main {
                focus.map(|p| p + Vec3::Y * 1.51)
            } else {
                (direction.length() < 3.5).then_some(hero.at + Vec3::Y * 1.4)
            };
            let emotion = if main && s.stun > now {
                vec3(-0.75, 0.22, 0.)
            } else if !main && self.config.objects[id].kind == Kind::Foe {
                vec3(-0.6, 0., 0.)
            } else {
                vec3(0.16 + live.mouth.jaw * 0.3, 0., 0.)
            };
            let intent = Intent {
                time: now as f32 * dt,
                dt,
                phase: n as f32 * 0.637,
                root: live.root,
                look,
                hands,
                grip: [live.grip; 2],
                mouth: live.mouth,
                emotion,
                wind,
                ..Default::default()
            };
            let pose = if let Some(mut item) = grasp {
                if let Some(pose) = live.solver.carry(&actor.rig, intent, &track, &mut item) {
                    let held = s.props.get_mut(s.carried.as_ref().unwrap()).unwrap();
                    held.at = item.center;
                    Some(pose)
                } else {
                    s.message = "Too wide to hold".into();
                    s.carried = None;
                    live.solver
                        .matched(&actor.rig, intent, &track, live.reaction)
                }
            } else {
                live.solver
                    .matched(&actor.rig, intent, &track, live.reaction)
            };
            live.pose = Some(pose.context("character retargeting failed")?);
        }
        Ok(())
    }
}

impl Cast {
    // Visemes, the live voice and recorded sound share a 16 kHz source.
    // Convert each fixed tick independently so fractional frames do not drift.
    pub fn audio_tick(&self, s: &State, output: &mut impl std::io::Write) -> std::io::Result<()> {
        let index = |t: u64| t * 16000 / 60;
        let mut frame = [0u8; 534];
        let count = (index(s.tick + 1) - index(s.tick)) as usize * 2;
        if let Some((name, start)) = &s.speaking
            && let Some(data) = self.pcm.get(name)
            && s.tick >= *start
        {
            let from = (index(s.tick) - index(*start)) as usize * 2;
            if let Some(slice) = data.get(from..) {
                let length = count.min(slice.len());
                frame[..length].copy_from_slice(&slice[..length]);
            }
        }
        output.write_all(&frame[..count])
    }
    #[cfg(feature = "cinema")]
    pub fn speak(&self, state: &State, output: &gw_audio::Output) -> Result<()> {
        use gw_audio::{Bus, Clip};
        output
            .mixer()
            .stop(Bus::Voice, std::time::Duration::from_millis(15));
        if let Some((id, t)) = &state.speaking
            && let Some(data) = self.pcm.get(id)
        {
            let offset = (state.tick.saturating_sub(*t) * 16000 / 60) as usize * 2;
            if offset >= data.len() {
                return Ok(());
            }
            let mut stereo = Vec::with_capacity((data.len() - offset) * 6);
            for sample in data[offset..].as_chunks::<2>().0 {
                for _ in 0..6 {
                    stereo.extend_from_slice(sample);
                }
            }
            output.mixer().play(Bus::Voice, &Clip::pcm(stereo)?, 1.);
        }
        Ok(())
    }
}
