use super::*;
use crate::{landscape::Landscape, lights::Light, renderer::Renderer, vfx};
use gw_audio::{Bus, Emitter, Mixer, VoiceId};
use std::time::Duration;

#[derive(Default)]
pub(super) struct Live {
    voice: Option<VoiceId>,
    effect: Option<vfx::Handle>,
    finished: bool,
    elapsed: f64,
}
impl Live {
    fn stop(&mut self, stage: &mut Landscape, mixer: &mut Mixer) {
        if let Some(id) = self.effect.take() {
            stage.vfx.stop(id, true);
        }
        if let Some(id) = self.voice.take() {
            mixer.stop_voice(id, Duration::ZERO);
        }
    }
}
#[derive(Default, Debug, PartialEq, Eq)]
pub struct FrameStats {
    pub models: usize,
    pub lights: usize,
    pub effects: usize,
    pub voices: usize,
    pub pending_effects: usize,
    pub pending_voices: usize,
}
impl World {
    /// Synchronize after simulation and before drawing. The caller advances the shared VFX clock.
    /// Use one landscape and mixer for the lifetime of this binding.
    pub fn sync(
        &mut self,
        r: &Renderer,
        stage: &mut Landscape,
        mixer: &mut Mixer,
        dt: Duration,
    ) -> FrameStats {
        self.sync_source(r, stage, mixer, dt, None)
    }

    // Borrow a simulation graph directly. GPU assets and mixer voices stay
    // in the view, even across hot restores and debugger branches.
    pub(super) fn sync_source(
        &mut self,
        r: &Renderer,
        stage: &mut Landscape,
        mixer: &mut Mixer,
        dt: Duration,
        source: Option<&Graph<Components>>,
    ) -> FrameStats {
        let graph = source.unwrap_or(&self.graph);
        let mut stats = FrameStats::default();
        // Retire first, so swaps can reuse scarce voice and effect slots this frame.
        self.live.retain(|&handle, entries| {
            entries.retain(|path, state| {
                let keep = graph.handle(path.split_once('/').unwrap().0) == Some(handle)
                    && graph.find(path).is_some_and(Object::active);
                if !keep {
                    state.stop(stage, mixer)
                }
                keep
            });
            !entries.is_empty()
        });
        stage.world_lights.clear();
        stage.world_rect_lights.clear();
        for list in &mut self.placements {
            list.clear()
        }
        for (handle, node, c) in graph.active() {
            let t = node.world();
            if let Some(p) = &c.light {
                let mut light = Light::point(t.position, p.range * t.scale, p.color);
                light.shadow = p.shadow;
                stage.world_lights.push(light);
                stats.lights += 1;
            }
            if let Some(panel) = &c.rect_light {
                stage.world_rect_lights.push(panel.placed(t));
                stats.lights += 1;
            }
            if let Some(name) = &c.mesh {
                self.placements[self.slots[name]].push(t.instance());
                stats.models += 1;
            }
            if c.animation.is_none() && c.audio.is_none() && c.effect.is_none() {
                continue;
            }
            let entries = self.live.entry(handle).or_default();
            let key = node.path();
            if !entries.contains_key(key) {
                entries.insert(key.into(), Live::default());
            }
            let live = entries.get_mut(key).unwrap();
            if let Some(a) = &c.animation {
                live.elapsed += dt.as_secs_f64();
                let index = (live.elapsed * a.fps as f64) as usize % a.frames.len();
                self.placements[self.slots[&a.frames[index]]].push(t.instance());
                stats.models += 1;
            }
            if let Some(p) = &c.effect {
                let target = t.point(p.target);
                if let Some(id) = live.effect
                    && !stage.vfx.retarget(id, t.position, target)
                {
                    stage.vfx.stop(id, true);
                    live.effect = None;
                    live.finished = !p.repeat;
                }
                if live.effect.is_none() && !live.finished {
                    live.effect =
                        stage
                            .vfx
                            .play(&self.effects[&p.name], t.position, target, p.seed);
                }
                stats.effects += usize::from(live.effect.is_some());
                stats.pending_effects += usize::from(live.effect.is_none() && !live.finished);
            }
            if let Some(s) = &c.audio {
                let emitter = Emitter {
                    position: t.position.to_array(),
                    near: s.near * t.scale,
                    far: s.far * t.scale,
                };
                if let Some(id) = live.voice
                    && !mixer.set_emitter(id, emitter, Duration::from_millis(8))
                {
                    mixer.stop_voice(id, Duration::ZERO);
                    live.voice = None;
                }
                if live.voice.is_none() {
                    live.voice = mixer.loop_at(
                        Bus::Ambience,
                        &self.sounds[&s.clip],
                        s.gain,
                        emitter,
                        Duration::from_millis(8),
                    );
                }
                stats.voices += usize::from(live.voice.is_some());
                stats.pending_voices += usize::from(live.voice.is_none());
            }
        }
        for (model, list) in self.models.iter_mut().zip(&self.placements) {
            model.place(r, list)
        }
        stats
    }

    /// Release owned resources before dropping or replacing a bound world.
    pub fn clear(&mut self, r: &Renderer, stage: &mut Landscape, mixer: &mut Mixer) {
        self.graph.clear();
        self.sync(r, stage, mixer, Duration::ZERO);
    }
}
