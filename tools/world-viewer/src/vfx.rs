//! Seeded, layered world-space visual effects. See docs/VFX.md.
pub mod adaptive;
pub mod dynamics;
pub mod fracture;
mod presets;
pub mod score;
use dynamics::{Dynamics, Impact};
pub use presets::{PRESETS, Preset};
mod advanced;
pub(crate) mod decal;
mod flat;
mod draw;
pub(crate) mod falls;
pub(crate) mod smoke;
pub use smoke::Plume;
pub use falls::Veil;
pub use decal::{Decal, DecalMaterial, Pattern};
pub(crate) mod debris;
pub(crate) mod volume;
pub use advanced::{Advanced, Debris, Volume};
#[cfg(test)]
mod tests;
use glam::{Vec3, Vec4};
use serde::{Deserialize, Serialize};
use std::{f32::consts::TAU, sync::Arc};

const HZ: f32 = 120.;
const DT: f32 = 1. / HZ;
const MAX_LAYERS: usize = 32;
const MAX_SYSTEMS: usize = 128;

#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    #[default]
    Glow,
    Spark,
    Plasma,
    Sigil,
    Wave,
    Star,
    Bolt,
    /// Continuous core between the source and the current particle.
    Beam,
    Mist,
    /// A burning, round head with a torn tail behind it. `stretch` is the length
    /// in head widths, seen from the side.
    Ball,
    /// A long crystal turning about its own flight, `stretch` times as long as wide.
    Shard,
}
#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    Source,
    #[default]
    Target,
    Flight,
    Contact,
}

/// Linear HDR RGBA, radius in metres. The middle key is at half life.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Layer {
    pub shape: Shape,
    pub anchor: Anchor,
    pub delay: f32,
    pub duration: f32,
    pub rate: f32,
    pub burst: u32,
    pub life: f32,
    pub jitter: f32,
    pub offset: Vec3,
    pub spread: f32,
    pub ring: bool,
    pub velocity: Vec3,
    pub radial: f32,
    pub scatter: f32,
    pub gravity: f32,
    pub drag: f32,
    pub vortex: f32,
    pub attraction: f32,
    pub turbulence: f32,
    pub bounce: Option<f32>,
    pub on_hit: Option<usize>,
    pub on_death: Option<usize>,
    pub size: [f32; 3],
    pub color: [Vec4; 3],
    pub spin: f32,
    pub stretch: f32,
    pub light: f32,
    /// Smallest radius on screen, as a share of the picture's height. A thing the
    /// player must find grows with distance instead of vanishing. 0 leaves it.
    pub seen: f32,
    /// Pinned particles circle their path at this radius, `spin` radians a second,
    /// a burst of them evenly spaced.
    pub orbit: f32,
    pub follow: bool,
    pub detail: bool,
}

impl Default for Layer {
    fn default() -> Self {
        Self {
            shape: Shape::Glow,
            anchor: Anchor::Target,
            delay: 0.,
            duration: 0.,
            rate: 0.,
            burst: 1,
            life: 1.,
            jitter: 0.,
            offset: Vec3::ZERO,
            spread: 0.,
            ring: false,
            velocity: Vec3::ZERO,
            radial: 0.,
            scatter: 0.,
            gravity: 0.,
            drag: 0.,
            vortex: 0.,
            attraction: 0.,
            turbulence: 0.,
            bounce: None,
            on_hit: None,
            on_death: None,
            size: [0.1, 0.1, 0.],
            color: [Vec4::ONE, Vec4::ONE, Vec4::W],
            spin: 0.,
            stretch: 0.035,
            light: 0.,
            seen: 0.,
            orbit: 0.,
            follow: false,
            detail: false,
        }
    }
}
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    /// Each block is 128 cyclic motes evaluated in the vertex shader.
    pub blocks: u32,
    /// Seconds up to 120, or f32::INFINITY ("forever" in JSON) until stopped.
    #[serde(with = "field_duration")]
    pub duration: f32,
    pub cycle: f32,
    pub spread: f32,
    pub drift: Vec3,
    pub curl: f32,
    pub radius: f32,
    pub color: Vec4,
    #[serde(default)]
    pub offset: Vec3,
    #[serde(default)]
    pub delay: f32,
}

mod field_duration {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(value: &f32, serializer: S) -> Result<S::Ok, S::Error> {
        if *value == f32::INFINITY {
            serializer.serialize_str("forever")
        } else {
            serializer.serialize_f32(*value)
        }
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Duration {
            Seconds(f64),
            Mode(String),
        }
        match Duration::deserialize(d)? {
            Duration::Mode(mode) if mode == "forever" => Ok(f32::INFINITY),
            Duration::Seconds(v) if (v as f32).is_finite() => Ok(v as f32),
            _ => Err(serde::de::Error::custom("field duration must be seconds up to 120 or 'forever'")),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    #[serde(default)]
    pub fields: Vec<Field>,
    #[serde(default)]
    pub flight: f32,
    #[serde(default)]
    pub height: f32,
    #[serde(default)]
    pub layers: Vec<Layer>,
}
#[derive(Clone, Debug)]
pub struct Effect(Arc<Recipe>, Arc<Advanced>);
impl Effect {
    pub fn parse(json: &str) -> anyhow::Result<Self> {
        Self::parse_registered(json, &Default::default())
    }
    /// Validate against the same CPU image set accepted by Landscape::decal_images.
    pub fn parse_with_images(
        json: &str,
        pictures: &[(&str, &[u8], u32, u32)],
    ) -> anyhow::Result<Self> {
        Self::parse_with_textures(json, pictures, &[])
    }
    /// Validate sRGB pictures and linear normal/ORM maps without a renderer.
    pub fn parse_with_textures(
        json: &str,
        pictures: &[(&str, &[u8], u32, u32)],
        data: &[(&str, &[u8], u32, u32)],
    ) -> anyhow::Result<Self> {
        Self::parse_registered(json, &crate::landscape::decals::image_ids(pictures, data)?)
    }
    pub(crate) fn parse_registered(json: &str, images: &decal::Images) -> anyhow::Result<Self> {
        // Serde flatten would silently swallow unknown top-level fields.
        #[derive(Deserialize, Default)]
        #[serde(default, deny_unknown_fields)]
        struct File {
            advanced: Advanced,
            layers: Vec<Layer>,
            fields: Vec<Field>,
            flight: f32,
            height: f32,
        }
        let File {
            advanced,
            layers,
            fields,
            flight,
            height,
        } = serde_json::from_str(json)?;
        Self::validated(
            Recipe {
                layers,
                fields,
                flight,
                height,
            },
            advanced,
            |id, kind| images.get(id).is_some_and(|(k, _)| *k == kind),
        )
    }
    pub fn compile(r: Recipe) -> anyhow::Result<Self> {
        Self::with_advanced(r, Advanced::default())
    }
    pub fn with_advanced(r: Recipe, extra: Advanced) -> anyhow::Result<Self> {
        Self::validated(r, extra, |_, _| false)
    }
    fn validated(
        r: Recipe,
        extra: Advanced,
        known: impl Fn(&str, decal::ImageKind) -> bool,
    ) -> anyhow::Result<Self> {
        use anyhow::ensure;
        extra.validate()?;
        for mark in &extra.decals {
            for (id, kind) in mark.textures() {
                ensure!(
                    known(id, kind),
                    "unknown decal image {id:?} of type {kind:?}, load it with Landscape::decal_textures and use Landscape::parse_effect"
                );
            }
        }
        ensure!(
            (1..=MAX_LAYERS).contains(
                &(r.layers.len()
                    + r.fields.len()
                    + extra.decals.len()
                    + extra.volumes.len()
                    + usize::from(extra.debris.is_some()))
            ) && (0.0..=120.).contains(&r.flight)
                && r.height.abs() <= 1000.,
            "invalid effect envelope"
        );
        for (i, f) in r.fields.iter().enumerate() {
            ensure!((1..=1024).contains(&f.blocks), "fields[{i}].blocks must be 1..=1024");
            ensure!((DT..=120.).contains(&f.duration) || f.duration == f32::INFINITY,
                "fields[{i}].duration must be {DT}..=120 seconds or 'forever', got {}", f.duration);
            ensure!((DT..=120.).contains(&f.cycle), "fields[{i}].cycle must be {DT}..=120 seconds");
            ensure!((0.0..=120.).contains(&f.delay), "fields[{i}].delay must be 0..=120 seconds");
            ensure!((0.0..=512.).contains(&f.spread), "fields[{i}].spread must be 0..=512");
            ensure!((0.0..=20.).contains(&f.curl), "fields[{i}].curl must be 0..=20");
            ensure!(f.drift.length() <= 100., "fields[{i}].drift length must be at most 100");
            ensure!(f.offset.length() <= 1000., "fields[{i}].offset length must be at most 1000");
            ensure!((0.0001..=1.).contains(&f.radius), "fields[{i}].radius must be 0.0001..=1");
            ensure!(f.color.is_finite() && f.color.min_element() >= 0.
                && f.color.max_element() <= 512. && f.color.w <= 1.,
                "fields[{i}].color requires RGB in 0..=512 and alpha in 0..=1");
        }
        for (i, l) in r.layers.iter().enumerate() {
            ensure!(
                l.burst <= 8192
                    && (0.0..=8192.).contains(&l.rate)
                    && (DT..=120.).contains(&l.life)
                    && (0.0..=120.).contains(&l.duration)
                    && (0.0..=120.).contains(&l.delay)
                    && (0.0..=0.95).contains(&l.jitter)
                    && l.bounce.is_none_or(|v| (0.0..=1.).contains(&v))
                    && l.size.iter().all(|x| (0.0..=256.).contains(x))
                    && l.color.iter().all(|c| c.min_element() >= 0.
                        && c.max_element() <= 512.
                        && c.is_finite()
                        && c.w <= 1.)
                    && l.offset.length() <= 1000.
                    && l.velocity.length() <= 1000.
                    && [l.radial, l.gravity, l.vortex, l.attraction, l.spin]
                        .iter()
                        .all(|x| x.abs() <= 1000.)
                    && [
                        l.spread,
                        l.scatter,
                        l.drag,
                        l.turbulence,
                        l.light,
                        l.stretch
                    ]
                    .iter()
                    .all(|x| (0.0..=1000.).contains(x)),
                "invalid values in layer {i}"
            );
            ensure!((0.0..=0.1).contains(&l.seen), "seen must be 0..=0.1 of the picture in layer {i}");
            ensure!(
                l.orbit == 0. || (l.follow && (0.0..=100.).contains(&l.orbit)),
                "orbit needs follow and at most 100 metres in layer {i}"
            );
            ensure!(
                l.on_hit.is_none() || l.bounce.is_some(),
                "on_hit requires bounce in layer {i}"
            );
            ensure!(
                !l.follow || (l.bounce.is_none() && l.spread == 0.),
                "follow pins a particle to its anchor in layer {i}"
            );
            ensure!(
                l.anchor != Anchor::Flight || r.flight > 0.,
                "flight needs travel time"
            );
            ensure!(
                l.anchor != Anchor::Contact
                    || (l.rate == 0.
                        && l.delay == 0.
                        && !l.follow
                        && l.on_hit.is_none()
                        && l.on_death.is_none()),
                "contact layer {i} must be a terminal burst"
            );
            for j in [l.on_hit, l.on_death].into_iter().flatten() {
                ensure!(
                    r.layers.get(j).is_some_and(|s| s.anchor == Anchor::Contact),
                    "invalid child of layer {i}"
                );
            }
        }
        Ok(Self(Arc::new(r), Arc::new(extra)))
    }
    pub fn eruption() -> Self {
        Self::parse(include_str!("vfx/eruption.json")).unwrap()
    }
    pub fn cinders() -> Self {
        Self::parse(include_str!("vfx/cinders.json")).unwrap()
    }
    pub fn storm() -> Self {
        Self::parse(include_str!("vfx/storm.json")).unwrap()
    }
    pub fn ember() -> Self {
        Self::parse(include_str!("vfx/ember.json")).unwrap()
    }
    pub fn ward() -> Self {
        Self::parse(include_str!("vfx/ward.json")).unwrap()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Handle(u64);
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub alive: usize,
    pub systems: usize,
    pub dropped: u64,
    /// Subset of dropped particles belonging to non-detail cue layers.
    pub cue_drops: u64,
    /// Valid gameplay cues refused because all system slots were occupied.
    pub cue_refusals: u64,
    pub collisions: u64,
    pub children: u64,
    pub skipped_ticks: u64,
}
#[derive(Debug, PartialEq)]
struct Particle {
    p: Vec3,
    v: Vec3,
    age: f32,
    life: f32,
    layer: usize,
    phase: f32,
    mist_slot: u8,
    hit: bool,
}
struct Cast {
    cue: bool,
    placed: bool,
    next_mist: u8,
    shaft_dust: bool,
    id: Handle,
    effect: Effect,
    from: Vec3,
    to: Vec3,
    tick: u32,
    launch_origin: Vec3,
    flight_start: f32,
    flight_progress: Option<f32>,
    fragments: std::cell::RefCell<Option<debris::State>>,
    normal: Option<Vec3>,
    /// The floor under its flat marks (flat.rs).
    laid: Vec<flat::Laid>,
    plane: glam::Quat,
    field_seed: u32,
    seed: u32,
    particles: Vec<Particle>,
    stopped: bool,
    /// How much of it shows, 0 to 1 (`Vfx::fade`).
    strength: f32,
}
impl Cast {
    fn progress(&self, t: f32) -> f32 {
        self.flight_progress.unwrap_or_else(|| {
            ((t - self.flight_start) / self.effect.0.flight.max(f32::MIN_POSITIVE)).clamp(0., 1.)
        })
    }
    /// Which way the flight goes now, along its arc.
    fn way(&self) -> Vec3 {
        let f = self.progress(self.tick as f32 * DT);
        self.to - self.from + Vec3::Y * (4. * self.effect.0.height * (1. - 2. * f))
    }
    fn anchor(&self, a: Anchor, t: f32) -> Vec3 {
        match a {
            Anchor::Source => self.from,
            Anchor::Flight => {
                let f = self.progress(t);
                self.from.lerp(self.to, f) + Vec3::Y * (4. * self.effect.0.height * f * (1. - f))
            }
            _ => self.to,
        }
    }
    fn random(&mut self) -> f32 {
        self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.seed >> 8) as f32 / 16777216.
    }
    fn emit(&mut self, layer: usize, p: Vec3, count: usize, ctx: &mut Step) {
        let r = self.effect.0.clone();
        let l = &r.layers[layer];
        if l.detail && !ctx.detail {
            return;
        }
        let protected = self.cue && !l.detail;
        let held = if protected {
            0
        } else {
            ctx.cue_slots.saturating_sub(ctx.cue_live)
        };
        let available = ctx
            .free
            .saturating_sub(held.max(if l.detail { ctx.reserve } else { 0 }));
        let n = count.min(available);
        if protected {
            ctx.cue_live += n;
            ctx.stats.cue_drops += (count - n) as u64;
        }
        ctx.stats.dropped += (count - n) as u64;
        ctx.free -= n;
        if l.anchor == Anchor::Contact {
            ctx.stats.children += n as u64;
        }
        for i in 0..n {
            let mut phase = self.random() * TAU;
            let dir = Vec3::new(phase.cos(), 0., phase.sin());
            let radius = if l.ring { 1. } else { self.random().sqrt() } * l.spread;
            let y = self.random() * 2. - 1.;
            let a = self.random() * TAU;
            let noise = Vec3::new(a.sin(), 0., a.cos()) * (1. - y * y).sqrt() + Vec3::Y * y;
            let v = l.velocity + dir * l.radial + noise * (l.scatter * self.random().cbrt());
            let life = l.life * (1. - l.jitter * self.random());
            if l.orbit > 0. {
                phase = TAU * i as f32 / n as f32;
            }
            // Keep each puff in the same subset for its whole life, even when
            // older puffs retire. Leave the simulation and random stream intact.
            let mist = l.shape == Shape::Mist || (l.shape == Shape::Spark && !self.effect.1.volumes.is_empty());
            let mist_slot = if self.placed && mist {
                let slot = self.next_mist;
                self.next_mist = (slot + 1) % smoke::PUFFS;
                slot
            } else { 0 };
            self.particles.push(Particle {
                mist_slot,
                p: p + l.offset + dir * radius,
                v,
                life,
                age: 0.,
                layer,
                phase,
                hit: false,
            });
        }
    }
    fn step(&mut self, ctx: &mut Step) -> bool {
        let r = self.effect.0.clone();
        let t = self.tick as f32 * DT;
        let mut pending = !self.stopped && r.fields.iter().any(|f| t < f.delay + f.duration);
        if !self.stopped {
            // Snapshot at launch even when rendering is skipped or detail is off.
            if self
                .effect
                .1
                .debris
                .as_ref()
                .is_some_and(|d| self.tick == (d.delay * HZ).round() as u32)
            {
                self.launch_origin = self.to;
            }
            for (i, l) in r.layers.iter().enumerate() {
                if l.anchor == Anchor::Contact {
                    continue;
                }
                let start = (l.delay * HZ).round() as u32;
                if self.tick < start {
                    pending = true;
                    continue;
                }
                let k = self.tick - start;
                let duration = (l.duration * HZ).round() as u32;
                let mut n = if k == 0 { l.burst as usize } else { 0 };
                if k < duration {
                    pending = true;
                    let total = |j: u32| (j as f64 * l.rate as f64 / HZ as f64) as usize;
                    n += total(k + 1) - total(k);
                }
                if n > 0 {
                    self.emit(i, self.anchor(l.anchor, t), n, ctx);
                }
            }
        }
        self.tick = self.tick.saturating_add(1);
        let from = self.from;
        let to = self.to;
        let flight = self.anchor(Anchor::Flight, t + DT);
        let way = self.way().normalize_or(Vec3::X);
        let side = way.cross(Vec3::Y).normalize_or(Vec3::Z);
        let events = &mut ctx.events;
        self.particles.retain_mut(|p| {
            let l = &r.layers[p.layer];
            let center = match l.anchor {
                Anchor::Flight => flight,
                Anchor::Source => from,
                _ => to,
            };
            if l.follow {
                let (sin, cos) = (p.phase + p.age * l.spin).sin_cos();
                p.p = center + l.offset + (side * cos + side.cross(way) * sin) * l.orbit;
            } else {
                let d = center - p.p;
                let a = p.phase + p.age * 5.;
                let turbulence = if l.turbulence > 0. {
                    Vec3::new(a.cos(), (a * 1.7).sin(), a.sin()) * l.turbulence
                } else {
                    Vec3::ZERO
                };
                p.v += (Vec3::Y * l.gravity
                    + d * l.attraction
                    + d.cross(Vec3::Y) * l.vortex
                    + turbulence)
                    * DT;
                if let Some(field) = ctx.dynamics.acceleration {
                    let force = field(p.p);
                    if force.is_finite() {
                        p.v += DT * force;
                    }
                }
                p.v /= 1. + DT * l.drag;
                let prev = p.p;
                p.p += p.v * DT;
                if let Some(b) = l.bounce {
                    let floor = ctx
                        .dynamics
                        .floor
                        .map_or(to.y, |height| height(p.p.x, p.p.z));
                    let mut contact = None;
                    if p.p.y <= floor && p.v.y < 0. && floor.is_finite() {
                        let fraction = ((prev.y - floor) / (-p.v.y * DT)).clamp(0., 1.);
                        let mut point = prev.lerp(p.p, fraction);
                        point.y = floor;
                        contact = Some((fraction, point, Vec3::Y));
                    }
                    if let Some(sweep) = ctx.dynamics.sweep
                        && let Some(hit) = sweep(prev, p.p)
                        && (0.0..=1.0).contains(&hit.fraction)
                        && contact.is_none_or(|(t, _, _)| hit.fraction < t)
                        && let Some(n) = hit.normal.try_normalize()
                        && n.dot(p.v) < 0.
                    {
                        contact = Some((hit.fraction, prev.lerp(p.p, hit.fraction), n));
                    }
                    if let Some((fraction, point, normal)) = contact {
                        if !p.hit {
                            p.hit = true;
                            ctx.stats.collisions += 1;
                            (ctx.impact)(Impact {
                                cast: self.id,
                                layer: p.layer,
                                point,
                                normal,
                                velocity: p.v,
                            });
                            if let Some(j) = l.on_hit {
                                events.push((j, point));
                            }
                        }
                        let incoming = p.v.dot(normal);
                        let outgoing = -incoming * b;
                        p.v += normal * (if outgoing < 0.12 { 0. } else { outgoing } - incoming);
                        p.p = point + p.v * ((1. - fraction) * DT);
                    }
                }
            }
            p.age += DT;
            if p.age >= p.life || !p.p.is_finite() || !p.v.is_finite() {
                if let Some(j) = l.on_death.filter(|_| p.p.is_finite()) {
                    events.push((j, p.p));
                }
                if self.cue && !l.detail {
                    ctx.cue_live -= 1;
                }
                ctx.free += 1;
                return false;
            }
            true
        });
        while let Some((j, p)) = ctx.events.pop() {
            if !self.stopped {
                self.emit(j, p, r.layers[j].burst as usize, ctx);
            }
        }
        pending || !self.particles.is_empty() || (!self.stopped && self.effect.1.pending(t + DT))
    }
}

struct Step<'a> {
    stats: &'a mut Stats,
    free: usize,
    reserve: usize,
    cue_slots: usize,
    cue_live: usize,
    detail: bool,
    events: &'a mut Vec<(usize, Vec3)>,
    dynamics: Dynamics<'a>,
    impact: &'a mut dyn FnMut(Impact),
}
/// Shared by the water material and its depth-traced reflection. First row
/// is (clock, count, 0, 0), then up to eight (x, y, z, start) rows.
#[derive(Clone, Copy, Default)]
pub(crate) struct Ripples {
    pub data: [[f32; 4]; 9],
}

impl Ripples {
    pub fn nearest(mut impacts: Vec<(Vec3, f64)>, eye: Vec3, now: f64) -> Self {
        impacts.retain(|&(_, start)| (0.0..1.5).contains(&(now - start)));
        impacts.sort_by(|a, b| a.0.distance_squared(eye).total_cmp(&b.0.distance_squared(eye)));
        // Rebase both timestamps together to preserve precision during long sessions.
        let origin = (now / 60.).floor() * 60.;
        let mut frame = Self::default();
        frame.data[0] = [(now - origin) as f32, impacts.len().min(8) as f32, 0., 0.];
        for (row, (p, start)) in frame.data[1..].iter_mut().zip(impacts) {
            *row = p.extend((start - origin) as f32).to_array();
        }
        frame
    }
}

pub struct Vfx {
    pub(crate) ripples: Ripples,
    pub(crate) falls: Vec<falls::Fall>,
    /// The great falls of the open land and the second they are in.
    pub(crate) veils: (std::sync::Arc<[Veil]>, f32),
    /// Smokes far from the eye, set anew each frame as the falls are.
    pub(crate) smokes: Vec<smoke::Smoke>,
    /// Blocks of motes in the air of a place, laid anew each frame (landscape/environment.rs).
    pub(crate) motes: Vec<[[f32; 4]; 4]>,
    casts: Vec<Cast>,
    next: u64,
    capacity: usize,
    cue_slots: usize,
    cue_systems: usize,
    remainder: f64,
    stats: Stats,
    events: Vec<(usize, Vec3)>,
    pub detail: bool,
    /// Maximum visible GPU blocks of 128 particles each. Hard limit 1024.
    pub field_budget: usize,
    pub debris_budget: u32,
    debris_boxes: Vec<(Vec3, Vec3)>,
    /// Maximum visible volumes, nearest first. Zero disables ray marching.
    pub volume_budget: usize,
    /// Samples along each ray per volume, clamped to 4..=32.
    pub volume_steps: u32,
    /// Layers out of six to draw in ambient plumes and placed mist.
    pub mist_layers: u8,
    /// How many effects cast real light, nearest first, and how many metres it reaches. Every
    /// surface pixel within reach pays for each of them, far more than for the effect itself.
    pub light_budget: usize,
    pub light_reach: f32,
    /// What lights volumes in a lit interior. None draws them at their own
    /// brightness, as an open scene under the sky wants.
    pub media_light: Option<MediaLight>,
}
/// The light that falls on smoke, fog and dust in a lit interior: the air's
/// ambient and the lamps shaded this frame. A volume's colour is multiplied by
/// the light at its centre, so fog far from any lamp stays dark; its own heat
/// glow is not.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaLight {
    pub ambient: Vec3,
    pub lamps: Vec<crate::lights::Light>,
}
impl MediaLight {
    /// Light a cloud at `p` sends on: the ambient, plus a quarter of each lamp
    /// as `lights.wgsl`'s `local_light_at` gives it on a face turned towards
    /// the lamp, since a cloud scatters into every direction where a wall
    /// sends its light back into one half.
    pub fn at(&self, p: Vec3) -> Vec3 {
        let mut lamps = Vec3::ZERO;
        for l in &self.lamps {
            let delta = l.position - p;
            let d2 = delta.length_squared();
            let r = d2.sqrt() / l.range.max(1e-3);
            if r >= 1. {
                continue;
            }
            let window = (1. - r.powi(4)).clamp(0., 1.);
            let cone = l.cone.as_ref().map_or(1., |c| {
                let dir = -delta / d2.sqrt().max(1e-6);
                let outer = c.outer.cos();
                smoothstep(outer, c.inner.cos().max(outer + 1e-4), dir.dot(c.direction.normalize()))
            });
            lamps += l.color * (window * window / (1. + d2)) * cone;
        }
        self.ambient + lamps * 0.25
    }
}
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
impl Default for Vfx {
    fn default() -> Self {
        Self::new(8192)
    }
}
impl Vfx {
    /// Retire all systems without changing quality, budgets or reusing ids.
    pub fn clear(&mut self) {
        self.falls.clear();
        self.veils = Default::default();
        self.smokes.clear();
        self.motes.clear();
        self.ripples = Ripples::default();
        self.casts.clear();
        self.events.clear();
        self.remainder = 0.;
        self.stats = Stats::default();
    }
    pub fn new(capacity: usize) -> Self {
        Self {
            falls: vec![],
            veils: Default::default(),
            smokes: vec![],
            motes: vec![],
            ripples: Ripples::default(),
            casts: vec![],
            next: 0,
            capacity: capacity.min(65536),
            cue_slots: 0,
            cue_systems: 0,
            remainder: 0.,
            stats: Stats::default(),
            events: vec![],
            detail: true,
            field_budget: 256,
            debris_budget: 32768,
            debris_boxes: Vec::new(),
            volume_budget: 8,
            volume_steps: 20,
            mist_layers: smoke::PUFFS,
            light_budget: 16,
            light_reach: 6.,
            media_light: None,
        }
    }
    /// Reserve admission for gameplay cues. Call before filling the pool.
    /// Existing casts and particles are never evicted. Zero restores shared admission.
    pub fn reserve_cues(&mut self, systems: usize, particles: usize) {
        self.cue_systems = systems.min(MAX_SYSTEMS);
        self.cue_slots = particles.min(self.capacity);
    }
    fn ordinary_slots(&self) -> usize {
        let held = if self.cue_systems == 0 {
            0
        } else {
            self.cue_systems
                .saturating_sub(self.casts.iter().filter(|c| c.cue).count())
        };
        (MAX_SYSTEMS - self.casts.len()).saturating_sub(held)
    }
    /// Only non-detail layers can spend the protected particle budget.
    pub fn play_cue(&mut self, effect: &Effect, from: Vec3, to: Vec3, seed: u32) -> Option<Handle> {
        self.start(effect, from, to, seed, true)
    }
    pub fn play(&mut self, effect: &Effect, from: Vec3, to: Vec3, seed: u32) -> Option<Handle> {
        self.start(effect, from, to, seed, false)
    }
    pub(crate) fn play_placed(&mut self, effect: &Effect, from: Vec3, to: Vec3, seed: u32) -> Option<Handle> {
        let handle = self.play(effect, from, to, seed)?;
        self.casts.last_mut().unwrap().placed = true;
        Some(handle)
    }
    pub(crate) fn play_shaft_dust(&mut self, effect: &Effect, from: Vec3, to: Vec3, seed: u32) -> Option<Handle> {
        let handle = self.play(effect, from, to, seed)?;
        self.casts.last_mut().unwrap().shaft_dust = true;
        Some(handle)
    }
    fn start(
        &mut self,
        effect: &Effect,
        from: Vec3,
        to: Vec3,
        seed: u32,
        cue: bool,
    ) -> Option<Handle> {
        if !from.is_finite() || !to.is_finite() {
            return None;
        }
        if self.casts.len() == MAX_SYSTEMS || (!cue && self.ordinary_slots() == 0) {
            self.stats.cue_refusals += u64::from(cue);
            return None;
        }
        if self.casts.is_empty() {
            self.remainder = 0.;
        }
        self.next += 1;
        let id = Handle(self.next);
        self.casts.push(Cast {
            cue,
            placed: false,
            next_mist: 0,
            shaft_dust: false,
            id,
            effect: effect.clone(),
            from,
            to,
            tick: 0,
            launch_origin: to,
            flight_start: 0.,
            flight_progress: None,
            fragments: Default::default(),
            normal: None,
            laid: vec![],
            plane: glam::Quat::IDENTITY,
            field_seed: seed,
            seed,
            particles: vec![],
            stopped: false,
            strength: 1.,
        });
        Some(id)
    }
    // Starts append increasing handles. Expiry and stop preserve their order.
    // Avoid a scan of all systems for each moving emitter and fading puff.
    fn cast_index(&self, id: Handle) -> Option<usize> {
        self.casts.binary_search_by_key(&id.0, |c| c.id.0).ok()
    }
    fn cast_mut(&mut self, id: Handle) -> Option<&mut Cast> {
        let i = self.cast_index(id)?;
        self.casts.get_mut(i)
    }
    /// Face all wave and sigil layers towards a surface normal, keeping
    /// their authored spin in that plane. Does not rotate particle paths.
    pub fn face(&mut self, id: Handle, normal: Vec3) -> bool {
        let Some(n) = normal.try_normalize() else {
            return false;
        };
        let Some(cast) = self.cast_mut(id) else {
            return false;
        };
        cast.plane = glam::Quat::from_rotation_arc(Vec3::Y, n);
        true
    }
    /// Update a projectile's destination without changing its release point.
    pub fn aim(&mut self, id: Handle, to: Vec3) -> bool {
        if let Some(cast) = self.cast_mut(id).filter(|_| to.is_finite()) {
            cast.to = to;
            return true;
        }
        false
    }
    /// Sample a projectile on an external clock while keeping the release point
    /// fixed. Particle lifetimes still run on the effect clock.
    pub fn sample_flight(&mut self, id: Handle, to: Vec3, progress: f32) -> bool {
        if !to.is_finite() || !progress.is_finite() {
            return false;
        }
        let Some(cast) = self.cast_mut(id) else {
            return false;
        };
        cast.to = to;
        cast.flight_progress = Some(progress.clamp(0., 1.));
        true
    }

    pub fn retarget(&mut self, id: Handle, from: Vec3, to: Vec3) -> bool {
        if let Some(c) = self.cast_mut(id).filter(|_| from.is_finite() && to.is_finite())
        {
            c.from = from;
            c.to = to;
            return true;
        }
        false
    }
    /// Show only a part of a cast, from 0 to 1: its particles, fields, volumes and lights. Decals
    /// and debris stay as they are.
    pub fn fade(&mut self, id: Handle, strength: f32) -> bool {
        let Some(cast) = self.cast_mut(id).filter(|_| strength.is_finite()) else {
            return false;
        };
        cast.strength = strength.clamp(0., 1.);
        true
    }
    pub fn stop(&mut self, id: Handle, immediate: bool) {
        if immediate {
            if let Some(i) = self.cast_index(id) { self.casts.remove(i); }
        } else if let Some(c) = self.cast_mut(id) {
            c.stopped = true;
        }
    }
    /// A flight has arrived: what is pinned to it goes, sparks and smoke it left live out their time.
    pub fn land(&mut self, id: Handle) {
        if let Some(c) = self.cast_mut(id) {
            c.stopped = true;
            let r = c.effect.0.clone();
            c.particles.retain(|p| !r.layers[p.layer].follow);
        }
    }
    /// Whether this handle still has a live cast in the pool.
    /// Where a cast that still plays starts.
    pub fn origin(&self, id: Handle) -> Option<Vec3> {
        self.cast_index(id).map(|i| self.casts[i].from)
    }
    pub fn alive(&self, id: Handle) -> bool {
        self.cast_index(id).is_some()
    }
    pub fn stats(&self) -> Stats {
        Stats {
            alive: self.casts.iter().map(|c| c.particles.len()).sum(),
            systems: self.casts.len(),
            ..self.stats
        }
    }
    pub fn advance(&mut self, dt: f32) {
        self.advance_over(dt, None);
    }
    /// Use instead of advance when sampling a game height field.
    pub fn advance_over(&mut self, dt: f32, floor: Option<&dyn Fn(f32, f32) -> f32>) {
        self.advance_in(
            dt,
            Dynamics {
                floor,
                ..Default::default()
            },
            |_| {},
        );
    }
    /// Advance the fixed clock and report first contact once per particle.
    pub fn advance_in(&mut self, dt: f32, dynamics: Dynamics<'_>, mut impact: impl FnMut(Impact)) {
        if !dt.is_finite() || dt <= 0. || self.casts.is_empty() {
            return;
        }
        self.remainder += dt as f64 * HZ as f64;
        let ticks = (self.remainder + 1e-6).floor();
        self.remainder -= ticks;
        self.stats.skipped_ticks = self
            .stats
            .skipped_ticks
            .saturating_add((ticks as u64).saturating_sub(60));
        let free = self.capacity - self.stats().alive;
        let mut ctx = Step {
            stats: &mut self.stats,
            free,
            reserve: (self.capacity / 16).min(256),
            cue_slots: self.cue_slots,
            cue_live: self
                .casts
                .iter()
                .filter(|c| c.cue)
                .map(|c| {
                    c.particles
                        .iter()
                        .filter(|p| !c.effect.0.layers[p.layer].detail)
                        .count()
                })
                .sum(),
            detail: self.detail,
            events: &mut self.events,
            dynamics,
            impact: &mut impact,
        };
        for _ in 0..(ticks as u32).min(60) {
            self.casts.retain_mut(|c| c.step(&mut ctx));
        }
    }
}
