//! Bounded, deterministic world-space ability effects: beams, ribbon trails,
//! sprite sheets and travelling arcs.
use glam::{Vec3, Vec4};

pub const MAX_BEAMS: usize = 256;
pub const MAX_TRAILS: usize = 64;
pub const MAX_TRAIL_POINTS: usize = 64;
pub const MAX_SPRITES: usize = 256;
pub const MAX_ARCS: usize = 64;

const BEAM_SEGMENTS: usize = 8;
const TIME_EPS: f64 = 1e-5;

// Equal frame intervals split into f32 deltas can straddle a raster boundary.
// Keep the full sum and snap only the sampled time, never the frame delta.
fn sample_age(elapsed: &mut f64, delta: f64) -> f64 {
    *elapsed += delta;
    (*elapsed * 1_000_000.).round() / 1_000_000.
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Blend {
    #[default]
    Add,
    Alpha,
}

/// Colour (linear, may exceed 1 for glow) and opacity at the two ends of something.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ramp {
    pub from: Vec4,
    pub to: Vec4,
}
impl Default for Ramp {
    fn default() -> Self {
        Self {
            from: Vec4::ONE,
            to: Vec4::ONE,
        }
    }
}
impl Ramp {
    fn valid(self) -> bool {
        self.from.is_finite() && self.to.is_finite()
    }
    fn sample(self, t: f32) -> Vec4 {
        self.from.lerp(self.to, t.clamp(0., 1.))
    }
}

/// How it is drawn across its width or face.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Fill {
    /// A soft-edged strip: full in the middle, fading to nothing at the edges.
    #[default]
    Soft,
    /// A frame grid on one layer of the effect sheets: `cols` x `rows` cells, the first
    /// `frames` of them played over the effect's life (sprites) or the cell `frame`
    /// stretched along the strip and scrolled `scroll` lengths a second (beams, trails).
    Sheet {
        layer: u32,
        cols: u32,
        rows: u32,
        frames: u32,
        scroll: f32,
    },
}
impl Fill {
    fn valid(self) -> bool {
        match self {
            Self::Soft => true,
            Self::Sheet {
                cols,
                rows,
                frames,
                scroll,
                ..
            } => cols > 0 && rows > 0 && frames > 0 && scroll.is_finite(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beam {
    pub from: Vec3,
    pub to: Vec3,
    /// Width in metres at `from` and at `to`.
    pub width: [f32; 2],
    /// Colour along its length, `from` end to `to` end.
    pub along: Ramp,
    /// Multiplies colour and opacity over its life, birth to death.
    pub over_life: Ramp,
    pub life: f32,
    pub fill: Fill,
    pub blend: Blend,
}
impl Default for Beam {
    fn default() -> Self {
        Self {
            from: Vec3::ZERO,
            to: Vec3::Z,
            width: [0.25, 0.25],
            along: Ramp::default(),
            over_life: Ramp {
                from: Vec4::ONE,
                to: Vec4::new(1., 1., 1., 0.),
            },
            life: 0.4,
            fill: Fill::Soft,
            blend: Blend::Add,
        }
    }
}
impl Beam {
    fn valid(&self) -> bool {
        self.from.is_finite()
            && self.to.is_finite()
            && self.width[0].is_finite()
            && self.width[1].is_finite()
            && self.width[0] >= 0.
            && self.width[1] >= 0.
            && self.along.valid()
            && self.over_life.valid()
            && self.life.is_finite()
            && self.life > 0.
            && self.fill.valid()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trail {
    /// Seconds each point of the ribbon lives.
    pub point_life: f32,
    /// Width in metres at the head and at the tail.
    pub width: [f32; 2],
    /// Colour head to tail.
    pub along: Ramp,
    pub fill: Fill,
    pub blend: Blend,
}
impl Default for Trail {
    fn default() -> Self {
        Self {
            point_life: 0.35,
            width: [0.3, 0.],
            along: Ramp {
                from: Vec4::ONE,
                to: Vec4::new(1., 1., 1., 0.),
            },
            fill: Fill::Soft,
            blend: Blend::Add,
        }
    }
}
impl Trail {
    fn valid(&self) -> bool {
        self.point_life.is_finite()
            && self.point_life > 0.
            && self.width[0].is_finite()
            && self.width[1].is_finite()
            && self.width[0] >= 0.
            && self.width[1] >= 0.
            && self.along.valid()
            && self.fill.valid()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Facing {
    #[default]
    Camera,
    /// Flat on the ground plane (rings under feet).
    Up,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sprite {
    pub at: Vec3,
    /// Metres across at birth and at death.
    pub size: [f32; 2],
    /// Radians at birth, and radians a second.
    pub rotation: f32,
    pub spin: f32,
    pub over_life: Ramp,
    pub life: f32,
    pub fill: Fill,
    pub blend: Blend,
    pub facing: Facing,
}
impl Default for Sprite {
    fn default() -> Self {
        Self {
            at: Vec3::ZERO,
            size: [1., 1.],
            rotation: 0.,
            spin: 0.,
            over_life: Ramp {
                from: Vec4::ONE,
                to: Vec4::new(1., 1., 1., 0.),
            },
            life: 0.5,
            fill: Fill::Soft,
            blend: Blend::Alpha,
            facing: Facing::Camera,
        }
    }
}
impl Sprite {
    fn valid(&self, check_at: bool) -> bool {
        (!check_at || self.at.is_finite())
            && self.size[0].is_finite()
            && self.size[1].is_finite()
            && self.size[0] >= 0.
            && self.size[1] >= 0.
            && self.rotation.is_finite()
            && self.spin.is_finite()
            && self.over_life.valid()
            && self.life.is_finite()
            && self.life > 0.
            && self.fill.valid()
    }
}

/// A head that travels from `from` to `to` along a raised parabola, drawing a ribbon.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arc {
    pub from: Vec3,
    pub to: Vec3,
    /// Metres the middle of the path rises above the straight line.
    pub rise: f32,
    /// Seconds the head takes to arrive.
    pub travel: f32,
    pub trail: Trail,
    /// A sprite drawn at the head while it travels, if any (its `at` is ignored).
    pub head: Option<Sprite>,
}
impl Default for Arc {
    fn default() -> Self {
        Self {
            from: Vec3::ZERO,
            to: Vec3::Z * 4.,
            rise: 1.5,
            travel: 0.6,
            trail: Trail::default(),
            head: None,
        }
    }
}
impl Arc {
    fn valid(&self) -> bool {
        self.from.is_finite()
            && self.to.is_finite()
            && self.rise.is_finite()
            && self.travel.is_finite()
            && self.travel > 0.
            && self.trail.valid()
            && self.head.is_none_or(|h| h.valid(false))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Kind {
    Beam,
    Trail,
    Sprite,
    Arc,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Id {
    kind: Kind,
    slot: u16,
    generation: u32,
}

struct Slot<T> {
    generation: u32,
    value: Option<T>,
}
impl<T> Default for Slot<T> {
    fn default() -> Self {
        Self {
            generation: 0,
            value: None,
        }
    }
}

struct LiveBeam {
    spec: Beam,
    elapsed: f64,
    age: f64,
    /// Set by `Effects::end`: the age at which it was ended and the seconds it fades over.
    ending: Option<(f64, f64)>,
}

/// What is left of an effect that was ended early: 1 until ended, falling to 0.
fn left(ending: Option<(f64, f64)>, age: f64) -> f32 {
    match ending {
        Some((from, fade)) => (1. - (age - from) / fade).clamp(0., 1.) as f32,
        None => 1.,
    }
}
fn faded(ending: Option<(f64, f64)>, age: f64) -> bool {
    ending.is_some_and(|(from, fade)| age >= from + fade - TIME_EPS)
}

#[derive(Clone, Copy)]
struct SamplePoint {
    pos: Vec3,
    born: f64,
}

/// Fixed-capacity ring of ribbon sample points, oldest first.
struct Ribbon {
    points: [SamplePoint; MAX_TRAIL_POINTS],
    start: usize,
    len: usize,
}
impl Ribbon {
    fn new(at: Vec3, born: f64) -> Self {
        let pt = SamplePoint { pos: at, born };
        let mut r = Self {
            points: [pt; MAX_TRAIL_POINTS],
            start: 0,
            len: 0,
        };
        r.push(at, born);
        r
    }
    fn push(&mut self, pos: Vec3, born: f64) {
        if self.len == MAX_TRAIL_POINTS {
            self.points[self.start] = SamplePoint { pos, born };
            self.start = (self.start + 1) % MAX_TRAIL_POINTS;
        } else {
            let idx = (self.start + self.len) % MAX_TRAIL_POINTS;
            self.points[idx] = SamplePoint { pos, born };
            self.len += 1;
        }
    }
    fn get(&self, i: usize) -> SamplePoint {
        self.points[(self.start + i) % MAX_TRAIL_POINTS]
    }
    fn last(&self) -> Option<SamplePoint> {
        (self.len > 0).then(|| self.get(self.len - 1))
    }
    fn pop_front(&mut self) {
        if self.len > 0 {
            self.start = (self.start + 1) % MAX_TRAIL_POINTS;
            self.len -= 1;
        }
    }
    fn clear(&mut self) {
        self.start = 0;
        self.len = 0;
    }
    /// Drop points whose next neighbour is also expired, keeping at most one
    /// expired anchor so the retreating tail interpolates cleanly to `point_life`.
    /// Returns true if no live point remains.
    fn expire(&mut self, age: f64, point_life: f64) -> bool {
        let cutoff = age - point_life;
        while self.len >= 2 && self.get(1).born <= cutoff + TIME_EPS {
            self.pop_front();
        }
        if self.len == 1 && self.get(0).born <= cutoff + TIME_EPS {
            self.clear();
        }
        self.len == 0
    }
    /// Gather rendered ribbon points ordered from head (newest) to tail (oldest),
    /// including an optional live head and an interpolated tail tip at exact `point_life`.
    fn gather(
        &self,
        age: f64,
        point_life: f64,
        live_head: Option<Vec3>,
        out: &mut Vec<SamplePoint>,
    ) {
        out.clear();
        if let Some(head) = live_head {
            out.push(SamplePoint { pos: head, born: age });
        }
        let cutoff = age - point_life;
        for rev in (0..self.len).rev() {
            let pt = self.get(rev);
            if pt.born <= cutoff + TIME_EPS {
                // Anchor point just past expiry: interpolate the exact tail tip
                // between this anchor and the newest live point after it.
                if let Some(&newer) = out.last() {
                    let span = newer.born - pt.born;
                    if span > 1e-9 {
                        let frac = ((cutoff - pt.born) / span).clamp(0., 1.) as f32;
                        let tail_pos = pt.pos.lerp(newer.pos, frac);
                        if tail_pos.distance_squared(newer.pos) > 1e-10 {
                            out.push(SamplePoint {
                                pos: tail_pos,
                                born: cutoff,
                            });
                        }
                    }
                }
                break;
            }
            if out
                .last()
                .is_none_or(|prev| prev.pos.distance_squared(pt.pos) > 1e-10)
            {
                out.push(pt);
            }
        }
    }
}

fn sample_interval(point_life: f32) -> f64 {
    (f64::from(point_life) / 56.0).max(1.0 / 60.0)
}

struct LiveTrail {
    spec: Trail,
    ribbon: Ribbon,
    head: Vec3,
    elapsed: f64,
    age: f64,
    sample_step: f64,
    next_sample_idx: u64,
    ended: bool,
}

struct LiveSprite {
    spec: Sprite,
    elapsed: f64,
    age: f64,
    ending: Option<(f64, f64)>,
}

struct LiveArc {
    spec: Arc,
    /// Retargeting anchor: for `u >= seg_u0`, base path interpolates linearly from
    /// `seg_from` to `spec.to`, so `set_arc_end` never causes a jump of the head.
    seg_u0: f64,
    seg_from: Vec3,
    ribbon: Ribbon,
    elapsed: f64,
    age: f64,
    sample_step: f64,
    next_sample_idx: u64,
    arrived_sampled: bool,
}
impl LiveArc {
    fn pos_at(&self, time: f64) -> Vec3 {
        let travel = f64::from(self.spec.travel);
        let u = (time / travel).clamp(0., 1.);
        let s = if self.seg_u0 >= 1. - 1e-9 {
            1.
        } else {
            ((u - self.seg_u0) / (1. - self.seg_u0)).clamp(0., 1.)
        };
        let base = self.seg_from.lerp(self.spec.to, s as f32);
        let arch = 4. * self.spec.rise * (u * (1. - u)) as f32;
        base + Vec3::Y * arch
    }
    fn base_at(&self, u: f64) -> Vec3 {
        let s = if self.seg_u0 >= 1. - 1e-9 {
            1.
        } else {
            ((u - self.seg_u0) / (1. - self.seg_u0)).clamp(0., 1.)
        };
        self.seg_from.lerp(self.spec.to, s as f32)
    }
}

pub struct Effects {
    beams: Vec<Slot<LiveBeam>>,
    trails: Vec<Slot<LiveTrail>>,
    sprites: Vec<Slot<LiveSprite>>,
    arcs: Vec<Slot<LiveArc>>,
    alive_count: usize,
    dropped_count: u64,
}
impl Default for Effects {
    fn default() -> Self {
        Self::new()
    }
}

fn alloc<T>(slots: &mut [Slot<T>], kind: Kind, value: T) -> Option<Id> {
    for (i, slot) in slots.iter_mut().enumerate() {
        if slot.value.is_none() {
            slot.generation = slot.generation.wrapping_add(1);
            slot.value = Some(value);
            return Some(Id {
                kind,
                slot: i as u16,
                generation: slot.generation,
            });
        }
    }
    None
}

fn get_mut<T>(slots: &mut [Slot<T>], kind: Kind, id: Id) -> Option<&mut T> {
    if id.kind != kind {
        return None;
    }
    let slot = slots.get_mut(id.slot as usize)?;
    if slot.generation != id.generation {
        return None;
    }
    slot.value.as_mut()
}

fn get<T>(slots: &[Slot<T>], kind: Kind, id: Id) -> Option<&T> {
    if id.kind != kind {
        return None;
    }
    let slot = slots.get(id.slot as usize)?;
    if slot.generation != id.generation {
        return None;
    }
    slot.value.as_ref()
}

impl Effects {
    pub fn new() -> Self {
        Self {
            beams: (0..MAX_BEAMS).map(|_| Slot::default()).collect(),
            trails: (0..MAX_TRAILS).map(|_| Slot::default()).collect(),
            sprites: (0..MAX_SPRITES).map(|_| Slot::default()).collect(),
            arcs: (0..MAX_ARCS).map(|_| Slot::default()).collect(),
            alive_count: 0,
            dropped_count: 0,
        }
    }

    pub fn beam(&mut self, beam: Beam) -> Option<Id> {
        if !beam.valid() {
            return None;
        }
        match alloc(&mut self.beams, Kind::Beam, LiveBeam { spec: beam, elapsed: 0., age: 0., ending: None }) {
            Some(id) => {
                self.alive_count += 1;
                Some(id)
            }
            None => {
                self.dropped_count = self.dropped_count.saturating_add(1);
                None
            }
        }
    }

    /// Move a live beam's ends (a channel between two moving characters).
    pub fn set_beam(&mut self, id: Id, from: Vec3, to: Vec3) -> bool {
        if !from.is_finite() || !to.is_finite() {
            return false;
        }
        let Some(beam) = get_mut(&mut self.beams, Kind::Beam, id) else {
            return false;
        };
        beam.spec.from = from;
        beam.spec.to = to;
        true
    }

    pub fn trail(&mut self, trail: Trail, at: Vec3) -> Option<Id> {
        if !trail.valid() || !at.is_finite() {
            return None;
        }
        let step = sample_interval(trail.point_life);
        let live = LiveTrail {
            spec: trail,
            ribbon: Ribbon::new(at, 0.),
            head: at,
            elapsed: 0., age: 0.,
            sample_step: step,
            next_sample_idx: 1,
            ended: false,
        };
        match alloc(&mut self.trails, Kind::Trail, live) {
            Some(id) => {
                self.alive_count += 1;
                Some(id)
            }
            None => {
                self.dropped_count = self.dropped_count.saturating_add(1);
                None
            }
        }
    }

    /// Give a live trail its head position for this frame.
    pub fn trail_to(&mut self, id: Id, at: Vec3) -> bool {
        if !at.is_finite() {
            return false;
        }
        let Some(trail) = get_mut(&mut self.trails, Kind::Trail, id) else {
            return false;
        };
        if trail.ended {
            return false;
        }
        trail.head = at;
        true
    }

    /// Stop feeding a trail: its points fade out over `point_life` and the slot frees.
    pub fn end_trail(&mut self, id: Id) -> bool {
        let Some(trail) = get_mut(&mut self.trails, Kind::Trail, id) else {
            return false;
        };
        if trail.ended {
            return false;
        }
        if trail
            .ribbon
            .last()
            .is_none_or(|p| p.pos.distance_squared(trail.head) > 1e-10)
        {
            trail.ribbon.push(trail.head, trail.age);
        }
        trail.ended = true;
        true
    }

    pub fn sprite(&mut self, sprite: Sprite) -> Option<Id> {
        if !sprite.valid(true) {
            return None;
        }
        match alloc(
            &mut self.sprites,
            Kind::Sprite,
            LiveSprite { spec: sprite, elapsed: 0., age: 0., ending: None },
        ) {
            Some(id) => {
                self.alive_count += 1;
                Some(id)
            }
            None => {
                self.dropped_count = self.dropped_count.saturating_add(1);
                None
            }
        }
    }

    /// Move a live sprite (an aura following a character).
    pub fn set_sprite(&mut self, id: Id, at: Vec3) -> bool {
        if !at.is_finite() {
            return false;
        }
        let Some(sprite) = get_mut(&mut self.sprites, Kind::Sprite, id) else {
            return false;
        };
        sprite.spec.at = at;
        true
    }

    pub fn arc(&mut self, arc: Arc) -> Option<Id> {
        if !arc.valid() {
            return None;
        }
        let step = sample_interval(arc.trail.point_life);
        let live = LiveArc {
            seg_u0: 0.,
            seg_from: arc.from,
            ribbon: Ribbon::new(arc.from, 0.),
            spec: arc,
            elapsed: 0., age: 0.,
            sample_step: step,
            next_sample_idx: 1,
            arrived_sampled: false,
        };
        match alloc(&mut self.arcs, Kind::Arc, live) {
            Some(id) => {
                self.alive_count += 1;
                Some(id)
            }
            None => {
                self.dropped_count = self.dropped_count.saturating_add(1);
                None
            }
        }
    }

    /// Branch from the live head. Each child inherits the textured ribbon,
    /// blend, width profile, sprite and timing. Admission is all or nothing.
    pub fn fork(&mut self, id: Id, targets: &[Vec3], width_scale: f32) -> Option<Vec<Id>> {
        let from = self.arc_head(id)?;
        let mut branch = get(&self.arcs, Kind::Arc, id)?.spec;
        if !(0.001..=1.).contains(&width_scale)
            || targets.is_empty()
            || targets.len() > self.arcs.iter().filter(|s| s.value.is_none()).count()
        {
            return None;
        }
        branch.from = from;
        branch.trail.width = branch.trail.width.map(|width| width * width_scale);
        let branches: Vec<_> = targets.iter().map(|&to| Arc { to, ..branch }).collect();
        if !branches.iter().all(Arc::valid) {
            return None;
        }
        branches.into_iter().map(|arc| self.arc(arc)).collect()
    }

    /// Retarget a travelling arc's end (the ally moved).
    pub fn set_arc_end(&mut self, id: Id, to: Vec3) -> bool {
        if !to.is_finite() {
            return false;
        }
        let Some(arc) = get_mut(&mut self.arcs, Kind::Arc, id) else {
            return false;
        };
        let travel = f64::from(arc.spec.travel);
        if arc.age >= travel - TIME_EPS {
            return false;
        }
        let u = (arc.age / travel).clamp(0., 1.);
        arc.seg_from = arc.base_at(u);
        arc.seg_u0 = u;
        arc.spec.to = to;
        true
    }

    /// Where an arc's head is now, or `None` once it has arrived (for an impact effect).
    pub fn arc_head(&self, id: Id) -> Option<Vec3> {
        let arc = get(&self.arcs, Kind::Arc, id)?;
        let travel = f64::from(arc.spec.travel);
        if arc.age >= travel - TIME_EPS {
            None
        } else {
            Some(arc.pos_at(arc.age))
        }
    }

    /// End a live effect before its time: a channel that was interrupted, an aura that
    /// was dispelled. A beam or sprite fades out over `fade` seconds from how it looks
    /// now (0 removes it at once). A trail stops being fed and its points fade over their
    /// own `point_life`, as with `end_trail`. An arc's head stops where it is and its
    /// ribbon fades the same way. False for a stale id or a `fade` that is not a number.
    pub fn end(&mut self, id: Id, fade: f32) -> bool {
        if !fade.is_finite() {
            return false;
        }
        let fade = f64::from(fade.max(0.));
        match id.kind {
            Kind::Beam => {
                let Some(beam) = get_mut(&mut self.beams, Kind::Beam, id) else {
                    return false;
                };
                if beam.ending.is_none() {
                    beam.ending = Some((beam.age, fade.max(TIME_EPS)));
                }
                if fade <= 0. {
                    self.free(id);
                }
                true
            }
            Kind::Sprite => {
                let Some(sprite) = get_mut(&mut self.sprites, Kind::Sprite, id) else {
                    return false;
                };
                if sprite.ending.is_none() {
                    sprite.ending = Some((sprite.age, fade.max(TIME_EPS)));
                }
                if fade <= 0. {
                    self.free(id);
                }
                true
            }
            Kind::Trail => self.end_trail(id),
            Kind::Arc => {
                let Some(arc) = get_mut(&mut self.arcs, Kind::Arc, id) else {
                    return false;
                };
                let travel = f64::from(arc.spec.travel);
                if arc.age < travel - TIME_EPS {
                    if arc.age <= TIME_EPS {
                        self.free(id);
                        return true;
                    }
                    // Park the path's end at the head, so nothing moves again.
                    let head = arc.pos_at(arc.age);
                    arc.spec.to = head;
                    arc.seg_from = head;
                    arc.seg_u0 = 1.;
                    arc.spec.rise = 0.;
                    arc.spec.travel = arc.age as f32;
                }
                true
            }
        }
    }

    /// Empty one slot now.
    fn free(&mut self, id: Id) {
        fn take<T>(slots: &mut [Slot<T>], id: Id) -> bool {
            let Some(slot) = slots.get_mut(id.slot as usize) else {
                return false;
            };
            if slot.generation != id.generation || slot.value.is_none() {
                return false;
            }
            slot.value = None;
            slot.generation = slot.generation.wrapping_add(1);
            true
        }
        let gone = match id.kind {
            Kind::Beam => take(&mut self.beams, id),
            Kind::Trail => take(&mut self.trails, id),
            Kind::Sprite => take(&mut self.sprites, id),
            Kind::Arc => take(&mut self.arcs, id),
        };
        if gone {
            self.alive_count -= 1;
        }
    }

    pub fn alive(&self) -> usize {
        self.alive_count
    }

    pub fn dropped(&self) -> u64 {
        self.dropped_count
    }

    pub fn clear(&mut self) {
        fn clear_pool<T>(slots: &mut [Slot<T>]) {
            for slot in slots {
                if slot.value.is_some() {
                    slot.value = None;
                    slot.generation = slot.generation.wrapping_add(1);
                }
            }
        }
        clear_pool(&mut self.beams);
        clear_pool(&mut self.trails);
        clear_pool(&mut self.sprites);
        clear_pool(&mut self.arcs);
        self.alive_count = 0;
    }

    pub fn advance(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0. {
            return;
        }
        let dt64 = f64::from(dt);

        for slot in &mut self.beams {
            if let Some(beam) = slot.value.as_mut() {
                beam.age = sample_age(&mut beam.elapsed, dt64);
                if beam.age >= f64::from(beam.spec.life) - TIME_EPS || faded(beam.ending, beam.age) {
                    slot.value = None;
                    slot.generation = slot.generation.wrapping_add(1);
                    self.alive_count -= 1;
                }
            }
        }

        for slot in &mut self.trails {
            if let Some(trail) = slot.value.as_mut() {
                trail.age = sample_age(&mut trail.elapsed, dt64);
                if !trail.ended {
                    let point_life = f64::from(trail.spec.point_life);
                    // Skip grid times already older than `point_life` in huge steps.
                    let min_t = trail.age - point_life - trail.sample_step;
                    if min_t > 0. {
                        let min_idx = (min_t / trail.sample_step).floor() as u64;
                        if trail.next_sample_idx < min_idx {
                            trail.next_sample_idx = min_idx;
                        }
                    }
                    loop {
                        let t_k = trail.next_sample_idx as f64 * trail.sample_step;
                        if t_k > trail.age + TIME_EPS {
                            break;
                        }
                        trail.ribbon.push(trail.head, t_k);
                        trail.next_sample_idx += 1;
                    }
                }
                let empty = trail.ribbon.expire(trail.age, f64::from(trail.spec.point_life));
                if trail.ended && empty {
                    slot.value = None;
                    slot.generation = slot.generation.wrapping_add(1);
                    self.alive_count -= 1;
                }
            }
        }

        for slot in &mut self.sprites {
            if let Some(sprite) = slot.value.as_mut() {
                sprite.age = sample_age(&mut sprite.elapsed, dt64);
                if sprite.age >= f64::from(sprite.spec.life) - TIME_EPS
                    || faded(sprite.ending, sprite.age)
                {
                    slot.value = None;
                    slot.generation = slot.generation.wrapping_add(1);
                    self.alive_count -= 1;
                }
            }
        }

        for slot in &mut self.arcs {
            if let Some(arc) = slot.value.as_mut() {
                arc.age = sample_age(&mut arc.elapsed, dt64);
                let travel = f64::from(arc.spec.travel);
                let point_life = f64::from(arc.spec.trail.point_life);
                let sample_limit = arc.age.min(travel);
                if !arc.arrived_sampled {
                    let min_t = arc.age - point_life - arc.sample_step;
                    if min_t > 0. {
                        let min_idx = (min_t / arc.sample_step).floor() as u64;
                        if arc.next_sample_idx < min_idx {
                            arc.next_sample_idx = min_idx;
                        }
                    }
                    loop {
                        let t_k = arc.next_sample_idx as f64 * arc.sample_step;
                        if t_k > sample_limit + TIME_EPS {
                            break;
                        }
                        if t_k < travel - TIME_EPS {
                            let p = arc.pos_at(t_k);
                            arc.ribbon.push(p, t_k);
                        }
                        arc.next_sample_idx += 1;
                    }
                    if arc.age >= travel - TIME_EPS {
                        arc.ribbon.push(arc.spec.to, travel);
                        arc.arrived_sampled = true;
                    }
                }
                let empty = arc.ribbon.expire(arc.age, point_life);
                if arc.age >= travel - TIME_EPS && empty {
                    slot.value = None;
                    slot.generation = slot.generation.wrapping_add(1);
                    self.alive_count -= 1;
                }
            }
        }
    }

    pub(crate) fn build_mesh(
        &self,
        eye: Vec3,
        cam_right: Vec3,
        cam_up: Vec3,
        sheet_count: u32,
        reduced_motion: bool,
    ) -> EffectMesh {
        let mut mesh = EffectMesh::default();
        if self.alive_count == 0 {
            return mesh;
        }

        // Collect all alpha-blended items to sort back-to-front before emitting.
        #[derive(Clone, Copy)]
        enum AlphaItem {
            Beam(usize),
            Trail(usize),
            Sprite(usize),
            ArcRibbon(usize),
            ArcHead(usize),
        }
        let mut alpha_order: Vec<(f32, u8, usize, AlphaItem)> = Vec::new();
        let mut scratch: Vec<SamplePoint> = Vec::with_capacity(MAX_TRAIL_POINTS + 2);

        for (i, slot) in self.beams.iter().enumerate() {
            if let Some(b) = &slot.value
                && b.spec.blend == Blend::Alpha
            {
                let mid = b.spec.from.lerp(b.spec.to, 0.5);
                alpha_order.push((mid.distance_squared(eye), 0, i, AlphaItem::Beam(i)));
            }
        }
        for (i, slot) in self.trails.iter().enumerate() {
            if let Some(t) = &slot.value
                && t.spec.blend == Blend::Alpha
            {
                let mid = t
                    .ribbon
                    .last()
                    .map_or(t.head, |last| t.ribbon.get(0).pos.lerp(last.pos, 0.5));
                alpha_order.push((mid.distance_squared(eye), 1, i, AlphaItem::Trail(i)));
            }
        }
        for (i, slot) in self.sprites.iter().enumerate() {
            if let Some(s) = &slot.value
                && s.spec.blend == Blend::Alpha
            {
                alpha_order.push((s.spec.at.distance_squared(eye), 2, i, AlphaItem::Sprite(i)));
            }
        }
        for (i, slot) in self.arcs.iter().enumerate() {
            if let Some(a) = &slot.value {
                if a.spec.trail.blend == Blend::Alpha {
                    let head_pos = if a.age < f64::from(a.spec.travel) - TIME_EPS {
                        a.pos_at(a.age)
                    } else {
                        a.spec.to
                    };
                    let mid = if a.ribbon.len > 0 {
                        a.ribbon.get(0).pos.lerp(head_pos, 0.5)
                    } else {
                        head_pos
                    };
                    alpha_order.push((mid.distance_squared(eye), 3, i, AlphaItem::ArcRibbon(i)));
                }
                if let Some(h) = a.spec.head
                    && h.blend == Blend::Alpha
                    && a.age < f64::from(a.spec.travel) - TIME_EPS
                {
                    let p = a.pos_at(a.age);
                    alpha_order.push((p.distance_squared(eye), 4, i, AlphaItem::ArcHead(i)));
                }
            }
        }

        // Farthest first; deterministic tie-breaker on kind and slot index.
        alpha_order.sort_by(|a, b| {
            b.0.total_cmp(&a.0)
                .then(a.1.cmp(&b.1))
                .then(a.2.cmp(&b.2))
        });

        for (_, _, _, item) in alpha_order {
            match item {
                AlphaItem::Beam(i) => emit_beam(
                    self.beams[i].value.as_ref().unwrap(),
                    eye,
                    sheet_count,
                    reduced_motion,
                    &mut mesh,
                ),
                AlphaItem::Trail(i) => emit_trail(
                    self.trails[i].value.as_ref().unwrap(),
                    eye,
                    sheet_count,
                    reduced_motion,
                    &mut scratch,
                    &mut mesh,
                ),
                AlphaItem::Sprite(i) => emit_sprite(
                    &self.sprites[i].value.as_ref().unwrap().spec,
                    self.sprites[i].value.as_ref().unwrap().age,
                    None,
                    self.sprites[i]
                        .value
                        .as_ref()
                        .map_or(1., |s| left(s.ending, s.age)),
                    cam_right,
                    cam_up,
                    sheet_count,
                    reduced_motion,
                    &mut mesh,
                ),
                AlphaItem::ArcRibbon(i) => emit_arc_ribbon(
                    self.arcs[i].value.as_ref().unwrap(),
                    eye,
                    sheet_count,
                    reduced_motion,
                    &mut scratch,
                    &mut mesh,
                ),
                AlphaItem::ArcHead(i) => emit_arc_head(
                    self.arcs[i].value.as_ref().unwrap(),
                    cam_right,
                    cam_up,
                    sheet_count,
                    reduced_motion,
                    &mut mesh,
                ),
            }
        }
        mesh.alpha_indices = mesh.indices.len() as u32;

        // Emit all additive effects after alpha ones.
        for slot in &self.beams {
            if let Some(b) = &slot.value
                && b.spec.blend == Blend::Add
            {
                emit_beam(b, eye, sheet_count, reduced_motion, &mut mesh);
            }
        }
        for slot in &self.trails {
            if let Some(t) = &slot.value
                && t.spec.blend == Blend::Add
            {
                emit_trail(t, eye, sheet_count, reduced_motion, &mut scratch, &mut mesh);
            }
        }
        for slot in &self.sprites {
            if let Some(s) = &slot.value
                && s.spec.blend == Blend::Add
            {
                emit_sprite(
                    &s.spec,
                    s.age,
                    None,
                    left(s.ending, s.age),
                    cam_right,
                    cam_up,
                    sheet_count,
                    reduced_motion,
                    &mut mesh,
                );
            }
        }
        for slot in &self.arcs {
            if let Some(a) = &slot.value {
                if a.spec.trail.blend == Blend::Add {
                    emit_arc_ribbon(a, eye, sheet_count, reduced_motion, &mut scratch, &mut mesh);
                }
                if let Some(h) = a.spec.head
                    && h.blend == Blend::Add
                    && a.age < f64::from(a.spec.travel) - TIME_EPS
                {
                    emit_arc_head(a, cam_right, cam_up, sheet_count, reduced_motion, &mut mesh);
                }
            }
        }

        mesh
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct EffectVertex {
    pub pos: [f32; 3],
    pub uv: [f32; 2],
    pub color: [f32; 4],
    pub cell: [f32; 4],
    pub mode_layer: [f32; 2],
}

#[derive(Default)]
pub(crate) struct EffectMesh {
    pub vertices: Vec<EffectVertex>,
    pub indices: Vec<u32>,
    pub alpha_indices: u32,
}

const MODE_SOFT_STRIP: f32 = 0.;
const MODE_SOFT_SPRITE: f32 = 1.;
const MODE_SHEET_STRIP: f32 = 2.;
const MODE_SHEET_SPRITE: f32 = 3.;

fn sheet_params(
    fill: Fill,
    sheet_count: u32,
    is_sprite: bool,
    t_life: f64,
    age: f64,
    reduced_motion: bool,
) -> (f32, f32, [f32; 4], f32) {
    match fill {
        Fill::Soft => (
            if is_sprite {
                MODE_SOFT_SPRITE
            } else {
                MODE_SOFT_STRIP
            },
            0.,
            [0., 0., 1., 1.],
            0.,
        ),
        Fill::Sheet {
            layer,
            cols,
            rows,
            frames,
            scroll,
        } => {
            if sheet_count == 0 || layer >= sheet_count {
                return (
                    if is_sprite {
                        MODE_SOFT_SPRITE
                    } else {
                        MODE_SOFT_STRIP
                    },
                    0.,
                    [0., 0., 1., 1.],
                    0.,
                );
            }
            let max_cells = cols.saturating_mul(rows).max(1);
            let frame = if is_sprite || (frames > 1 && t_life >= 0.) {
                let f = (t_life * f64::from(frames) + 1e-5).floor();
                (f.clamp(0., f64::from(frames - 1)) as u32).min(max_cells - 1)
            } else {
                0
            };
            let col = frame % cols;
            let row = frame / cols;
            let du = 1. / cols as f32;
            let dv = 1. / rows as f32;
            let cell = [col as f32 * du, row as f32 * dv, du, dv];
            let scroll_offset = if reduced_motion || is_sprite {
                0.
            } else {
                (f64::from(scroll) * age) as f32
            };
            (
                if is_sprite {
                    MODE_SHEET_SPRITE
                } else {
                    MODE_SHEET_STRIP
                },
                layer as f32,
                cell,
                scroll_offset,
            )
        }
    }
}

fn emit_beam(
    beam: &LiveBeam,
    eye: Vec3,
    sheet_count: u32,
    reduced_motion: bool,
    mesh: &mut EffectMesh,
) {
    let spec = &beam.spec;
    let axis = spec.to - spec.from;
    let len = axis.length();
    if len < 1e-5 || (spec.width[0] <= 0. && spec.width[1] <= 0.) {
        return;
    }
    let dir = axis / len;
    let t_life = (beam.age / f64::from(spec.life)).clamp(0., 1.);
    let mut life_color = spec.over_life.sample(t_life as f32);
    life_color.w *= left(beam.ending, beam.age);
    if life_color.w <= 0. {
        return;
    }

    // Check degeneracy: if looking straight down the beam, every cross product
    // along the line is near zero, so emit nothing rather than NaN or spikes.
    let mid = spec.from.lerp(spec.to, 0.5);
    let to_eye_mid = eye - mid;
    let d_mid = to_eye_mid.length();
    if d_mid < 1e-5 || dir.cross(to_eye_mid / d_mid).length() < 1e-3 {
        return;
    }

    let (mode, layer, cell, scroll) = sheet_params(
        spec.fill,
        sheet_count,
        false,
        t_life,
        beam.age,
        reduced_motion,
    );

    let base_vertex = mesh.vertices.len() as u32;
    let mut prev_side = Vec3::ZERO;
    for i in 0..=BEAM_SEGMENTS {
        let u = i as f32 / BEAM_SEGMENTS as f32;
        let p = spec.from.lerp(spec.to, u);
        let to_eye = eye - p;
        let d = to_eye.length();
        let mut side = if d > 1e-5 {
            let cross = dir.cross(to_eye / d);
            let cl = cross.length();
            if cl > 1e-3 {
                cross / cl
            } else {
                prev_side
            }
        } else {
            prev_side
        };
        if side.length_squared() < 0.5 {
            let fallback = dir.cross(to_eye_mid / d_mid);
            side = fallback.normalize_or_zero();
        }
        if prev_side.length_squared() > 0.5 && side.dot(prev_side) < 0. {
            side = -side;
        }
        prev_side = side;

        let half_w = 0.5 * (spec.width[0] * (1. - u) + spec.width[1] * u);
        let color = (spec.along.sample(u) * life_color).to_array();
        let u_tex = u - scroll;
        mesh.vertices.push(EffectVertex {
            pos: (p - side * half_w).to_array(),
            uv: [u_tex, 0.],
            color,
            cell,
            mode_layer: [mode, layer],
        });
        mesh.vertices.push(EffectVertex {
            pos: (p + side * half_w).to_array(),
            uv: [u_tex, 1.],
            color,
            cell,
            mode_layer: [mode, layer],
        });
    }
    for i in 0..BEAM_SEGMENTS as u32 {
        let a = base_vertex + i * 2;
        mesh.indices.extend_from_slice(&[a, a + 1, a + 3, a, a + 3, a + 2]);
    }
}

fn emit_ribbon_points(
    pts: &[SamplePoint],
    spec: &Trail,
    age: f64,
    eye: Vec3,
    sheet_count: u32,
    reduced_motion: bool,
    mesh: &mut EffectMesh,
) {
    if pts.len() < 2 || (spec.width[0] <= 0. && spec.width[1] <= 0.) {
        return;
    }
    let (mode, layer, cell, scroll) =
        sheet_params(spec.fill, sheet_count, false, -1., age, reduced_motion);

    let base_vertex = mesh.vertices.len() as u32;
    let point_life = f64::from(spec.point_life);
    let mut prev_side = Vec3::ZERO;
    let mut emitted = 0u32;

    for i in 0..pts.len() {
        let p = pts[i].pos;
        let dir = if i == 0 {
            (pts[1].pos - p).normalize_or_zero()
        } else if i + 1 == pts.len() {
            (p - pts[i - 1].pos).normalize_or_zero()
        } else {
            let a = (p - pts[i - 1].pos).normalize_or_zero();
            let b = (pts[i + 1].pos - p).normalize_or_zero();
            (a + b)
                .try_normalize()
                .unwrap_or_else(|| (pts[i + 1].pos - pts[i - 1].pos).normalize_or_zero())
        };
        let to_eye = eye - p;
        let d = to_eye.length();
        let mut side = if d > 1e-5 && dir.length_squared() > 0.5 {
            let cross = dir.cross(to_eye / d);
            let cl = cross.length();
            if cl > 1e-3 {
                cross / cl
            } else {
                prev_side
            }
        } else {
            prev_side
        };
        if prev_side.length_squared() > 0.5 && side.dot(prev_side) < 0. {
            side = -side;
        }
        if side.length_squared() > 0.5 {
            prev_side = side;
        }

        let t = ((age - pts[i].born) / point_life).clamp(0., 1.) as f32;
        let half_w = 0.5 * (spec.width[0] * (1. - t) + spec.width[1] * t);
        let color = spec.along.sample(t).to_array();
        let u_tex = t - scroll;

        mesh.vertices.push(EffectVertex {
            pos: (p - side * half_w).to_array(),
            uv: [u_tex, 0.],
            color,
            cell,
            mode_layer: [mode, layer],
        });
        mesh.vertices.push(EffectVertex {
            pos: (p + side * half_w).to_array(),
            uv: [u_tex, 1.],
            color,
            cell,
            mode_layer: [mode, layer],
        });
        emitted += 1;
    }

    // Backfill the first vertex's side if point 0 was collinear with eye but later points were not.
    if prev_side.length_squared() > 0.5 {
        for i in 0..emitted.saturating_sub(1) {
            let a = base_vertex + i * 2;
            mesh.indices
                .extend_from_slice(&[a, a + 1, a + 3, a, a + 3, a + 2]);
        }
    } else {
        mesh.vertices.truncate(base_vertex as usize);
    }
}

fn emit_trail(
    trail: &LiveTrail,
    eye: Vec3,
    sheet_count: u32,
    reduced_motion: bool,
    scratch: &mut Vec<SamplePoint>,
    mesh: &mut EffectMesh,
) {
    let live_head = (!trail.ended).then_some(trail.head);
    trail
        .ribbon
        .gather(trail.age, f64::from(trail.spec.point_life), live_head, scratch);
    emit_ribbon_points(
        scratch,
        &trail.spec,
        trail.age,
        eye,
        sheet_count,
        reduced_motion,
        mesh,
    );
}

fn emit_arc_ribbon(
    arc: &LiveArc,
    eye: Vec3,
    sheet_count: u32,
    reduced_motion: bool,
    scratch: &mut Vec<SamplePoint>,
    mesh: &mut EffectMesh,
) {
    let live_head = (arc.age < f64::from(arc.spec.travel) - TIME_EPS).then(|| arc.pos_at(arc.age));
    arc.ribbon.gather(
        arc.age,
        f64::from(arc.spec.trail.point_life),
        live_head,
        scratch,
    );
    emit_ribbon_points(
        scratch,
        &arc.spec.trail,
        arc.age,
        eye,
        sheet_count,
        reduced_motion,
        mesh,
    );
}

fn emit_arc_head(
    arc: &LiveArc,
    cam_right: Vec3,
    cam_up: Vec3,
    sheet_count: u32,
    reduced_motion: bool,
    mesh: &mut EffectMesh,
) {
    let Some(mut spec) = arc.spec.head else {
        return;
    };
    spec.at = arc.pos_at(arc.age);
    emit_sprite(
        &spec,
        arc.age,
        Some(f64::from(arc.spec.travel)),
        1.,
        cam_right,
        cam_up,
        sheet_count,
        reduced_motion,
        mesh,
    );
}

#[allow(clippy::too_many_arguments)]
fn emit_sprite(
    spec: &Sprite,
    age: f64,
    life_override: Option<f64>,
    left: f32,
    cam_right: Vec3,
    cam_up: Vec3,
    sheet_count: u32,
    reduced_motion: bool,
    mesh: &mut EffectMesh,
) {
    let life = life_override.unwrap_or_else(|| f64::from(spec.life));
    let t = (age / life).clamp(0., 1.);
    let sz = spec.size[0] * (1. - t as f32) + spec.size[1] * t as f32;
    if sz <= 0. {
        return;
    }
    let mut color = spec.over_life.sample(t as f32);
    color.w *= left;
    if color.w <= 0. {
        return;
    }
    let angle = if reduced_motion {
        spec.rotation
    } else {
        spec.rotation + (f64::from(spec.spin) * age) as f32
    };
    let (s, c) = angle.sin_cos();
    let (right, up) = match spec.facing {
        Facing::Camera => (cam_right * c + cam_up * s, -cam_right * s + cam_up * c),
        Facing::Up => (Vec3::new(c, 0., s), Vec3::new(-s, 0., c)),
    };

    let (mode, layer, cell, _) =
        sheet_params(spec.fill, sheet_count, true, t, age, reduced_motion);

    let half = 0.5 * sz;
    let base = mesh.vertices.len() as u32;
    let color = color.to_array();
    // Top-left, top-right, bottom-right, bottom-left so image v=0 is at +up.
    let corners = [
        (spec.at - right * half + up * half, [0., 0.]),
        (spec.at + right * half + up * half, [1., 0.]),
        (spec.at + right * half - up * half, [1., 1.]),
        (spec.at - right * half - up * half, [0., 1.]),
    ];
    for (pos, uv) in corners {
        mesh.vertices.push(EffectVertex {
            pos: pos.to_array(),
            uv,
            color,
            cell,
            mode_layer: [mode, layer],
        });
    }
    mesh.indices
        .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pools_are_bounded_and_ids_go_stale() {
        let mut fx = Effects::new();
        let mut ids = Vec::new();
        for _ in 0..MAX_BEAMS {
            ids.push(fx.beam(Beam::default()).expect("within pool"));
        }
        assert_eq!(fx.alive(), MAX_BEAMS);
        assert_eq!(fx.dropped(), 0);
        assert!(fx.beam(Beam::default()).is_none());
        assert_eq!(fx.dropped(), 1);

        // Expire all beams, reuse slot 0, and verify stale id is rejected.
        fx.advance(Beam::default().life + 0.1);
        assert_eq!(fx.alive(), 0);
        let old = ids[0];
        assert!(!fx.set_beam(old, Vec3::ZERO, Vec3::X));
        let fresh = fx.beam(Beam::default()).expect("slot freed");
        assert_ne!(old, fresh);
        assert!(!fx.set_beam(old, Vec3::ZERO, Vec3::X));
        assert!(fx.set_beam(fresh, Vec3::ZERO, Vec3::X));

        // Same check across trails, sprites and arcs.
        fx.clear();
        assert!(!fx.set_beam(fresh, Vec3::ZERO, Vec3::Y));

        let mut tids = Vec::new();
        for _ in 0..MAX_TRAILS {
            tids.push(fx.trail(Trail::default(), Vec3::ZERO).unwrap());
        }
        assert!(fx.trail(Trail::default(), Vec3::ZERO).is_none());
        assert_eq!(fx.dropped(), 2);
        assert!(fx.end_trail(tids[0]));
        assert!(!fx.trail_to(tids[0], Vec3::X));
        fx.advance(Trail::default().point_life + 0.1);
        let t_new = fx.trail(Trail::default(), Vec3::ZERO).unwrap();
        assert!(!fx.trail_to(tids[0], Vec3::Y));
        assert!(!fx.end_trail(tids[0]));
        assert!(fx.trail_to(t_new, Vec3::Y));

        fx.clear();
        let mut sids = Vec::new();
        for _ in 0..MAX_SPRITES {
            sids.push(fx.sprite(Sprite::default()).unwrap());
        }
        assert!(fx.sprite(Sprite::default()).is_none());
        fx.advance(Sprite::default().life + 0.1);
        let s_new = fx.sprite(Sprite::default()).unwrap();
        assert!(!fx.set_sprite(sids[0], Vec3::X));
        assert!(fx.set_sprite(s_new, Vec3::X));

        fx.clear();
        let mut aids = Vec::new();
        for _ in 0..MAX_ARCS {
            aids.push(fx.arc(Arc::default()).unwrap());
        }
        assert!(fx.arc(Arc::default()).is_none());
        fx.advance(Arc::default().travel + Arc::default().trail.point_life + 0.1);
        assert_eq!(fx.alive(), 0);
        let a_new = fx.arc(Arc::default()).unwrap();
        assert!(!fx.set_arc_end(aids[0], Vec3::X));
        assert!(fx.arc_head(aids[0]).is_none());
        assert!(fx.set_arc_end(a_new, Vec3::X));
        assert!(fx.arc_head(a_new).is_some());
    }

    #[test]
    fn non_finite_and_non_positive_life_are_refused() {
        let mut fx = Effects::new();
        assert!(fx.beam(Beam { from: Vec3::NAN, ..Default::default() }).is_none());
        assert!(fx.beam(Beam { life: 0., ..Default::default() }).is_none());
        assert!(fx.beam(Beam { life: -1., ..Default::default() }).is_none());
        assert!(fx.beam(Beam { width: [-0.1, 0.2], ..Default::default() }).is_none());
        assert!(fx.trail(Trail { point_life: 0., ..Default::default() }, Vec3::ZERO).is_none());
        assert!(fx.trail(Trail::default(), Vec3::NAN).is_none());
        assert!(fx.sprite(Sprite { life: -0.5, ..Default::default() }).is_none());
        assert!(fx.sprite(Sprite { spin: f32::INFINITY, ..Default::default() }).is_none());
        assert!(fx.arc(Arc { travel: 0., ..Default::default() }).is_none());
        assert!(fx.arc(Arc { rise: f32::NAN, ..Default::default() }).is_none());
        assert_eq!(fx.alive(), 0);

        let b = fx.beam(Beam::default()).unwrap();
        assert!(!fx.set_beam(b, Vec3::NAN, Vec3::Z));
        let t = fx.trail(Trail::default(), Vec3::ZERO).unwrap();
        assert!(!fx.trail_to(t, Vec3::INFINITY));
        let s = fx.sprite(Sprite::default()).unwrap();
        assert!(!fx.set_sprite(s, Vec3::NEG_INFINITY));
        let a = fx.arc(Arc::default()).unwrap();
        assert!(!fx.set_arc_end(a, Vec3::NAN));
    }

    #[test]
    fn arc_retarget_does_not_jump_and_step_count_is_invariant() {
        let mut fx = Effects::new();
        let id = fx
            .arc(Arc {
                from: Vec3::new(0., 1., 0.),
                to: Vec3::new(10., 1., 0.),
                rise: 2.,
                travel: 1.,
                trail: Trail::default(),
                head: None,
            })
            .unwrap();
        assert_eq!(fx.arc_head(id).unwrap(), Vec3::new(0., 1., 0.));
        fx.advance(0.5);
        let mid = fx.arc_head(id).unwrap();
        assert!((mid - Vec3::new(5., 3., 0.)).length() < 1e-5, "{mid}");
        assert!(fx.set_arc_end(id, Vec3::new(10., 1., 6.)));
        let after = fx.arc_head(id).unwrap();
        assert!((after - mid).length() < 1e-6, "head jumped: {mid} -> {after}");
        fx.advance(0.5);
        assert!(fx.arc_head(id).is_none());
        assert_eq!(fx.alive(), 1);
        fx.advance(Trail::default().point_life + 0.05);
        assert_eq!(fx.alive(), 0);

        // Determinism across 1, 7 and 60 steps.
        let run = |steps: u32| {
            let mut fx = Effects::new();
            fx.beam(Beam {
                from: Vec3::new(-2., 1., 0.),
                to: Vec3::new(2., 1., 0.),
                life: 2.,
                fill: Fill::Sheet {
                    layer: 0,
                    cols: 1,
                    rows: 1,
                    frames: 1,
                    scroll: 1.5,
                },
                ..Default::default()
            });
            fx.sprite(Sprite {
                at: Vec3::new(0., 2., 0.),
                life: 2.,
                spin: 2.,
                fill: Fill::Sheet {
                    layer: 0,
                    cols: 4,
                    rows: 2,
                    frames: 8,
                    scroll: 0.,
                },
                ..Default::default()
            });
            fx.arc(Arc {
                from: Vec3::new(-3., 1., 0.),
                to: Vec3::new(3., 1., 0.),
                rise: 2.,
                travel: 1.5,
                trail: Trail {
                    point_life: 0.6,
                    ..Default::default()
                },
                head: Some(Sprite::default()),
            });
            let dt = 1. / steps as f32;
            for _ in 0..steps {
                fx.advance(dt);
            }
            fx.build_mesh(Vec3::new(0., 2., 6.), Vec3::X, Vec3::Y, 1, false)
        };
        let m1 = run(1);
        let m7 = run(7);
        let m60 = run(60);
        assert_eq!(m1.vertices.len(), m7.vertices.len());
        assert_eq!(m1.vertices.len(), m60.vertices.len());
        assert_eq!(m1.indices, m7.indices);
        assert_eq!(m1.indices, m60.indices);
        for ((a, b), c) in m1.vertices.iter().zip(&m7.vertices).zip(&m60.vertices) {
            for k in 0..3 {
                assert!((a.pos[k] - b.pos[k]).abs() < 1e-4);
                assert!((a.pos[k] - c.pos[k]).abs() < 1e-4);
            }
            for k in 0..4 {
                assert!((a.color[k] - b.color[k]).abs() < 1e-4);
                assert!((a.color[k] - c.color[k]).abs() < 1e-4);
            }
            assert_eq!(a.cell, b.cell);
            assert_eq!(a.cell, c.cell);
        }
    }
}
