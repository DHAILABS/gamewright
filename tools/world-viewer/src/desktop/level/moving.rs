//! World-time motion and heat for placed models and their parts (`gw_assets::motion`).
//! Sampling the clock directly keeps a machine in step even after time out of sight.
use super::*;

/// Around the eye everything moves that is not hidden: its shadow may lie in view when it does not.
const AROUND: f32 = 30.;

/// One entry of `Models::placed` that moves.
#[derive(Clone, Debug)]
pub struct Move {
    /// Index into `Models::placed`.
    pub placed: usize,
    /// The placed model it is a part of. It is hidden, tinted and moved with that one.
    pub owner: Option<usize>,
    pub heat: Option<Heat>,
    /// Motions about points, each in the frame the one before it leaves.
    pub steps: Vec<(Vec3, Motion)>,
    /// What carries it, the nearest last. Each takes along whatever stands where it is at its start.
    pub carriers: Vec<Carrier>,
}

/// A placed model, or a part of one, that carries other marks along.
#[derive(Clone, Debug)]
pub struct Carrier {
    /// Index into `Models::placed` of the whole model.
    pub placed: usize,
    /// Where its mark stands.
    pub mark: Affine3A,
    pub heat: Option<Heat>,
    /// Its motions, as `Move::steps`.
    pub steps: Vec<(Vec3, Motion)>,
}
impl Carrier {
    /// What it has done by then to a thing that stands on it.
    fn sweep(&self, seconds: f64) -> Affine3A {
        let start: Vec3 = self.steps.iter().map(|(pivot, _)| *pivot).sum();
        steps_at(&self.steps, self.mark, seconds) * (self.mark * Affine3A::from_translation(start)).inverse()
    }
    /// Metres it takes a thing at `at` away from there at most.
    fn reach(&self, at: Vec3) -> f32 {
        let mut pivot = Vec3::ZERO;
        self.steps.iter().map(|(by, motion)| {
            pivot += *by;
            match motion {
                Motion::Slide(_) | Motion::Still => motion.reach(),
                _ => motion.reach() + 2. * self.mark.transform_point3(pivot).distance(at),
            }
        }).sum()
    }
}

/// One mark that is carried, including any lights and effects.
#[derive(Clone, Debug)]
pub struct Rider {
    /// Index into `Level::markers`.
    pub marker: usize,
    pub mark: Affine3A,
    /// Its own motion, when it is a model with one.
    pub steps: Vec<(Vec3, Motion)>,
    pub carriers: Vec<Carrier>,
    /// Host-only marks are positioned by guest_view and have no stage effects to update.
    on_stage: bool,
    /// Its places in `Lighting::lamps`: the first, and where each stands and points at the start.
    lamps: (usize, Vec<(Vec3, Vec3, f32)>),
    heat: Option<Heat>,
}

impl Rider {
    pub(super) fn lamp_indices(&self) -> std::ops::Range<usize> {
        self.lamps.0..self.lamps.0 + self.lamps.1.len()
    }
    pub(super) fn travel(&self, at: Vec3) -> f32 {
        let mut reach = self.steps.iter().map(|(_, m)| m.reach() + 2. * at.distance(self.mark.translation.into())).sum::<f32>();
        for c in self.carriers.iter().rev() {
            let turns = c.steps.iter().filter(|(_, m)| !matches!(m, Motion::Slide(_) | Motion::Still)).count();
            reach += c.reach(at) + 2. * turns as f32 * reach;
        }
        reach
    }

    /// World transform shared by lamps, effects and sound emitters on this mark.
    pub fn at(&self, seconds: f64) -> Affine3A {
        carried(&self.carriers, seconds) * steps_at(&self.steps, self.mark, seconds)
    }
}

fn steps_at(steps: &[(Vec3, Motion)], mark: Affine3A, seconds: f64) -> Affine3A {
    steps.iter().fold(mark, |at, (pivot, motion)| at * Affine3A::from_translation(*pivot) * motion.pose(seconds))
}
fn carried(carriers: &[Carrier], seconds: f64) -> Affine3A {
    carriers.iter().fold(Affine3A::IDENTITY, |at, carrier| at * carrier.sweep(seconds))
}

impl Models {
    /// Give every mark that rides on another its carriers.
    pub(super) fn mount(&mut self, plan: &Plan, level: &Level) -> Result<()> {
        // As `Lighting::load` counts them.
        let mut lamp = 0;
        let mut reported = HashSet::new();
        for (i, marker) in level.markers.iter().enumerate() {
            if marker.model().is_some_and(|id| self.skipped.contains(id)) { continue; }
            let model = marker.model().and_then(|id| plan.models.get(id));
            let lights = if let Some(m) = model {
                m.lights.as_slice()
            } else if let Some(id) = marker.light() {
                plan.lights.get(id).map_or(&[][..], std::slice::from_ref)
            } else {
                &[]
            };
            let first = lamp;
            lamp += lights.len();
            let heat = marker.heat.as_ref().or_else(|| model.and_then(|m| m.heat.as_ref()));
            let motion = marker.motion.or_else(|| model.and_then(|m| m.motion));
            let path = matches!(motion, Some(Motion::Cycle(_) | Motion::Track(_)));
            // Named paths can carry sound even without a lamp or a puff.
            let sounds = path && level.marker_sources.get(i).is_some_and(|s| s.named.is_some());
            if marker.rides.is_none() && !sounds && (lights.is_empty() || (!path && heat.is_none())) { continue; }
            let mut carriers = vec![];
            let mut rides = &marker.rides;
            while let Some(on) = rides {
                // A failed decoration cannot carry another mark. Leave the rider
                // at its authored position, with any nearer valid carriers.
                if level.markers[on.on].model().is_some_and(|id| self.skipped.contains(id)) { break; }
                let carrier = self.carrier(plan, level, on).with_context(|| {
                    let id = level.marker_sources.get(i).and_then(|s| s.path.as_deref());
                    format!("Mark {}", id.unwrap_or(&marker.kind))
                });
                match carrier {
                    Err(e) if self.zone => {
                        if reported.insert((on.on, &on.node)) { eprintln!("{e:#}. Ride left out"); }
                        break;
                    }
                    result => carriers.push(result?),
                }
                rides = &level.markers[on.on].rides;
            }
            carriers.reverse();
            let mark = Affine3A::from_rotation_translation(Quat::from_rotation_y(marker.angle()), marker.position.into());
            if !carriers.is_empty() {
                // Placements and their moves both follow marker order.
                let first = self.moves.partition_point(|m| self.placed[m.placed].marker < i);
                for m in &mut self.moves[first..] {
                    if self.placed[m.placed].marker != i { break; }
                    m.carriers.clone_from(&carriers);
                }
            }
            self.riders.push(Rider {
                heat: heat.cloned().or_else(|| carriers.iter().rev().find_map(|c| c.heat.clone())),
                marker: i, mark, carriers,
                on_stage: marker.model().is_some() || marker.light().is_some() || marker.effect().is_some(),
                steps: motion.map(|m| (Vec3::ZERO, m)).into_iter().collect(),
                lamps: (first, lights.iter().map(|l| {
                    let toward = l.cone.as_ref().map_or(Vec3::NEG_Y, |c| Vec3::from(c.toward).normalize_or(Vec3::NEG_Y));
                    (Vec3::from(l.at), toward, l.strength)
                }).collect()),
            });
        }
        Ok(())
    }
    /// Kind bounds already include the sweep of each child in the owner's frame.
    /// Apply the mark's motion and any carrier frames from the inside out.
    pub(super) fn swept_bounds(&mut self) {
        let sweep = |steps: &[(Vec3, Motion)], mark, mut lo, mut hi| {
            for (pivot, motion) in steps.iter().rev() {
                (lo, hi) = motion.swept(lo, hi);
                lo += *pivot;
                hi += *pivot;
            }
            turned(mark, lo, hi)
        };
        for m in &self.moves {
            let mark = self.placed[m.owner.unwrap_or(m.placed)].at;
            let p = &mut self.placed[m.placed];
            let k = &self.kinds[p.kind];
            let (mut lo, mut hi) = sweep(&m.steps, mark, k.lo, k.hi);
            for c in m.carriers.iter().rev() {
                let start: Vec3 = c.steps.iter().map(|(pivot, _)| *pivot).sum();
                let local = (c.mark * Affine3A::from_translation(start)).inverse();
                (lo, hi) = turned(local, lo, hi);
                (lo, hi) = sweep(&c.steps, c.mark, lo, hi);
            }
            (p.lo, p.hi) = (lo, hi);
            if let Some(rule) = &mut self.ranges[m.placed] {
                rule.diameter = rule.diameter.max((hi - lo).max_element());
            }
        }
    }

    fn carrier(&self, plan: &Plan, level: &Level, on: &gw_assets::blockout::Rides) -> Result<Carrier> {
        let marker = &level.markers[on.on];
        let id = marker.model().context("only a model carries others")?;
        let placed = self.placed.partition_point(|p| p.marker < on.on);
        let whole = self.placed.get(placed).filter(|p| p.marker == on.on).context("its carrier is not placed")?;
        let mut steps: Vec<_> = marker.motion.or(plan.models.get(id).and_then(|m| m.motion)).map(|motion| (Vec3::ZERO, motion)).into_iter().collect();
        let mut heat = marker.heat.clone().or_else(|| plan.models.get(id)?.heat.clone());
        if let Some(node) = &on.node {
            let first = self.moves.partition_point(|m| m.placed <= placed);
            let name = format!("{id}#{node}");
            let part = self.moves[first..].iter().take_while(|m| m.owner == Some(placed))
                .find(|m| self.kinds[self.placed[m.placed].kind].id == name)
                .with_context(|| format!("rides on {node:?}, and model {id} has no moving part of that name"))?;
            steps.extend(part.steps.last().copied());
            heat = part.heat.clone();
        }
        Ok(Carrier { placed, mark: whole.at, steps, heat })
    }
}
impl Move {
    /// Where it is at a time of the world, for a mark that stands at `mark`.
    pub fn at(&self, mark: Affine3A, seconds: f64) -> Affine3A {
        carried(&self.carriers, seconds) * steps_at(&self.steps, mark, seconds)
    }
    /// Metres from `mark` beyond the model's own radius that it comes at most.
    fn reach(&self, mark: Vec3) -> f32 {
        // The one that carries the others last comes to a place they have moved already.
        let mut reach: f32 = self.steps.iter().map(|(pivot, motion)| pivot.length() + motion.reach()).sum();
        for carrier in self.carriers.iter().rev() {
            let turns = carrier.steps.iter().filter(|(_, motion)| !matches!(motion, Motion::Slide(_) | Motion::Still)).count();
            reach += carrier.reach(mark) + 2. * turns as f32 * reach;
        }
        reach
    }
}

/// The same on the stage: its place in `LevelStage::placements`.
pub(super) struct Mover {
    what: std::sync::Arc<Move>,
    mark: Affine3A,
    placement: usize,
    entry: usize,
}

impl Mover {
    pub(super) fn placed(&self) -> usize { self.what.placed }
}

/// Whether to move a thing this frame that lies within `radius` of `middle`. `focal` is the
/// picture's height in pixels over the tangent of its view, `half` the tangent to its corner.
fn worth(sight: Sight, focal: f32, half: f32, middle: Vec3, radius: f32) -> bool {
    let away = middle - sight.eye;
    let distance = away.length();
    if distance <= radius + AROUND { return true; }
    if radius / distance * focal < 1. { return false; }
    let ahead = sight.forward.normalize_or(Vec3::NEG_Z);
    let along = away.dot(ahead);
    (away - ahead * along).length() <= along * half + radius * (1. + half * half).sqrt()
}

impl LevelStage {
    /// What carries a mark from its authored world position and orientation this frame.
    pub(super) fn carrier_motion(&self, marker: usize) -> Affine3A {
        // mount visits the marks in order, including ones only the host draws.
        let Ok(i) = self.riders.binary_search_by_key(&marker, |r| r.marker) else { return Affine3A::IDENTITY };
        carried(&self.riders[i].carriers, self.time.unwrap_or(f64::from(self.clock)))
    }

    /// The world's time in seconds, which everybody shares. Models that move and effects with a
    /// period follow it. Without one they follow the time the stage has been drawn for.
    pub fn set_time(&mut self, seconds: Option<f64>) {
        self.time = seconds.filter(|s| s.is_finite());
        self.effects.time = self.time;
    }
    pub(super) fn set_movers(&mut self, r: &Renderer, models: &Models) {
        self.rigid_at.clear();
        self.parts.clear();
        for (i, (_, at)) in self.placements.iter().enumerate() {
            for (j, &(n, _)) in at.iter().enumerate() {
                self.rigid_at.insert(n, (i, j));
            }
        }
        self.movers = models.moves.iter().filter_map(|what| {
            let &(placement, entry) = self.rigid_at.get(&what.placed)?;
            if let Some(owner) = what.owner { self.parts.entry(owner).or_default().push(what.placed); }
            let mark = models.placed[what.owner.unwrap_or(what.placed)].at;
            Some(Mover { what: std::sync::Arc::new(what.clone()), mark, placement, entry })
        }).collect();
        self.riders.clone_from(&models.riders);
        self.install_motion(r);
    }

    pub(super) fn install_motion(&mut self, r: &Renderer) {
        self.machines.clear();
        if self.movers.is_empty() { return; }
        let mut table = crate::landscape::machines::Table::default();
        for m in &self.movers {
            let address = table.add(&m.what, m.mark);
            // Bound displacement from the resting origin. Rotation preserves
            // distances, so each enclosing motion adds at most the travel of
            // the resting point in its own frame.
            let mut local = Vec3::ZERO;
            let mut travel = 0_f32;
            for &(pivot, step) in m.what.steps.iter().rev() {
                travel += step.reach();
                if !matches!(step, Motion::Still | Motion::Slide(_)) { travel += 2. * local.length(); }
                local += pivot;
            }
            let rest = m.mark * Affine3A::from_translation(local);
            for c in &m.what.carriers { travel += c.reach(rest.translation.into()); }
            self.placements[m.placement].1[m.entry].1 = rest;
            self.machines.entry(m.placement).or_default().push((m.entry, address, travel));
        }
        if !self.land.install_machines(r, table) {
            self.machines.clear();
            self.turn_models(r, None);
            return;
        }
        self.land.machine_time(r, self.time.unwrap_or(f64::from(self.clock)));
        for i in self.machines.keys().copied().collect::<Vec<_>>() { self.place_batch(r, i); }
    }
    /// The parts that go with a placed model, and the model itself.
    pub(super) fn with_parts(&self, placed: usize) -> Vec<usize> {
        std::iter::once(placed)
            .chain(self.parts.get(&placed).into_iter().flatten().copied())
            .collect()
    }
    /// A mark has been moved: what moves about it goes along.
    pub(super) fn move_mark(&mut self, r: &Renderer, placed: usize, mark: Affine3A) {
        let mut any = false;
        for m in self.movers.iter_mut().filter(|m| m.what.placed == placed || m.what.owner == Some(placed)) {
            m.mark = mark;
            any = true;
        }
        let carriers = self.movers.iter_mut().filter(|m| !m.what.carriers.is_empty()).flat_map(|m| &mut std::sync::Arc::make_mut(&mut m.what).carriers).chain(self.riders.iter_mut().flat_map(|r| &mut r.carriers));
        for carrier in carriers.filter(|c| c.placed == placed) {
            carrier.mark = mark;
            any = true;
        }
        if any { self.install_motion(r); }
    }
    pub(super) fn any_moves(&self) -> bool {
        !self.riders.is_empty() || self.movers.iter().any(|m| self.drawn(m.what.placed, m.mark.translation.y))
    }
    /// Take the lights and effects of what rides along. Such a light throws no shadow: one is kept
    /// for a place, and this has none.
    pub(super) fn carry_riders(&mut self) {
        let seconds = self.time.unwrap_or(f64::from(self.clock));
        let active = self.rooms.riders.as_deref();
        for i in 0..active.map_or(self.riders.len(), |a| a.len()) {
            let rider = &self.riders[active.map_or(i, |a| a[i])];
            if !rider.on_stage || (rider.carriers.is_empty() && rider.lamps.1.is_empty()) { continue; }
            let now = rider.at(seconds);
            let glow = rider.heat.as_ref().map(|h| h.radiance(seconds));
            for (i, &(at, toward, strength)) in rider.lamps.1.iter().enumerate() {
                let Some(lamp) = self.lighting.lamps.get_mut(rider.lamps.0 + i) else { continue };
                lamp.at = now.transform_point3(at);
                if let Some(rgb) = glow { lamp.color = rgb * strength; }
                lamp.shadow = false;
                if let Some((way, _)) = &mut lamp.cone { *way = now.transform_vector3(toward).normalize_or(Vec3::NEG_Y); }
            }
            let (_, turn, at) = now.to_scale_rotation_translation();
            self.effects.move_marker(rider.marker, at, turn, &mut self.land.vfx);
        }
    }
    /// Put what moves where the time has it: for `sight` what can be seen moving, else all of it.
    pub(super) fn turn_models(&mut self, r: &Renderer, sight: Option<Sight>) {
        if self.movers.is_empty() { return; }
        let seconds = self.time.unwrap_or(f64::from(self.clock));
        if !self.machines.is_empty() && self.cut.is_none() {
            self.land.machine_time(r, seconds);
            return;
        }
        // A section cut in the editor needs the actual height of each origin.
        let size = r.extent();
        let (wide, high) = (size.width as f32, size.height.max(1) as f32);
        let tan = (Sight::FOV_Y * 0.5).tan();
        let half = tan * (1. + (wide / high).powi(2)).sqrt();
        let mut again = std::collections::BTreeSet::new();
        let haze = sight.map(|s| (s, self.land.haze_lod(s.eye)));
        let active = sight.and(self.rooms.movers.as_deref());
        for i in 0..active.map_or(self.movers.len(), |a| a.len()) {
            let m = &self.movers[active.map_or(i, |a| a[i])];
            let (batch, at) = &self.placements[m.placement];
            if let Some((sight, haze)) = &haze {
                if !self.drawn(m.what.placed, at[m.entry].1.translation.y) { continue; }
                let middle = Vec3::from(m.mark.translation);
                let radius = self.batches[*batch].model_sphere(m.mark).1 + m.what.reach(middle);
                let distance = middle.distance(sight.eye);
                let ended = !self.all_models && self.model_ranges.get(m.what.placed).copied().flatten()
                    .is_some_and(|rule| rule.coverage((distance - radius).max(0.), self.land.detail, self.land.cull_below_pixels) <= 0.);
                if ended || haze.hidden(distance - radius) || !worth(*sight, high / tan, half, middle, radius) { continue; }
            }
            let (placement, entry, now) = (m.placement, m.entry, m.what.at(m.mark, seconds));
            let glows = !self.heat.is_empty() && self.heat.contains_key(&m.what.placed);
            let (batch, at) = &mut self.placements[placement];
            let old = std::mem::replace(&mut at[entry].1, now);
            // Its own place in the list alone, as long as the list stays as it is.
            let slot = self.slots.get(placement).and_then(|s| s.get(entry)).copied().unwrap_or(u32::MAX);
            if glows || slot == u32::MAX || self.cut.is_some() || !self.batches[*batch].turn(slot as usize, &old, &now) {
                again.insert(placement);
            }
        }
        for placement in again { self.place_batch(r, placement); }
    }
}
