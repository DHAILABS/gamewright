//! Plan-placed visual effects for `LevelStage`: flames, falls, drips, light shafts,
//! VFX presets and custom recipe files.
use crate::{
    lens::Mist,
    vfx::falls::{Fall, flight},
    vfx::smoke::Smoke,
    particles::{Flame, Particles},
    vfx::{Effect as VfxEffect, Handle, PRESETS, Pattern, Preset, Vfx},
};
use anyhow::{Context, Result, bail};
use glam::{Quat, Vec2, Vec3, Vec3Swizzles, vec3};
use gw_assets::blockout::{Collider, Effect as EffectSpec, Level, Plan};
use std::{collections::HashMap, path::Path};

use super::level::{Lighting, Surfaces};

/// Effects within this distance of the eye play unless all effects are enabled. Past it only the
/// smoke of recipes with a `Volume::far` is seen, as a few puffs (`vfx::smoke`).
pub const EFFECTS_NEAR: f32 = 40.;

/// Default shaft length straight down when `to` is omitted, in metres.
const DEFAULT_SHAFT_LEN: f32 = 6.;

/// Base flame height at `scale == 1.0` (a torch), in metres.
const TORCH_HEIGHT: f32 = 0.4;

/// Which placed effects play on a `LevelStage`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Effects {
    /// Flames, falls, drips, shafts, presets and custom recipes.
    #[default]
    All,
    /// Flames and fall sheets (plus a selected effect mark while editing in Design Mode).
    Lights,
    /// No effects play.
    Off,
}

/// High-level kind of a placed effect instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectKind {
    Flame,
    Falls,
    Drip,
    Shaft,
    Preset,
    Recipe,
}

/// All placed effects loaded for a plan, ready to attach to a `LevelStage`.
#[derive(Clone, Default)]
pub struct PlacedEffects {
    /// Solids of the block-out for floor probing when a drip moves.
    solids: Vec<Collider>,
    /// Upward triangles of water surfaces for ripple-vs-splash checks.
    water_tris: Vec<[Vec3; 3]>,
    /// Placed effect instances in deterministic plan/marker order.
    pub(crate) instances: Vec<Instance>,
    selected: Option<Vec<usize>>,
    flames: HashMap<usize, usize>,
    /// Unique compiled VFX recipes to warm GPU pipelines via `prepare_effect`.
    prepared: Vec<VfxEffect>,
    /// Whether any placed effect is a shaft (uses `Lens.mist`).
    has_shafts: bool,
    seconds: f64,
    /// The world's time in seconds, from a host that has one (`LevelStage::set_time`).
    pub(crate) time: Option<f64>,
}

#[derive(Clone)]
pub(crate) struct Instance {
    pub kind: EffectKind,
    pub marker: usize,
    pub lamp: Option<usize>,
    pub local_offset: Vec3,
    pub local_to: Option<Vec3>,
    pub scale: f32,
    pub seed: u32,
    pub from: Vec3,
    pub to: Vec3,
    pub state: State,
}

#[derive(Clone)]
pub(crate) enum State {
    Flame {
        flame: FlameState,
        active: bool,
    },
    Falls {
        fall: Fall,
        launch: Launch,
        splash: VfxEffect,
        handle: Option<Handle>,
    },
    Drip {
        recipe: VfxEffect,
        on_water: bool,
        period: f32,
        countdown: f32,
        cycle: u32,
        handles: Vec<Handle>,
        // Keep each launch's own destination and impact time, even if its
        // mark moves or the particle crown finishes before the ripple.
        impacts: Vec<(Vec3, f64)>,
        active: bool,
    },
    Shaft {
        dust: VfxEffect,
        beam_radius: f32,
        radiance: Vec3,
        strength: f32,
        handle: Option<Handle>,
        cycle: u32,
        active: bool,
    },
    Vfx {
        effect: VfxEffect,
        /// How its smoke is seen past `EFFECTS_NEAR`.
        far: Option<Smoke>,
        forever: bool,
        /// Play once every so many seconds of the world's time, so many seconds in at its beginning.
        every: Option<(gw_assets::motion::Period, f64)>,
        /// The period it played last in, or found on when it came into range.
        round: Option<i64>,
        // Previous periodic launches may still be playing.
        previous: Vec<Handle>,
        handle: Option<Handle>,
        cycle: u32,
        active: bool,
    },
}

/// Cloneable wrapper around `particles::Flame` so `PlacedEffects` can be cloned
/// cleanly onto a `LevelStage`.
pub(crate) struct FlameState {
    flame: Flame,
    at: Vec3,
    height: f32,
    embers: bool,
}

impl Clone for FlameState {
    fn clone(&self) -> Self {
        Self::new(self.at, self.height, self.embers)
    }
}

impl FlameState {
    fn new(at: Vec3, height: f32, embers: bool) -> Self {
        let mut flame = Flame::new(at, height);
        if embers {
            flame = flame.embers();
        }
        Self {
            flame,
            at,
            height,
            embers,
        }
    }
    fn reset(&mut self) {
        *self = Self::new(self.at, self.height, self.embers);
    }
    fn set_at(&mut self, at: Vec3) {
        self.at = at;
        self.flame.at = at;
    }
}

impl Instance {
    fn distance(&self, eye: Vec3) -> f32 {
        if self.kind == EffectKind::Shaft {
            point_segment_distance(eye, self.from, self.to)
        } else {
            self.from.distance(eye)
        }
    }

    fn near(&self, distance: f32, all: bool) -> bool {
        if self.kind == EffectKind::Falls { distance <= EFFECTS_NEAR }
        else { all || distance < EFFECTS_NEAR }
    }

    pub(super) fn in_view_range(&self, eye: Vec3) -> bool {
        let d = self.distance(eye);
        self.near(d, false) || matches!(&self.state, State::Vfx { far: Some(smoke), .. } if smoke.shown(d, true) > 0.)
    }
}

impl PlacedEffects {
    /// Compile and resolve every effect placed by `effect:ID` marks and by
    /// `light.effect` (on standalone lights and model lights).
    pub fn load(
        plan: &Plan,
        level: &Level,
        surfaces: &Surfaces,
        lighting: &Lighting,
        dir: &Path,
    ) -> Result<Self> {
        Self::load_for(plan, level, surfaces, lighting, dir, false)
    }

    pub(super) fn load_for(plan: &Plan, level: &Level, surfaces: &Surfaces, lighting: &Lighting,
        dir: &Path, zone: bool) -> Result<Self> {
        let mut compiled: HashMap<&str, CompiledSpec> = HashMap::new();
        let mut prepared: Vec<VfxEffect> = Vec::new();
        for (id, spec) in &plan.effects {
            let entry = match compile_spec(id, spec, dir) {
                Err(e) if zone => {
                    eprintln!("Effect {id}: {e:#}. Left out");
                    continue;
                }
                result => result?,
            };
            if let CompiledSpec::Vfx { effect, .. } = &entry {
                prepared.push(effect.clone());
            }
            compiled.insert(id.as_str(), entry);
        }

        let water_tris = collect_water_tris(level, surfaces);
        let base_drip = base_drip_recipe()?;
        let base_dust = VfxEffect::preset("cave_dust")?;
        let mut prepared_drip = false;
        let mut prepared_shaft = false;
        let mut has_shafts = false;
        let mut instances = Vec::new();

        // Walk markers in the exact same order as `Lighting::load` so `lamp_idx`
        // matches `lighting.lamps[lamp_idx]` 1-to-1.
        let mut lamp_idx = 0usize;
        for (marker_idx, marker) in level.markers.iter().enumerate() {
            let turn = Quat::from_rotation_y(marker.angle());
            let base_pos = Vec3::from(marker.position);
            let source_path = level
                .marker_sources
                .get(marker_idx)
                .and_then(|s| s.path.as_deref());
            let mark_hash = hash_marker(source_path, &marker.kind, marker.position, marker_idx);

            let mut add = |id: &str, lamp, offset: Vec3, sub: u32| -> Result<()> {
                let Some(recipe) = compiled.get(id) else {
                    if zone { return Ok(()); }
                    bail!("No effect {id:?} in plan.effects");
                };
                let spec = &plan.effects[id];
                let seed = spec.seed.wrapping_add(mark_hash).wrapping_add(sub.wrapping_mul(0x9e37_79b9));
                let inst = match build_instance(spec, recipe, marker_idx, lamp, offset, base_pos + turn * offset,
                    turn, seed, &level.solids, &water_tris, lighting, &base_drip, &base_dust) {
                    Err(e) if zone => {
                        eprintln!("Effect {id} at {base_pos}: {e:#}. Left out");
                        return Ok(());
                    }
                    result => result?,
                };
                if matches!(inst.kind, EffectKind::Drip) && !prepared_drip {
                    prepared_drip = true;
                    if let State::Drip { recipe, .. } = &inst.state {
                        prepared.push(recipe.clone());
                    }
                }
                if matches!(inst.kind, EffectKind::Shaft) {
                    has_shafts = true;
                    if !prepared_shaft {
                        prepared_shaft = true;
                        if let State::Shaft { dust, .. } = &inst.state {
                            prepared.push(dust.clone());
                        }
                    }
                }
                instances.push(inst);
                Ok(())
            };
            let lights = if let Some(id) = marker.model() {
                plan.models.get(id).map(|m| m.lights.as_slice())
            } else if let Some(id) = marker.light() {
                plan.lights.get(id).map(std::slice::from_ref)
            } else {
                if let Some(id) = marker.effect() { add(id, None, Vec3::ZERO, 0)?; }
                None
            };
            for (sub, light) in lights.unwrap_or_default().iter().enumerate() {
                if let Some(id) = &light.effect {
                    add(id, Some(lamp_idx), light.at.into(), sub as u32)?;
                }
                lamp_idx += 1;
            }
        }

        one_smoke_a_place(&mut instances);

        Ok(Self {
            solids: level.solids.clone(),
            water_tris,
            selected: None,
            flames: instances.iter().enumerate().filter(|(_, i)| i.kind == EffectKind::Flame)
                .filter_map(|(n, i)| Some((i.lamp?, n))).collect(),
            instances,
            prepared,
            has_shafts,
            seconds: 0.,
            time: None,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.instances.is_empty()
    }

    pub fn len(&self) -> usize {
        self.instances.len()
    }

    /// Kinds of every placed effect instance, in plan order.
    pub fn kinds(&self) -> Vec<EffectKind> {
        self.instances.iter().map(|i| i.kind).collect()
    }

    /// Unique compiled VFX recipes for GPU pipeline preparation at load.
    pub fn prepared_effects(&self) -> &[VfxEffect] {
        &self.prepared
    }

    /// Whether any placed effect is a light shaft.
    pub fn has_shafts(&self) -> bool {
        self.has_shafts
    }

    /// Whether any effect will play under the given quality switch, cut and selection.
    pub fn any_eligible(&self, mode: Effects, selected_marker: Option<usize>, cut: Option<f32>) -> bool {
        if mode == Effects::Off {
            return false;
        }
        self.instances.iter().any(|inst| {
            let under_cut = cut.is_none_or(|c| inst.from.y < c);
            under_cut && allows(mode, inst.kind, inst.marker, selected_marker)
        })
    }

    pub fn fall_foot(&self, marker: usize, start: Vec3, yaw: f32) -> Option<Vec3> {
        self.fall_path(marker, start, yaw).map(|(_, foot)| foot)
    }

    /// The optional bend and the foot, including the live transform during a drag.
    pub fn fall_path(&self, marker: usize, start: Vec3, yaw: f32) -> Option<(Option<Vec3>, Vec3)> {
        let inst = self.instances.iter().find(|i| i.marker == marker && i.kind == EffectKind::Falls)?;
        let State::Falls { launch, .. } = inst.state else { return None };
        let turn = Quat::from_rotation_y(yaw);
        let bend = launch.run.map(|r| start + turn * r);
        let foot = launch.landing(start, turn, inst.local_to, &self.solids, &self.water_tris);
        Some((bend, foot))
    }

    /// Reset all runtime handles, timers and flames to t = 0 for deterministic replay/warming.
    pub fn reset(&mut self) {
        self.seconds = 0.;
        for inst in &mut self.instances {
            match &mut inst.state {
                State::Flame { flame, active } => {
                    flame.reset();
                    *active = false;
                }
                State::Falls { fall, handle, .. } => {
                    *handle = None;
                    fall.seconds = 0.;
                }
                State::Drip {
                    period,
                    countdown,
                    cycle,
                    handles,
                    impacts,
                    active,
                    ..
                } => {
                    *countdown = initial_drip_delay(inst.seed, *period);
                    *cycle = 0;
                    handles.clear();
                    impacts.clear();
                    *active = false;
                }
                State::Shaft {
                    handle,
                    cycle,
                    active,
                    ..
                } => {
                    *handle = None;
                    *cycle = 0;
                    *active = false;
                }
                State::Vfx {
                    handle,
                    cycle,
                    active,
                    round, previous,
                    ..
                } => {
                    previous.clear();
                    *round = None;
                    *handle = None;
                    *cycle = 0;
                    *active = false;
                }
            }
        }
    }

    /// Stop all live VFX casts immediately and mark every instance inactive.
    pub fn stop_all(&mut self, vfx: &mut Vfx) {
        vfx.falls.clear();
        vfx.smokes.clear();
        vfx.ripples = Default::default();
        for inst in &mut self.instances {
            stop_instance(inst, vfx);
        }
    }

    /// Stop casts once on leaving a room. No per-frame range checks or
    /// retargeting on dormant emitters. Preserve plan order and seeds.
    pub(super) fn select(&mut self, keep: &[bool], vfx: &mut Vfx) {
        let old = self.selected.as_deref();
        for n in 0..old.map_or(self.instances.len(), |a| a.len()) {
            let i = old.map_or(n, |a| a[n]);
            if !keep[i] { stop_instance(&mut self.instances[i], vfx); }
        }
        let selected = self.selected.get_or_insert_with(Vec::new);
        selected.clear();
        selected.extend((0..keep.len()).filter(|&i| keep[i]));
    }

    pub(super) fn restore(&mut self) { self.selected = None; }

    pub(super) fn for_marker(&self, marker: usize) -> std::ops::Range<usize> {
        let first = self.instances.partition_point(|i| i.marker < marker);
        first..first + self.instances[first..].partition_point(|i| i.marker == marker)
    }

    /// Move every effect placed by `marker_index` (an `effect:`, `light:` or
    /// `model:` mark) while dragging it in Design Mode.
    pub fn move_marker(&mut self, marker_index: usize, pos: Vec3, turn: Quat, vfx: &mut Vfx) {
        for i in self.for_marker(marker_index) {
            let inst = &mut self.instances[i];
            let from = pos + turn * inst.local_offset;
            inst.from = from;
            match &mut inst.state {
                State::Flame { flame, .. } => {
                    inst.to = from;
                    flame.set_at(from);
                }
                State::Falls { fall, launch, handle, .. } => {
                    inst.to = launch.landing(from, turn, inst.local_to, &self.solids, &self.water_tris);
                    fall.start = from;
                    fall.run = turn * launch.run.unwrap_or_default();
                    fall.foot = inst.to;
                    fall.velocity = turn * launch.velocity();
                    fall.right = turn * launch.right();
                    fall.churn = is_water_under(&self.water_tris, from, inst.to);
                    if let Some(h) = *handle {
                        vfx.retarget(h, inst.to, inst.to);
                    }
                }
                State::Drip {
                    recipe,
                    on_water,
                    ..
                } => {
                    let to = match inst.local_to {
                        Some(v) => from + turn * v,
                        None => vec3(from.x, probe_floor(&self.solids, from), from.z),
                    };
                    inst.to = to;
                    *on_water = is_water_under(&self.water_tris, from, to);
                    if let Ok(base) = base_drip_recipe()
                        && let Ok(tuned) = tune_drip(&base, from, to, inst.scale, *on_water)
                    {
                        *recipe = tuned;
                    }
                }
                State::Shaft { handle, .. } => {
                    let offset = inst.local_to.unwrap_or(vec3(0., -DEFAULT_SHAFT_LEN, 0.));
                    let to = from + turn * offset;
                    inst.to = to;
                    if let Some(h) = *handle {
                        let centre = (from + to) * 0.5;
                        vfx.retarget(h, from, centre);
                    }
                }
                State::Vfx { handle, .. } => {
                    let to = match inst.local_to {
                        Some(v) => from + turn * v,
                        None => from,
                    };
                    inst.to = to;
                    if let Some(h) = *handle {
                        vfx.retarget(h, from, to);
                    }
                }
            }
        }
    }

    /// The lamps that a placed flame gives, by their place in `Lighting::lamps`.
    pub fn flame_lamps(&self) -> impl Iterator<Item = usize> + '_ {
        self.instances.iter().filter(|i| i.kind == EffectKind::Flame).filter_map(|i| i.lamp)
    }

    /// If `lamp_idx` is driven by an active flame effect, return its colour
    /// multiplier from `Flame::light` (in place of `Lamp::flicker`).
    pub fn flame_swing(&self, lamp_idx: usize) -> Option<Vec3> {
        let inst = &self.instances[*self.flames.get(&lamp_idx)?];
        if let State::Flame { flame, active } = &inst.state
            && *active
        {
            return Some(flame.flame.light(1., Vec3::ONE).color);
        }
        None
    }

    /// Advance all effects for one frame, starting those within 40 m (or all
    /// when `all_effects`), stopping those outside range or disallowed by
    /// `mode`, re-casting ended finite presets, ticking flames, and selecting
    /// the four nearest shafts for `Lens.mist`. Smoke with a `Volume::far` goes
    /// over into its far form on the way out, unless `all_effects` plays.
    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        eye: Vec3,
        dt: f32,
        cut: Option<f32>,
        mode: Effects,
        selected_marker: Option<usize>,
        all_effects: bool,
        lighting: &Lighting,
        particles: &mut Particles,
        vfx: &mut Vfx,
    ) -> [Mist; 4] {
        vfx.falls.clear();
        vfx.smokes.clear();
        let volumes = vfx.detail && vfx.volume_budget > 0;
        self.seconds += f64::from(dt.max(0.));
        let time = self.time.unwrap_or(self.seconds);
        let mut ripples = Vec::new();
        let mut shafts: Vec<(f32, usize, Mist)> = Vec::new();

        let selected = self.selected.as_deref();
        for n in 0..selected.map_or(self.instances.len(), |a| a.len()) {
            let idx = selected.map_or(n, |a| a[n]);
            let inst = &mut self.instances[idx];
            let under_cut = cut.is_none_or(|c| inst.from.y < c);
            let allowed = allows(mode, inst.kind, inst.marker, selected_marker);
            let dist = inst.distance(eye);
            let in_range = inst.near(dist, all_effects);
            let should_play = under_cut && allowed && in_range;
            // Near and far are one smoke: each fades where the other comes.
            let far = match &inst.state {
                State::Vfx { far: Some(smoke), .. } if under_cut && allowed && !all_effects => {
                    let strength = smoke.shown(dist, volumes);
                    if strength > 0. {
                        vfx.smokes.push(smoke.over(inst.to, self.seconds, inst.seed, strength));
                    }
                    true
                }
                _ => false,
            };

            if !should_play {
                stop_instance(inst, vfx);
                continue;
            }

            let from = inst.from;
            let to = inst.to;
            let seed = inst.seed;

            match &mut inst.state {
                State::Flame { flame, active } => {
                    if !*active {
                        flame.reset();
                        *active = true;
                    }
                    if dt > 0. {
                        flame.flame.tick(particles, dt);
                    }
                }
                State::Falls { fall, splash, handle, .. } => {
                    fall.seconds += dt;
                    let mut visible = *fall;
                    if mode == Effects::Lights {
                        visible.mist = 0.;
                        visible.churn = false;
                    }
                    vfx.falls.push(visible);
                    if mode == Effects::All && !fall.churn {
                        if handle.is_none_or(|h| !vfx.alive(h)) {
                            *handle = vfx.play(splash, to, to, seed);
                        }
                    } else if let Some(h) = handle.take() {
                        vfx.stop(h, true);
                    }
                }
                State::Drip {
                    recipe,
                    on_water,
                    period,
                    countdown,
                    cycle,
                    handles,
                    impacts,
                    active,
                    ..
                } => {
                    handles.retain(|&h| vfx.alive(h));
                    if !*active {
                        *active = true;
                    }
                    if dt > 0. {
                        *countdown -= dt;
                        while *countdown <= 0. {
                            *cycle = cycle.wrapping_add(1);
                            let cast_seed = seed.wrapping_add(*cycle);
                            if let Some(h) = vfx.play(recipe, from, to, cast_seed) {
                                handles.push(h);
                                if *on_water {
                                    let flight = recipe.parts().0.layers[0].life;
                                    impacts.push((to, self.seconds + f64::from(flight)));
                                }
                            }
                            let jitter =
                                (rand01(seed.wrapping_add(cycle.wrapping_mul(7919))) - 0.5)
                                    * 0.24
                                    * *period;
                            *countdown += (*period + jitter).clamp(0.9, 4.5);
                        }
                    }
                    impacts.retain(|&(_, start)| self.seconds - start < 1.5);
                    ripples.extend_from_slice(impacts);
                }
                State::Shaft {
                    dust,
                    beam_radius,
                    radiance,
                    strength,
                    handle,
                    cycle,
                    active,
                } => {
                    if *strength == 0. { continue; }
                    let centre = (from + to) * 0.5;
                    let delta = to - from;
                    let len = delta.length().max(0.2);
                    let axis = delta.normalize_or(Vec3::NEG_Y);
                    let radius = (len * 0.5).max(*beam_radius);
                    let need_cast = match *handle {
                        None => true,
                        Some(h) => !vfx.alive(h),
                    };
                    if need_cast {
                        let cast_seed = seed.wrapping_add(*cycle);
                        *handle = vfx.play_shaft_dust(dust, from, centre, cast_seed);
                        *cycle = cycle.wrapping_add(1);
                    }
                    *active = true;
                    // Refresh ambient radiance when not tied to a specific light.
                    let rad = if inst.lamp.is_some() {
                        *radiance
                    } else {
                        shaft_radiance(from, centre, None, lighting)
                    };
                    // Fade from the beam axis to just outside its soft edge.
                    let edge = (dist / (*beam_radius * 1.25)).clamp(0., 1.);
                    let fade = edge * edge * (3. - 2. * edge);
                    shafts.push((
                        dist,
                        idx,
                        Mist {
                            centre,
                            radius,
                            radiance: rad,
                            density: 0.085 * *strength * fade,
                            axis,
                            beam_radius: *beam_radius,
                        },
                    ));
                }
                State::Vfx {
                    effect,
                    far: far_smoke,
                    forever,
                    every,
                    round, previous,
                    handle,
                    cycle,
                    active,
                } => {
                    let need_cast = match (*every, *handle) {
                        // The puff before goes on to its own end. Whoever comes by waits for the next.
                        (Some((period, from)), _) => {
                            let now = period.round(time + from) as i64;
                            *cycle = now as u32;
                            round.replace(now).is_some_and(|last| last != now)
                        }
                        (None, None) => true,
                        (None, Some(h)) if !*forever => !vfx.alive(h),
                        (None, Some(_)) => false,
                    };
                    if need_cast {
                        let cast_seed = seed.wrapping_add(*cycle);
                        if every.is_some() {
                            previous.retain(|&h| vfx.alive(h));
                            if let Some(h) = handle.take().filter(|&h| vfx.alive(h)) { previous.push(h); }
                        }
                        *handle = vfx.play_placed(effect, from, to, cast_seed);
                        *cycle = cycle.wrapping_add(1);
                    }
                    if let Some(h) = *handle && far_smoke.is_some() {
                        vfx.fade(h, if far { Smoke::near(dist) } else { 1. });
                    }
                    *active = true;
                }
            }
        }

        vfx.ripples = crate::vfx::Ripples::nearest(ripples, eye, self.seconds);
        shafts.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut mist = [Mist::default(); 4];
        for (slot, (_, _, m)) in mist.iter_mut().zip(shafts.into_iter().take(4)) {
            *slot = m;
        }
        mist
    }
}

fn allows(mode: Effects, kind: EffectKind, marker: usize, selected_marker: Option<usize>) -> bool {
    match mode {
        Effects::All => true,
        Effects::Lights => matches!(kind, EffectKind::Flame | EffectKind::Falls) || selected_marker == Some(marker),
        Effects::Off => false,
    }
}

/// Two smokes in one place are one smoke. A place may set a smoke that is seen from afar beside
/// one whose recipe stops at `EFFECTS_NEAR`, only so that something is seen from afar. Played both,
/// the smoke would change its colour and its shape on the way. The one that stops lends its look,
/// near and far, the other only how far it is seen.
fn one_smoke_a_place(instances: &mut Vec<Instance>) {
    let mut taken = Vec::new();
    for i in 0..instances.len() {
        let State::Vfx { far: Some(marked), .. } = &instances[i].state else { continue };
        let (reach, at) = (marked.reach(), instances[i].from);
        let lends = instances.iter_mut().filter(|o| o.from.distance(at) < 0.3).find_map(|o| match &mut o.state {
            State::Vfx { effect, far: far @ None, .. } => {
                *far = Smoke::lent(effect, reach);
                far.is_some().then_some(())
            }
            _ => None,
        });
        if lends.is_some() { taken.push(i); }
    }
    let mut i = 0;
    instances.retain(|_| {
        i += 1;
        !taken.contains(&(i - 1))
    });
}

fn stop_instance(inst: &mut Instance, vfx: &mut Vfx) {
    match &mut inst.state {
        State::Flame { active, .. } => {
            *active = false;
        }
        State::Falls { handle, .. } => {
            if let Some(h) = handle.take() {
                vfx.stop(h, true);
            }
        }
        State::Drip {
            handles, impacts, active, ..
        } => {
            impacts.clear();
            for h in handles.drain(..) {
                vfx.stop(h, true);
            }
            *active = false;
        }
        State::Vfx { handle, active, round, previous, .. } => {
            for h in previous.drain(..) { vfx.stop(h, true); }
            *round = None;
            if let Some(h) = handle.take() {
                vfx.stop(h, true);
            }
            *active = false;
        }
        State::Shaft { handle, active, .. } => {
            if let Some(h) = handle.take() {
                vfx.stop(h, true);
            }
            *active = false;
        }
    }
}

enum CompiledSpec {
    Falls { width: f32, speed: f32, mist: f32, splash: VfxEffect },
    Flame,
    Drip,
    Shaft,
    Vfx {
        kind: EffectKind,
        effect: VfxEffect,
        forever: bool,
    },
}

fn compile_spec(id: &str, spec: &EffectSpec, dir: &Path) -> Result<CompiledSpec> {
    let compiled = compile_kind(id, spec, dir)?;
    if spec.period.is_some() && matches!(compiled, CompiledSpec::Vfx { forever: true, .. }) {
        bail!("Effect {id}: {:?} never ends, so it cannot play once every period", spec.effect);
    }
    Ok(compiled)
}
fn compile_kind(id: &str, spec: &EffectSpec, dir: &Path) -> Result<CompiledSpec> {
    match spec.effect.as_str() {
        "falls" => {
            let width = spec.width.unwrap_or(1.) * spec.scale;
            let splash = base_drip_recipe()?.tuned(|r, a| {
                r.layers.clear();
                let d = &mut a.decals[0];
                d.pattern = Pattern::Splash;
                d.delay = 0.;
                d.life = 0.;
                d.radius = (0.45 + width * 0.75).min(256.);
                d.color = glam::vec4(0.09, 0.12, 0.15, 0.75);
                d.material.orm = Some(vec3(0.85, 0.14, 0.));
                d.material.emission = Vec3::ZERO;
                d.material.relief = 0.;
            })?;
            Ok(CompiledSpec::Falls {
                width, speed: spec.throw.unwrap_or(1.) * spec.scale,
                mist: spec.mist.unwrap_or(0.5), splash,
            })
        }
        "flame" => Ok(CompiledSpec::Flame),
        "drip" => Ok(CompiledSpec::Drip),
        "shaft" => Ok(CompiledSpec::Shaft),
        other if spec.is_recipe() => {
            let path = dir.join(other);
            let json = std::fs::read_to_string(&path)
                .with_context(|| format!("Effect {id}: cannot read {}", path.display()))?;
            let fx = VfxEffect::parse(&json)
                .with_context(|| format!("Effect {id}: invalid recipe {}", path.display()))?;
            let scaled = scale_effect(&fx, spec.scale)
                .with_context(|| format!("Effect {id}: cannot scale recipe by {}", spec.scale))?;
            let forever = is_forever(&scaled);
            Ok(CompiledSpec::Vfx {
                kind: EffectKind::Recipe,
                effect: scaled,
                forever,
            })
        }
        other => match Preset::find(other) {
            Some(preset) => {
                let fx = VfxEffect::parse(preset.json)
                    .with_context(|| format!("Effect {id}: preset {other:?}"))?;
                let scaled = scale_effect(&fx, spec.scale).with_context(|| {
                    format!("Effect {id}: cannot scale preset {other:?} by {}", spec.scale)
                })?;
                let forever = is_forever(&scaled);
                Ok(CompiledSpec::Vfx {
                    kind: EffectKind::Preset,
                    effect: scaled,
                    forever,
                })
            }
            None => {
                let near = closest_presets(other, 3);
                bail!(
                    "Effect {id:?}: unknown effect {other:?}; closest presets: {}",
                    near.join(", ")
                );
            }
        },
    }
}

/// Three closest preset names (and built-ins) to `unknown`, by edit distance.
pub fn closest_presets(unknown: &str, n: usize) -> Vec<&'static str> {
    let query = unknown.to_ascii_lowercase();
    let mut scored: Vec<(usize, &'static str)> = PRESETS
        .iter()
        .map(|p| p.name)
        .chain(["flame", "drip", "shaft", "falls"])
        .map(|name| (levenshtein(&query, name), name))
        .collect();
    scored.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(b.1)));
    scored.into_iter().take(n).map(|(_, name)| name).collect()
}

fn levenshtein(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for (i, &ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, &cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            cur[j + 1] = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// Whether a compiled VFX recipe stays alive indefinitely until stopped.
fn is_forever(effect: &VfxEffect) -> bool {
    let (r, a) = effect.parts();
    r.fields.iter().any(|f| f.duration.is_infinite())
        || a.decals.iter().any(|d| d.life == 0.)
}

/// Scale a preset or recipe's spatial parameters using `Effect::tuned`, matching
/// `vfx::score::Cue`'s scaling formula and clamping to valid VFX ranges.
pub fn scale_effect(effect: &VfxEffect, scale: f32) -> Result<VfxEffect> {
    if (scale - 1.0).abs() <= 1e-6 {
        return Ok(effect.clone());
    }
    let s = scale;
    let clamp_vec = |v: Vec3, max_len: f32| {
        let len = v.length();
        if len > max_len && len > 0. {
            v * (max_len / len)
        } else {
            v
        }
    };
    effect.tuned(|r, a| {
        r.height = (r.height * s).clamp(-1000., 1000.);
        for l in &mut r.layers {
            l.offset = clamp_vec(l.offset * s, 1000.);
            l.spread = (l.spread * s).clamp(0., 1000.);
            l.scatter = (l.scatter * s).clamp(0., 1000.);
            l.velocity = clamp_vec(l.velocity * s, 1000.);
            l.radial = (l.radial * s).clamp(-1000., 1000.);
            l.gravity = (l.gravity * s).clamp(-1000., 1000.);
            for v in &mut l.size {
                *v = (*v * s).clamp(0., 256.);
            }
        }
        for f in &mut r.fields {
            f.offset = clamp_vec(f.offset * s, 1000.);
            f.spread = (f.spread * s).clamp(0., 512.);
            f.drift = clamp_vec(f.drift * s, 100.);
            f.radius = (f.radius * s).clamp(0.0001, 1.);
        }
        for v in &mut a.volumes {
            v.radius = (v.radius * s).clamp(Vec3::splat(0.01), Vec3::splat(100.));
            v.end_radius = (v.end_radius * s).clamp(Vec3::splat(0.01), Vec3::splat(100.));
            v.offset = clamp_vec(v.offset * s, 1000.);
            v.drift = clamp_vec(v.drift * s, 100.);
        }
        for d in &mut a.decals {
            d.radius = (d.radius * s).clamp(0.001, 256.);
            d.depth = (d.depth * s).clamp(0.001, 256.);
            d.material.relief = (d.material.relief * s).clamp(-0.25, 0.25);
        }
        if let Some(d) = &mut a.debris {
            d.radius = (d.radius * s).clamp(0.001, 1.);
            d.speed = (d.speed * s).clamp(0., 100.);
            d.offset = clamp_vec(d.offset * s, 1000.);
            d.lift = (d.lift * s).clamp(-100., 100.);
        }
    })
}

fn base_drip_recipe() -> Result<VfxEffect> {
    VfxEffect::parse(include_str!("drip.json"))
}

fn tune_drip(
    base: &VfxEffect,
    from: Vec3,
    to: Vec3,
    scale: f32,
    on_water: bool,
) -> Result<VfxEffect> {
    let delta = to - from;
    let drop_h = (-delta.y).max(0.08);
    let g = 9.8f32;
    let v0 = 0.5f32;
    let fall_time = ((-v0 + (v0 * v0 + 2. * g * drop_h).sqrt()) / g).clamp(1. / 120., 10.);
    let vx = (delta.x / fall_time).clamp(-50., 50.);
    let vz = (delta.z / fall_time).clamp(-50., 50.);
    let s = scale.clamp(0.1, 10.);
    base.tuned(|r, a| {
        if let Some(drop_layer) = r.layers.get_mut(0) {
            drop_layer.life = fall_time;
            drop_layer.velocity = vec3(vx, -v0, vz);
            drop_layer.gravity = -g;
            for sz in &mut drop_layer.size {
                *sz = (*sz * s).clamp(0.002, 2.);
            }
        }
        if let Some(crown) = r.layers.get_mut(1) {
            for sz in &mut crown.size {
                *sz = (*sz * s).clamp(0., 2.);
            }
            crown.radial = (crown.radial * s).clamp(0., 10.);
            crown.velocity.y = (crown.velocity.y * s.sqrt()).clamp(0., 10.);
        }
        if on_water {
            a.decals.clear();
        } else if let Some(decal) = a.decals.first_mut() {
            decal.delay = fall_time;
            decal.pattern = Pattern::Splash;
            decal.radius = (0.26 * s).clamp(0.02, 16.);
            decal.depth = 0.24;
            decal.life = 3.2;
            decal.fade = 1.2;
            decal.color = glam::vec4(0.12, 0.14, 0.17, 0.75);
            decal.material.orm = Some(vec3(0.85, 0.14, 0.));
            decal.material.emission = Vec3::ZERO;
            decal.material.relief = 0.;
        }
    })
}

fn tune_shaft_dust(
    base: &VfxEffect,
    axis: Vec3,
    beam_radius: f32,
    radiance: Vec3,
    scale: f32,
    strength: f32,
) -> Result<VfxEffect> {
    let hue = {
        let m = radiance.max_element();
        if m > 1e-4 { radiance / m } else { Vec3::ONE }
    };
    let s = scale.clamp(0.1, 10.);
    base.tuned(|r, _| {
        for f in &mut r.fields {
            f.duration = f32::INFINITY;
            f.offset = Vec3::ZERO;
            f.spread = (beam_radius * 1.15).clamp(0.1, 512.);
            f.drift = axis * 0.35 + vec3(0.06, -0.1, 0.04);
            f.radius = (0.018 * s).clamp(0.004, 0.08);
            f.blocks = (4. * s).round().clamp(1., 12.) as u32;
            f.color = (hue * 1.6).extend(0.45 * strength);
        }
    })
}

#[allow(clippy::too_many_arguments)]
fn build_instance(
    spec: &EffectSpec,
    compiled: &CompiledSpec,
    marker: usize,
    lamp: Option<usize>,
    local_offset: Vec3,
    at: Vec3,
    turn: Quat,
    seed: u32,
    solids: &[Collider],
    water_tris: &[[Vec3; 3]],
    lighting: &Lighting,
    base_drip: &VfxEffect,
    base_dust: &VfxEffect,
) -> Result<Instance> {
    let local_to = spec.to.map(Vec3::from);
    match compiled {
        CompiledSpec::Flame => {
            let height = TORCH_HEIGHT * spec.scale;
            Ok(Instance {
                kind: EffectKind::Flame,
                marker,
                lamp,
                local_offset,
                local_to,
                scale: spec.scale,
                seed,
                from: at,
                to: at,
                state: State::Flame {
                    flame: FlameState::new(at, height, spec.embers),
                    active: false,
                },
            })
        }
        CompiledSpec::Falls { width, speed, mist, splash } => {
            let launch = Launch { run: spec.run.map(Vec3::from), speed: *speed };
            let to = launch.landing(at, turn, local_to, solids, water_tris);
            Ok(Instance {
                kind: EffectKind::Falls, marker, lamp, local_offset, local_to,
                scale: spec.scale, seed, from: at, to,
                state: State::Falls {
                    launch,
                    fall: Fall {
                        start: at, run: turn * launch.run.unwrap_or_default(), foot: to,
                        right: turn * launch.right(), velocity: turn * launch.velocity(),
                        width: *width, seed, mist: *mist, seconds: 0.,
                        churn: is_water_under(water_tris, at, to),
                    },
                    splash: splash.clone(),
                    handle: None,
                },
            })
        }
        CompiledSpec::Drip => {
            let to = match local_to {
                Some(v) => at + turn * v,
                None => vec3(at.x, probe_floor(solids, at), at.z),
            };
            let on_water = is_water_under(water_tris, at, to);
            let recipe = tune_drip(base_drip, at, to, spec.scale, on_water)?;
            let period = 1.2 + rand01(seed) * 2.8;
            let countdown = initial_drip_delay(seed, period);
            Ok(Instance {
                kind: EffectKind::Drip,
                marker,
                lamp,
                local_offset,
                local_to,
                scale: spec.scale,
                seed,
                from: at,
                to,
                state: State::Drip {
                    recipe,
                    on_water,
                    period,
                    countdown,
                    cycle: 0,
                    handles: Vec::new(),
                    impacts: Vec::new(),
                    active: false,
                },
            })
        }
        CompiledSpec::Shaft => {
            let offset = local_to.unwrap_or(vec3(0., -DEFAULT_SHAFT_LEN, 0.));
            let to = at + turn * offset;
            let delta = to - at;
            let axis = delta.normalize_or(Vec3::NEG_Y);
            let centre = (at + to) * 0.5;
            let beam_radius = (1.1 * spec.scale).clamp(0.08, 20.);
            let radiance = shaft_radiance(at, centre, lamp, lighting);
            let strength = spec.strength.unwrap_or(1.);
            let dust = tune_shaft_dust(base_dust, axis, beam_radius, radiance, spec.scale, strength)?;
            Ok(Instance {
                kind: EffectKind::Shaft,
                marker,
                lamp,
                local_offset,
                local_to,
                scale: spec.scale,
                seed,
                from: at,
                to,
                state: State::Shaft {
                    dust,
                    beam_radius,
                    radiance,
                    strength,
                    handle: None,
                    cycle: 0,
                    active: false,
                },
            })
        }
        CompiledSpec::Vfx {
            kind,
            effect,
            forever,
        } => {
            let to = match local_to {
                Some(v) => at + turn * v,
                None => at,
            };
            Ok(Instance {
                kind: *kind,
                marker,
                lamp,
                local_offset,
                local_to,
                scale: spec.scale,
                seed,
                from: at,
                to,
                state: State::Vfx {
                    effect: effect.clone(),
                    far: Smoke::of(effect).filter(|_| spec.period.is_none()),
                    forever: *forever,
                    every: spec.period.map(|period| (period, spec.from)),
                    round: None,
                    previous: vec![],
                    handle: None,
                    cycle: 0,
                    active: false,
                },
            })
        }
    }
}

/// Radiance for a shaft: from the light at the same mark (or within 0.6 m),
/// else from the ambient air at the shaft's centre.
fn shaft_radiance(from: Vec3, centre: Vec3, lamp: Option<usize>, lighting: &Lighting) -> Vec3 {
    let source = lamp
        .and_then(|i| lighting.lamps.get(i))
        .or_else(|| {
            lighting
                .lamps
                .iter()
                .filter(|l| l.at.distance(from) <= 0.6)
                .min_by(|a, b| a.at.distance_squared(from).total_cmp(&b.at.distance_squared(from)))
        });
    if let Some(l) = source {
        let max_ch = l.color.max_element();
        if max_ch > 1e-4 {
            let hue = l.color / max_ch;
            let intensity = (0.45 + 0.04 * max_ch.min(25.)).clamp(0.45, 1.35);
            return hue * intensity;
        }
    }
    let ambient = lighting.air_at(centre).ambient;
    let max_ch = ambient.max_element();
    if max_ch > 1e-4 {
        let hue = ambient / max_ch;
        let intensity = (max_ch * 6.0).clamp(0.35, 0.95);
        hue * intensity
    } else {
        vec3(0.45, 0.5, 0.55)
    }
}

/// In the mark's local frame, so dragging never accumulates rotation error.
#[derive(Clone, Copy)]
pub(crate) struct Launch {
    run: Option<Vec3>,
    speed: f32,
}

impl Launch {
    fn velocity(self) -> Vec3 {
        self.run.unwrap_or(Vec3::Z).normalize() * self.speed
    }

    fn right(self) -> Vec3 {
        Vec3::Y.cross(self.run.unwrap_or(Vec3::Z)).normalize_or(Vec3::X)
    }

    fn landing(self, start: Vec3, turn: Quat, to: Option<Vec3>,
               solids: &[Collider], water: &[[Vec3; 3]]) -> Vec3 {
        if let Some(offset) = to {
            return start + turn * offset;
        }
        let lip = start + turn * self.run.unwrap_or_default();
        landing(lip, turn * self.velocity(), solids, water)
    }
}

/// First horizontal surface intersected by the uncorrected arc.
fn landing(lip: Vec3, velocity: Vec3, solids: &[Collider], water: &[[Vec3; 3]]) -> Vec3 {
    let at = |y: f32| {
        let p = lip + velocity * flight(lip.y - y, velocity.y);
        vec3(p.x, y, p.z)
    };
    let mut top = f32::NEG_INFINITY;
    for s in solids {
        let y = s.max[1];
        if y > top && y < lip.y - 0.001 {
            let p = at(y);
            if p.x >= s.min[0] && p.x < s.max[0] && p.z >= s.min[2] && p.z < s.max[2] {
                top = y;
            }
        }
    }
    for tri in water {
        let y = (tri[0].y + tri[1].y + tri[2].y) / 3.;
        if y > top && y < lip.y - 0.001 && point_in_tri(at(y).xz(), tri.map(|v| v.xz())) {
            top = y;
        }
    }
    at(if top.is_finite() { top } else { lip.y - 3. })
}

/// Highest solid box top directly below `from`, or `from.y - 3.0` if none.
fn probe_floor(solids: &[Collider], from: Vec3) -> f32 {
    let mut floor = f32::NEG_INFINITY;
    for s in solids {
        if from.x >= s.min[0]
            && from.x < s.max[0]
            && from.z >= s.min[2]
            && from.z < s.max[2]
            && s.max[1] <= from.y + 1e-3
        {
            floor = floor.max(s.max[1]);
        }
    }
    if floor.is_finite() {
        floor
    } else {
        from.y - 3.0
    }
}

/// Collect upward-facing triangles belonging to palette entries with `water`.
fn collect_water_tris(level: &Level, surfaces: &Surfaces) -> Vec<[Vec3; 3]> {
    if level.paint.len() * 3 != level.mesh.len() {
        return vec![];
    }
    let mut out = vec![];
    for (i, t) in level.mesh.as_chunks::<3>().0.iter().enumerate() {
        let slot = level.paint[i] as usize;
        let is_water = surfaces
            .slots
            .get(slot)
            .and_then(Option::as_ref)
            .is_some_and(|s| s.water.is_some());
        if !is_water {
            continue;
        }
        let p = [
            vec3(t[0][0], t[0][1], t[0][2]),
            vec3(t[1][0], t[1][1], t[1][2]),
            vec3(t[2][0], t[2][1], t[2][2]),
        ];
        let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
        if n.y > 0.5 {
            out.push(p);
        }
    }
    out
}

/// Whether `target` lands on an upward water surface under `from`.
fn is_water_under(water_tris: &[[Vec3; 3]], from: Vec3, target: Vec3) -> bool {
    let q = target.xz();
    for tri in water_tris {
        let y = (tri[0].y + tri[1].y + tri[2].y) / 3.;
        if y <= from.y + 0.05 && (y - target.y).abs() <= 0.25 {
            let t2 = [tri[0].xz(), tri[1].xz(), tri[2].xz()];
            if point_in_tri(q, t2) {
                return true;
            }
        }
    }
    false
}

fn point_in_tri(p: Vec2, t: [Vec2; 3]) -> bool {
    let cross = |a: Vec2, b: Vec2, c: Vec2| (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    let d0 = cross(t[0], t[1], p);
    let d1 = cross(t[1], t[2], p);
    let d2 = cross(t[2], t[0], p);
    let eps = 1e-4;
    let has_neg = d0 < -eps || d1 < -eps || d2 < -eps;
    let has_pos = d0 > eps || d1 > eps || d2 > eps;
    !(has_neg && has_pos)
}

fn point_segment_distance(p: Vec3, a: Vec3, b: Vec3) -> f32 {
    let ab = b - a;
    let len2 = ab.length_squared();
    if len2 < 1e-10 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0., 1.);
    p.distance(a + ab * t)
}

fn fnv1a_bytes(bytes: &[u8]) -> u32 {
    let mut h = 0x811c_9dc5u32;
    for &b in bytes {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

fn hash_marker(path: Option<&str>, kind: &str, pos: [f32; 3], index: usize) -> u32 {
    if let Some(p) = path {
        return fnv1a_bytes(p.as_bytes());
    }
    let mut h = fnv1a_bytes(kind.as_bytes());
    for c in pos {
        let q = (c * 100.).round() as i32;
        h ^= fnv1a_bytes(&q.to_le_bytes());
        h = h.wrapping_mul(0x0100_0193);
    }
    h ^ (index as u32).wrapping_mul(0x9e37_79b9)
}

fn rand01(seed: u32) -> f32 {
    let mut x = seed ^ 0xa5a5_5a5a;
    x = x.wrapping_mul(1664525).wrapping_add(1013904223);
    x ^= x >> 16;
    x = x.wrapping_mul(0x45d9_f3b);
    x ^= x >> 16;
    (x >> 8) as f32 / 16_777_216.0
}

fn initial_drip_delay(seed: u32, period: f32) -> f32 {
    rand01(seed ^ 0x9e37_79b9) * period * 0.5
}

#[cfg(test)]
mod tests {
    use super::*;
    use gw_assets::blockout::Plan;
    use serde_json::json;

    fn load_plan(val: serde_json::Value) -> (Plan, Level, Surfaces, Lighting, PlacedEffects) {
        let dir = tempfile::tempdir().unwrap();
        let plan: Plan = serde_json::from_value(val).unwrap();
        let level = plan.build().unwrap();
        let surfaces = Surfaces::default();
        let lighting = Lighting::load(&plan, &level);
        let effects = PlacedEffects::load(&plan, &level, &surfaces, &lighting, dir.path()).unwrap();
        (plan, level, surfaces, lighting, effects)
    }

    #[test]
    fn effects_started_for_plan_count_and_kinds() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("peat.json"),
            r#"{"fields":[{"blocks":1,"duration":"forever","cycle":5,"spread":2,"drift":[0,0.2,0],"curl":0.2,"radius":0.02,"color":[0.4,0.5,0.4,0.5]}]}"#,
        )
        .unwrap();
        let plan: Plan = serde_json::from_value(json!({
            "version": 1,
            "unit": 0.5,
            "palette": {"stone": [0.4, 0.4, 0.4]},
            "effects": {
                "torch": {"effect": "flame", "scale": 1.0, "embers": true},
                "smoke": {"effect": "chimney", "scale": 0.6, "seed": 3},
                "drip":  {"effect": "drip", "to": [0, -2.4, 0]},
                "shaft": {"effect": "shaft", "to": [0.4, -6, 0.2], "scale": 0.8},
                "peat":  {"effect": "peat.json"}
            },
            "lights": {
                "wall_torch": {"colour": [1, 0.55, 0.2], "strength": 6, "reach": 9, "effect": "torch"}
            },
            "steps": [
                {"op": "add", "min": [0, 0, 0], "max": [20, 1, 20], "paint": "stone"},
                {"op": "mark", "id": "l1", "kind": "light:wall_torch", "at": [4, 4, 4]},
                {"op": "mark", "id": "s1", "kind": "effect:smoke", "at": [4, 5, 4]},
                {"op": "mark", "id": "d1", "kind": "effect:drip", "at": [8, 6, 8]},
                {"op": "mark", "id": "sh1", "kind": "effect:shaft", "at": [10, 10, 10]},
                {"op": "mark", "id": "p1", "kind": "effect:peat", "at": [12, 2, 12]}
            ]
        }))
        .unwrap();
        let level = plan.build().unwrap();
        let lighting = Lighting::load(&plan, &level);
        let fx = PlacedEffects::load(&plan, &level, &Surfaces::default(), &lighting, dir.path())
            .unwrap();
        assert_eq!(fx.len(), 5);
        assert_eq!(
            fx.kinds(),
            vec![
                EffectKind::Flame,
                EffectKind::Preset,
                EffectKind::Drip,
                EffectKind::Shaft,
                EffectKind::Recipe,
            ]
        );
    }

    #[test]
    fn unknown_preset_names_it_and_lists_three_closest() {
        let dir = tempfile::tempdir().unwrap();
        let plan: Plan = serde_json::from_value(json!({
            "version": 1,
            "unit": 0.5,
            "palette": {"stone": [0.4, 0.4, 0.4]},
            "effects": {
                "bad": {"effect": "chimny"}
            },
            "steps": [
                {"op": "add", "min": [0, 0, 0], "max": [8, 1, 8], "paint": "stone"},
                {"op": "mark", "kind": "effect:bad", "at": [4, 2, 4]}
            ]
        }))
        .unwrap();
        let level = plan.build().unwrap();
        let lighting = Lighting::load(&plan, &level);
        let err = PlacedEffects::load(&plan, &level, &Surfaces::default(), &lighting, dir.path())
            .err()
            .unwrap()
            .to_string();
        assert!(err.contains("chimny"), "{err}");
        assert!(err.contains("chimney"), "{err}");
        let list = err.split("closest presets:").nth(1).unwrap();
        assert_eq!(list.split(',').count(), 3, "{err}");
    }

    #[test]
    fn light_with_flame_effect_flickers_with_flame() {
        let (_, _, _, lighting, mut fx) = load_plan(json!({
            "version": 1,
            "unit": 0.5,
            "palette": {"stone": [0.4, 0.4, 0.4]},
            "effects": {
                "torch": {"effect": "flame", "scale": 1.0}
            },
            "lights": {
                "lamp": {"colour": [1, 0.5, 0.2], "strength": 10, "reach": 9, "flicker": 0.0, "effect": "torch"}
            },
            "steps": [
                {"op": "add", "min": [0, 0, 0], "max": [16, 1, 16], "paint": "stone"},
                {"op": "mark", "id": "t1", "kind": "light:lamp", "at": [6, 4, 6]}
            ]
        }));
        let mut particles = Particles::new(256, 1);
        let mut vfx = Vfx::default();
        let mut reference = Flame::new(lighting.lamps[0].at, TORCH_HEIGHT);
        let eye = vec3(3., 2., 3.);
        let dt = 1. / 60.;
        let mut seen_swing = (f32::MAX, f32::MIN);
        for _ in 0..120 {
            particles.advance(dt);
            vfx.advance(dt);
            fx.step(eye, dt, None, Effects::All, None, false, &lighting, &mut particles, &mut vfx);
            reference.tick(&mut Particles::new(64, 1), dt);
            let got = fx.flame_swing(0).expect("active flame swing");
            let want = reference.light(1., Vec3::ONE).color;
            assert!(got.abs_diff_eq(want, 1e-5), "got {got} want {want}");
            seen_swing.0 = seen_swing.0.min(got.x);
            seen_swing.1 = seen_swing.1.max(got.x);
        }
        assert!(seen_swing.1 - seen_swing.0 > 0.1, "flame should flicker: {seen_swing:?}");
    }

    #[test]
    fn recasting_finite_preset_keeps_one_cast_alive_per_mark() {
        let (_, _, _, lighting, mut fx) = load_plan(json!({
            "version": 1,
            "unit": 0.5,
            "palette": {"stone": [0.4, 0.4, 0.4]},
            "effects": {
                "smoke": {"effect": "chimney", "scale": 0.6, "seed": 3}
            },
            "steps": [
                {"op": "add", "min": [0, 0, 0], "max": [16, 1, 16], "paint": "stone"},
                {"op": "mark", "id": "s1", "kind": "effect:smoke", "at": [4, 4, 4]},
                {"op": "mark", "id": "s2", "kind": "effect:smoke", "at": [8, 4, 8]}
            ]
        }));
        let mut particles = Particles::new(256, 1);
        let mut vfx = Vfx::default();
        let eye = vec3(3., 2., 3.);
        let dt = 1. / 30.;
        // Chimney finishes around ~3.04 s; run for 10 s (multiple recasts).
        for step in 0..300 {
            particles.advance(dt);
            vfx.advance(dt);
            fx.step(eye, dt, None, Effects::All, None, false, &lighting, &mut particles, &mut vfx);
            assert_eq!(
                vfx.stats().systems,
                2,
                "step {step}: expected 1 cast alive per mark"
            );
        }
        // Verify cycle counter incremented past 1 (it actually re-cast).
        for inst in &fx.instances {
            let State::Vfx { cycle, .. } = &inst.state else {
                panic!("expected Vfx state");
            };
            assert!(*cycle >= 3, "expected recasts over 10 s, got cycle {cycle}");
        }
    }

    #[test]
    fn effects_past_40m_stop_and_start_again_on_approach() {
        let (_, _, _, lighting, mut fx) = load_plan(json!({
            "version": 1,
            "unit": 0.5,
            "palette": {"stone": [0.4, 0.4, 0.4]},
            "effects": {
                "torch": {"effect": "flame"},
                "smoke": {"effect": "chimney"}
            },
            "steps": [
                {"op": "add", "min": [0, 0, 0], "max": [16, 1, 16], "paint": "stone"},
                {"op": "mark", "id": "f1", "kind": "effect:torch", "at": [4, 2, 4]},
                {"op": "mark", "id": "s1", "kind": "effect:smoke", "at": [4, 3, 4]}
            ]
        }));
        let mut particles = Particles::new(256, 1);
        let mut vfx = Vfx::default();
        let near = vec3(2., 2., 2.);
        let far = vec3(100., 2., 2.);
        let dt = 1. / 30.;

        // Near: both active.
        for _ in 0..20 {
            particles.advance(dt);
            vfx.advance(dt);
            fx.step(near, dt, None, Effects::All, None, false, &lighting, &mut particles, &mut vfx);
        }
        assert_eq!(vfx.stats().systems, 1);
        assert!(particles.alive() > 0);

        // Move past 40 m: VFX stops immediately, flame stops ticking and drains.
        for _ in 0..30 {
            particles.advance(dt);
            vfx.advance(dt);
            fx.step(far, dt, None, Effects::All, None, false, &lighting, &mut particles, &mut vfx);
        }
        assert_eq!(vfx.stats().systems, 0);
        assert_eq!(particles.alive(), 0);

        // Approach again: both restart.
        for _ in 0..20 {
            particles.advance(dt);
            vfx.advance(dt);
            fx.step(near, dt, None, Effects::All, None, false, &lighting, &mut particles, &mut vfx);
        }
        assert_eq!(vfx.stats().systems, 1);
        assert!(particles.alive() > 0);
    }

    /// `n` marks of `effect`, 3 m apart, from (2, 1.5, 2) towards +X.
    fn row_of(effect: &str, n: usize) -> (Lighting, PlacedEffects) {
        let mut steps = vec![json!({"op": "add", "min": [0, 0, 0], "max": [80, 1, 16], "paint": "stone"})];
        steps.extend((0..n).map(|i| json!({"op": "mark", "id": format!("s{i}"), "kind": "effect:smoke", "at": [4 + 6 * i, 3, 4]})));
        let (_, _, _, lighting, fx) = load_plan(json!({
            "version": 1, "unit": 0.5, "palette": {"stone": [0.4, 0.4, 0.4]},
            "effects": {"smoke": {"effect": effect}}, "steps": steps
        }));
        (lighting, fx)
    }

    #[test]
    fn smoke_is_seen_far_off_and_its_forms_change_without_a_jump() {
        let (lighting, mut fx) = row_of("chimney", 1);
        let at = fx.instances[0].from;
        let (mut particles, mut vfx) = (Particles::new(64, 1), Vfx::default());
        let mut look = |away: f32, vfx: &mut Vfx| {
            fx.step(at + Vec3::X * away, 1. / 60., None, Effects::All, None, false, &lighting, &mut particles, vfx);
            let State::Vfx { handle, .. } = &fx.instances[0].state else { panic!() };
            let near = handle.map_or(0., |_| Smoke::near(away));
            (near, vfx.smokes.first().map_or(0., |s| s.strength), vfx.stats().systems)
        };
        // Close by it is the recipe alone, further off the puffs alone, and none of it past its reach.
        assert_eq!(look(10., &mut vfx), (1., 0., 1));
        for away in [45., 67., 120.] {
            assert_eq!(look(away, &mut vfx), (0., 1., 0), "{away} m");
        }
        assert_eq!(look(151., &mut vfx), (0., 0., 0));
        // On the way neither form comes or goes at once, and one of them always shows well.
        let mut last = look(20., &mut vfx);
        for step in 0..=1400 {
            let away = 20. + step as f32 * 0.1;
            let now = look(away, &mut vfx);
            assert!((now.0 - last.0).abs() < 0.03 && (now.1 - last.1).abs() < 0.03, "{away} m: {last:?} to {now:?}");
            assert!(away > 127. || now.0.max(now.1) > 0.6, "{away} m: {now:?}");
            last = now;
        }
        // A recipe without a far form stops at 40 m as before. Without volumes the puffs stay up close.
        let (lighting, mut fog) = row_of("ground_fog", 1);
        fog.step(at + Vec3::X * 67., 0.1, None, Effects::All, None, false, &lighting, &mut Particles::new(64, 1), &mut vfx);
        assert!(!vfx.smoking());
        vfx.volume_budget = 0;
        assert_eq!(look(10., &mut vfx).1, 1.);
    }

    /// The trading post's chimney: a tall pale plume that stops at 40 m, and in the same place the
    /// engine's dark chimney smoke, which is seen from 150.
    #[test]
    fn two_smokes_in_one_place_are_one_in_look_near_and_far() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("plume.json"), r#"{
            "layers":[{"shape":"mist","offset":[0,0.1,0],"life":3.2,"size":[0.25,0.9,0],"color":[[0.42,0.42,0.44,0.5],[0.45,0.45,0.48,0.3],[0.5,0.5,0.54,0]],"velocity":[0.35,1.1,0],"rate":9,"duration":38}],
            "advanced":{"volumes":[{"life":40,"offset":[0.84,3.5,0],"radius":[0.95,3.5,0.95],"end_radius":[0.95,3.5,0.95],"drift":[0,0,0],"density":2.2,"color":[0.42,0.43,0.46],"swirl":0.3}]}
        }"#).unwrap();
        let load = |marks: &[&str]| {
            let mut steps = vec![json!({"op": "add", "min": [0, 0, 0], "max": [80, 1, 16], "paint": "stone"})];
            steps.extend(marks.iter().map(|m| json!({"op": "mark", "id": m, "kind": format!("effect:{m}"), "at": [4, 3, 4]})));
            let plan: Plan = serde_json::from_value(json!({
                "version": 1, "unit": 0.5, "palette": {"stone": [0.4, 0.4, 0.4]},
                "effects": {"plume": {"effect": "plume.json"}, "far": {"effect": "chimney", "scale": 3.6}}, "steps": steps
            })).unwrap();
            let level = plan.build().unwrap();
            let lighting = Lighting::load(&plan, &level);
            let fx = PlacedEffects::load(&plan, &level, &Surfaces::default(), &lighting, dir.path()).unwrap();
            (lighting, fx)
        };
        for marks in [["plume", "far"], ["far", "plume"]] {
            let (lighting, mut fx) = load(&marks);
            assert_eq!(fx.len(), 1, "{marks:?}");
            let at = fx.instances[0].from;
            let (mut particles, mut vfx) = (Particles::new(64, 1), Vfx::default());
            let mut look = |away: f32, vfx: &mut Vfx| {
                fx.step(at + Vec3::X * away, 1. / 60., None, Effects::All, None, false, &lighting, &mut particles, vfx);
                (vfx.stats().systems, vfx.smokes.len())
            };
            assert_eq!(look(10., &mut vfx).0, 1, "{marks:?}: the plume alone");
            assert_eq!(look(45., &mut vfx), (0, 1));
            // From afar it has the plume's own colour, between that of its shaded cloud and of its mist.
            let eye = at + vec3(0., 1.5, 45.);
            let view = glam::Mat4::look_to_rh(eye, Vec3::NEG_Z, Vec3::Y);
            let proj = glam::Mat4::perspective_rh(0.96, 16. / 9., 0.06, 240.);
            let mut mesh = crate::effects::EffectMesh::default();
            vfx.smoke_quads(view, proj, false, &mut mesh);
            assert!(!mesh.vertices.is_empty());
            for v in &mesh.vertices {
                assert!((0.28..0.45).contains(&v.color[0]), "{marks:?}: {:?}", v.color);
                // And it stands where the plume stands, no ball at its foot.
                assert!((-2. ..9.5).contains(&(v.pos[1] - at.y)), "{:?}", v.pos);
            }
            let top = mesh.vertices.iter().map(|v| v.pos[1] - at.y).fold(0., f32::max);
            assert!(top > 5., "{top}");
        }
        // Alone each keeps its own way.
        let (_, fx) = load(&["plume"]);
        assert!(matches!(&fx.instances[0].state, State::Vfx { far: None, .. }));
        let (_, fx) = load(&["far"]);
        assert!(matches!(&fx.instances[0].state, State::Vfx { far: Some(_), .. }));
    }

    /// The work for ten far smokes in view on the processor: placing them, their puffs, culling,
    /// sorting and the corners. The picture's part is what they cover, which it prints.
    #[test]
    fn ten_smokes_afar_cost_little() {
        let (lighting, mut fx) = row_of("chimney", 10);
        let middle = fx.instances[4].from;
        let (mut particles, mut vfx) = (Particles::new(64, 1), Vfx::default());
        let size = glam::vec2(2560., 1440.);
        let proj = glam::Mat4::perspective_rh(0.96, size.x / size.y, 0.06, 240.);
        for away in [45., 67., 120.] {
            let eye = middle + vec3(0., 1.5, away);
            let view = glam::Mat4::look_to_rh(eye, Vec3::NEG_Z, Vec3::Y);
            let mut times = Vec::new();
            let mut mesh = crate::effects::EffectMesh::default();
            for _ in 0..600 {
                mesh = Default::default();
                let start = std::time::Instant::now();
                fx.step(eye, 1. / 60., None, Effects::All, None, false, &lighting, &mut particles, &mut vfx);
                vfx.smoke_quads(view, proj, false, &mut mesh);
                times.push(start.elapsed().as_secs_f64() * 1000.);
            }
            times.sort_by(f64::total_cmp);
            assert_eq!(vfx.smokes.len(), 10);
            assert!(mesh.alpha_indices as usize == mesh.indices.len() && (40..=60).contains(&(mesh.vertices.len() / 4)));
            let covered: f32 = mesh.vertices.chunks(4).map(|q| {
                let p = |i: usize| {
                    let p = (proj * view).project_point3(Vec3::from(q[i].pos));
                    glam::vec2(p.x, p.y) * size * 0.5
                };
                (p(1) - p(0)).length() * (p(3) - p(0)).length()
            }).sum();
            eprintln!(
                "ten smokes at {away} m: {:.4} ms (median {:.4}), {} puffs, {:.2}% of 2560 x 1440",
                times[60], times[300], mesh.vertices.len() / 4, 100. * covered / size.element_product(),
            );
            // The quiet tenth of the frames: the machine may be busy with other work.
            assert!(times[60] < 0.3, "{:.4} ms", times[60]);
        }
    }

    #[test]
    fn four_nearest_shafts_go_to_lens() {
        let (_, _, _, lighting, mut fx) = load_plan(json!({
            "version": 1,
            "unit": 0.5,
            "palette": {"stone": [0.4, 0.4, 0.4]},
            "effects": {
                "s": {"effect": "shaft", "to": [0, -6, 0], "scale": 1.0}
            },
            "steps": [
                {"op": "add", "min": [0, 0, 0], "max": [100, 1, 20], "paint": "stone"},
                {"op": "mark", "id": "sh1", "kind": "effect:s", "at": [4, 14, 4]},
                {"op": "mark", "id": "sh2", "kind": "effect:s", "at": [12, 14, 4]},
                {"op": "mark", "id": "sh3", "kind": "effect:s", "at": [20, 14, 4]},
                {"op": "mark", "id": "sh4", "kind": "effect:s", "at": [28, 14, 4]},
                {"op": "mark", "id": "sh5", "kind": "effect:s", "at": [36, 14, 4]},
                {"op": "mark", "id": "sh6", "kind": "effect:s", "at": [44, 14, 4]}
            ]
        }));
        let mut particles = Particles::new(256, 1);
        let mut vfx = Vfx::default();
        // Eye near x = 22 m (cell 44): nearest 4 shafts are at x = 22, 18, 14, 10 m
        // (markers sh6=22, sh5=18, sh4=14, sh3=10).
        let eye = vec3(21., 4., 2.);
        let mist = fx.step(
            eye,
            1. / 60.,
            None,
            Effects::All,
            None,
            false,
            &lighting,
            &mut particles,
            &mut vfx,
        );
        let xs: Vec<f32> = mist.iter().map(|m| m.centre.x).collect();
        assert_eq!(xs, vec![22., 18., 14., 10.]);
        assert!(mist.iter().all(|m| m.radius > 0. && m.axis.length() > 0.99));
    }

    #[test]
    fn lights_quality_plays_only_flames() {
        let (_, _, _, lighting, mut fx) = load_plan(json!({
            "version": 1,
            "unit": 0.5,
            "palette": {"stone": [0.4, 0.4, 0.4]},
            "effects": {
                "torch": {"effect": "flame"},
                "smoke": {"effect": "chimney"},
                "drip":  {"effect": "drip"},
                "shaft": {"effect": "shaft"}
            },
            "steps": [
                {"op": "add", "min": [0, 0, 0], "max": [20, 1, 20], "paint": "stone"},
                {"op": "mark", "id": "f1", "kind": "effect:torch", "at": [4, 2, 4]},
                {"op": "mark", "id": "s1", "kind": "effect:smoke", "at": [6, 3, 4]},
                {"op": "mark", "id": "d1", "kind": "effect:drip", "at": [8, 6, 4]},
                {"op": "mark", "id": "sh1", "kind": "effect:shaft", "at": [10, 12, 4]}
            ]
        }));
        let mut particles = Particles::new(256, 1);
        let mut vfx = Vfx::default();
        let eye = vec3(3., 2., 3.);
        let dt = 1. / 30.;
        let mut last_mist = [Mist::default(); 4];
        for _ in 0..90 {
            particles.advance(dt);
            vfx.advance(dt);
            last_mist = fx.step(
                eye,
                dt,
                None,
                Effects::Lights,
                None,
                false,
                &lighting,
                &mut particles,
                &mut vfx,
            );
        }
        assert!(particles.alive() > 0, "flames should play in Lights mode");
        assert_eq!(vfx.stats().systems, 0, "smoke/drip/shaft must not play in Lights mode");
        assert!(last_mist.iter().all(|m| m.radius == 0.), "no shafts in Lights mode");
    }

    #[test]
    fn same_plan_and_frames_give_identical_particles_twice() {
        let plan_json = json!({
            "version": 1,
            "unit": 0.5,
            "palette": {"stone": [0.4, 0.4, 0.4]},
            "effects": {
                "torch": {"effect": "flame", "scale": 1.1},
                "smoke": {"effect": "chimney", "scale": 0.6, "seed": 7},
                "drip":  {"effect": "drip", "seed": 2}
            },
            "steps": [
                {"op": "add", "min": [0, 0, 0], "max": [20, 1, 20], "paint": "stone"},
                {"op": "mark", "id": "f1", "kind": "effect:torch", "at": [4, 2, 4]},
                {"op": "mark", "id": "s1", "kind": "effect:smoke", "at": [4, 3, 4]},
                {"op": "mark", "id": "d1", "kind": "effect:drip", "at": [8, 8, 8]}
            ]
        });
        let run_once = || {
            let (_, _, _, lighting, mut fx) = load_plan(plan_json.clone());
            let mut particles = Particles::new(2048, 1);
            let mut vfx = Vfx::default();
            let eye = vec3(3., 2., 3.);
            let dt = 1. / 60.;
            for _ in 0..90 {
                particles.advance(dt);
                vfx.advance(dt);
                fx.step(eye, dt, None, Effects::All, None, false, &lighting, &mut particles, &mut vfx);
            }
            let p_inst = particles.instances(eye, Vec3::NEG_Z);
            let view = glam::Mat4::look_to_rh(eye, Vec3::NEG_Z, Vec3::Y);
            let proj = glam::Mat4::perspective_rh(1.0, 1.6, 0.1, 100.);
            let v_inst = vfx.instances(view, proj, false);
            (particles.alive(), p_inst, vfx.stats().alive, v_inst)
        };
        let a = run_once();
        let b = run_once();
        assert!(a.0 > 0 && a.2 > 0, "expected live flame and vfx particles: {}, {}", a.0, a.2);
        assert_eq!(a, b);
    }

    #[test]
    fn chute_launch_follows_turned_slope_and_keeps_mark_relative_target() {
        let (_, _, _, _, mut fx) = load_plan(json!({
            "version":1,"unit":1,"palette":{"stone":[0.4,0.4,0.4]},
            "effects":{"chute":{"effect":"falls","run":[0,-3,4],"throw":5,"to":[0,-6,6]}},
            "steps":[
                {"op":"add","min":[0,-1,0],"max":[12,0,12],"paint":"stone"},
                {"op":"mark","kind":"effect:chute","at":[2,6,2],"turn":1}
            ]
        }));
        let State::Falls { fall, launch, .. } = fx.instances[0].state else { panic!() };
        let lip = vec3(6., 3., 2.);
        assert!(fall.point(0.).abs_diff_eq(lip, 1e-5));
        let v = (fall.point(0.001) - lip) / (0.001 * flight(3., -3.));
        assert!(v.abs_diff_eq(vec3(4., -3., 0.), 0.01));
        assert!(fall.point(1.).abs_diff_eq(vec3(8., 0., 2.), 1e-5));
        let moved = vec3(3., 6., 1.);
        let foot = launch.landing(moved, Quat::IDENTITY, None, &fx.solids, &[]);
        assert!(foot.abs_diff_eq(vec3(3., 0., 5. + 4. * flight(3., -3.)), 1e-5));
        fx.move_marker(0, moved, Quat::IDENTITY, &mut Vfx::default());
        let State::Falls { fall, .. } = fx.instances[0].state else { panic!() };
        assert_eq!(fall.point(0.), vec3(3., 3., 5.));
        assert_eq!(fall.point(1.), vec3(3., 0., 7.));
    }

    #[test]
    fn shaft_strength_scales_dust_and_mist_and_beam_fades_at_the_eye() {
        let sample = |strength: Option<f32>, distance: f32| {
            let (_, _, _, lighting, mut fx) = load_plan(json!({
                "version":1,"unit":1,"palette":{"stone":[0.4,0.4,0.4]},
                "effects":{"beam":{"effect":"shaft","strength":strength}},
                "steps":[
                    {"op":"add","min":[0,-1,0],"max":[12,0,12],"paint":"stone"},
                    {"op":"mark","kind":"effect:beam","at":[2,6,2]}
                ]
            }));
            let mut vfx = Vfx::default();
            let mist = fx.step(vec3(2. + distance, 3., 2.), 0.1, None, Effects::All, None,
                               false, &lighting, &mut Particles::new(64, 1), &mut vfx);
            let State::Shaft { dust, .. } = &fx.instances[0].state else { panic!() };
            let alpha = dust.parts().0.fields[0].color.w;
            (mist[0].density, alpha, vfx.stats().systems)
        };
        let (density, alpha, _) = sample(None, 3.);
        assert!(density > 0. && alpha > 0.);
        for strength in [0.5, 1., 2.] {
            assert_eq!(sample(Some(strength), 3.), (density * strength, alpha * strength, 1));
        }
        assert_eq!(sample(Some(0.), 3.), (0., 0., 0));
        assert_eq!(sample(None, 0.).0, 0.);
        assert!((0.01..density).contains(&sample(None, 0.6).0));
    }

    #[test]
    fn falls_launch_forward_then_hit_turned_target_and_follow_drag() {
        let (_, _, _, _, mut fx) = load_plan(json!({
            "version":1,"unit":1,"palette":{"stone":[0.4,0.4,0.4]},
            "effects":{"weir":{"effect":"falls","throw":2,"width":1.5,"scale":1.2,"to":[1,-4,3]}},
            "steps":[
                {"op":"add","min":[0,-1,0],"max":[12,0,12],"paint":"stone"},
                {"op":"mark","kind":"effect:weir","at":[2,4,5],"turn":1,"yaw":30}
            ]
        }));
        let State::Falls { fall, .. } = fx.instances[0].state else { panic!() };
        let turn = Quat::from_rotation_y(120_f32.to_radians());
        let lip = vec3(2., 4., 5.);
        assert_eq!(fall.point(0.), lip);
        assert!((fall.width - 1.8).abs() < 1e-5);
        assert!(fall.right.abs_diff_eq(turn * Vec3::X, 1e-5));
        assert!(fall.point(1.).abs_diff_eq(lip + turn * vec3(1., -4., 3.), 1e-5));
        let velocity = (fall.point(0.001) - lip) / (0.001 * flight(4., 0.));
        assert!(velocity.abs_diff_eq(turn * Vec3::Z * 2.4, 0.01));
        assert!((fall.point(0.5).y - 3.).abs() < 1e-5);

        let moved = vec3(4., 4., 3.);
        fx.move_marker(0, moved, Quat::IDENTITY, &mut Vfx::default());
        let State::Falls { fall, .. } = fx.instances[0].state else { panic!() };
        assert_eq!(fall.point(0.), moved);
        assert_eq!(fall.point(1.), vec3(5., 0., 6.));
        assert_eq!(fall.right, Vec3::X);
    }

    #[test]
    fn falls_churn_only_nearest_water_and_obey_quality_and_range() {
        let dir = tempfile::tempdir().unwrap();
        image::RgbImage::new(2, 2).save(dir.path().join("w.png")).unwrap();
        let mut data = json!({
            "version":1,"unit":1,
            "palette":{"stone":[0.4,0.4,0.4],"pool":[0.1,0.2,0.2]},
            "surfaces":{"pool":{"albedo":"w.png","water":{}}},
            "effects":{"weir":{"effect":"falls"}},
            "steps":[
                {"op":"add","min":[0,-1,0],"max":[2,0,6],"paint":"stone"},
                {"op":"add","min":[2,-1,0],"max":[20,0,6],"paint":"pool"}
            ]
        });
        for x in [13, 1, 9, 5, 7, 3, 41] {
            data["steps"].as_array_mut().unwrap().push(json!({
                "op":"mark","kind":"effect:weir","at":[x,4,2]
            }));
        }
        let plan: Plan = serde_json::from_value(data).unwrap();
        let level = plan.build().unwrap();
        let surfaces = Surfaces::load(&plan, dir.path()).unwrap();
        let lighting = Lighting::load(&plan, &level);
        let mut fx = PlacedEffects::load(&plan, &level, &surfaces, &lighting, dir.path()).unwrap();
        let eye = vec3(0., 4., 2.);
        let mut vfx = Vfx::default();
        let mut particles = Particles::new(64, 1);
        let mut step = |mode, vfx: &mut Vfx| {
            fx.step(eye, 0.1, None, mode, Some(1), false, &lighting, &mut particles, vfx);
        };
        step(Effects::All, &mut vfx);
        assert_eq!(vfx.falls.len(), 6);
        assert_eq!(vfx.stats().systems, 1); // the single stone splash
        assert_eq!(vfx.fall_quads(eye).len(), 6 * (32 + 80));
        let churn = vfx.churn(eye);
        assert_eq!(churn[..4].iter().map(|p| p[0]).collect::<Vec<_>>(), [3., 5., 7., 9.]);
        assert!((churn[0][2] - 2. - flight(4., 0.)).abs() < 1e-5);
        assert!(vfx.falls.iter().all(|f| f.mist == 0.5 && f.foot.y == 0.));
        step(Effects::Lights, &mut vfx);
        assert_eq!(vfx.fall_quads(eye).len(), 6 * 32);
        assert_eq!(vfx.stats().systems, 0);
        assert!(vfx.falls.iter().all(|f| f.mist == 0.));
        assert_eq!(vfx.churn(eye), [[0.; 4]; 5]);
        step(Effects::All, &mut vfx);
        step(Effects::Off, &mut vfx);
        assert!(vfx.falls.is_empty());
        assert_eq!(vfx.stats().systems, 0);
        assert_eq!(vfx.churn(eye), [[0.; 4]; 5]);
    }

    #[test]
    fn drip_detects_water_vs_stone_from_palette_surface() {
        let dir = tempfile::tempdir().unwrap();
        image::RgbImage::from_pixel(2, 2, image::Rgb([80, 90, 80]))
            .save(dir.path().join("w.png"))
            .unwrap();
        let plan: Plan = serde_json::from_value(json!({
            "version": 1,
            "unit": 0.5,
            "palette": {"stone": [0.4, 0.4, 0.4], "pool": [0.1, 0.2, 0.2]},
            "surfaces": {
                "pool": {"albedo": "w.png", "water": {}}
            },
            "effects": {
                "drip": {"effect": "drip"}
            },
            "steps": [
                {"op": "add", "min": [0, 0, 0], "max": [10, 1, 10], "paint": "stone"},
                {"op": "add", "min": [10, 0, 0], "max": [20, 1, 10], "paint": "pool"},
                {"op": "mark", "id": "on_stone", "kind": "effect:drip", "at": [5, 8, 5]},
                {"op": "mark", "id": "on_water", "kind": "effect:drip", "at": [15, 8, 5]}
            ]
        }))
        .unwrap();
        let level = plan.build().unwrap();
        let surfaces = Surfaces::load(&plan, dir.path()).unwrap();
        let lighting = Lighting::load(&plan, &level);
        let fx = PlacedEffects::load(&plan, &level, &surfaces, &lighting, dir.path()).unwrap();
        let State::Drip { on_water: stone_w, recipe: stone_r, .. } = &fx.instances[0].state else {
            panic!();
        };
        let State::Drip { on_water: water_w, recipe: water_r, .. } = &fx.instances[1].state else {
            panic!();
        };
        assert!(!stone_w);
        assert!(*water_w);
        assert_eq!(stone_r.parts().1.decals[0].pattern, Pattern::Splash);
        assert!(water_r.parts().1.decals.is_empty());

        let mut fx = fx;
        let mut vfx = Vfx::default();
        let mut particles = Particles::new(32, 1);
        // Force simultaneous drops, then prevent any new casts during the test.
        for inst in &mut fx.instances {
            if let State::Drip { countdown, period, .. } = &mut inst.state {
                *countdown = 0.;
                *period = 10.;
            }
        }
        let mut step = |dt: f32| {
            vfx.advance(dt);
            fx.step(Vec3::ZERO, dt, None, Effects::All, None, false,
                    &lighting, &mut particles, &mut vfx);
            vfx.ripples
        };
        assert_eq!(step(0.1).data[0][1], 0.); // still falling
        let landed = step(0.9);
        assert_eq!(landed.data[0][1], 1.);
        assert_eq!(&landed.data[1][..3], &[7.5, 0.5, 2.5]);
        assert_eq!(step(1.5).data[0][1], 0.);

    }
}
