//! Rig-compatible named states with interrupted fades and one-shot playback.
use super::*;
use std::{collections::BTreeMap, sync::Arc};
type Pose = Vec<(Vec3, Quat, Vec3)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Playback {
    Loop,
    Once,
}
struct Fade {
    source: Pose,
    elapsed: f32,
    length: f32,
}
pub struct Player<K> {
    states: BTreeMap<K, (Arc<Clip>, Playback)>,
    current: K,
    time: f64,
    fade: Option<Fade>,
}
impl<K: Ord + Copy> Player<K> {
    /// Players can share the source tracks while keeping their own playback clocks and fades.
    pub fn new(first: K, clip: impl Into<Arc<Clip>>, mode: Playback) -> Self {
        Self {
            states: BTreeMap::from([(first, (clip.into(), mode))]),
            current: first,
            time: 0.,
            fade: None,
        }
    }
    pub fn add(&mut self, key: K, clip: impl Into<Arc<Clip>>, mode: Playback) -> Result<(), String> {
        let clip = clip.into();
        if self.states.contains_key(&key) {
            return Err("duplicate animation state".into());
        }
        let base = &self.states[&self.current].0;
        if base.nodes != clip.nodes
            || base.palette != clip.palette
            || base.rest.len() != clip.rest.len()
        {
            return Err("incompatible animation rig".into());
        }
        self.states.insert(key, (clip, mode));
        Ok(())
    }
    pub fn contains(&self, key: K) -> bool {
        self.states.contains_key(&key)
    }
    pub fn state(&self) -> K {
        self.current
    }
    pub fn seconds(&self) -> f32 {
        self.time as f32
    }
    pub fn finished(&self) -> bool {
        let (clip, mode) = &self.states[&self.current];
        *mode == Playback::Once && self.time >= f64::from(clip.duration)
    }
    /// Re-entering the current state restarts it. Capture the displayed local
    /// pose so an interruption never jumps back to the previous clip.
    pub fn play(&mut self, key: K, fade_seconds: f32) -> Result<(), String> {
        if !self.states.contains_key(&key) {
            return Err("unknown animation state".into());
        }
        if !fade_seconds.is_finite() || fade_seconds < 0. {
            return Err("invalid fade time".into());
        }
        self.fade = (fade_seconds > 0.).then(|| Fade {
            source: self.pose(),
            elapsed: 0.,
            length: fade_seconds,
        });
        self.current = key;
        self.time = 0.;
        Ok(())
    }
    /// As `play`, into the clip `seconds` after its start.
    pub fn play_from(&mut self, key: K, seconds: f32, fade_seconds: f32) -> Result<(), String> {
        let end = self.states.get(&key).ok_or("unknown animation state")?.0.duration;
        if !(0. ..=end).contains(&seconds) {
            return Err("start outside clip".into());
        }
        self.play(key, fade_seconds)?;
        self.time = seconds.into();
        Ok(())
    }
    /// Sample the current clip without emitting markers or keeping an old crossfade.
    pub fn seek(&mut self, seconds: f32) -> Result<(), String> {
        let (clip, _) = &self.states[&self.current];
        if !seconds.is_finite() || seconds < 0. || seconds > clip.duration {
            return Err("seek outside clip".into());
        }
        self.time = seconds.into();
        self.fade = None;
        Ok(())
    }
    /// Deliver markers for the destination state only, including every wrap.
    pub fn advance_marked(
        &mut self,
        dt: f32,
        track: &crate::animation::Markers,
        emit: impl FnMut(&crate::animation::Marker),
    ) -> Result<bool, String> {
        let (clip, mode) = &self.states[&self.current];
        if track.duration() != f64::from(clip.duration) {
            return Err("marker track length differs from clip".into());
        }
        if dt == 0. {
            return Ok(false);
        }
        let before = self.finished();
        self.time = track.crossed(self.time, dt.into(), *mode == Playback::Loop, emit)?;
        self.advance_fade(dt);
        Ok(!before && self.finished())
    }
    /// Returns true only on the update that reaches the end of a one-shot.
    pub fn advance(&mut self, dt: f32) -> bool {
        if !dt.is_finite() || dt <= 0. {
            return false;
        }
        let before = self.finished();
        let (clip, mode) = &self.states[&self.current];
        let time = self.time + f64::from(dt);
        self.time = match mode {
            Playback::Loop if clip.duration > 0. => time.rem_euclid(f64::from(clip.duration)),
            _ => time.min(f64::from(clip.duration)),
        };
        self.advance_fade(dt);
        !before && self.finished()
    }
    fn advance_fade(&mut self, dt: f32) {
        if let Some(f) = &mut self.fade {
            f.elapsed += dt;
            if f.elapsed >= f.length {
                self.fade = None
            }
        }
    }
    fn pose(&self) -> Pose {
        let mut target = self.states[&self.current].0.at(self.seconds());
        if let Some(f) = &self.fade {
            let w = f.elapsed / f.length;
            if w == 0. {
                return f.source.clone();
            }
            for ((t, r, s), &(a, b, c)) in target.iter_mut().zip(&f.source) {
                *t = a.lerp(*t, w);
                *r = b.normalize().slerp(r.normalize(), w);
                *s = c.lerp(*s, w);
            }
        }
        target
    }
    pub fn matrices(&self) -> Vec<Mat4> {
        self.states[&self.current].0.transforms(&self.pose())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn clip(distance: f32) -> Clip {
        Clip {
            duration: 1.,
            nodes: vec![(0, None)],
            rest: vec![(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE)],
            tracks: vec![Track {
                linear: true,
                node: 0,
                times: vec![0., 1.],
                values: Values::Translation(vec![Vec3::ZERO, Vec3::X * distance]),
            }],
            palette: vec![(0, Mat4::IDENTITY)],
        }
    }
    #[test]
    fn interrupted_fade_stays_continuous_and_one_shot_holds_last_frame() {
        let mut p = Player::new("idle", clip(1.), Playback::Loop);
        p.add("reach", clip(4.), Playback::Once).unwrap();
        assert!(!p.advance(2.5));
        assert_eq!(p.seconds(), 0.5);
        let old = p.matrices();
        p.play("reach", 0.5).unwrap();
        assert_eq!(old, p.matrices());
        p.advance(0.25);
        assert_eq!(p.matrices()[0].w_axis.x, 0.75);
        let mid = p.matrices();
        p.play("idle", 0.2).unwrap();
        assert_eq!(mid, p.matrices());
        assert!(p.play("missing", 0.).is_err());
        assert_eq!(p.state(), "idle");
        p.play("reach", 0.).unwrap();
        assert!(p.advance(1.2));
        assert!(!p.advance(0.1));
        assert_eq!(p.matrices()[0].w_axis.x, 4.);
        assert!(p.finished());
    }
    #[test]
    fn invalid_states_fail_without_replacing_current_clip() {
        let mut p = Player::new(1, clip(1.), Playback::Loop);
        let mut other = clip(1.);
        other.palette.clear();
        assert!(p.add(2, other, Playback::Loop).is_err());
        assert!(p.add(1, clip(3.), Playback::Loop).is_err());
        assert!(p.play(1, f32::NAN).is_err());
        p.advance(0.5);
        assert_eq!(p.matrices()[0].w_axis.x, 0.5);
    }
    #[test]
    fn markers_survive_wraps_and_seeks() {
        use crate::animation::{Marker, Markers};
        let track = Markers::new(
            1.,
            [0.25, 1.]
                .map(|at| Marker {
                    at,
                    event: "step".into(),
                    data: Default::default(),
                })
                .into(),
        )
        .unwrap();
        let mut p = Player::new("walk", clip(1.), Playback::Loop);
        let mut events = vec![];
        p.seek(0.25).unwrap();
        p.advance_marked(2., &track, |k| events.push(k.at)).unwrap();
        assert_eq!(events, [1., 0.25, 1., 0.25]);
        assert_eq!(p.seconds(), 0.25);
        assert!(p.advance_marked(f32::MAX, &track, |_| panic!()).is_err());
        p.add("stop", clip(1.), Playback::Once).unwrap();
        p.play("stop", 0.3).unwrap();
        assert!(p.advance_marked(1., &track, |_| {}).unwrap());
        assert!(!p.advance_marked(1., &track, |_| panic!()).unwrap());
    }
    #[test]
    fn blend_coordinates_preserve_phase_and_graph_exits() {
        use super::super::actor::{Graph, Space};
        let mut rig = Skin::default();
        rig.joints.push(Joint {
            name: "root".into(),
            parent: None,
            pivot: Vec3::ZERO,
            bind: Mat4::IDENTITY,
        });
        let (a, b, c, d) = (clip(0.), clip(1.), clip(2.), clip(3.));
        let space = Space([&a, &b, &c, &d]);
        let sample = space
            .sample(&rig, 1.5, glam::Vec2::splat(0.5), Some("root"))
            .unwrap();
        assert_eq!(sample.travel, Vec3::X * 2.25);
        let mut player = Player::new(0, a, Playback::Loop);
        player.add(1, b, Playback::Once).unwrap();
        let mut graph = Graph::new(player);
        graph.connect(0, Some("enter"), 1, 0.25).unwrap();
        graph.connect(1, None, 0, 0.1).unwrap();
        assert!(!graph.send("other"));
        assert!(graph.send("enter"));
        assert!(graph.advance(1.2));
        assert_eq!(graph.player().state(), 0);
    }
}
