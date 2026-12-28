//! Distance selection and shared poses for placed level models.
use super::*;
use crate::landscape::{Animator, crowd::{Crowd, Rig}, detail_masks,
    lighter::{Joined, Lighter, LighterSkin, Measure, lighter, lighter_skins, share}};
use std::{borrow::Cow, collections::HashMap, sync::{Condvar, Mutex, MutexGuard, atomic::{AtomicUsize, Ordering::Relaxed}}};

const HEIGHT: f32 = 800.;
const FADE: f32 = 0.15;

#[derive(Clone,Copy)]
pub(crate) struct RangeRule {
    /// Never hidden by distance. The version still follows it.
    pub landmark: bool,
    pub metres: Option<f32>,
    pub diameter: f32,
}
impl RangeRule {
    // Reference frame is 1280x800 regardless of the actual render scale.
    pub(super) fn coverage(self, distance:f32, detail:f32, pixels:f32) -> f32 {
        if self.landmark {return 1.;}
        let limit = match self.metres {
            Some(d) => d,
            None if pixels<=0. => return 1.,
            None => self.diameter * (HEIGHT*0.5) / ((Sight::FOV_Y*0.5).tan()*pixels),
        } * detail;
        ((1.-distance/limit.max(0.001))/0.2).clamp(0.,1.)
    }
}

/// Metres between a thing's top and what stands on it.
const TOUCH: f32 = 0.25;
/// What carries another thing is drawn at least as far, so that nothing hangs in the air.
pub(super) fn carry(placed: &[Placed], ranges: &mut [Option<RangeRule>]) {
    if ranges.iter().all(Option::is_none) { return; }
    let reach = |rule: &Option<RangeRule>| rule.map_or(f32::INFINITY, |r| {
        if r.landmark { return f32::INFINITY; }
        r.metres.unwrap_or(r.diameter * HEIGHT * 0.5 / ((Sight::FOV_Y * 0.5).tan() * 1.5))
    });
    let mut tops: Vec<_> = (0..placed.len()).collect();
    tops.sort_by(|&a, &b| placed[a].hi.y.total_cmp(&placed[b].hi.y));
    let mut order = tops.clone();
    // The highest first: what it lends to the thing below goes on to the next.
    order.sort_by(|&a, &b| placed[b].lo.y.total_cmp(&placed[a].lo.y));
    for i in order {
        let (upper, far) = (&placed[i], reach(&ranges[i]));
        let foot = upper.hi - upper.lo;
        let first = tops.partition_point(|&j| placed[j].hi.y < upper.lo.y - TOUCH);
        for &j in tops[first..].iter().take_while(|&&j| placed[j].hi.y <= upper.lo.y + TOUCH) {
            let lower = &placed[j];
            let shared = (upper.hi.min(lower.hi) - upper.lo.max(lower.lo)).max(Vec3::ZERO);
            if lower.lo.y >= upper.lo.y - TOUCH || shared.x * shared.z <= 0.5 * foot.x * foot.z
                || reach(&ranges[j]) >= far { continue; }
            if let Some(rule) = &mut ranges[j] {
                if far.is_finite() { rule.metres = Some(far); } else { rule.landmark = true; }
            }
        }
    }
}

#[derive(Default)]
pub struct ModelStats {
    /// Placements refreshed, counting both sides of a fade once.
    pub creatures_posed: usize,
    /// Mesh instances submitted, starting with full detail. Both sides
    /// of a fade count towards their respective versions.
    pub creatures_by_version: Vec<usize>,
    pub models_stand_in: usize,
    pub models_small_culled: usize,
    /// Rigid model placements sent to the GPU in the camera view, after view,
    /// cell and size culling, both sides of a fade counted.
    pub models_sent: usize,
    /// Draws they took in one pass of a zone, one for every placement and
    /// material tested by itself and one for a run of equal models drawn
    /// together. 0 where the test behind the ground did not run.
    pub model_draws: usize,
    /// Placements in view and range left out as wholly behind a wall.
    pub models_walled: usize,
    /// Commands and triangles of the last frame, the level itself included.
    pub sent: crate::landscape::ModelWork,
}

fn stand_in_pixels(radius: f32, from: f32, previous: f32) -> (f32, f32) {
    // fade_pixels runs down from its threshold. The diameter at 'from'
    // therefore marks the *end* of the fade. Keep adjacent bands disjoint.
    let diameter = radius * HEIGHT / (Sight::FOV_Y * 0.5).tan();
    let start = diameter / (from * (1. - FADE)).max(previous);
    (start, start - diameter / from)
}

fn laid<'a>(model: &'a Painted, surface: Option<&ModelSurface>) -> (Cow<'a, Painted>, Vec<crate::paint::Lay>) {
    match surface {
        Some(surface) => {
            let (model, lay) = apply_model_surface(model, surface);
            (Cow::Owned(model), lay)
        }
        None => (Cow::Borrowed(model), vec![]),
    }
}

/// Coarser versions of a model that brings none of its own.
#[derive(Default)]
pub(super) enum Automatic {
    #[default]
    None,
    Rigid(Vec<Lighter>),
    Skinned(Vec<LighterSkin>),
}
impl Automatic {
    fn of(kind: &Kind, placed: usize) -> Self {
        match &kind.model {
            Shape::Rigid(model) => Self::Rigid(lighter(&laid(model, kind.surface.as_ref()).0, placed)),
            Shape::Skinned { bytes, .. } => {
                let mut skin = gw_assets::skin::Skin::default();
                match skin.append(bytes, |_, c| c) {
                    Ok(()) => Self::Skinned(lighter_skins(&skin)),
                    // Its own upload reports what is wrong with it.
                    Err(_) => Self::None,
                }
            }
        }
    }
    /// For every kind that is placed and has no `lod`, and how many of them got any.
    /// None while the switch `versions` is off.
    pub(super) fn all(models: &Models) -> (Vec<Self>, usize) {
        if cheaper::on("versions") { Self::make(models) } else { (models.kinds.iter().map(|_| Self::None).collect(), 0) }
    }
    /// It works on all processors but one.
    fn make(models: &Models) -> (Vec<Self>, usize) {
        let mut wanted = vec![0; models.kinds.len()];
        for p in &models.placed { wanted[p.kind] += 1; }
        for (i, kind) in models.kinds.iter().enumerate() {
            wanted[i] += models.cracks.plants.get(&kind.id).map_or(0, |roots| roots.len());
            if kind.model.empty() || models.lods.contains_key(&kind.id) { wanted[i] = 0; }
        }
        let out: Vec<Mutex<Self>> = wanted.iter().map(|_| Mutex::default()).collect();
        let next = AtomicUsize::new(0);
        let workers = std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1)).clamp(1, 8);
        std::thread::scope(|s| {
            for _ in 0..workers {
                s.spawn(|| loop {
                    let i = next.fetch_add(1, Relaxed);
                    let Some(&placed) = wanted.get(i) else { break };
                    if placed > 0 { *out[i].lock().unwrap() = Self::of(&models.kinds[i], placed); }
                });
            }
        });
        let out: Vec<Self> = out.into_iter().map(|v| v.into_inner().unwrap()).collect();
        let made = out.iter().filter(|a| match a {
            Self::None => false,
            Self::Rigid(v) => !v.is_empty(),
            Self::Skinned(v) => !v.is_empty(),
        }).count();
        (out, made)
    }
}

/// Joins the equal corners of a place's models on other threads, in the order in which they are
/// uploaded, while the ones before them are uploaded. One that nobody has begun when its turn
/// comes is left to the caller, so nothing depends on these threads.
pub(super) struct Corners<'a> {
    models: Vec<(&'a Painted, Option<&'a ModelSurface>)>,
    reduce: std::collections::HashSet<usize>,
    state: Mutex<Joining>,
    turn: Condvar,
}
#[derive(Default)]
struct Joining {
    /// The first that nobody has begun, and the first that the caller has not come to.
    next: usize,
    taken: usize,
    done: HashMap<usize, Prepared>,
    stop: bool,
}
#[derive(Default)]
struct Prepared {
    joined: Option<Joined>,
    // Some(None) means reduction was attempted but gave no useful mesh.
    reduced: Option<Option<Painted>>,
}

/// Models joined before their turn at most. They are held in memory until then.
const AHEAD: usize = 12;
/// Lets the other threads go when the caller is through, or gives up.
pub(super) struct Stop<'a>(&'a Corners<'a>);
impl Drop for Stop<'_> {
    fn drop(&mut self) {
        self.0.lock().stop = true;
        self.0.turn.notify_all();
    }
}
impl<'a> Corners<'a> {
    /// The models that `placed` says stand somewhere.
    pub(super) fn of(models: &'a Models, placed: impl Fn(usize) -> bool) -> Self {
        let mut list = vec![];
        let mut reduce = std::collections::HashSet::new();
        if share() && cheaper::on("background") {
            for (i, kind) in models.kinds.iter().enumerate().filter(|(i, _)| placed(*i)) {
                let Shape::Rigid(near) = &models.kinds[i].model else { continue };
                if !cheaper::on("versions") && !models.lods.contains_key(&kind.id)
                    && kind.surface.is_none() && near.mesh.len() > 6000 {
                    reduce.insert(list.len());
                }
                let far = models.lods.get(&kind.id).into_iter().flatten().filter_map(|(_, shape)| match shape {
                    Shape::Rigid(m) => Some(m),
                    Shape::Skinned { .. } => None,
                });
                list.extend(std::iter::once(near).chain(far).filter(|m| !m.mesh.is_empty()).map(|m| (m, kind.surface.as_ref())));
            }
        }
        let mut corners = Self::new(list);
        corners.reduce = reduce;
        corners
    }
    fn new(models: Vec<(&'a Painted, Option<&'a ModelSurface>)>) -> Self {
        Self { models, reduce: Default::default(), state: Mutex::default(), turn: Condvar::new() }
    }
    pub(super) fn helpers(&self) -> usize {
        if self.models.len() < 2 { return 0; }
        std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1)).clamp(1, 3)
    }
    pub(super) fn stop_at_end(&self) -> Stop<'_> { Stop(self) }
    fn lock(&self) -> MutexGuard<'_, Joining> { self.state.lock().unwrap_or_else(|e| e.into_inner()) }
    fn wait<'b>(&self, state: MutexGuard<'b, Joining>) -> MutexGuard<'b, Joining> {
        self.turn.wait(state).unwrap_or_else(|e| e.into_inner())
    }
    pub(super) fn work(&self) {
        let mut state = self.lock();
        loop {
            if state.stop || state.next >= self.models.len() { return; }
            if state.next >= state.taken + AHEAD {
                state = self.wait(state);
                continue;
            }
            let i = state.next;
            state.next += 1;
            drop(state);
            let (model, surface) = self.models[i];
            // What goes wrong here goes wrong again at the upload, which reports it.
            let prepared = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Prepared {
                joined: Joined::new(&laid(model, surface).0).ok(),
                reduced: self.reduce.contains(&i).then(|| Batch::prop_mesh(model, false)),
            })).unwrap_or_default();
            state = self.lock();
            if i + 1 >= state.taken { state.done.insert(i, prepared); }
            self.turn.notify_all();
        }
    }
    /// The joined model, once: ask in the order of the uploads. None if the caller has to join it.
    fn take(&self, model: &Painted) -> Option<Joined> {
        self.prepared(model)?.joined
    }

    fn prepared(&self, model: &Painted) -> Option<Prepared> {
        let mut state = self.lock();
        let i = state.taken + self.models[state.taken..].iter().position(|(m, _)| std::ptr::eq(*m, model))?;
        state.taken = i + 1;
        state.done.retain(|k, _| *k >= i);
        let begun = state.next > i;
        state.next = state.next.max(i + 1);
        self.turn.notify_all();
        while begun {
            if let Some(prepared) = state.done.remove(&i) { return Some(prepared); }
            state = self.wait(state);
        }
        None
    }
}

/// Distinct files or nodes can give exactly the same rigid part. Keep the
/// placement numbers (heat, motion and tint), sharing its mesh and draws.
/// Only append to a previous batch after the whole owner uploaded successfully.
#[derive(Default)]
pub(super) struct Equal {
    by_mesh: HashMap<u64, Vec<(usize, usize)>>,
    pub(super) pending: Vec<(usize, Vec<(usize, Affine3A)>)>,
}

impl Equal {
    pub(super) fn find(&mut self, models: &Models, kind: usize, model: &Painted, slot: usize) -> Option<usize> {
        use std::hash::{DefaultHasher, Hasher};
        let k = &models.kinds[kind];
        if !models.zone || !cheaper::on("batches") || cheaper::on("versions")
            || k.surface.is_some() || models.hides.contains_key(&k.id)
            || model.materials.iter().any(|m| m.blend) { return None; }
        let mut hash = DefaultHasher::new();
        hash.write(bytemuck::cast_slice(&model.mesh));
        let list = self.by_mesh.entry(hash.finish()).or_default();
        let versions = |id: &str| models.lods.get(id).map_or(&[][..], Vec::as_slice);
        let far = versions(&k.id);
        for &(other, batch) in list.iter() {
            let o = &models.kinds[other];
            let Shape::Rigid(near) = &o.model else { continue };
            if models.own_light.get(&k.id) != models.own_light.get(&o.id) || near != model { continue; }
            let old = versions(&o.id);
            if old.len() == far.len() && old.iter().zip(far).all(|((x, a), (y, b))| {
                x == y && matches!((a, b), (Shape::Rigid(a), Shape::Rigid(b)) if a == b)
            }) { return Some(batch); }
        }
        list.push((kind, slot));
        None
    }

    pub(super) fn rollback(&mut self, first: usize) {
        self.pending.clear();
        for list in self.by_mesh.values_mut() { list.retain(|&(_, slot)| slot < first); }
    }

    pub(super) fn commit(&mut self, placements: &mut [(usize, Vec<(usize, Affine3A)>)]) {
        for (i, at) in self.pending.drain(..) { placements[i].1.extend(at); }
    }
}

pub(super) fn rigid(
    r: &Renderer, near: &Painted, surface: Option<&ModelSurface>, versions: &[&(f32, Shape)], automatic: &Automatic,
    corners: &Corners,
) -> Result<Batch> {
    let lighter = match automatic { Automatic::Rigid(v) => &v[..], _ => &[] };
    let upload = |model: &Painted, joined: Option<&Joined>, lighter: &[Lighter]| -> Result<Batch> {
        if model.mesh.is_empty() { return Ok(Batch::new(r, &[])); }
        let (model, lay) = laid(model, surface);
        Batch::rigid_versions(r, &model, joined, &lay, lighter, None)
    };
    let Prepared { joined, reduced } = corners.prepared(near).unwrap_or_default();
    if versions.is_empty() && !cheaper::on("versions") {
        let batch = match reduced {
            Some(Some(far)) => Batch::rigid_reduced(r, near, joined.as_ref(), &far),
            Some(None) => None,
            None => Batch::rigid_prop(r, near, joined.as_ref(), surface.is_some()),
        };
        if let Some(batch) = batch { return Ok(batch); }
    }
    let mut batch = upload(near, joined.as_ref(), lighter)?;
    for &&(_, ref shape) in versions {
        if let Shape::Rigid(far) = shape {
            batch.include_radius(Batch::radius(&far.mesh));
        }
    }
    let radius = batch.model_sphere(Affine3A::IDENTITY).1;
    let mut previous = 0.;
    for &&(from, ref shape) in versions {
        let Shape::Rigid(model) = shape else { unreachable!() };
        let (pixels, fade) = stand_in_pixels(radius, from, previous);
        // Whoever made it said from where it looks right, so its triangles do not count.
        batch = batch.with_stand_in(upload(model, corners.take(model).as_ref(), &[])?, pixels).fade_pixels(fade);
        previous = from;
    }
    Ok(batch)
}

/// When a creature's next version takes over.
enum Change {
    /// At the distance its author chose, and nowhere else.
    Metres(f32),
    /// Made here, by what its triangles cover.
    Measured(Measure),
}
/// Metres in the reference frame from which each version is drawn. `whole` is how
/// far away there a figure one metre long has to be before its triangles count.
fn thresholds(changes: &[Change], radius: f32, root: f32, whole: f32) -> Vec<f32> {
    let focal = HEIGHT * 0.5 / (Sight::FOV_Y * 0.5).tan();
    let mut previous = 0.;
    changes.iter().map(|c| {
        previous = match c {
            Change::Metres(from) => *from,
            Change::Measured(m) => m.from(focal, radius, root).max(whole * m.size / (1. - FADE)).max(previous / 0.75),
        };
        previous
    }).collect()
}

#[derive(Clone, Copy)]
struct Choice {
    near: usize,
    fade: Option<f32>,
}

fn choose(distance: f32, thresholds: &[f32]) -> Choice {
    let near = thresholds.partition_point(|&from| distance >= from);
    let fade = thresholds.get(near).and_then(|&from| {
        let previous = if near == 0 { 0. } else { thresholds[near - 1] };
        let start = (from * (1. - FADE)).max(previous);
        (distance > start).then(|| (distance - start) / (from - start))
    });
    Choice { near, fade }
}

fn cadence(distance: f32) -> usize {
    if distance > 40. { 4 } else if distance > 20. { 2 } else { 1 }
}

fn due(frame: usize, placed: usize, distance: f32) -> bool {
    let period = cadence(distance);
    frame % period == placed % period
}

#[derive(Default)]
struct Slot {
    at: Vec<(Affine3A, f32)>,
    every: usize,
    sphere: Option<(Vec3, f32)>,
}

struct Version {
    crowd: Crowd<usize>,
    bounds: PoseBounds,
    slots: Vec<Slot>,
}

struct Creature {
    shown: bool,
}

pub(super) struct Posed {
    pub(super) still: bool,
    pub(super) at: Vec<(usize, Affine3A)>,
    changes: Vec<Change>,
    radius: f32,
    travel: f32,
    last_clock: Option<f32>,
    versions: Vec<Version>,
    creatures: Vec<Creature>,
}

impl Posed {
    pub(super) fn upload(
        r: &Renderer, batches: &mut Vec<Batch>, kind: &Kind, lods: &[(f32, Shape)],
        still: bool, at: Vec<(usize, Affine3A)>, automatic: &Automatic,
    ) -> Result<Self> {
        // A phase for each sampling rate. A lone placement can reuse one.
        let count = if still || at.len() == 1 { 1 } else { 3 };
        let load = |shape: &Shape| -> Result<Rig<usize>> {
            let Shape::Skinned { bytes, clip, .. } = shape else { unreachable!() };
            Ok(Rig::load(bytes, [(0, clip.as_str())]).map_err(anyhow::Error::msg)?.smooth())
        };
        let mut rigs = vec![load(&kind.model)?.textured().map_err(anyhow::Error::msg)?];
        let mut changes = vec![];
        for (from, shape) in lods {
            changes.push(Change::Metres(*from));
            rigs.push(load(shape)?.textured().map_err(anyhow::Error::msg)?);
        }
        if lods.is_empty() && let Automatic::Skinned(lighter) = automatic && !lighter.is_empty() {
            let surfaces = rigs[0].surfaces(r);
            for l in lighter {
                changes.push(Change::Measured(l.measure));
                rigs.push(load(&kind.model)?.lighter(l.skin.clone(), surfaces.clone()));
            }
        }
        let versions: Vec<_> = rigs.into_iter().map(|rig| Version {
            bounds: PoseBounds::new(rig.skin()),
            crowd: rig.upload_phased(r, batches, &kind.id, |_| count),
            slots: (0..count).map(|_| Slot::default()).collect(),
        }).collect();
        let center = (kind.lo + kind.hi) * 0.5;
        let creatures = at.iter().map(|_| Creature { shown: false }).collect();
        let travel = versions.iter().map(|v| v.crowd.travel_radius()).fold(center.length() + center.distance(kind.hi), f32::max);
        Ok(Self {
            still, at, creatures, versions, travel, last_clock: None,
            changes,
            radius: center.distance(kind.hi),
        })
    }
    pub(super) fn version_count(&self) -> usize {
        self.versions.len()
    }

    pub(super) fn set_own_light(&self, batches: &mut [Batch], share: f32) {
        for v in &self.versions { v.crowd.set_own_light(batches, share); }
    }

    pub(super) fn show(&mut self, drawn: impl Fn(usize, f32) -> bool) {
        for (&(n, at), creature) in self.at.iter().zip(&mut self.creatures) {
            creature.shown = drawn(n, at.translation.y);
        }
    }

    fn submit(&mut self, r: &Renderer, batches: &mut [Batch], clock: f32) {
        let dt = self.last_clock.replace(clock).map_or(0., |prev| (clock - prev).max(0.));
        for v in &mut self.versions {
            for (i, slot) in v.slots.iter_mut().enumerate() {
                let interval = if slot.every > 1 { dt * slot.every as f32 } else { 0. };
                let time = (!self.still || slot.sphere.is_none()).then_some(if self.still { 0. } else { clock });
                if let Some(sphere) = v.crowd.submit_affine(r, batches, i, time, &slot.at, &v.bounds, interval) {
                    slot.sphere = Some(sphere);
                }
                slot.at.clear();
            }
        }
    }
}

/// A current-camera test for live figures. Never reject a new pose on
/// the strength of an occlusion result from an earlier picture.
pub struct FigureView<'a> {
    rooms: &'a rooms::View,
    view: crate::landscape::cells::CreatureView<'a>,
    haze: crate::landscape::haze::Haze<'a>,
    sight: Sight,
    scale: f32,
    pub hidden: usize,
    pub spaced: usize,
}
impl FigureView<'_> {
    pub fn period(&mut self, center: Vec3, radius: f32, height: f32) -> Option<usize> {
        let metres = self.sight.eye.distance(center);
        if !self.rooms.sphere(center, radius) || self.haze.hidden(metres - radius)
            || !self.view.visible(Affine3A::IDENTITY, (center, radius), false) {
            self.hidden += 1;
            return None;
        }
        let depth = (center - self.sight.eye).dot(self.sight.forward);
        let every = cadence(depth * self.scale * super::HEIGHT / height.max(0.01) / self.haze.model_scale(metres));
        self.spaced += usize::from(every > 1);
        Some(every)
    }
}

impl LevelStage {
    pub fn figure_view(&self, r: &Renderer, target: Option<&wgpu::Texture>, sight: Sight) -> FigureView<'_> {
        FigureView {
            rooms: &self.rooms,
            view: self.land.creature_view(r, target, sight, None),
            haze: self.land.haze_lod(sight.eye), sight,
            scale: HEIGHT / r.extent().height as f32 / self.land.detail,
            hidden: 0, spaced: 0,
        }
    }

    pub fn set_detail(&mut self, detail:f32) {
        self.land.detail = if detail.is_finite() {detail.clamp(0.5,2.)} else {1.};
    }
    /// Pixels a triangle of a placed model should cover at least, on average, before
    /// a version made while loading takes over: 8 at first. More is faster and coarser.
    /// With 0 only a heavy model changes, at 48 pixels across. Versions made by hand
    /// change at their metres whatever this says.
    pub fn set_triangle_pixels(&mut self, pixels: f32) {
        self.land.triangle_pixels = pixels;
    }
    /// The share of the picture's height above which figures with bones, and things
    /// without, keep their best version whatever their triangles say: a fifth for
    /// both at first. Versions made by hand come at their metres. 0 is off.
    pub fn set_whole(&mut self, figures: f32, things: f32) {
        (self.land.whole_figures, self.land.whole_things) = (figures, things);
    }
    pub fn set_all_models(&mut self, all:bool) {self.all_models=all;}

    pub(super) fn range_models(&mut self, eye:Vec3) {
        // Keep the stage's ceiling/selection mask intact. Compute coverage
        // in exactly the same instance order as place_models.
        let haze=self.land.haze_lod(eye);
        self.ends.frame(eye, std::time::Instant::now());
        let active = self.rooms.batches.as_deref();
        for i in 0..active.map_or(self.placements.len(), |a| a.len()) {
            let index = active.map_or(i, |a| a[i]);
            let (batch, at) = &self.placements[index];
            // Without a distance rule or haze there is no camera dependency.
            // Empty coverage already means unmanaged, empty haze scale means one.
            if !haze.fine {
                let b = &mut self.batches[*batch];
                let fixed = (Vec3::ZERO, 0., 0., false, 0);
                if b.range_at == Some(fixed) { continue; }
                if b.range_at.is_none() && at.iter().all(|(n, _)| self.model_ranges.get(*n).copied().flatten().is_none()) {
                    b.coverage.clear();
                    b.haze_scale.clear();
                    b.range_at = Some(fixed);
                    continue;
                }
            }
            let key = (eye, self.land.detail, self.land.cull_below_pixels, self.all_models, self.ends.revision);
            if !haze.fine && self.batches[*batch].range_at == Some(key) { continue; }
            let scales=&mut self.batches[*batch].haze_scale;
            let mut scales=std::mem::take(scales);
            scales.clear();
            let mut coverage=std::mem::take(&mut self.batches[*batch].coverage);
            coverage.clear();
            let slots = &self.slots[index];
            for j in self.rooms.entries(index, at.len()) {
                let (n, a) = at[j];
                // `place_batch` has asked what is drawn.
                if slots[j] == u32::MAX { continue; }
                let rule=self.model_ranges.get(n).copied().flatten();
                let d=(eye.distance(a.translation.into())-self.batches[*batch].travel(slots[j] as usize)).max(0.);
                let scale=haze.model_scale(d);
                scales.push(scale);
                coverage.push(if haze.far.is_some() && haze.hidden(d-self.batches[*batch].model_sphere(a).1) {0.} else {
                    rule.map_or(-1.,|range| if self.all_models {1.} else {
                        self.ends.share(n, range.coverage(d,self.land.detail,self.land.cull_below_pixels))
                    })
                });
            }
            // A partial share still has to advance on the next picture.
            self.batches[*batch].range_at = (!haze.fine && coverage.iter().all(|&a| a <= 0. || a >= 1.))
                .then_some(key);
            self.batches[*batch].coverage=coverage;
            self.batches[*batch].haze_scale=scales;
        }
    }

    /// Toggle authored versions and automatic prop stand-ins independently of size culling.
    pub fn set_detail_levels(&mut self, enabled: bool) {
        self.land.detail_levels = enabled;
    }

    /// Minimum model diameter in frame pixels (0 disables the test).
    pub fn set_cull_pixels(&mut self, pixels: f32) {
        self.land.cull_below_pixels = pixels;
    }

    pub fn model_stats(&self) -> &ModelStats {
        &self.model_stats
    }

    /// For guests drawn at level marks, share the placed models' visibility and pose cadence.
    /// Pass a marker index and its bounding sphere in the authored world. A visible guest gets
    /// its carriers' motion and whether to refresh a previous pose. Drop the view before drawing.
    pub fn guest_view(&self, r: &Renderer, target: Option<&wgpu::Texture>, sight: Sight)
        -> impl FnMut(usize, Vec3, f32) -> Option<(Affine3A, bool)> + '_
    {
        let mut view = self.land.creature_view(r, target, sight, None);
        let haze = self.land.haze_lod(sight.eye);
        let scale = HEIGHT / r.extent().height as f32 / self.land.detail;
        move |marker, center, radius| {
            let by = self.carrier_motion(marker);
            let metres = sight.eye.distance(by.transform_point3(center));
            if !self.rooms.sphere(by.transform_point3(center), radius) || haze.hidden(metres - radius) || !view.visible(by, (center, radius), false) { return None; }
            Some((by, due(self.pose_frame, marker, metres * scale / haze.model_scale(metres))))
        }
    }

    pub(super) fn pose_models(&mut self, r: &Renderer, target: Option<&wgpu::Texture>, sight: Sight) {
        let stats = &mut self.model_stats;
        stats.creatures_posed = 0;
        stats.creatures_by_version.fill(0);
        stats.models_small_culled = 0;
        let frame = self.pose_frame;
        self.pose_frame = frame.wrapping_add(1);
        if self.posed.is_empty() { return; }
        let haze=self.land.haze_lod(sight.eye);
        let scale = HEIGHT / r.extent().height as f32 / self.land.detail;
        let usual = (Sight::FOV_Y * 0.5).tan();
        let whole = if self.land.whole_figures > 0. { scale / (2. * usual * self.land.whole_figures) } else { 0. };
        let root = self.land.triangle_root();
        let mut view = self.land.creature_view(r, target, sight, None);
        for p in &mut self.posed {
            let count = p.versions[0].slots.len();
            let thresholds = if self.land.detail_levels { thresholds(&p.changes, p.radius, root, whole) } else { vec![] };
            for (&(n, at), creature) in p.at.iter().zip(&mut p.creatures) {
                if !creature.shown { continue; }
                let metres = sight.eye.distance(at.translation.into());
                let rule = self.model_ranges.get(n).copied().flatten();
                let coverage = rule.map_or(1., |range| if self.all_models {1.} else {
                    self.ends.share(n, range.coverage(metres,self.land.detail,self.land.cull_below_pixels))
                });
                let travel = crate::landscape::reach(&crate::landscape::pack_affine(&at), p.travel);
                if coverage<=0. || haze.hidden(metres-travel) { stats.models_small_culled+=1; continue; }
                let distance = metres * scale/haze.model_scale(metres);
                let last_version = match p.changes.last() { Some(Change::Metres(from)) => distance >= *from, _ => true };
                if !self.rooms.sphere(at.translation.into(), travel) || !view.visible(at, (Vec3::ZERO, p.travel), last_version && rule.is_none()) {
                    continue;
                }
                let choice = choose(distance, &thresholds);
                let near = choice.near;
                let far = near + usize::from(choice.fade.is_some());
                let every = cadence(distance * super::HEIGHT / (2. * p.radius).max(0.01));
                let sample = if count == 1 { 0 } else { every.trailing_zeros() as usize };
                let masks = choice.fade.map_or([1.; 2], detail_masks);
                for i in near..=far {
                    stats.creatures_by_version[i] += 1;
                    let slot = &mut p.versions[i].slots[sample % count];
                    if i == near && (!p.still || slot.sphere.is_none()) { stats.creatures_posed += 1; }
                    slot.every = every;
                    slot.at.push((at, crate::landscape::coverage_mask(masks[i-near],coverage)));
                }
            }
        }
        stats.models_small_culled += view.small;
        drop(view);
        Animator::batch(r, || {
            for p in &mut self.posed {
                p.submit(r, &mut self.batches, self.clock);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaled_switches_and_complementary_coverage() {
        let at = |d, height| choose(d * HEIGHT / height, &[20., 40.]);
        assert!(at(17., 800.).fade.is_none());
        let half = at(18.5, 800.);
        assert_eq!(half.near, 0);
        assert_eq!(detail_masks(half.fade.unwrap()), [-1., -4.]);
        assert_eq!(at(20., 800.).near, 1);
        assert_eq!(at(20., 1600.).near, 0);
        assert_eq!(at(40., 1600.).near, 1);
        assert_eq!(at(20., 400.).near, 2);
        assert_eq!(at(37., 800.).fade, Some(0.5));
    }

    #[test]
    fn corners_joined_ahead_are_those_the_caller_would_join() {
        let models: Vec<Painted> = (0..40).map(|i| {
            let corner = |x: f32, y: f32| [x, y, i as f32, 0.5, 0.5, 0.5];
            let square = [corner(0., 0.), corner(1., 0.), corner(1., 1.), corner(0., 0.), corner(1., 1.), corner(0., 1.)];
            Painted { mesh: square.repeat(1 + i % 7), ..Default::default() }
        }).collect();
        let list = || models.iter().map(|m| (m, None)).collect();
        // Without helpers every model is left to the caller.
        let alone = Corners::new(list());
        assert!(models.iter().all(|m| alone.take(m).is_none()));
        for helpers in 1..4 {
            let corners = Corners::new(list());
            std::thread::scope(|s| {
                for _ in 0..helpers { s.spawn(|| corners.work()); }
                let _stop = corners.stop_at_end();
                // One model in five is not uploaded after all.
                for (i, m) in models.iter().enumerate().filter(|(i, _)| i % 5 != 3) {
                    if i > 10 { while corners.lock().next <= i { std::thread::yield_now(); } }
                    let joined = corners.take(m);
                    assert!(i <= 10 || joined.is_some(), "model {i}");
                    if let Some(joined) = joined { assert_eq!(joined, Joined::new(m).unwrap()); }
                    let held = corners.lock().done.len();
                    assert!(held <= AHEAD + helpers, "{held} models held");
                }
            });
            // A caller that gives up early leaves nobody waiting.
            let corners = Corners::new(list());
            std::thread::scope(|s| {
                for _ in 0..helpers { s.spawn(|| corners.work()); }
                let _stop = corners.stop_at_end();
                corners.take(&models[0]);
            });
        }
    }

    #[test]
    fn creatures_change_at_authored_metres_or_else_by_their_triangles() {
        let measured = |spacing| Change::Measured(Measure { spacing, stray: 0., heavy: false, size: 2. });
        let focal = 400. / 0.54_f32.tan();
        let root = 8_f32.sqrt();
        // Whoever made a version said from where it looks right. Nothing else counts.
        let authored = [Change::Metres(15.), Change::Metres(40.)];
        for (root, whole) in [(0., 0.), (root, 0.), (root, 3.), (100., 100.)] {
            assert_eq!(thresholds(&authored, 1., root, whole), [15., 40.]);
        }
        let all = [measured(3e-4), measured(1.2e-3)];
        let from = thresholds(&all, 1., root, 0.);
        assert!((from[0] - focal * 3e-4_f32.sqrt() / root).abs() < 1e-3);
        assert!((from[1] / from[0] - 2.).abs() < 1e-3);
        // A figure 2 m long fills a fifth of the picture at 8.3 m. Only from there
        // on does the next version begin to come.
        let fifth = 2. / (2. * 0.54_f32.tan() * 0.2);
        let whole = thresholds(&all, 1., root, 1. / (2. * 0.54_f32.tan() * 0.2));
        assert!((whole[0] * (1. - FADE) - fifth).abs() < 1e-3, "{whole:?}");
        assert!(choose(fifth * 0.999, &whole).fade.is_none());
        // With the measure off a made version never comes.
        let off = thresholds(&[measured(3e-4)], 1., 0., 0.);
        assert_eq!(choose(1e4, &off).near, 0);
        assert!(choose(1e4, &off).fade.is_none());
    }

    /// Prints what each model of a place comes to and how long making it took.
    /// It needs no graphics card.
    #[test]
    fn versions_of_a_place() -> Result<()> {
        let Some(path) = std::env::var_os("GW_DETAIL_PLAN") else { return Ok(()) };
        let models = super::super::read(Path::new(&path))?.models;
        let start = std::time::Instant::now();
        let (all, _) = Automatic::make(&models);
        eprintln!("versions made in {:.2} s", start.elapsed().as_secs_f32());
        let focal = 450. / (Sight::FOV_Y * 0.5).tan();
        for (kind, made) in models.kinds.iter().zip(&all) {
            let radius = kind.lo.abs().max(kind.hi.abs()).length();
            let of = |n: usize, m: Measure| format!("{n} from {:.1} m, by the fifth {:.1} m (strays {:.0} mm)", m.from(focal, radius, 8_f32.sqrt()),
                m.size / (2. * (Sight::FOV_Y * 0.5).tan() * 0.2), m.stray * 1000.);
            let (near, far): (_, Vec<_>) = match (&kind.model, made) {
                (Shape::Rigid(m), Automatic::Rigid(v)) => (m.mesh.len() / 3, v.iter().map(|l| of(l.mesh.indices.len() / 3, l.measure)).collect()),
                (_, Automatic::Skinned(v)) => (0, v.iter().map(|l| of(l.skin.indices.len() / 3, l.measure)).collect()),
                _ => continue,
            };
            let placed = models.placed.iter().filter(|p| std::ptr::eq(&models.kinds[p.kind], kind)).count();
            eprintln!("{} placed {placed}: {near} triangles, then {}", kind.path.display(), far.join(", "));
        }
        Ok(())
    }

    #[test]
    fn rigid_fade_ends_at_authored_distance() {
        let (start, width) = stand_in_pixels(0.5, 20., 0.);
        let end = 400. / (0.54_f32.tan() * 20.);
        assert!((start - end / 0.85).abs() < 1e-4);
        assert!((start - width - end).abs() < 1e-4);
    }

    #[test]
    fn spaced_samples_blend_the_drawn_pose_and_its_sphere() -> Result<()> {
        let bytes = include_bytes!("../../../../../crates/gw/templates/forest/fox.glb");
        let dir = tempfile::tempdir()?;
        std::fs::write(dir.path().join("fox.glb"), bytes)?;
        let plan: Plan = serde_json::from_value(serde_json::json!({
            "version":1, "unit":0.5, "palette":{"a":[0.5,0.5,0.5]},
            "models":{"fox":{"path":"fox.glb","clip":"trot","lod":[{"path":"fox.glb","from":50}]}},
            "steps":[{"op":"add","min":[0,-1,0],"max":[20,0,20],"paint":"a"},
                     {"op":"mark","kind":"model:fox","at":[10,0,10]}]
        }))?;
        let level = plan.build().map_err(anyhow::Error::msg)?;
        let models = Models::load(&plan, &level, dir.path())?;
        let mut r = Renderer::headless()?;
        r.resize_frame(1280, 800);
        let mut stage = LevelStage::new(&mut r, &level, Quality::Low)?;
        stage.set_models(&r, &models)?;
        stage.set_culling(false);
        let rig = Rig::load(bytes, [(0, "trot")]).map_err(anyhow::Error::msg)?;
        let clip = gw_assets::skin::Clip::load(bytes, "trot", rig.skin()).map_err(anyhow::Error::msg)?;
        let bounds = PoseBounds::new(rig.skin());
        let sight = Sight { eye: vec3(5., 0., 51.), forward: Vec3::NEG_Z };
        for frame in 0..=4 {
            stage.clock = frame as f32 * 0.037;
            let dispatches = Animator::batch(&r, || stage.pose_models(&r, None, sight));
            assert_eq!(dispatches, 2);
            assert_eq!(stage.model_stats().creatures_by_version, [1, 1]);
            let every = stage.posed[0].versions[0].slots[0].every;
            let mut palette = clip.sample(stage.clock);
            if every > 1 && frame > 1 {
                // The first interval starts once the frame duration is known.
                let a = (1 + (frame - 1) / every * every) as f32 * 0.037;
                let b = a + every as f32 * 0.037;
                let t = (stage.clock - a) / (b - a);
                palette = clip.sample(a);
                for (p, q) in palette.iter_mut().zip(clip.sample(b)) {
                    *p = *p + (q - *p) * t;
                }
            }
            let expected = bounds.sphere(&palette);
            for v in &stage.posed[0].versions {
                let (centre, radius) = v.slots[0].sphere.unwrap();
                assert!(centre.distance(expected.0) < 1e-5 && (radius - expected.1).abs() < 1e-5);
            }
        }
        Ok(())
    }

    #[test]
    fn stagger_by_placement() {
        for (distance, period) in [(20., 1), (21., 2), (40., 2), (41., 4)] {
            for n in 0..8 {
                let poses: Vec<_> = (0..8).filter(|&frame| due(frame, n, distance)).collect();
                assert_eq!(poses.len(), 8 / period);
                assert!(poses.windows(2).all(|p| p[1] - p[0] == period));
                assert_eq!((0..8).filter(|&i| due(n, i, distance)).count(), 8 / period);
            }
        }
    }
}

#[test]
fn range_and_detail_at_reference_width() {
    let mut rule=RangeRule {landmark:false,metres:Some(100.),diameter:0.2};
    assert_eq!(rule.coverage(50.,0.5,1.5),0.);
    assert!((rule.coverage(180.,2.,1.5)-0.5).abs()<0.001);
    rule.metres=None;
    let end=rule.diameter*400./(Sight::FOV_Y*0.5).tan()/1.5;
    assert_eq!(rule.coverage(end*1.01,1.,1.5),0.);
    assert_eq!(rule.coverage(end*0.79,1.,1.5),1.);
    rule.landmark=true;
    assert_eq!(rule.coverage(999.,0.5,64.),1.);
}

#[test]
fn range_fade_keeps_one_version_as_whole_as_the_range_allows() {
    use crate::landscape::coverage_mask;
    for a in [0.1,0.5,0.9] {
        for t in [0.1,0.5,0.9] {
            let decode = |mask| {
                let code=(-8.-coverage_mask(mask,a)) as u32 & 65535;
                (code>>8,code&255)
            };
            let [near,far]=detail_masks(t).map(decode);
            assert_eq!((far.0,near.1),decode(1.));
            assert!(near==decode(1.) || far==decode(1.));
        }
    }
}
