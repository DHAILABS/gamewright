//! A block-out level drawn as the game draws it, shared by the level viewer
//! and Design Mode's place view.
mod cracks;
mod cover;
mod daylight;
mod holes;
mod lod;
mod moving;
mod rooms;
pub use moving::{Carrier, Move, Rider};
pub(super) mod terrain;
pub use terrain::{floor_at, step_on, foot_height, steep_height, walking_eye, walk_on, rock_stands_out, inside as inside_terrain};
use crate::waiting::Progress;
use lod::Posed;
pub use lod::{FigureView, ModelStats};
use super::{Quality, architecture::Ground};
pub use super::effects::{EFFECTS_NEAR, EffectKind, Effects, PlacedEffects};
use crate::{
    landscape::{Batch, Camera, CullStats, cells::Cells, cheaper, shelf, still, crowd::PoseBounds, Fog, Interior, Landscape, Sight},
    lights::Light,
    overlay::Overlay,
    post::{Bloom, Settings, Tonemap},
    renderer::Renderer,
};
use anyhow::{Context, Result, bail};
use glam::{Affine3A, Quat, Vec2, Vec3, Vec3Swizzles, vec2, vec3};
use gw_assets::{
    blockout::{Collider, Lantern, Level, Plan},
    zone_ground::{TravelBinding, TravelParameters},
    motion::{Motion, Heat},
    rigid::Painted,
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

/// Eye height of a standing player above the floor, in metres.
pub const EYE: f32 = 1.65;
/// Horizontal radius of a walking player, in metres.
pub const RADIUS: f32 = 0.3;
/// Headroom a standing player needs above the feet, in metres.
pub const HEIGHT: f32 = 1.8;
/// Highest ledge a walking player climbs in one step, in metres.
pub const STEP: f32 = 0.55;
/// Downward acceleration while falling, in metres per second squared.
pub const GRAVITY: f32 = 20.;

/// The level's mesh on a quiet stage: even fill light, a low sun, a stone
/// ground well under the level and a lantern at the eye, so an enclosed
/// dungeon is never black.
pub struct LevelStage {
    pub land: Landscape,
    cover: cover::Cover,
    /// Milliseconds the last frame spent on moving the ground and plants along.
    streaming_ms: f32,
    contact_centre: Vec2,
    /// What the ground's shade was baked from, and whether with the plants.
    contact_boxes: Vec<(Vec3,Vec3)>,
    contact_plants: bool,
    terrain: Option<std::sync::Arc<gw_assets::blockout::TerrainData>>,
    wet_ground: bool,
    mesh: Vec<[f32; 6]>,
    /// The level's boxes, to measure how high a face stands above its floor
    /// for coats.
    solids: Vec<Collider>,
    uv: Vec<[f32; 2]>,
    paint: Vec<u16>,
    normals: Vec<[f32; 3]>,
    surfaces: Surfaces,
    /// The level's own batch first, then the models'. The level's keeps its
    /// slot while a cut leaves nothing of it, so later indices hold.
    batches: Vec<Batch>,
    level: bool,
    /// What the models are made of, on the card only near the eye.
    stock: shelf::Stock,
    /// Each rigid model's batch and instances. Mask indices follow
    /// `Models::placed`, then `Models::plant_positions`.
    placements: Vec<(usize, Vec<(usize, Affine3A)>)>,
    /// Those of them that move.
    movers: Vec<moving::Mover>,
    // Per batch: placement entry, motion table address, travel of the origin.
    machines: crate::landscape::FastMap<usize, Vec<(usize, usize, f32)>>,
    parts: crate::landscape::FastMap<usize, Vec<usize>>,
    rigid_at: crate::landscape::FastMap<usize, (usize, usize)>,
    /// For each of `placements` where its batch has each entry, or `u32::MAX` for one not drawn.
    slots: Vec<Vec<u32>>,
    rooms: rooms::View,
    /// The lights and effects that something else carries.
    riders: Vec<Rider>,
    /// The world's time in seconds, from a host that has one.
    time: Option<f64>,
    crack_ceilings: Vec<u16>,
    ceiling_plants: crate::landscape::FastSet<usize>,
    hide_ceiling_cracks: bool,
    /// Which placements are drawn, in mask order. Every one
    /// when `None`. Hidden ones cost nothing on the GPU.
    shown: Option<Vec<bool>>,
    /// Colour multipliers of single rigid placements, by mask index. The rest are white.
    tints: crate::landscape::FastMap<usize, [f32; 3]>,
    heat: crate::landscape::FastMap<usize, Heat>,
    /// Single placements that are not drawn, by mask index, whatever `shown` says.
    hidden: crate::landscape::FastSet<usize>,
    model_ranges: Vec<Option<lod::RangeRule>>,
    ends: crate::landscape::change::Ends,
    all_models: bool,
    posed: Vec<Posed>,
    pose_frame: usize,
    model_stats: ModelStats,
    cpu: [usize; 6],
    lamp_rank: Vec<(usize, f32, f32)>,
    /// Seconds of clip played.
    clock: f32,
    /// The plan's lights, drawn instead of the sun and the eye's lamp when lit.
    lighting: Lighting,
    /// The player's lantern from the plan, or the default when the plan has none.
    lantern: Option<Lantern>,
    /// Whether the player's lantern is switched on (lit views only).
    lantern_on: bool,
    /// Who carries the lantern: their feet and heading. The eye does when there is none.
    bearer: Option<(Vec3, f32)>,
    /// Current interior air, blending over 1 s when the eye changes room.
    air: AirBlend,
    lit: bool,
    /// Whether the nearest lights that cast shadows do: costly, off by default.
    shadows: bool,
    /// Connected upward water surfaces under the cut, for screen-space reflection.
    water_bodies: Vec<WaterBody>,
    /// How many of them, from the first, are the level's own. The rest are models.
    level_water: usize,
    model_water: ModelWater,
    /// Whether the most prominent water body gets lens screen-space reflection.
    water_reflection: bool,
    /// Caller parallax switch (on by default). Also turns off under
    /// `Effects::Off` or when the plan sets `"parallax": false`.
    parallax_enabled: bool,
    /// Plan-placed visual effects (flames, falls, drips, shafts, presets, recipes).
    effects: PlacedEffects,
    /// Which placed effects play.
    effects_mode: Effects,
    /// Whether effects play beyond 40 m from the eye.
    all_effects: bool,
    /// Marker index currently selected/dragged in Design Mode (always plays in Lights mode).
    selected_marker: Option<usize>,
    pub low: Vec3,
    pub high: Vec3,
    cut: Option<f32>,
}

/// What a game adds to one frame of a stage, for `LevelStage::draw_with`.
pub struct Guests<'a> {
    /// The game's own batches: heroes, creatures, gear. They pass through the
    /// stage's shadows, light and haze, and come back in the same order.
    pub models: &'a mut Vec<Batch>,
    /// Lights for this frame, beside the plan's lamps.
    pub lights: &'a [Light],
    /// The player's feet. The near sun shadows and the choice of nearest
    /// lights centre here, not on a third-person camera's eye.
    pub focus: Vec3,
}

/// A plan file read with the models its `model:` markers place and the
/// surfaces its palette names.
pub struct Place {
    pub level: Level,
    pub plan: Option<Plan>,
    pub models: Models,
    pub surfaces: Surfaces,
    /// Palette names in slot order.
    pub palette: Vec<String>,
    /// The lights its models and `light:` marks give, for a lit view.
    pub lighting: Lighting,
    /// The visual effects its `effect:` marks and lights give.
    pub effects: PlacedEffects,
    /// Status of each entry in the plan's tweak file, in file order.
    pub tweaks: Vec<gw_assets::blockout::tweak::Status>,
    /// The plan as written along with its tweak file and statuses, for editors.
    pub read: Option<gw_assets::blockout::Read>,
}

/// A plan's lights where they stand in the level, for a lit view.
#[derive(Clone, Debug, Default)]
pub struct Lighting {
    pub lamps: Vec<Lamp>,
    /// Linear RGB everywhere: the plan's ambient colour times its strength.
    pub ambient: Option<Vec3>,
    /// The air: its colour and density per metre.
    pub fog: Option<(Vec3, f32)>,
    /// Named rooms with ambient light and fog of their own.
    pub rooms: Vec<RoomAir>,
    /// The player's lantern, if the plan gave one.
    pub lantern: Option<Lantern>,
}

/// Ambient light and fog at a point, with the room that gives them if any.
#[derive(Clone, Debug, PartialEq)]
pub struct Air {
    /// Linear RGB everywhere: colour times strength.
    pub ambient: Vec3,
    /// Fog colour and density per metre, when present.
    pub fog: Option<(Vec3, f32)>,
    /// Name of the room supplying this air, or `None` for the place's own.
    pub room: Option<String>,
}

/// One named room's own air and its collision boxes.
#[derive(Clone, Debug)]
pub struct RoomAir {
    pub name: String,
    /// Linear RGB everywhere: colour times strength.
    pub ambient: Vec3,
    /// Fog colour and density per metre, when present.
    pub fog: Option<(Vec3, f32)>,
    solids: Vec<Collider>,
    columns: Columns,
}

impl RoomAir {
    /// Lowest underside of a box wholly above `eye` when this room also has a
    /// box wholly below `eye` in the same (X, Z) column.
    fn roof_over(&self, eye: Vec3) -> Option<f32> {
        let mut floor = false;
        let mut roof = f32::INFINITY;
        for i in self.columns.near(eye.x, eye.z) {
            let s = &self.solids[i];
            if eye.x >= s.min[0] && eye.x < s.max[0] && eye.z >= s.min[2] && eye.z < s.max[2] {
                if s.max[1] < eye.y {
                    floor = true;
                }
                if s.min[1] > eye.y {
                    roof = roof.min(s.min[1]);
                }
            }
        }
        (floor && roof.is_finite()).then_some(roof)
    }
}

/// Boxes by 2 m column of X and Z.
#[derive(Clone, Debug, Default)]
struct Columns(HashMap<(i32, i32), Vec<usize>>);

impl Columns {
    const SIZE: f32 = 2.;
    fn new(solids: &[Collider]) -> Self {
        let mut map: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        let cell = |v: f32| (v / Self::SIZE).floor() as i32;
        for (i, s) in solids.iter().enumerate() {
            for x in cell(s.min[0])..=cell(s.max[0]) {
                for z in cell(s.min[2])..=cell(s.max[2]) {
                    map.entry((x, z)).or_default().push(i);
                }
            }
        }
        Self(map)
    }
    /// Height above the floor below and depth below the roof above a point
    /// of a face, in metres; 100 where there is none. The point is probed
    /// 5 cm off the face along its normal `n` and 5 cm toward `middle`, the
    /// face's middle, so a corner where walls meet reads its own face.
    fn heights(&self, solids: &[Collider], p: Vec3, n: Vec3, middle: Vec3) -> [f32; 2] {
        let p = p + (middle - p).normalize_or_zero() * 0.05;
        let q = p + n * 0.05;
        let (mut floor, mut roof) = (f32::NEG_INFINITY, f32::INFINITY);
        for i in self.near(q.x, q.z) {
            let s = &solids[i];
            if q.x >= s.min[0] && q.x < s.max[0] && q.z >= s.min[2] && q.z < s.max[2] {
                if s.max[1] <= q.y + 1e-3 {
                    floor = floor.max(s.max[1]);
                }
                if s.min[1] >= q.y - 1e-3 {
                    roof = roof.min(s.min[1]);
                }
            }
        }
        // A wall open to the sky above measures from its own top: climb the
        // boxes stacked behind the face.
        let behind = p - n * 0.05;
        let holds = |s: &Collider, y: f32| {
            behind.x >= s.min[0] && behind.x < s.max[0] && behind.z >= s.min[2] && behind.z < s.max[2]
                && y >= s.min[1] - 1e-3 && y < s.max[1] + 1e-3
        };
        let mut top = behind.y;
        let walled = n.y.abs() < 0.5
            && self.near(behind.x, behind.z).any(|i| holds(&solids[i], behind.y));
        for _ in 0..64 {
            let Some(up) = self
                .near(behind.x, behind.z)
                .map(|i| &solids[i])
                .filter(|s| holds(s, top) && s.max[1] > top + 1e-3)
                .map(|s| s.max[1])
                .reduce(f32::max)
            else {
                break;
            };
            top = up;
        }
        let wall = if walled { top - p.y } else { f32::INFINITY };
        [(q.y - floor).clamp(0., 100.), (roof - q.y).min(wall).clamp(0., 100.)]
    }
    /// Depth of water below an upward water vertex `p` down to the block-out
    /// floor below, in metres. Probes 5 cm toward `middle` so edge vertices
    /// read the water column rather than an adjacent wall.
    fn water_depth(&self, solids: &[Collider], p: Vec3, middle: Vec3) -> f32 {
        let q = p + (middle - p).normalize_or_zero() * 0.05;
        let mut water_bottom = f32::INFINITY;
        for i in self.near(q.x, q.z) {
            let s = &solids[i];
            if q.x >= s.min[0] && q.x < s.max[0] && q.z >= s.min[2] && q.z < s.max[2] {
                if s.min[1] <= q.y - 1e-3 && s.max[1] >= q.y - 1e-3 {
                    water_bottom = water_bottom.min(s.min[1]);
                }
            }
        }
        let limit = if water_bottom.is_finite() {
            water_bottom + 1e-3
        } else {
            q.y - 1e-3
        };
        let mut floor = f32::NEG_INFINITY;
        for i in self.near(q.x, q.z) {
            let s = &solids[i];
            if q.x >= s.min[0] && q.x < s.max[0] && q.z >= s.min[2] && q.z < s.max[2] {
                if s.max[1] <= limit {
                    floor = floor.max(s.max[1]);
                }
            }
        }
        if floor.is_finite() {
            (q.y - floor).clamp(0., 100.)
        } else if water_bottom.is_finite() {
            (q.y - water_bottom).clamp(0., 100.)
        } else {
            100.
        }
    }
    /// Horizontal distance from a water vertex `p` to the nearest solid at the
    /// water's height (walls, piers, boulders rising through `p.y + 0.05`) or
    /// flush stone bank edge, in metres, capped at 100 m.
    fn water_shore(&self, solids: &[Collider], p: Vec3, banks: &BankEdges) -> f32 {
        let cx = (p.x / Self::SIZE).floor() as i32;
        let cz = (p.z / Self::SIZE).floor() as i32;
        let y = p.y;
        let mut best = 100.0f32;
        let max_ring = 5i32;
        for ring in 0..=max_ring {
            if ring > 1 && (ring as f32 - 1.) * Self::SIZE >= best {
                break;
            }
            for dx in -ring..=ring {
                for dz in -ring..=ring {
                    if ring > 0 && dx.abs() < ring && dz.abs() < ring {
                        continue;
                    }
                    if let Some(list) = self.0.get(&(cx + dx, cz + dz)) {
                        for &i in list {
                            let s = &solids[i];
                            if s.min[1] <= y + 0.05 && s.max[1] > y + 0.05 {
                                let ox = (s.min[0] - p.x).max(0.).max(p.x - s.max[0]);
                                let oz = (s.min[2] - p.z).max(0.).max(p.z - s.max[2]);
                                best = best.min(ox.hypot(oz));
                            }
                        }
                    }
                }
            }
        }
        best.min(banks.distance(p))
    }
    fn has_solid_at(&self, solids: &[Collider], x: f32, y: f32, z: f32) -> bool {
        self.near(x, z).any(|i| {
            let s = &solids[i];
            x >= s.min[0]
                && x < s.max[0]
                && z >= s.min[2]
                && z < s.max[2]
                && y >= s.min[1]
                && y <= s.max[1]
        })
    }
    fn near(&self, x: f32, z: f32) -> impl Iterator<Item = usize> + '_ {
        let key = (
            (x / Self::SIZE).floor() as i32,
            (z / Self::SIZE).floor() as i32,
        );
        self.0.get(&key).into_iter().flatten().copied()
    }
}

/// Seconds to move linearly from the shown air to a new air.
const AIR_BLEND: f32 = 1.;

/// Linear blend between airs as the eye moves between rooms.
#[derive(Clone, Debug, Default)]
struct AirBlend {
    shown: Option<Air>,
    from: Option<Air>,
    target: Option<Air>,
    elapsed: f32,
}

impl AirBlend {
    /// Advance toward `target` by `dt` seconds and return the air to draw.
    fn step(&mut self, target: Air, dt: f32) -> Air {
        let dt = dt.max(0.);
        let Some(mut shown) = self.shown.clone() else {
            self.shown = Some(target.clone());
            self.target = Some(target.clone());
            self.from = None;
            self.elapsed = 0.;
            return target;
        };
        let same = self
            .target
            .as_ref()
            .is_some_and(|t| t.ambient == target.ambient && t.fog == target.fog);
        if !same {
            self.from = Some(shown.clone());
            self.target = Some(target);
            self.elapsed = 0.;
        } else if let Some(t) = &mut self.target {
            t.room = target.room;
        }
        if let (Some(from), Some(to)) = (&self.from, &self.target) {
            self.elapsed += dt;
            if self.elapsed >= AIR_BLEND {
                shown = to.clone();
                self.from = None;
                self.elapsed = 0.;
            } else {
                shown = lerp_air(from, to, self.elapsed / AIR_BLEND);
            }
        } else if let Some(to) = &self.target {
            shown.room = to.room.clone();
        }
        self.shown = Some(shown.clone());
        shown
    }
    fn blending(&self) -> bool {
        self.from.is_some()
    }
    fn reset(&mut self) {
        *self = Self::default();
    }
}

fn lerp_air(from: &Air, to: &Air, t: f32) -> Air {
    let ambient = from.ambient.lerp(to.ambient, t);
    let fog = match (from.fog, to.fog) {
        (Some((c0, d0)), Some((c1, d1))) => {
            let d = d0 + (d1 - d0) * t;
            (d > 0.).then_some((c0.lerp(c1, t), d))
        }
        (None, Some((c1, d1))) => {
            let d = d1 * t;
            (d > 0.).then_some((c1, d))
        }
        (Some((c0, d0)), None) => {
            let d = d0 * (1. - t);
            (d > 0.).then_some((c0, d))
        }
        (None, None) => None,
    };
    Air {
        ambient,
        fog,
        room: to.room.clone(),
    }
}

fn interior(air: &Air) -> Interior {
    match air.fog {
        Some((color, per_metre)) if per_metre > 0. => {
            Interior::new(color, air.ambient).with_fog(Fog::Density { color, per_metre })
        }
        _ => Interior::new(air.ambient * 0.5, air.ambient),
    }
}

/// One light in the level.
#[derive(Clone, Debug, PartialEq)]
pub struct Lamp {
    /// The model or light id it comes from.
    pub source: String,
    pub at: Vec3,
    /// Linear RGB one metre away: colour times strength.
    pub color: Vec3,
    pub reach: f32,
    pub flicker: f32,
    pub shadow: bool,
    /// The hour never dims it.
    pub all_hours: bool,
    /// A spot's direction and its full width in radians.
    pub cone: Option<(Vec3, f32)>,
}

/// Lights shaded in one frame; past it the nearest to the eye are kept.
pub const LIGHTS_SHADED: usize = crate::lights::MAX;
/// The dark a lit view starts from when a plan gives no ambient.
pub const AMBIENT: Vec3 = vec3(0.028, 0.032, 0.04);

impl Lighting {
    /// Every light of every `model:` and `light:` mark, turned with its mark.
    pub fn load(plan: &Plan, level: &Level) -> Self {
        let parts = if plan.ambient.as_ref().is_some_and(|a| !a.rooms.is_empty()) {
            gw_assets::blockout::rooms(plan)
        } else { vec![] };
        Self::with_rooms(plan, level, &parts)
    }

    fn with_rooms(plan: &Plan, level: &Level, parts: &[gw_assets::blockout::RoomBox]) -> Self {
        let mut lamps = vec![];
        for marker in &level.markers {
            let (source, specs) = if let Some(id) = marker.model() {
                match plan.models.get(id) {
                    Some(m) => (id, m.lights.as_slice()),
                    None => continue,
                }
            } else if let Some(id) = marker.light() {
                match plan.lights.get(id) {
                    Some(l) => (id, std::slice::from_ref(l)),
                    None => continue,
                }
            } else {
                continue;
            };
            let turn = Quat::from_rotation_y(marker.angle());
            for l in specs {
                lamps.push(Lamp {
                    source: source.to_owned(),
                    at: Vec3::from(marker.position) + turn * Vec3::from(l.at),
                    color: Vec3::from(l.colour) * l.strength,
                    reach: l.reach,
                    flicker: l.flicker,
                    shadow: l.shadow,
                    all_hours: l.all_hours,
                    cone: l.cone.as_ref().map(|c| {
                        (
                            (turn * Vec3::from(c.toward)).normalize_or(Vec3::NEG_Y),
                            c.angle.to_radians(),
                        )
                    }),
                });
            }
        }
        let ambient = plan.ambient.as_ref();
        let mut rooms = vec![];
        if let Some(a) = ambient
            && !a.rooms.is_empty()
        {
            for entry in &a.rooms {
                let room_ambient = Vec3::from(entry.colour) * entry.strength;
                let room_fog = entry
                    .fog
                    .as_ref()
                    .filter(|f| f.density > 0.)
                    .map(|f| (Vec3::from(f.colour), f.density));
                for name in &entry.rooms {
                    let solids: Vec<_> = parts.iter().filter(|p| &p.id == name)
                        .flat_map(|p| p.solids.iter().copied()).collect();
                    let columns = Columns::new(&solids);
                    rooms.push(RoomAir {
                        name: name.clone(),
                        ambient: room_ambient,
                        fog: room_fog,
                        solids,
                        columns,
                    });
                }
            }
        }
        Self {
            lamps,
            ambient: ambient.map(|a| Vec3::from(a.colour) * a.strength),
            fog: ambient
                .and_then(|a| a.fog.as_ref())
                .filter(|f| f.density > 0.)
                .map(|f| (Vec3::from(f.colour), f.density)),
            rooms,
            lantern: plan.lantern.clone(),
        }
    }
    /// The ambient light and fog at `eye`: the holding room whose roof over
    /// the eye is lowest, or the place's own outside every named room.
    pub fn air_at(&self, eye: Vec3) -> Air {
        if let Some(room) = self
            .rooms
            .iter()
            .filter_map(|r| r.roof_over(eye).map(|roof| (roof, r)))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, r)| r)
        {
            return Air {
                ambient: room.ambient,
                fog: room.fog,
                room: Some(room.name.clone()),
            };
        }
        Air {
            ambient: self.ambient.unwrap_or(AMBIENT),
            fog: self.fog,
            room: None,
        }
    }
    /// The own air of room `id`, if it has one.
    pub fn room_air(&self, id: &str) -> Option<&RoomAir> {
        self.rooms.iter().find(|r| r.name == id)
    }
}

/// Whether a palette entry is a ceiling: its name starts with `ceiling`.
pub fn is_ceiling(name: &str) -> bool {
    name.starts_with("ceiling")
}

/// A place's level drawn with or without its ceilings, the open one built
/// the first time it is asked for.
pub struct Ceilings {
    plan: Option<Plan>,
    closed: Level,
    open: std::sync::OnceLock<Level>,
    /// Whether the plan marks any ceiling at all.
    pub marked: bool,
}

impl Ceilings {
    pub fn new(place: &Place) -> Self {
        Self {
            plan: place.plan.clone(),
            closed: place.level.clone(),
            open: Default::default(),
            marked: place.palette.iter().any(|name| is_ceiling(name)),
        }
    }
    /// The level to draw: whole, or with its ceilings left out.
    pub fn level(&self, shown: bool) -> Result<&Level> {
        if shown || !self.marked {
            return Ok(&self.closed);
        }
        if self.open.get().is_none() {
            let plan = self
                .plan
                .as_ref()
                .context("A GLB has no ceilings to hide")?;
            let mut open = without_ceilings(plan)?;
            open.terrain = self.closed.terrain.clone();
            let _ = self.open.set(open);
        }
        Ok(self.open.get().unwrap())
    }
}

/// The plan's level with no ceilings: every `add`, `add_outline` or
/// `add_sections` painted with a ceiling entry is left out, so the walls under
/// it keep their tops. Only for drawing: the plan's own build still decides
/// where one can walk.
pub fn without_ceilings(plan: &Plan) -> Result<Level> {
    use gw_assets::blockout::Step;
    let keep = |steps: &mut Vec<Step>| {
        steps.retain(|s| {
            !matches!(
                s,
                Step::Add { paint, .. }
                    | Step::AddOutline { paint, .. }
                    | Step::AddSections { paint, .. }
                    if is_ceiling(paint)
            )
        });
    };
    let mut open = plan.clone();
    keep(&mut open.steps);
    open.parts.values_mut().for_each(keep);
    open.build().map_err(anyhow::Error::msg)
}

/// Tiling textures by palette slot, in the palette's name order.
#[derive(Clone)]
pub struct Surfaces {
    pub slots: Vec<Option<Tiling>>,
    /// Surfaces not in `palette` (coat-only), available by name for models.
    extra: HashMap<String, Tiling>,
    /// Plan-wide parallax switch (default on).
    pub parallax: bool,
}

impl Default for Surfaces {
    fn default() -> Self {
        Self {
            slots: vec![],
            extra: HashMap::new(),
            parallax: true,
        }
    }
}

#[derive(Clone)]
pub struct Tiling {
    /// Mark the cliff material on rigid model overrides.
    pub rock: bool,
    pub name: String,
    pub material: gw_assets::Material,
    /// The images the material indexes, still encoded.
    pub textures: std::sync::Arc<[gw_assets::Texture]>,
    /// Metres per repeat.
    pub size: f32,
    /// Linear RGB multiplying the images.
    pub tint: [f32; 3],
    /// Laid by world position rather than by texture coordinates.
    pub world: bool,
    /// The broken repeat and large patches, if any.
    pub vary: Option<gw_assets::blockout::Vary>,
    /// Where a joint between courses runs in the pictures, as a fraction of
    /// their height from the top.
    pub phase: f32,
    /// Coats over the surface.
    pub layers: Vec<gw_assets::blockout::Coat>,
    /// The picture of the coat that has one, by index in `textures`, and its
    /// repeats per metre.
    pub layer_image: Option<(u32, f32)>,
    /// Height picture for parallax, by index in `textures`.
    pub height: Option<u32>,
    /// Metres of apparent depth for the height picture's full range.
    pub depth: f32,
    /// Moving, reflecting water parameters, if this surface is water.
    pub water: Option<gw_assets::blockout::Water>,
}

/// One connected horizontal body of upward water faces, for screen-space
/// reflection selection.
#[derive(Clone, Debug, PartialEq)]
pub struct WaterBody {
    pub min: Vec3,
    pub max: Vec3,
    pub y: f32,
    pub area: f32,
    pub reflect: f32,
    pub roughness: f32,
}

impl WaterBody {
    /// Receiver box for the lens screen-space reflection pass.
    pub fn screen_reflection(&self) -> crate::lens::ScreenReflection {
        crate::lens::ScreenReflection {
            center: vec3(
                (self.min.x + self.max.x) * 0.5,
                self.y,
                (self.min.z + self.max.z) * 0.5,
            ),
            half_size: vec3(
                ((self.max.x - self.min.x) * 0.5).max(0.05),
                0.08,
                ((self.max.z - self.min.z) * 0.5).max(0.05),
            ),
            normal: Some(Vec3::Y),
            strength: self.reflect,
            reach: ((self.max - self.min).xz().length() + 12.).clamp(12., 32.),
            roughness: self.roughness,
        }
    }
}

/// Flush stone bank edges bordering water at each height, indexed in a 2 m grid.
#[derive(Default)]
struct BankEdges {
    cells: HashMap<(i32, i32, i32), Vec<(Vec2, Vec2)>>,
}

impl BankEdges {
    const CELL: f32 = 2.;
    fn build(water_tris: &[(i32, [Vec2; 3])], columns: &Columns, solids: &[Collider]) -> Self {
        let cell = |v: f32| (v / Self::CELL).floor() as i32;
        let mut grid: HashMap<(i32, i32, i32), Vec<usize>> = HashMap::new();
        for (idx, &(y_mm, tri)) in water_tris.iter().enumerate() {
            let lo = tri[0].min(tri[1]).min(tri[2]);
            let hi = tri[0].max(tri[1]).max(tri[2]);
            for x in cell(lo.x)..=cell(hi.x) {
                for z in cell(lo.y)..=cell(hi.y) {
                    grid.entry((y_mm, x, z)).or_default().push(idx);
                }
            }
        }
        let in_water = |y_mm: i32, q: Vec2| -> bool {
            grid.get(&(y_mm, cell(q.x), cell(q.y)))
                .is_some_and(|list| list.iter().any(|&i| point_in_tri_2d(q, water_tris[i].1)))
        };
        let mut cells: HashMap<(i32, i32, i32), Vec<(Vec2, Vec2)>> = HashMap::new();
        for &(y_mm, tri) in water_tris {
            let y = y_mm as f32 * 0.001;
            for e in 0..3 {
                let a = tri[e];
                let b = tri[(e + 1) % 3];
                let c = tri[(e + 2) % 3];
                let edge = b - a;
                let len = edge.length();
                if len < 1e-4 {
                    continue;
                }
                let mut out = vec2(edge.y, -edge.x) / len;
                if out.dot(c - a) > 0. {
                    out = -out;
                }
                // Split long greedy edges into <= 0.75 m pieces so partial
                // T-junction contacts classify accurately without exploding count.
                let steps = (len / 0.75).ceil().clamp(1., 64.) as usize;
                for s in 0..steps {
                    let p0 = a.lerp(b, s as f32 / steps as f32);
                    let p1 = a.lerp(b, (s + 1) as f32 / steps as f32);
                    let probe = (p0 + p1) * 0.5 + out * 0.05;
                    if in_water(y_mm, probe) {
                        continue;
                    }
                    if columns.has_solid_at(solids, probe.x, y - 0.05, probe.y) {
                        let lo = p0.min(p1);
                        let hi = p0.max(p1);
                        for x in cell(lo.x)..=cell(hi.x) {
                            for z in cell(lo.y)..=cell(hi.y) {
                                cells.entry((y_mm, x, z)).or_default().push((p0, p1));
                            }
                        }
                    }
                }
            }
        }
        Self { cells }
    }
    fn distance(&self, p: Vec3) -> f32 {
        if self.cells.is_empty() {
            return 100.;
        }
        let y_mm = (p.y * 1000.).round() as i32;
        let q = p.xz();
        let cx = (q.x / Self::CELL).floor() as i32;
        let cz = (q.y / Self::CELL).floor() as i32;
        let mut best = 100.0f32;
        for ring in 0..=2i32 {
            if ring > 1 && (ring as f32 - 1.) * Self::CELL >= best {
                break;
            }
            for dx in -ring..=ring {
                for dz in -ring..=ring {
                    if ring > 0 && dx.abs() < ring && dz.abs() < ring {
                        continue;
                    }
                    if let Some(segs) = self.cells.get(&(y_mm, cx + dx, cz + dz)) {
                        for &(a, b) in segs {
                            best = best.min(point_seg_dist_2d(q, a, b));
                        }
                    }
                }
            }
        }
        best
    }
}

fn point_seg_dist_2d(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let len2 = ab.length_squared();
    if len2 < 1e-10 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0., 1.);
    p.distance(a + ab * t)
}

fn point_in_tri_2d(p: Vec2, t: [Vec2; 3]) -> bool {
    let cross = |a: Vec2, b: Vec2, c: Vec2| (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    let d0 = cross(t[0], t[1], p);
    let d1 = cross(t[1], t[2], p);
    let d2 = cross(t[2], t[0], p);
    let eps = 1e-4;
    let has_neg = d0 < -eps || d1 < -eps || d2 < -eps;
    let has_pos = d0 > eps || d1 > eps || d2 > eps;
    !(has_neg && has_pos)
}

fn segs_intersect_2d(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    let orient = |p: Vec2, q: Vec2, r: Vec2| (q.x - p.x) * (r.y - p.y) - (q.y - p.y) * (r.x - p.x);
    let o1 = orient(a, b, c);
    let o2 = orient(a, b, d);
    let o3 = orient(c, d, a);
    let o4 = orient(c, d, b);
    if ((o1 > 0. && o2 < 0.) || (o1 < 0. && o2 > 0.))
        && ((o3 > 0. && o4 < 0.) || (o3 < 0. && o4 > 0.))
    {
        return true;
    }
    let eps = 1e-3;
    point_seg_dist_2d(c, a, b) <= eps
        || point_seg_dist_2d(d, a, b) <= eps
        || point_seg_dist_2d(a, c, d) <= eps
        || point_seg_dist_2d(b, c, d) <= eps
}

fn tris_touch_2d(a: [Vec2; 3], b: [Vec2; 3]) -> bool {
    let eps = 1e-3;
    let alo = a[0].min(a[1]).min(a[2]) - Vec2::splat(eps);
    let ahi = a[0].max(a[1]).max(a[2]) + Vec2::splat(eps);
    let blo = b[0].min(b[1]).min(b[2]);
    let bhi = b[0].max(b[1]).max(b[2]);
    if alo.x > bhi.x || blo.x > ahi.x || alo.y > bhi.y || blo.y > ahi.y {
        return false;
    }
    if a.iter().any(|&p| point_in_tri_2d(p, b)) || b.iter().any(|&p| point_in_tri_2d(p, a)) {
        return true;
    }
    for i in 0..3 {
        for j in 0..3 {
            if segs_intersect_2d(a[i], a[(i + 1) % 3], b[j], b[(j + 1) % 3]) {
                return true;
            }
        }
    }
    false
}

/// Group touching upward water triangles at the same height and surface slot
/// into connected water bodies.
pub fn find_water_bodies(tris: &[(u16, [Vec3; 3])], surfaces: &Surfaces) -> Vec<WaterBody> {
    bodies_of(tris, |slot| surfaces.slots.get(slot as usize)?.as_ref()?.water.as_ref())
}

/// The water among a stage's placed models.
#[derive(Default)]
struct ModelWater {
    /// Every different water. Models of the same one join into one body where they touch.
    waters: Vec<gw_assets::blockout::Water>,
    /// An index into the stage's `placements`, one into `waters`, and the upward
    /// triangles about the model's origin.
    kinds: Vec<(usize, u16, Vec<[Vec3; 3]>)>,
}

/// The triangles of a model that lie up, as the shader tells them from the sides.
fn upward(model: &Painted) -> Vec<[Vec3; 3]> {
    model.mesh.as_chunks::<3>().0.iter()
        .map(|t| t.map(|v| Vec3::from_slice(&v[..3])))
        .filter(|t| (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero().y > 0.5)
        .collect()
}

fn bodies_of<'a>(
    tris: &[(u16, [Vec3; 3])],
    water: impl Fn(u16) -> Option<&'a gw_assets::blockout::Water>,
) -> Vec<WaterBody> {
    let mut by_plane: HashMap<(u16, i32), Vec<[Vec3; 3]>> = HashMap::new();
    for &(slot, tri) in tris {
        if water(slot).is_none() {
            continue;
        }
        let y = (tri[0].y + tri[1].y + tri[2].y) / 3.;
        let y_mm = (y * 1000.).round() as i32;
        by_plane.entry((slot, y_mm)).or_default().push(tri);
    }
    let mut keys: Vec<(u16, i32)> = by_plane.keys().copied().collect();
    keys.sort_unstable();
    let mut bodies = vec![];
    for key in keys {
        let (slot, _) = key;
        let water = water(slot).unwrap();
        let group = &by_plane[&key];
        let n = group.len();
        let mut parent: Vec<usize> = (0..n).collect();
        fn find(p: &mut [usize], mut x: usize) -> usize {
            while p[x] != x {
                p[x] = p[p[x]];
                x = p[x];
            }
            x
        }
        let tris2: Vec<[Vec2; 3]> = group.iter().map(|t| [t[0].xz(), t[1].xz(), t[2].xz()]).collect();
        let cell_size = 2.0f32;
        let cell = |v: f32| (v / cell_size).floor() as i32;
        let mut grid: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        for (i, t) in tris2.iter().enumerate() {
            let lo = t[0].min(t[1]).min(t[2]) - Vec2::splat(1e-3);
            let hi = t[0].max(t[1]).max(t[2]) + Vec2::splat(1e-3);
            for x in cell(lo.x)..=cell(hi.x) {
                for z in cell(lo.y)..=cell(hi.y) {
                    let bucket = grid.entry((x, z)).or_default();
                    for &j in bucket.iter() {
                        let ri = find(&mut parent, i);
                        let rj = find(&mut parent, j);
                        if ri != rj && tris_touch_2d(tris2[i], tris2[j]) {
                            parent[ri] = rj;
                        }
                    }
                    bucket.push(i);
                }
            }
        }
        let mut comps: HashMap<usize, (Vec3, Vec3, f32, f32, usize)> = HashMap::new();
        for (i, tri) in group.iter().enumerate() {
            let root = find(&mut parent, i);
            let area = 0.5 * (tri[1] - tri[0]).cross(tri[2] - tri[0]).length();
            let entry = comps
                .entry(root)
                .or_insert((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN), 0., 0., 0));
            for &p in tri {
                entry.0 = entry.0.min(p);
                entry.1 = entry.1.max(p);
            }
            entry.2 += (tri[0].y + tri[1].y + tri[2].y) / 3.;
            entry.3 += area;
            entry.4 += 1;
        }
        let mut roots: Vec<usize> = comps.keys().copied().collect();
        roots.sort_unstable();
        for root in roots {
            let (min, max, y_sum, area, count) = comps[&root];
            bodies.push(WaterBody {
                min,
                max,
                y: y_sum / count as f32,
                area,
                reflect: water.reflect,
                roughness: water.roughness,
            });
        }
    }
    bodies
}

/// Clip a polygon in homogeneous clip space against one plane `eval(v) >= 0`.
fn clip_poly(poly: &[glam::Vec4], eval: impl Fn(glam::Vec4) -> f32) -> Vec<glam::Vec4> {
    let mut out = Vec::with_capacity(poly.len() + 1);
    let n = poly.len();
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let da = eval(a);
        let db = eval(b);
        if da >= 0. {
            out.push(a);
        }
        if (da >= 0.) != (db >= 0.) {
            let t = da / (da - db);
            out.push(a + (b - a) * t);
        }
    }
    out
}

/// Screen share (0..=1) of a horizontal rectangle in the camera's view.
fn screen_share(vp: glam::Mat4, min: Vec3, max: Vec3, y: f32) -> f32 {
    let corners = [
        vec3(min.x, y, min.z),
        vec3(max.x, y, min.z),
        vec3(max.x, y, max.z),
        vec3(min.x, y, max.z),
    ];
    let mut poly: Vec<glam::Vec4> = corners.iter().map(|&c| vp * c.extend(1.)).collect();
    poly = clip_poly(&poly, |v| v.z);
    poly = clip_poly(&poly, |v| v.w - v.z);
    poly = clip_poly(&poly, |v| v.w + v.x);
    poly = clip_poly(&poly, |v| v.w - v.x);
    poly = clip_poly(&poly, |v| v.w + v.y);
    poly = clip_poly(&poly, |v| v.w - v.y);
    if poly.len() < 3 {
        return 0.;
    }
    let ndc: Vec<Vec2> = poly
        .iter()
        .map(|v| vec2(v.x / v.w.max(1e-5), v.y / v.w.max(1e-5)))
        .collect();
    let mut area = 0.0f32;
    for i in 0..ndc.len() {
        let a = ndc[i];
        let b = ndc[(i + 1) % ndc.len()];
        area += a.x * b.y - b.x * a.y;
    }
    (area.abs() * 0.5 / 4.).clamp(0., 1.)
}

/// Pick the water body that matters most for this view (largest on screen,
/// near the eye).
pub fn choose_water_reflection<'a>(bodies: impl IntoIterator<Item = &'a WaterBody>, sight: Sight) -> Option<&'a WaterBody> {
    let vp = sight.view_projection(Sight::REACH);
    let mut best: Option<(f32, &'a WaterBody)> = None;
    for body in bodies {
        if body.reflect <= 0. || sight.eye.y < body.y - 0.05 {
            continue;
        }
        let clamped = sight.eye.clamp(body.min, body.max);
        let dist = sight.eye.distance(clamped);
        if dist > 45. {
            continue;
        }
        let share = screen_share(vp, body.min, body.max, body.y);
        if share <= 1e-5 {
            continue;
        }
        let score = share / (1. + dist * 0.1);
        if best.is_none_or(|(s, _)| score > s) {
            best = Some((score, body));
        }
    }
    best.map(|(_, b)| b)
}

/// Bisect an upward water triangle along its longest horizontal edge until
/// every edge is at most `max_edge`, giving interior vertices accurate depth
/// and shore distance without multiplying skinny outline triangles by 4^depth.
fn subdivide_water_tri(
    tri: [[f32; 13]; 3],
    max_edge: f32,
    depth: u8,
    out: &mut Vec<[[f32; 13]; 3]>,
) {
    let xz = |v: [f32; 13]| vec2(v[0], v[2]);
    let d01 = xz(tri[0]).distance(xz(tri[1]));
    let d12 = xz(tri[1]).distance(xz(tri[2]));
    let d20 = xz(tri[2]).distance(xz(tri[0]));
    let longest = d01.max(d12).max(d20);
    if longest <= max_edge || depth == 0 {
        out.push(tri);
        return;
    }
    let mid = |a: [f32; 13], b: [f32; 13]| -> [f32; 13] {
        std::array::from_fn(|k| (a[k] + b[k]) * 0.5)
    };
    let (a, b) = if d01 >= d12 && d01 >= d20 {
        let m = mid(tri[0], tri[1]);
        ([tri[0], m, tri[2]], [m, tri[1], tri[2]])
    } else if d12 >= d20 {
        let m = mid(tri[1], tri[2]);
        ([tri[0], tri[1], m], [tri[0], m, tri[2]])
    } else {
        let m = mid(tri[2], tri[0]);
        ([tri[0], tri[1], m], [m, tri[1], tri[2]])
    };
    subdivide_water_tri(a, max_edge, depth - 1, out);
    subdivide_water_tri(b, max_edge, depth - 1, out);
}

/// Built-in seamless tileable ripple normal map PNG for water surfaces without
/// an explicit `normal` picture.
pub fn builtin_ripple_normal_png() -> Vec<u8> {
    static PNG: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    PNG.get_or_init(|| {
        let side = 128u32;
        let tau = std::f32::consts::TAU;
        // Integer frequencies keep the wave field seamlessly periodic on [0, 1)^2.
        const WAVES: [(f32, f32, f32, f32); 8] = [
            (2., 1., 0.32, 0.4),
            (-1., 3., 0.26, 1.7),
            (3., -2., 0.22, 2.9),
            (5., 2., 0.14, 0.9),
            (-4., 5., 0.11, 4.1),
            (7., -3., 0.08, 2.2),
            (2., 8., 0.06, 5.0),
            (-6., -4., 0.07, 1.3),
        ];
        let mut img = image::RgbImage::new(side, side);
        for y in 0..side {
            let v = y as f32 / side as f32 * tau;
            for x in 0..side {
                let u = x as f32 / side as f32 * tau;
                let (mut dh_du, mut dh_dv) = (0.0f32, 0.0f32);
                for &(fx, fy, amp, phase) in &WAVES {
                    let c = (fx * u + fy * v + phase).cos() * amp;
                    dh_du += c * fx;
                    dh_dv += c * fy;
                }
                let scale = 0.08;
                let n = vec3(-dh_du * scale, dh_dv * scale, 1.).normalize();
                let enc = |c: f32| ((c * 0.5 + 0.5).clamp(0., 1.) * 255.).round() as u8;
                img.put_pixel(x, y, image::Rgb([enc(n.x), enc(n.y), enc(n.z)]));
            }
        }
        let mut png = vec![];
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("encode built-in ripple normal");
        png
    })
    .clone()
}

impl Tiling {
    fn vary_array(&self, patches: bool) -> [f32; 8] {
        use gw_assets::blockout::Tiles;
        self.vary.as_ref().map_or([0.; 8], |v| {
            // How, and the courses or the most turn in radians.
            let (mode, y) = match v.tiles {
                None => (0., 0.),
                Some(Tiles::Shift) => (1., v.angle.to_radians()),
                Some(Tiles::Course) => (2., v.courses as f32),
            };
            let (p, tint, damp) = if patches && (v.tint > 0. || v.damp > 0.) {
                (1. / v.scale, v.tint, v.damp)
            } else {
                (0., 0., 0.)
            };
            [mode, y, v.step, p, tint, damp, self.phase, 0.]
        })
    }
    /// How its images lie on the block-out, for the shader.
    pub fn lay(&self) -> crate::paint::Lay {
        let vary = self.vary_array(true);
        let mut wash = [0.; 20];
        if let Some(w) = &self.water {
            wash[2] = 1.;
            wash[3] = 1. / self.size;
            wash[4..8].copy_from_slice(&[w.flow[0], w.flow[1], w.clarity, w.ripples]);
            wash[8..12].copy_from_slice(&[w.colour[0], w.colour[1], w.colour[2], w.foam]);
            wash[12..14].copy_from_slice(&[w.reflect, w.roughness]);
        } else {
            for (k, l) in self.layers.iter().take(2).enumerate() {
                if l.surface.is_some() {
                    wash[0] = k as f32 + 1.;
                    wash[1] = self.layer_image.map_or(1., |(_, repeats)| repeats);
                }
                let [r, g, b] = l.tint.unwrap_or([1.; 3]);
                wash[4 + 8 * k..12 + 8 * k]
                    .copy_from_slice(&[l.foot, l.top, l.up, l.noise, r, g, b, l.damp]);
            }
        }
        let parallax_depth = if self.height.is_some() && self.water.is_none() {
            self.depth / self.size
        } else {
            0.
        };
        crate::paint::Lay {
            world: if self.world { 1. / self.size } else { 0. },
            vary,
            layer: self.layer_image.map(|(i, _)| i),
            wash,
            height: if self.water.is_none() { self.height } else { None },
            relief: [parallax_depth, 0., 0., 0.],
        }
    }
    /// How its images lie on a placed model using `"surface"`: always world-laid
    /// at `size` metres per repeat, keeping only `up` coat layers (skipping
    /// `foot` and `top`, which need block-out floor/roof heights).
    /// Water lies the same way on both, its flow in the world's own axes.
    pub fn lay_for_model(&self) -> crate::paint::Lay {
        if self.water.is_some() {
            return crate::paint::Lay { world: 1. / self.size, ..self.lay() };
        }
        let mut vary = self.vary_array(true);
        vary[7] = self.rock as u8 as f32;
        let mut wash = [0.; 20];
        let mut layer = None;
        for (k, l) in self.layers.iter().filter(|l| l.up > 0.).take(2).enumerate() {
            if l.surface.is_some() {
                wash[0] = k as f32 + 1.;
                wash[1] = self.layer_image.map_or(1., |(_, repeats)| repeats);
                layer = self.layer_image.map(|(i, _)| i);
            }
            let [r, g, b] = l.tint.unwrap_or([1.; 3]);
            wash[4 + 8 * k..12 + 8 * k]
                .copy_from_slice(&[0., 0., l.up, l.noise, r, g, b, l.damp]);
        }
        let parallax_depth = if self.height.is_some() {
            self.depth / self.size
        } else {
            0.
        };
        crate::paint::Lay {
            world: 1. / self.size,
            vary,
            layer,
            wash,
            height: self.height,
            relief: [parallax_depth, 0., 0., 0.],
        }
    }
    /// How its relief maps lie on a placed model using `"relief"`: keeps the
    /// model's own base colour on UV0, and lays normal, roughness, occlusion
    /// and height (parallax) by world position mixed by `strength`.
    pub fn lay_for_relief(&self, strength: f32, base_rough: f32) -> crate::paint::Lay {
        let mut vary = self.vary_array(false);
        vary[7] = self.rock as u8 as f32;
        let parallax_depth = if self.height.is_some() {
            (self.depth / self.size) * strength
        } else {
            0.
        };
        crate::paint::Lay {
            world: 0.,
            vary,
            layer: None,
            wash: [0.; 20],
            height: self.height,
            relief: [parallax_depth, 1. / self.size, strength, base_rough.clamp(0., 1.)],
        }
    }
}

/// Where the joints between `courses` even courses run in a picture, as a
/// fraction of its height from the top: the rows whose mean brightness
/// departs most from the picture's typical row, lighter mortar or darker.
fn course_phase(bytes: &[u8], courses: u32) -> Result<f32> {
    let luma = image::load_from_memory(bytes)?.to_luma8();
    let (w, h) = (luma.width() as usize, luma.height() as usize);
    let n = courses.max(1) as usize;
    if h < 2 * n || w == 0 {
        return Ok(0.);
    }
    let means: Vec<f32> = luma
        .as_raw()
        .chunks(w)
        .map(|row| row.iter().map(|&v| v as f32).sum::<f32>() / w as f32)
        .collect();
    let mut sorted = means.clone();
    sorted.sort_by(f32::total_cmp);
    let typical = sorted[h / 2];
    // Smoothed over a few rows, so one stray row does not win.
    let s = (h / 256).max(1) as isize;
    let away = |y: isize| -> f32 {
        (-s..=s).map(|d| (means[(y + d).rem_euclid(h as isize) as usize] - typical).abs()).sum()
    };
    let period = h as f32 / n as f32;
    let best = (0..period as usize)
        .map(|o| {
            let score: f32 = (0..n).map(|k| away((o as f32 + k as f32 * period).round() as isize)).sum();
            (o, score)
        })
        .fold((0, f32::MIN), |a, b| if b.1 > a.1 { b } else { a })
        .0;
    Ok(best as f32 / h as f32)
}

fn load_tiling(
    plan: &Plan,
    name: &str,
    s: &gw_assets::blockout::Surface,
    dir: &Path,
) -> Result<Tiling> {
    let mut textures = vec![];
    let mut image = |file: &str| -> Result<u32> {
        let path = dir.join(file);
        let bytes = std::fs::read(&path)
            .with_context(|| format!("Surface {name}: cannot read {}", path.display()))?;
        textures.push(gw_assets::Texture {
            bytes,
            wrap: [gw_assets::Wrap::Repeat; 2],
        });
        Ok(textures.len() as u32 - 1)
    };
    let base = image(&s.albedo)?;
    let mut normal = s.normal.as_deref().map(&mut image).transpose()?;
    let orm = s.orm.as_deref().map(&mut image).transpose()?;
    let height = s.height.as_deref().map(&mut image).transpose()?;
    // The coat with a picture brings its albedo along.
    let layer_image = match s.layers.iter().filter_map(|l| l.coat()).find_map(|l| l.surface.as_deref()) {
        Some(other) => {
            let o = plan
                .surfaces
                .get(other)
                .with_context(|| format!("Surface {name}: no surface {other} for its layer"))?;
            Some((image(&o.albedo)?, 1. / o.size))
        }
        None => None,
    };
    drop(image);
    if normal.is_none() && s.water.is_some() {
        textures.push(gw_assets::Texture {
            bytes: builtin_ripple_normal_png(),
            wrap: [gw_assets::Wrap::Repeat; 2],
        });
        normal = Some(textures.len() as u32 - 1);
    }
    // Coursed surfaces slide course by course: cut in the joints.
    let phase = match &s.vary {
        Some(v) if v.tiles == Some(gw_assets::blockout::Tiles::Course) => match v.phase {
            Some(p) => p,
            None => course_phase(&textures[base as usize].bytes, v.courses)
                .with_context(|| format!("Surface {name}: cannot read {}", s.albedo))?,
        },
        _ => 0.,
    };
    let material = gw_assets::Material {
        base: Some(base),
        normal,
        rough: orm,
        occlusion: orm,
        // Without a map, plain rough stone: no metal.
        roughness: if orm.is_some() { 1. } else { 0.9 },
        metallic: if orm.is_some() { 1. } else { 0. },
        ..Default::default()
    };
    Ok(Tiling {
        rock: plan.terrain.as_ref().is_some_and(|t| t.rock.is_some_and(|r| r.skin)
            && t.cliff.is_some_and(|i| t.materials.get(i as usize).is_some_and(|m| m==name))),
        name: name.to_owned(),
        material,
        textures: textures.into(),
        size: s.size,
        tint: s.tint.unwrap_or([1.; 3]),
        world: s.projection == gw_assets::blockout::Projection::World,
        vary: s.vary.clone(),
        phase,
        layers: s.layers.iter().filter_map(|l| l.coat().cloned()).collect(),
        layer_image,
        height,
        depth: s.depth(),
        water: s.water.clone(),
    })
}

impl Surfaces {
    /// Read the images of every surface the plan names, relative to `dir`.
    pub fn load(plan: &Plan, dir: &Path) -> Result<Self> {
        Self::read(plan, dir, false)
    }

    fn read(plan: &Plan, dir: &Path, zone: bool) -> Result<Self> {
        let load = |name: &str, surface| -> Result<Option<Tiling>> {
            let result = load_tiling(plan, name, surface, dir).and_then(|tiling| {
                // A failed decode during upload would otherwise strip every wall.
                if zone {
                    for texture in tiling.textures.iter() {
                        crate::paint::Paint::decode(&texture.bytes)?;
                    }
                }
                Ok(tiling)
            });
            match result {
                Err(e) if zone => {
                    eprintln!("Surface {name}: {e:#}. Using the palette");
                    Ok(None)
                }
                result => result.map(Some),
            }
        };
        let mut slots = vec![];
        for name in plan.palette.keys() {
            let Some(s) = plan.surfaces.get(name) else {
                slots.push(None);
                continue;
            };
            slots.push(load(name, s)?);
        }
        let mut extra = HashMap::new();
        for (name, s) in &plan.surfaces {
            if !plan.palette.contains_key(name) && let Some(tiling) = load(name, s)? {
                extra.insert(name.clone(), tiling);
            }
        }
        Ok(Self {
            slots,
            extra,
            parallax: plan.parallax(),
        })
    }
    /// Look up a loaded surface by its key in `plan.surfaces`.
    pub fn get(&self, name: &str) -> Option<&Tiling> {
        self.slots
            .iter()
            .flatten()
            .find(|s| s.name == name)
            .or_else(|| self.extra.get(name))
    }
    pub fn is_empty(&self) -> bool {
        self.slots.iter().all(Option::is_none)
    }
}

// Standalone viewers resolve one binding at startup, including reloads
// and loads on background threads. Packaged hosts pass their own per load.
static TRAVEL: std::sync::OnceLock<TravelBinding> = std::sync::OnceLock::new();
pub fn travel_args(args: &mut Vec<String>) -> Result<()> {
    if let Some(binding) = TravelBinding::take(args).map_err(anyhow::Error::msg)? {
        TRAVEL.set(binding).map_err(|_| anyhow::anyhow!("duplicate travel binding"))?;
    }
    Ok(())
}

/// Read a plan, compiled now, or a GLB written by `gw level`, with its models.
/// Solid models join the level's collision boxes.
pub fn read(path: &Path) -> Result<Place> {
    read_with_cracks(path, true)
}

/// The viewer switch can suppress even loading the art and plant models.
pub fn read_with_cracks(path: &Path, enabled: bool) -> Result<Place> {
    read_with_progress(path, enabled, None)
}
pub fn read_with_progress(path: &Path, enabled: bool, progress: Option<&Progress>) -> Result<Place> {
    let env;
    let travel = if let Some(t) = TRAVEL.get() { Some(t) } else {
        env = TravelBinding::take(&mut Vec::new()).map_err(anyhow::Error::msg)?;
        env.as_ref()
    };
    read_place(path, enabled, progress, None, travel.map(TravelBinding::pair), false)
}

/// Host bytes for non-zone plans. Zones require read_with_ground_and_travel.
pub fn read_with_ground(path: &Path, bytes: &[u8], progress: Option<&Progress>) -> Result<Place> {
    read_place(path, true, progress, Some(bytes), None, false)
}

/// Ground and travel supplied by a host. The Ref must match terrain.travel.
pub fn read_with_ground_and_travel(path: &Path, bytes: &[u8], travel_ref: &str,
    parameters: TravelParameters, progress: Option<&Progress>) -> Result<Place> {
    read_place(path,true,progress,Some(bytes),Some((travel_ref,parameters)), false)
}

/// Packaged play can omit a broken decoration. Editing and authoring keep
/// the strict readers above, so the same fault still fails a content check.
pub fn read_zone(path: &Path, terrain: Option<(&[u8], &str, TravelParameters)>, progress: Option<&Progress>) -> Result<Place> {
    let (ground, travel) = match terrain {
        Some((bytes, name, parameters)) => (Some(bytes), Some((name, parameters))),
        None => (None, None),
    };
    read_place(path, true, progress, ground, travel, true)
}

fn read_place(path: &Path, enabled: bool, progress: Option<&Progress>, ground: Option<&[u8]>, travel: Option<(&str,TravelParameters)>, zone: bool) -> Result<Place> {
    if let Some(p) = progress { p.step("Reading the plan"); }
    let data = std::fs::read(path).with_context(|| format!("Cannot read {}", path.display()))?;
    if data.starts_with(b"glTF") {
        if ground.is_some() { bail!("Ground bytes require a plan"); }
        let level = Level::from_glb(&data).map_err(anyhow::Error::msg)?;
        return Ok(Place {
            level,
            plan: None,
            models: Models::default(),
            surfaces: Surfaces::default(),
            palette: vec![],
            lighting: Lighting::default(),
            effects: PlacedEffects::default(),
            tweaks: vec![],
            read: None,
        });
    }
    let (mut plan, tweaks, read) = if zone {
        let (plan, tweaks) = gw_assets::blockout::read_zone_bytes(path, &data).map_err(anyhow::Error::msg)?;
        (plan, tweaks, None)
    } else {
        let loaded = gw_assets::blockout::read(path).map_err(anyhow::Error::msg)?;
        (loaded.plan.clone(), loaded.statuses.clone(), Some(loaded))
    };
    drop(data);
    if ground.is_some() && travel.is_some() && plan.terrain.as_ref().is_none_or(|t| t.travel.is_none()) {
        bail!("packaged terrain needs a travel Ref");
    }
    if !enabled { plan.cracks_on = Some(false); }
    if let Some(p) = progress { p.step("Building the level"); }
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if plan.terrain.is_some() && let Some(p) = progress { p.step("Reading zone ground"); }
    let (mut level, walls) = if zone && plan.terrain.is_none() && ground.is_none() {
        plan.build_enclosed().map_err(anyhow::Error::msg)?
    } else {
        (plan.build_scene(dir, ground, travel, zone).map_err(anyhow::Error::msg)?, vec![])
    };
    if let Some(p) = progress { p.step("Reading surface pictures"); }
    let surfaces = Surfaces::read(&plan, dir, zone)?;
    if zone {
        for spec in plan.models.values_mut() {
            if spec.surface.as_ref().is_some_and(|s| surfaces.get(s).is_none()) {
                spec.surface = None;
            }
            if spec.relief.as_ref().is_some_and(|s| surfaces.get(s).is_none()) {
                spec.relief = None;
                spec.relief_strength = None;
            }
        }
    }
    // The part measurements and the air partition need no model files.
    let (mut models, partition) = std::thread::scope(|s| -> Result<_> {
        let parts = zone.then(|| s.spawn(|| gw_assets::blockout::rooms(&plan)));
        let graph = (!walls.is_empty() && crate::landscape::cheaper::on("rooms"))
            .then(|| s.spawn(|| rooms::Rooms::partition(&walls)));
        let mut models = Models::load_with_progress(&plan, &level, &surfaces, dir, progress, zone)?;
        if let Some(parts) = parts { models.rooms = parts.join().unwrap(); }
        Ok((models, graph.and_then(|worker| worker.join().unwrap())))
    })?;
    drop(walls);
    // Keep marker indices stable for bindings and for lamp and effect offsets.
    for id in &models.skipped {
        if let Some(spec) = plan.models.get_mut(id) { spec.lights.clear(); }
    }
    if zone && let Some(t) = level.terrain.as_mut().and_then(std::sync::Arc::get_mut) {
        for material in &mut t.materials {
            if surfaces.get(&material.name).is_none() {
                material.maps = Default::default();
                material.height = None;
            }
        }
        cover::retain_models(t, &models);
    }
    let lighting = if zone {
        Lighting::with_rooms(&plan, &level, &models.rooms)
    } else {
        Lighting::load(&plan, &level)
    };
    let effects = PlacedEffects::load_for(&plan, &level, &surfaces, &lighting, dir, zone)?;
    if let Some(graph) = partition {
        models.portals = rooms::Rooms::populate(graph, &models, &lighting, &effects);
    }
    level.solids.extend(models.solids());
    let palette = plan.palette.keys().cloned().collect();
    Ok(Place {
        level,
        plan: Some(plan),
        models,
        surfaces,
        palette,
        lighting,
        effects,
        tweaks,
        read,
    })
}

/// The models a plan places, each read once.
#[derive(Default)]
pub struct Models {
    pub(crate) zone: bool,
    /// Top-level parts measured once when reading a packaged zone.
    pub rooms: Vec<gw_assets::blockout::RoomBox>,
    pub(crate) portals: Option<std::sync::Arc<rooms::Rooms>>,
    pub(crate) skipped: HashSet<String>,
    pub(crate) unplantable: HashSet<String>,
    /// Kind index of the owner for each separately drawn part.
    pub(crate) owners: HashMap<usize, usize>,
    pub(crate) ranges: Vec<Option<lod::RangeRule>>,
    pub(crate) cracks: cracks::Cracks,
    pub(crate) lods: HashMap<String, Vec<(f32, Shape)>>,
    /// The kinds whose plan names a share of the people's extra light.
    pub(crate) own_light: HashMap<String, f32>,
    /// Boxes of solid matter in the kinds that name some, the cube from -1 to 1 moved.
    pub(crate) hides: HashMap<String, Vec<Affine3A>>,
    pub kinds: Vec<Kind>,
    /// What the marks place. A model's parts that move by themselves follow it, each with the same mark.
    pub placed: Vec<Placed>,
    /// Those of `placed` that move.
    pub moves: Vec<Move>,
    /// The marks whose lights and effects ride on another mark.
    pub riders: Vec<Rider>,
}

/// Plan surface override applied to a placed model's non-glowing materials.
#[derive(Clone)]
pub enum ModelSurface {
    /// Replace non-glowing materials with this plan surface, laid by world
    /// position at `size` metres per repeat.
    Surface(Tiling),
    /// Keep the model's base colour from its atlas and lay this surface's
    /// normal, roughness, occlusion and height (parallax) by world position.
    Relief { surface: Tiling, strength: f32 },
}

pub struct Kind {
    pub id: String,
    pub path: PathBuf,
    pub model: Shape,
    /// Optional plan surface or relief laid onto non-glowing materials.
    pub surface: Option<ModelSurface>,
    /// The model's own bounds, about its origin.
    pub lo: Vec3,
    pub hi: Vec3,
}

/// What a model is drawn from.
pub enum Shape {
    Rigid(Painted),
    /// A skinned GLB, drawn playing `clip` looped, or holding its first frame.
    Skinned {
        bytes: Vec<u8>,
        clip: String,
        still: bool,
    },
}

pub struct Placed {
    /// Index into `Models::kinds`.
    pub kind: usize,
    /// Index into `Level::markers`.
    pub marker: usize,
    pub at: Affine3A,
    /// The turn about +Y in radians, right-handed, as `at` holds it.
    pub yaw: f32,
    pub solid: bool,
    /// Bounds in the level, turned.
    pub lo: Vec3,
    pub hi: Vec3,
}

impl Models {
    /// The renderer handles the range of this placement, including the fade.
    pub fn has_draw_range(&self, i:usize)->bool {
        self.ranges.get(i).is_some_and(Option::is_some)
    }
    /// Plant instances follow regular placements in the visibility mask.
    /// They have no marker, selectable bounds or collision.
    pub fn plant_positions(&self) -> impl Iterator<Item = Vec3> + '_ {
        self.cracks.plants.values().flatten().map(|plant| Vec3::from(plant.at.translation))
    }

    /// Read every model a marker places, relative to `dir`.
    pub fn load(plan: &Plan, level: &Level, dir: &Path) -> Result<Self> {
        let needs_surfaces = plan
            .models
            .values()
            .any(|m| m.surface.is_some() || m.relief.is_some());
        let surfaces = if needs_surfaces {
            Surfaces::load(plan, dir)?
        } else {
            Surfaces::default()
        };
        Self::load_with_surfaces(plan, level, &surfaces, dir)
    }
    /// As `load`, reusing already-read `surfaces` for models with `surface` or `relief`.
    pub fn load_with_surfaces(
        plan: &Plan,
        level: &Level,
        surfaces: &Surfaces,
        dir: &Path,
    ) -> Result<Self> {
        Self::load_with_progress(plan, level, surfaces, dir, None, false)
    }
    fn load_with_progress(plan: &Plan, level: &Level, surfaces: &Surfaces, dir: &Path,
        progress: Option<&Progress>, zone: bool) -> Result<Self> {
        let mut cracks = match cracks::Cracks::build_for(plan, level, dir, progress, zone) {
            Err(e) if zone => {
                eprintln!("Cracks: {e:#}. Left out");
                cracks::Cracks::default()
            }
            result => result?,
        };
        if let Some(p) = progress { p.step("Reading models"); }
        let mut out = Self { zone, ..Self::default() };
        let moving: HashSet<_> = level.markers.iter()
            .filter(|m| m.motion.is_some() || m.rides.is_some()).filter_map(|m| m.model()).collect();
        let heated: HashSet<_> = level.markers.iter()
            .filter(|m| m.heat.is_some()).filter_map(|m| m.model()).collect();
        let marked = level.markers.iter().enumerate()
            .filter_map(|(i, m)| Some((m.model()?, Some((i, m)), None)));
        let plants = cracks.plants.iter().map(|(id, roots)| (id.as_str(), None, Some(roots)));
        // The parts of each kind that move by themselves: their own kinds, by where they sit.
        let mut parts: HashMap<usize, Vec<(usize, Vec3, Motion, Option<Heat>)>> = HashMap::new();
        let cover = plan.terrain.iter().flat_map(|t| &t.cover)
            .flat_map(|c| &c.rules).flat_map(|rule|rule.models.keys())
            .map(|id|(id.as_str(),None,None));
        // Decode independent files off-thread. The first use still decides
        // whether a file is a plant, whether failure is fatal, and its slot.
        let uses: Vec<_> = marked.chain(plants).chain(cover).collect();
        let mut first = HashSet::new();
        let mut jobs = vec![];
        for &(id, mark, _) in &uses {
            if first.insert(id) {
                let spec = plan.models.get(id).with_context(|| format!("No model {id:?} in the plan's models"))?;
                jobs.push((id, spec, mark.is_none()));
            }
        }
        let mut decoded = HashMap::new();
        if zone && jobs.len() > 1 {
            use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
            let workers = std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1)).clamp(1, 6);
            let next = AtomicUsize::new(0);
            let results = std::sync::Mutex::new(&mut decoded);
            if let Some(p) = progress { p.total(jobs.len()); }
            std::thread::scope(|s| {
                for _ in 0..workers.min(jobs.len()) {
                    s.spawn(|| while let Some(&(id, spec, plant)) = jobs.get(next.fetch_add(1, Relaxed)) {
                        let result = read_kind(id, spec, dir, surfaces, moving.contains(id), heated.contains(id), plant);
                        results.lock().unwrap().insert(id, result);
                        if let Some(p) = progress { p.advance(1); }
                    });
                }
            });
        }
        let mut kinds = HashMap::new();
        for (id, mark, roots) in uses {
            if out.skipped.contains(id) { continue; }
            let spec = plan.models.get(id).with_context(|| format!("No model {id:?} in the plan's models"))?;
            let kind = match kinds.get(id).copied() {
                Some(i) => i,
                None => {
                    // Marked models come first. Plants and scatter never contribute solids,
                    // even when their file uses the default solid flag.
                    let required = mark.is_some() && spec.solid;
                    let loaded = decoded.remove(id).unwrap_or_else(||
                        read_kind(id, spec, dir, surfaces, moving.contains(id), heated.contains(id), mark.is_none()));
                    let (kind, lods, cut, hides) = match loaded {
                        Err(e) if zone && !required => {
                            eprintln!("{e:#}. Left out");
                            out.skipped.insert(id.to_owned());
                            continue;
                        }
                        result => result?,
                    };
                    let path = kind.path.clone();
                    if !lods.is_empty() { out.lods.insert(id.to_owned(), lods); }
                    if !hides.is_empty() { out.hides.insert(id.to_owned(), hides); }
                    if let Some(share) = spec.own_light {
                        out.own_light.insert(id.to_owned(), share);
                    }
                    let own = out.kinds.len();
                    kinds.insert(id, own);
                    out.kinds.push(kind);
                    for (part, heat, lods) in cut {
                        let id = format!("{id}#{}", part.name);
                        let (lo, hi) = rigid_bounds(&part.model, &lods);
                        if !lods.is_empty() { out.lods.insert(id.clone(), lods); }
                        if let Some(share) = spec.own_light { out.own_light.insert(id.clone(), share); }
                        out.owners.insert(out.kinds.len(), own);
                        parts.entry(own).or_default().push((out.kinds.len(), part.pivot.into(), part.motion, heat));
                        // A plan's surface lies still in the world, so a part keeps its own pictures.
                        out.kinds.push(Kind { id, path: path.clone(), model: Shape::Rigid(part.model), surface: None, lo, hi });
                    }
                    own
                }
            };
            let k = &out.kinds[kind];
            let range = |scale:f32| {
                (spec.landmark || spec.draw.is_some() || level.terrain.is_some()).then_some(
                    lod::RangeRule {
                        landmark: spec.landmark,
                        metres: spec.draw,
                        diameter: (k.hi-k.lo).max_element()*scale,
                    })
            };
            let Some((marker_index, marker)) = mark else {
                if parts.contains_key(&kind) || spec.motion.is_some() || spec.heat.is_some() {
                    if zone {
                        if out.unplantable.insert(id.to_owned()) {
                            eprintln!("Model {id}: a moving or heated model cannot be planted. Keeping its marks");
                        }
                        continue;
                    }
                    bail!("Model {id}: what grows or lies strewn cannot move");
                }
                // Cover uses its own scatter ranges. Only crack plants follow
                // the marked placements in the stage's visibility mask.
                if let Some(roots) = roots {
                    out.ranges.extend(roots.iter().map(|p| range(p.at.matrix3.x_axis.length())));
                }
                continue;
            };
            let at = Affine3A::from_rotation_translation(
                Quat::from_rotation_y(marker.angle()),
                Vec3::from(marker.position),
            );
            let (lo, hi) = turned(at, k.lo, k.hi);
            let whole = marker.motion.or(spec.motion).map(|motion| (Vec3::ZERO, motion));
            let heat = marker.heat.as_ref().or(spec.heat.as_ref());
            let rides = marker.rides.is_some();
            let reach = range(1.);
            let owner = out.placed.len();
            out.ranges.push(reach);
            out.placed.push(Placed {
                kind,
                marker: marker_index,
                at,
                yaw: marker.angle(),
                solid: spec.solid,
                lo,
                hi,
            });
            if whole.is_some() || rides || heat.is_some() {
                out.moves.push(Move { placed: owner, owner: None, heat: heat.cloned(), steps: whole.into_iter().collect(), carriers: vec![] });
            }
            for &(kind, pivot, motion, ref own_heat) in parts.get(&kind).into_iter().flatten() {
                let at = at * Affine3A::from_translation(pivot);
                let (lo, hi) = turned(at, out.kinds[kind].lo, out.kinds[kind].hi);
                out.moves.push(Move {
                    placed: out.placed.len(),
                    owner: Some(owner),
                    heat: own_heat.as_ref().or(heat).cloned(),
                    steps: whole.into_iter().chain([(pivot, motion)]).collect(),
                    carriers: vec![],
                });
                // Seen as far as the model it belongs to.
                out.ranges.push(reach);
                out.placed.push(Placed { kind, marker: marker_index, at, yaw: marker.angle(), solid: false, lo, hi });
            }
        }
        cracks.plants.retain(|id, _| !out.skipped.contains(id) && !out.unplantable.contains(id));
        out.mount(plan, level)?;
        out.swept_bounds();
        lod::carry(&out.placed, &mut out.ranges);
        for m in &out.moves {
            if let Some(owner) = m.owner {
                out.ranges[m.placed] = out.ranges[owner];
            }
        }
        out.cracks = cracks;
        Ok(out)
    }
    /// Collision boxes of the solid models.
    pub fn solids(&self) -> impl Iterator<Item = Collider> + '_ {
        self.placed.iter().filter(|p| p.solid).map(|p| Collider {
            min: p.lo.into(),
            max: p.hi.into(),
        })
    }
}

type Versions = Vec<(f32, Shape)>;
type Parts = Vec<(gw_assets::rigid::Moving, Option<Heat>, Versions)>;

fn rigid_bounds(near: &Painted, lods: &Versions) -> (Vec3, Vec3) {
    let far = lods.iter().filter_map(|(_, shape)| match shape {
        Shape::Rigid(m) => Some(m),
        _ => None,
    });
    std::iter::once(near).chain(far).flat_map(|m| &m.mesh)
        .map(|v| Vec3::from_slice(v))
        .fold((Vec3::MAX, Vec3::MIN), |(lo, hi), p| (lo.min(p), hi.max(p)))
}

/// Finish all fallible work before publishing any kind, part or version.
fn read_kind(id: &str, spec: &gw_assets::blockout::ModelFile, dir: &Path, surfaces: &Surfaces,
    moving: bool, heated: bool, plant: bool) -> Result<(Kind, Versions, Parts, Vec<Affine3A>)> {
    let path = dir.join(&spec.path);
    let bytes = model_glb(dir, &spec.path)
        .map_err(|e| anyhow::anyhow!("Model {id}: cannot read {}: {e}", path.display()))?;
    let gw_assets::rigid::ModelInfo { skinned, mut animation, hides: boxes } =
        gw_assets::rigid::model_info(&bytes).map_err(anyhow::Error::msg)
            .with_context(|| format!("Model {id}: {}", path.display()))?;
    let (model, bounds, moving_nodes) = shape(&bytes, spec.clip.as_deref(), false, skinned, &animation.moves)
        .with_context(|| format!("Model {id}: {}", path.display()))?;
    // A wholly moving model has an empty fixed mesh. Its swept bounds follow below.
    let (mut lo, mut hi) = bounds.unwrap_or((Vec3::MAX, Vec3::MIN));
    let mut cut: Parts = moving_nodes.into_iter().map(|part| {
        let own = animation.heat.remove(&part.name);
        (part, own, vec![])
    }).collect();
    let lods = if spec.lod.is_empty() { vec![] } else {
        check_lods(id, spec, dir, &bytes, &model, &animation.moves, &mut cut)?
    };
    let surface = if let Some(name) = &spec.surface {
        let s = surfaces.get(name).with_context(|| {
            format!("Model {id}: no surface {name:?} in the plan's surfaces")
        })?;
        if s.water.is_some() && matches!(model, Shape::Skinned { .. }) {
            bail!("Model {id}: surface {name:?} is water, which cannot be laid on a skinned model");
        }
        Some(ModelSurface::Surface(s.clone()))
    } else if let Some(name) = &spec.relief {
        let s = surfaces.get(name).with_context(|| {
            format!("Model {id}: no surface {name:?} in the plan's surfaces")
        })?;
        if s.water.is_some() {
            bail!("Model {id}: relief {name:?} is water, which has no relief to lay on a model");
        }
        Some(ModelSurface::Relief {
            surface: s.clone(),
            strength: spec.relief_strength(),
        })
    } else {
        None
    };
    if plant && (!cut.is_empty() || spec.motion.is_some() || spec.heat.is_some()) {
        bail!("Model {id}: what grows or lies strewn cannot move");
    }
    if (heated || spec.heat.is_some()) && matches!(model, Shape::Skinned { .. }) {
        bail!("Model {id}: heat needs a rigid model");
    }
    if moving || spec.motion.is_some() {
        if matches!(model, Shape::Skinned { .. }) {
            bail!("Model {id}: a skinned model moves by its clip and takes no motion");
        }
        if surface.is_some() {
            bail!("Model {id}: a plan's surface lies still in the world. A model that moves needs its own pictures");
        }
    }
    let mut hides = vec![];
    if let Shape::Rigid(still) = &model {
        // A box in a moving part or an absent version cannot occlude anything.
        if cut.is_empty() && lods.iter().all(|(_, v)| !v.empty()) {
            hides = hiding(id, boxes, lo, hi);
        }
        (lo, hi) = rigid_bounds(still, &lods);
        for (part, _, versions) in &cut {
            let (min, max) = rigid_bounds(&part.model, versions);
            let (min, max) = part.motion.swept(min, max);
            let pivot = Vec3::from(part.pivot);
            lo = lo.min(pivot + min);
            hi = hi.max(pivot + max);
        }
    }
    Ok((Kind { id: id.into(), path, model, surface, lo, hi }, lods, cut, hides))
}

impl Shape {
    fn empty(&self) -> bool {
        matches!(self, Self::Rigid(m) if m.mesh.is_empty())
    }
}

/// Bundle JSON models before checking their skin, clips or rigid mesh.
/// The bundler rebases local URIs onto the model's plan-relative path.
/// Working plans can use parent directories and symlinks to reach shared art.
fn model_glb(dir: &Path, file: &str) -> Result<Vec<u8>, String> {
    if Path::new(file).is_absolute() {
        return Err(format!("expected a plan-relative model path: {file}"));
    }
    let read = |name: &str| std::fs::read(dir.join(name)).map_err(|e| format!("{name}: {e}"));
    let bytes = read(file)?;
    if Path::new(file).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("gltf")) {
        gw_assets::gltf_files::bundle(file, &bytes, read)
    } else {
        Ok(bytes)
    }
}

/// Retain the checked versions for upload alongside the main mesh.
fn check_lods(id: &str, spec: &gw_assets::blockout::ModelFile, dir: &Path, bytes: &[u8], model: &Shape,
    moves: &std::collections::BTreeMap<String, Motion>, parts: &mut Parts) -> Result<Versions> {
    let joints = |bytes: &[u8]| -> Result<Vec<String>> {
        let mut skin = gw_assets::skin::Skin::default();
        skin.append(bytes, |_, c| c).map_err(anyhow::Error::msg)?;
        Ok(skin.joint_names().into_iter().map(str::to_owned).collect())
    };
    let mut versions = vec![];
    let clip = match model {
        Shape::Skinned { clip, .. } => Some(clip.as_str()),
        Shape::Rigid(_) => None,
    };
    let skinned = clip.is_some();
    let near = if skinned { joints(bytes)? } else { vec![] };
    for lod in &spec.lod {
        let path = dir.join(&lod.path);
        let far = model_glb(dir, &lod.path)
            .map_err(|e| anyhow::anyhow!("Model {id}: cannot read lod {}: {e}", path.display()))?;
        let is_skin = gw_assets::skin::is_skinned(&far).map_err(anyhow::Error::msg)
            .with_context(|| format!("Model {id}: lod {}", path.display()))?;
        let (shape, _, cut) = shape(&far, clip, true, is_skin, moves)
            .with_context(|| format!("Model {id}: lod {}", path.display()))?;
        if matches!(shape, Shape::Skinned { .. }) != skinned {
            bail!("Model {id}: lod {} must be {} like {}", path.display(),
                if skinned { "skinned" } else { "rigid" }, spec.path);
        }
        if skinned && joints(&far)? != near {
            bail!("Model {id}: lod {} must have the same joints, by name and order, as {}", path.display(), spec.path);
        }
        // Even an omitted node has a (blank) version at this distance.
        let mut by_name: HashMap<_, _> = cut.into_iter().map(|p| (p.name, (p.pivot, p.model))).collect();
        for (part, _, versions) in parts.iter_mut() {
            let mut far = Painted::default();
            if let Some((pivot, mut mesh)) = by_name.remove(&part.name) {
                let offset = Vec3::from(pivot) - Vec3::from(part.pivot);
                for v in &mut mesh.mesh {
                    v[0] += offset.x;
                    v[1] += offset.y;
                    v[2] += offset.z;
                }
                far = mesh;
            }
            versions.push((lod.from, Shape::Rigid(far)));
        }
        versions.push((lod.from, shape));
    }
    Ok(versions)
}

/// The boxes a model hides things behind. One that reaches out of the model would hide
/// what can be seen. It is reported and left out, for the picture is right without it.
fn hiding(id: &str, boxes: Result<Vec<gw_assets::rigid::HidingBox>, String>, lo: Vec3, hi: Vec3) -> Vec<Affine3A> {
    let boxes = boxes.unwrap_or_else(|e| {
        eprintln!("Model {id}: {e}. It hides nothing");
        vec![]
    });
    boxes.iter().filter_map(|b| {
        let at = Affine3A::from_scale_rotation_translation(Vec3::from(b.size) * 0.5,
            Quat::from_rotation_y(b.turn.to_radians()), Vec3::from(b.middle));
        let (from, to) = turned(at, Vec3::NEG_ONE, Vec3::ONE);
        let inside = from.cmpge(lo - 0.02).all() && to.cmple(hi + 0.02).all();
        if !inside {
            eprintln!("Model {id}: hides: the box at {:?} reaches from {from} to {to}, outside the model's {lo} to {hi}. Left out", b.middle);
        }
        inside.then_some(at)
    }).collect()
}

fn shape(bytes: &[u8], clip: Option<&str>, lod: bool, skinned: bool, moves: &std::collections::BTreeMap<String, Motion>)
    -> Result<(Shape, Option<(Vec3, Vec3)>, Vec<gw_assets::rigid::Moving>)> {
    fn bounds(mut points: impl Iterator<Item = Vec3>) -> Option<(Vec3, Vec3)> {
        let first = points.next()?;
        Some(points.fold((first, first), |(lo, hi), p| (lo.min(p), hi.max(p))))
    }
    use gw_assets::skin;
    if !skinned {
        if let Some(clip) = clip {
            bail!("A rigid model has no clips to play {clip:?}");
        }
        let (model, parts) = gw_assets::rigid::import_moving(bytes, moves, lod).map_err(anyhow::Error::msg)?;
        let points = if lod || !moves.is_empty() { None } else {
            bounds(model.mesh.iter().map(|v| Vec3::from_slice(v)))
        };
        return Ok((Shape::Rigid(model), points, parts));
    }
    if !moves.is_empty() { bail!("a skinned model moves by its clips and has no moves of its own"); }
    let clips = skin::clip_names(bytes).map_err(anyhow::Error::msg)?;
    let (clip, still) = match clip {
        Some(c) if clips.iter().any(|n| n == c) => (c.to_owned(), false),
        Some(c) => bail!("No clip {c:?}; it has {}", clips.join(", ")),
        None => match clips.first() {
            Some(first) => (first.clone(), true),
            None => bail!("A skinned model needs a clip and this one has none"),
        },
    };
    let mut skin = skin::Skin::default();
    skin.append(bytes, |_, c| c).map_err(anyhow::Error::msg)?;
    let points = bounds(skin.vertices.iter().map(|v| Vec3::from_slice(&v[0])));
    if !lod && points.is_none() { bail!("A skinned model has no triangles"); }
    let model = Shape::Skinned {
        bytes: bytes.to_vec(),
        clip,
        still,
    };
    if !lod && points.is_none() { bail!("skinned model has no triangles"); }
    Ok((model, points, vec![]))
}

fn is_glowing(m: &gw_assets::Material) -> bool {
    m.glow.is_some() || m.glow_color.iter().any(|&c| c != 0.)
}

/// Apply a plan `surface` or `relief` override to a rigid model's non-glowing
/// materials, leaving glowing materials untouched. Textures copied from `Tiling`
/// keep identical encoded bytes so `paint::load_laid` shares one GPU copy with
/// the block-out walls.
pub fn apply_model_surface(
    model: &Painted,
    mode: &ModelSurface,
) -> (Painted, Vec<crate::paint::Lay>) {
    let mut out = Painted {
        mesh: model.mesh.clone(),
        uv: if model.uv.is_empty() {
            crate::paint::plain_uv(model.mesh.len() as u32)
        } else {
            model.uv.clone()
        },
        uv1: model.uv1.clone(),
        normals: model.normals.clone(),
        sections: vec![],
        materials: vec![],
        textures: vec![],
    };
    let mut lays = vec![];
    let mut model_tex: HashMap<u32, u32> = HashMap::new();
    let mut surf_tex: HashMap<u32, u32> = HashMap::new();
    let copy_tex = |src: &[gw_assets::Texture],
                    map: &mut HashMap<u32, u32>,
                    dst: &mut Vec<gw_assets::Texture>,
                    idx: Option<u32>|
     -> Option<u32> {
        let i = idx?;
        Some(*map.entry(i).or_insert_with(|| {
            let new_i = dst.len() as u32;
            dst.push(src[i as usize].clone());
            new_i
        }))
    };

    let fallback_sections = if model.sections.is_empty() && !model.mesh.is_empty() {
        vec![(0..model.mesh.len() as u32, None)]
    } else {
        vec![]
    };
    let sections = if model.sections.is_empty() {
        fallback_sections.as_slice()
    } else {
        model.sections.as_slice()
    };

    let mut shared_surface_mat: Option<u32> = None;
    let mut glowing_map: HashMap<u32, u32> = HashMap::new();
    let mut relief_map: HashMap<Option<u32>, u32> = HashMap::new();

    for (range, mat_idx) in sections {
        let orig = mat_idx.and_then(|i| model.materials.get(i as usize));
        if let (Some(old_i), Some(m)) = (*mat_idx, orig)
            && is_glowing(m)
        {
            let new_i = *glowing_map.entry(old_i).or_insert_with(|| {
                let mut copy = m.clone();
                copy.base = copy_tex(&model.textures, &mut model_tex, &mut out.textures, m.base);
                copy.normal = copy_tex(&model.textures, &mut model_tex, &mut out.textures, m.normal);
                copy.rough = copy_tex(&model.textures, &mut model_tex, &mut out.textures, m.rough);
                copy.occlusion =
                    copy_tex(&model.textures, &mut model_tex, &mut out.textures, m.occlusion);
                copy.glow = copy_tex(&model.textures, &mut model_tex, &mut out.textures, m.glow);
                copy.overlay =
                    copy_tex(&model.textures, &mut model_tex, &mut out.textures, m.overlay);
                let idx = out.materials.len() as u32;
                out.materials.push(copy);
                lays.push(crate::paint::Lay::default());
                idx
            });
            out.sections.push((range.clone(), Some(new_i)));
            continue;
        }
        match mode {
            ModelSurface::Surface(s) => {
                for v in &mut out.mesh[range.start as usize..range.end as usize] {
                    v[3] = s.tint[0];
                    v[4] = s.tint[1];
                    v[5] = s.tint[2];
                }
                if let Some(water) = &s.water {
                    // The simple lighting takes the picture from here, not from the
                    // place in the world. The second pair is the depth, and how far
                    // the bank is: nothing is known of one, so no foam lies along it.
                    out.uv1.resize(out.mesh.len(), [0.; 2]);
                    for i in (range.start as usize..range.end as usize).step_by(3) {
                        let p: [Vec3; 3] = std::array::from_fn(|k| Vec3::from_slice(&out.mesh[i + k][..3]));
                        let n = (p[1] - p[0]).cross(p[2] - p[0]).abs();
                        for (k, p) in p.into_iter().enumerate() {
                            let on = if n.y >= n.x.max(n.z) { p.xz() } else if n.x >= n.z { p.zy() } else { p.xy() };
                            out.uv[i + k] = (on / s.size).to_array();
                            out.uv1[i + k] = [water.depth.unwrap_or(100.), 100.];
                        }
                    }
                }
                let mat_id = *shared_surface_mat.get_or_insert_with(|| {
                    let mut laid = s.lay_for_model();
                    let mat = gw_assets::Material {
                        base: copy_tex(&s.textures, &mut surf_tex, &mut out.textures, s.material.base),
                        normal: copy_tex(
                            &s.textures,
                            &mut surf_tex,
                            &mut out.textures,
                            s.material.normal,
                        ),
                        rough: copy_tex(
                            &s.textures,
                            &mut surf_tex,
                            &mut out.textures,
                            s.material.rough,
                        ),
                        occlusion: copy_tex(
                            &s.textures,
                            &mut surf_tex,
                            &mut out.textures,
                            s.material.occlusion,
                        ),
                        ..s.material.clone()
                    };
                    laid.layer = copy_tex(&s.textures, &mut surf_tex, &mut out.textures, laid.layer);
                    laid.height =
                        copy_tex(&s.textures, &mut surf_tex, &mut out.textures, laid.height);
                    let idx = out.materials.len() as u32;
                    out.materials.push(mat);
                    lays.push(laid);
                    idx
                });
                out.sections.push((range.clone(), Some(mat_id)));
            }
            ModelSurface::Relief { surface: s, strength } => {
                let mat_id = *relief_map.entry(*mat_idx).or_insert_with(|| {
                    let base_mat = orig.cloned().unwrap_or_default();
                    let base_rough = base_mat.roughness;
                    let mut laid = s.lay_for_relief(*strength, base_rough);
                    let mat = gw_assets::Material {
                        base: copy_tex(
                            &model.textures,
                            &mut model_tex,
                            &mut out.textures,
                            base_mat.base,
                        ),
                        overlay: copy_tex(
                            &model.textures,
                            &mut model_tex,
                            &mut out.textures,
                            base_mat.overlay,
                        ),
                        normal: copy_tex(
                            &s.textures,
                            &mut surf_tex,
                            &mut out.textures,
                            s.material.normal,
                        ),
                        normal_scale: s.material.normal_scale,
                        rough: copy_tex(
                            &s.textures,
                            &mut surf_tex,
                            &mut out.textures,
                            s.material.rough,
                        ),
                        roughness: s.material.roughness,
                        metallic: s.material.metallic,
                        occlusion: copy_tex(
                            &s.textures,
                            &mut surf_tex,
                            &mut out.textures,
                            s.material.occlusion,
                        ),
                        occlusion_strength: s.material.occlusion_strength,
                        occlusion_uv1: false,
                        includes_occlusion: false,
                        glow: None,
                        glow_color: [0.; 3],
                        glow_by: gw_assets::GlowBy::Always,
                        flow: [0.; 2],
                        cutoff: base_mat.cutoff,
                        unlit: base_mat.unlit,
                        blend: base_mat.blend,
                        alpha: base_mat.alpha,
                    };
                    laid.height =
                        copy_tex(&s.textures, &mut surf_tex, &mut out.textures, laid.height);
                    let idx = out.materials.len() as u32;
                    out.materials.push(mat);
                    lays.push(laid);
                    idx
                });
                out.sections.push((range.clone(), Some(mat_id)));
            }
        }
    }
    (out, lays)
}

/// The level-aligned bounds of a box after a transform.
pub fn turned(at: Affine3A, lo: Vec3, hi: Vec3) -> (Vec3, Vec3) {
    (0..8).fold(
        (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
        |(a, b), i| {
            let c = vec3(
                if i & 1 == 0 { lo.x } else { hi.x },
                if i & 2 == 0 { lo.y } else { hi.y },
                if i & 4 == 0 { lo.z } else { hi.z },
            );
            let p = at.transform_point3(c);
            (a.min(p), b.max(p))
        },
    )
}

impl LevelStage {
    pub fn new(r: &mut Renderer, level: &Level, q: Quality) -> Result<Self> {
        Self::new_with_progress(r, level, q, None)
    }
    pub fn new_with_progress(r: &mut Renderer, level: &Level, q: Quality, progress: Option<&Progress>) -> Result<Self> {
        Self::new_with_surfaces(r, level, q, &Surfaces::default(), progress)
    }
    /// When the palette is already known, avoid clipping, sorting and
    /// uploading a temporary flat-colour copy of the entire level.
    pub fn new_with_surfaces(r: &mut Renderer, level: &Level, q: Quality, surfaces: &Surfaces,
        progress: Option<&Progress>) -> Result<Self> {
        if let Some(p) = progress { p.step("Building the level"); }
        let (low, high) = bounds(level)?;
        r.enable_post(Settings {
            tonemap: Tonemap::Aces,
            bloom: Self::bloom(q),
            vignette: 0.25,
            exposure: 0.85,
            ..Default::default()
        });
        let (maps, mesh) = terrain::prepare(level, low, high, progress)?;
        let tiles = maps.each_ref().map(|row| row.each_ref().map(Vec::as_slice));
        let mut land = if let Some(t) = &level.terrain {
            Landscape::for_zone(r, t, &tiles, progress)
        } else {
            Landscape::try_configured_with_progress(r, &mesh.vertices, &mesh.indices, &tiles, false, true, progress)
        }.map_err(anyhow::Error::msg)?;
        drop(mesh);
        land.set_environment(r, level.terrain.as_deref())?;
        terrain::upload(r, &mut land, level, progress);
        land.physical_ground = true;
        land.cull_below_pixels = if level.terrain.is_some() { 1.5 } else { 4. };
        land.shadow_softness = Self::shadow_softness(q);
        terrain::configure(&mut land, level, low, high);
        land.palette = land
            .palette
            .with_fill(vec3(0.36, 0.38, 0.44), vec3(0.16, 0.15, 0.14))
            .with_sun(vec3(1.25, 1.12, 0.92));

        let mut stage = Self {
            land,
            cover: cover::Cover::default(),
            streaming_ms: 0.,
            contact_centre: start(level).map_or(Vec2::ZERO,|(p,_)|p.xz()),
            contact_boxes: Vec::new(),
            contact_plants: true,
            terrain: level.terrain.clone(),
            wet_ground: terrain::has_water(level),
            mesh: level.mesh.clone(),
            solids: level.solids.clone(),
            uv: level.uv.clone(),
            paint: level.paint.clone(),
            normals: level.normals.clone(),
            surfaces: surfaces.clone(),
            batches: vec![],
            level: false,
            stock: Default::default(),
            placements: vec![],
            movers: vec![],
            machines: Default::default(),
            parts: Default::default(),
            rigid_at: Default::default(),
            slots: vec![],
            rooms: Default::default(),
            riders: vec![],
            time: None,
            crack_ceilings: vec![],
            ceiling_plants: Default::default(),
            hide_ceiling_cracks: false,
            shown: None,
            tints: Default::default(),
            heat: Default::default(),
            hidden: Default::default(),
            model_ranges: vec![],
            ends: Default::default(),
            all_models: false,
            posed: vec![],
            pose_frame: 0,
            model_stats: ModelStats::default(),
            cpu: [0; 6],
            lamp_rank: vec![],
            clock: 0.,
            lighting: Lighting::default(),
            lantern: None,
            lantern_on: false,
            bearer: None,
            air: AirBlend::default(),
            lit: false,
            shadows: false,
            water_bodies: vec![],
            level_water: 0,
            model_water: ModelWater::default(),
            water_reflection: true,
            parallax_enabled: true,
            effects: PlacedEffects::default(),
            effects_mode: Effects::All,
            all_effects: false,
            selected_marker: None,
            low,
            high,
            cut: None,
        };
        stage.sync_parallax();
        stage.rebuild(r, progress);
        Ok(stage)
    }
    fn bloom(q: Quality) -> Option<Bloom> {
        (q == Quality::High).then(|| Bloom { strength: 0.12, ..Default::default() })
    }
    fn shadow_softness(q: Quality) -> f32 {
        if q == Quality::High { 2. } else { 0. }
    }
    /// Change what `new` chose by its quality, between two frames.
    pub fn set_quality(&mut self, r: &mut Renderer, q: Quality) {
        self.land.shadow_softness = Self::shadow_softness(q);
        if let Some(post) = r.post_settings() {
            post.bloom = Self::bloom(q);
        }
    }
    /// The lights to draw when lit, replacing any given before.
    pub fn set_lighting(&mut self, lighting: &Lighting) {
        self.rooms.edited();
        self.lighting = lighting.clone();
        self.lantern = lighting.lantern.clone();
        self.air.reset();
        self.land.interior = None;
        self.set_lit(self.lit);
    }
    pub fn lighting(&self) -> &Lighting {
        &self.lighting
    }
    /// Switch the player's lantern on or off. Only lit views draw it.
    pub fn set_lantern(&mut self, on: bool) {
        self.lantern_on = on;
    }
    pub fn lantern(&self) -> bool {
        self.lantern_on
    }
    /// The body whose room this is, by its feet and heading, when the eye is behind it: it
    /// carries the lantern, and the air is that of the room it stands in.
    pub fn set_bearer(&mut self, bearer: Option<(Vec3, f32)>) {
        self.bearer = bearer;
    }
    /// The eyes of the bearer, or `sight` without one.
    fn inhabitant(&self, sight: Sight) -> Sight {
        self.bearer.map_or(sight, |(feet, heading)| Sight { eye: feet + Vec3::Y * EYE, forward: forward(heading, 0.) })
    }
    /// Override the lantern's settings, or `None` for the default.
    pub fn set_lantern_spec(&mut self, lantern: Option<Lantern>) {
        self.lantern = lantern;
    }
    /// The active lantern settings: the plan's, or the default when absent.
    pub fn lantern_spec(&self) -> Lantern {
        self.lantern.clone().unwrap_or_default()
    }
    pub fn lit(&self) -> bool {
        self.lit
    }
    /// Let the lights that cast shadows do so when lit: the two nearest the
    /// eye, at the cost of drawing what they see six times each.
    pub fn set_shadows(&mut self, on: bool) {
        self.shadows = on;
    }
    /// Whether placed models cast sun shadows, for comparisons. Set it after loading.
    pub fn set_model_shadows(&mut self, on: bool) {
        for &(batch, _) in &self.placements { self.batches[batch].casts_sun_shadow = on; }
    }
    pub fn shadows(&self) -> bool {
        self.shadows
    }
    /// Turn screen-space reflections on the most prominent water body on or
    /// off. Moving ripples and foam stay on either way.
    pub fn set_water_reflection(&mut self, on: bool) {
        self.water_reflection = on;
    }
    pub fn water_reflection(&self) -> bool {
        self.water_reflection
    }
    /// Switch parallax occlusion mapping on or off. Parallax also turns off
    /// when `Effects::Off` is active or when the plan sets `"parallax": false`.
    pub fn set_parallax(&mut self, on: bool) {
        self.parallax_enabled = on;
        self.sync_parallax();
    }
    pub fn parallax(&self) -> bool {
        self.parallax_enabled
    }
    /// Whether parallax occlusion mapping is currently active on the GPU.
    pub fn parallax_active(&self) -> bool {
        self.parallax_enabled && self.surfaces.parallax && self.effects_mode != Effects::Off
    }
    fn sync_parallax(&mut self) {
        self.land.parallax = self.parallax_active();
    }
    /// Find the water among the models that are drawn now, beside the level's own.
    fn sync_model_water(&mut self) {
        self.water_bodies.truncate(self.level_water);
        let mut tris = vec![];
        for (i, slot, up) in &self.model_water.kinds {
            for (_, at) in self.placements[*i].1.iter().filter(|(n, at)| self.drawn(*n, at.translation.y)) {
                tris.extend(up.iter().map(|t| (*slot, t.map(|p| at.transform_point3(p)))));
            }
        }
        self.water_bodies.extend(bodies_of(&tris, |slot| self.model_water.waters.get(slot as usize)));
    }
    /// Connected water bodies currently under the cut: the level's, then the models'.
    pub fn water_bodies(&self) -> &[WaterBody] {
        &self.water_bodies
    }
    /// Attach the plan's placed effects and prepare their VFX pipelines on the GPU.
    pub fn set_placed_effects(&mut self, r: &Renderer, effects: &PlacedEffects) {
        self.set_placed_effects_with_progress(r, effects, None)
    }
    pub fn set_placed_effects_with_progress(&mut self, r: &Renderer, effects: &PlacedEffects, progress: Option<&Progress>) {
        if let Some(p) = progress { p.step("Placing effects"); }
        self.effects.stop_all(&mut self.land.vfx);
        self.land.particles = crate::particles::Particles::new(2048, 1);
        self.rooms.edited();
        self.effects = effects.clone();
        self.effects.time = self.time;
        for fx in self.effects.prepared_effects() {
            self.land.prepare_effect(r, fx);
        }
        if self.effects.has_shafts() {
            self.land.prepare_lens(r, false);
        }
    }
    /// Switch which placed effects play: `All`, `Lights` (flames and fall sheets), or `Off`.
    pub fn set_effects(&mut self, mode: Effects) {
        if mode == self.effects_mode {
            return;
        }
        self.effects_mode = mode;
        if mode == Effects::Off {
            self.effects.stop_all(&mut self.land.vfx);
            self.land.particles = crate::particles::Particles::new(2048, 1);
        }
        self.sync_parallax();
    }
    pub fn effects(&self) -> Effects {
        self.effects_mode
    }
    /// Play effects at any distance when true, or only within 40 m of the eye.
    pub fn set_all_effects(&mut self, all: bool) {
        self.all_effects = all;
    }
    /// Marker index currently selected in Design Mode (its effect plays even in
    /// `Effects::Lights` mode while being picked, moved or turned).
    pub fn set_selected_marker(&mut self, marker: Option<usize>) {
        self.selected_marker = marker;
    }
    /// Move every effect placed by `marker_index` while dragging it in Design Mode.
    pub fn move_marker_effects(&mut self, marker_index: usize, pos: Vec3, yaw: f32) {
        self.rooms.edited();
        for r in self.riders.iter_mut().filter(|r| r.marker == marker_index) {
            r.mark = Affine3A::from_rotation_translation(Quat::from_rotation_y(yaw), pos);
        }
        self.effects
            .move_marker(marker_index, pos, Quat::from_rotation_y(yaw), &mut self.land.vfx);
    }
    /// Reset effects to a clean deterministic state and advance them for
    /// `seconds` in fixed 60 Hz steps at `eye`, so still views (such as tours)
    /// show developed flames, risen smoke, fallen drips and drifting dust.
    pub fn warm_effects(&mut self, eye: Vec3, seconds: f32) {
        self.land.particles = crate::particles::Particles::new(2048, 1);
        self.land.vfx.clear();
        self.effects.reset();
        self.clock = 0.;
        let steps = (seconds * 60.).round().max(0.) as u32;
        let dt = 1. / 60.;
        for _ in 0..steps {
            self.land.advance(dt);
            self.clock += dt;
            let _ = self.effects.step(
                eye,
                dt,
                self.cut,
                self.effects_mode,
                self.selected_marker,
                self.all_effects,
                &self.lighting,
                &mut self.land.particles,
                &mut self.land.vfx,
            );
        }
    }
    /// Draw by the plan's lights, its ambient and its fog, under a roof with
    /// no sky or sun, or in the flat working light: sun, sky and a lamp at
    /// the eye.
    pub fn set_lit(&mut self, lit: bool) {
        self.lit = lit;
        if !lit {
            self.air.reset();
            self.land.interior = None;
        } else if self.land.interior.is_none() {
            self.land.interior = Some(interior(&Air {
                ambient: self.lighting.ambient.unwrap_or(AMBIENT),
                fog: self.lighting.fog,
                room: None,
            }));
        }
    }
    /// How many of the lights under the cut are shaded this frame, of how
    /// many there are.
    pub fn lights_shaded(&self) -> (usize, usize) {
        let n = self.lamps_under_cut().count();
        (n.min(LIGHTS_SHADED), n)
    }
    fn lamps_under_cut(&self) -> impl Iterator<Item = (usize, &Lamp)> {
        self.rooms.lights(self.lighting.lamps.len())
            .filter_map(|i| Some((i, self.lighting.lamps.get(i)?)))
            .filter(|(_, l)| self.cut.is_none_or(|c| l.at.y < c))
    }
    /// CPU submission time in microseconds, alongside FrameTrace's GPU passes.
    pub fn trace_cpu(&self, trace: &mut crate::timing::FrameTrace) {
        for (name, value) in ["level_rooms_us", "level_motion_us", "level_effects_us", "level_lights_us",
            "level_range_us", "level_pose_us"].into_iter().zip(self.cpu) {
            trace.counter(name, value);
        }
        let [shadows, visible, surfaces, reused] = self.land.model_cpu.get();
        trace.counter("shadow_submit_us", shadows);
        trace.counter("portal_prepare_us", self.land.portal_us.get());
        trace.counter("model_visibility_us", visible);
        trace.counter("model_surfaces_us", surfaces);
        trace.counter("model_rows_retained", reused);
        trace.counter("machine_parts_gpu", if self.machines.is_empty() || self.cut.is_some() { 0 } else { self.movers.len() });
        trace.counter("level_figures", self.model_stats.creatures_by_version.iter().sum());
        trace.counter("level_instances", self.model_stats.models_sent);
    }

    /// The plan's lights for this frame, each flickering on its own phase.
    /// When on, the player's lantern comes first so the nearest-lights limit
    /// never drops it. Outdoors the hour dims the plan's lights, and one that
    /// gives nothing is left out.
    fn light_lamps(&mut self, sight: Sight) {
        let t = self.clock;
        let mut lights = std::mem::take(&mut self.land.lights);
        lights.clear();
        if self.lit && self.lantern_on {
            let spec = self.lantern_spec();
            let pos = lantern_at(self.inhabitant(sight), spec.height);
            let color = Vec3::from(spec.colour)
                * spec.strength
                * flicker_scale(t, LANTERN_PHASE, spec.flicker);
            let light = Light::point(pos, spec.reach, color);
            lights.push(if spec.shadow && self.shadows {
                light.shadowed()
            } else {
                light
            });
        }
        let by_hour = if self.lit { 1. } else { self.land.lamps_by_hour() };
        let limit = LIGHTS_SHADED.saturating_sub(lights.len());
        let reach = self.land.level_lamp_reach;
        let mut plan_lamps = std::mem::take(&mut self.lamp_rank);
        plan_lamps.clear();
        let short_points = cheaper::on("lamp-points");
        let lamps = self.lamps_under_cut();
        // Eye distances only matter if the plan can overflow the available slots.
        // The renderer still ranks the combined list at the player's focus.
        let rank = !short_points || lamps.size_hint().1.is_none_or(|n| n > limit);
        plan_lamps.extend(lamps
            .filter(|(_, l)| (l.all_hours || by_hour > 0.) && l.color != Vec3::ZERO)
            .map(|(i, l)| {
                if !rank { return (i, 0., 0.); }
                let d = l.at.distance(sight.eye);
                (i, (d - l.reach * reach).max(0.), d)
            }));
        if plan_lamps.len() > limit {
            // Compute each distance once. Only the lamps that fit have to be
            // sorted, with the original mark order breaking ties as before.
            type Ranked = (usize, f32, f32);
            let order = |a: &Ranked, b: &Ranked| a.1.total_cmp(&b.1)
                .then_with(|| a.2.total_cmp(&b.2)).then_with(|| a.0.cmp(&b.0));
            plan_lamps.select_nth_unstable_by(limit, order);
            plan_lamps.truncate(limit);
            plan_lamps.sort_unstable_by(order);
        }
        for &(i, _, _) in &plan_lamps {
            let l = &self.lighting.lamps[i];
            let color = match self.effects.flame_swing(i) {
                Some(swing) => l.color * swing,
                None if short_points && l.flicker == 0. => l.color,
                None => {
                    let phase = i as f32 * 2.399;
                    l.color * flicker_scale(t, phase, l.flicker)
                }
            } * if l.all_hours { 1. } else { by_hour };
            let light = match l.cone {
                Some((toward, angle)) => {
                    let half = (angle * 0.5).min(1.55);
                    Light::spot(l.at, toward, l.reach * reach, color, [half * 0.8, half])
                }
                None => Light::point(l.at, l.reach * reach, color),
            };
            lights.push(if l.shadow && self.shadows {
                light.shadowed()
            } else {
                light
            });
        }
        self.lamp_rank = plan_lamps;
        self.land.lights = lights;
    }
    pub fn terrain(&self) -> Option<&gw_assets::blockout::TerrainData> {
        self.terrain.as_deref()
    }
    /// Show another version of the level on the same stage.
    pub fn replace(&mut self, r: &Renderer, level: &Level) -> Result<()> {
        self.forget_rooms(r);
        let (low, high) = bounds(level)?;
        // A ceiling toggle shares the same grid. A file reload may change it.
        let changed = match (&self.terrain, &level.terrain) {
            (Some(a), Some(b)) => !std::sync::Arc::ptr_eq(a, b),
            (None, None) => false,
            _ => true,
        };
        if changed {
            let (maps, mesh) = terrain::prepare(level, low, high, None)?;
            self.land.set_environment(r, level.terrain.as_deref())?;
            let tiles = maps.each_ref().map(|row| row.each_ref().map(Vec::as_slice));
            self.land.replace_ground_maps(r, &tiles, level.terrain.as_deref())
                .map_err(anyhow::Error::msg)?;
            self.land.replace(r, &mesh.vertices, &mesh.indices);
            terrain::upload(r, &mut self.land, level, None);
            terrain::configure(&mut self.land, level, low, high);
            self.land.zone_cut(self.cut);
            self.cover = cover::Cover::default();
            self.land.cover = Default::default();
            self.terrain = level.terrain.clone();
            self.land.clear_daylight(r);
            self.wet_ground = terrain::has_water(level);
        }
        self.contact_centre = start(level).map_or(Vec2::ZERO,|(p,_)|p.xz());
        (self.low, self.high) = (low, high);
        self.mesh = level.mesh.clone();
        self.solids = level.solids.clone();
        self.uv = level.uv.clone();
        self.paint = level.paint.clone();
        self.normals = level.normals.clone();
        self.sync_cracks(r);
        self.rebuild(r, None);
        Ok(())
    }
    /// Draw the level's palette entries with these textures where they name
    /// one, and flat colour elsewhere.
    pub fn set_surfaces(&mut self, r: &Renderer, surfaces: &Surfaces) {
        self.set_surfaces_with_progress(r, surfaces, None)
    }
    pub fn set_surfaces_with_progress(&mut self, r: &Renderer, surfaces: &Surfaces, progress: Option<&Progress>) {
        if let Some(p) = progress { p.step("Painting surfaces"); }
        self.surfaces = surfaces.clone();
        self.sync_parallax();
        self.rebuild(r, progress);
    }
    /// The longest side of the level's footprint, in metres.
    pub fn extent(&self) -> f32 {
        (self.high - self.low).xz().max_element().max(10.)
    }
    /// What the last frame's drawing thread spent on ground and plants that
    /// follow the eye, in milliseconds.
    pub fn streaming_ms(&self) -> f32 {
        self.streaming_ms
    }
    pub fn cut(&self) -> Option<f32> {
        self.cut
    }
    /// Hide everything above a height, clipping walls at it.
    pub fn set_cut(&mut self, r: &Renderer, cut: Option<f32>) {
        if cut != self.cut {
            self.cut = cut;
            if cut.is_none() && !self.machines.is_empty() { self.install_motion(r); }
            self.land.zone_cut(cut);
            self.sync_cracks(r);
            self.rebuild(r, None);
        }
    }
    fn sync_cracks(&mut self, r: &Renderer) {
        self.hide_ceiling_cracks = !self.crack_ceilings.is_empty()
            && !self.paint.iter().any(|s| self.crack_ceilings.contains(s));
        self.land.cut_cracks(r, self.cut, self.hide_ceiling_cracks);
    }
    /// Draw these models, replacing any drawn before.
    pub fn set_models(&mut self, r: &Renderer, models: &Models) -> Result<()> {
        self.set_models_with_progress(r, models, None)
    }
    pub fn set_models_with_progress(&mut self, r: &Renderer, models: &Models, progress: Option<&Progress>) -> Result<()> {
        self.rooms = rooms::View::new(models);
        self.effects.restore();
        self.bake_daylight(r, models, progress);
        if models.cracks.triangles() > 0 {
            eprintln!("{} cracks ({} triangles), {} plant instances before culling",
                models.cracks.count, models.cracks.triangles(), models.plant_positions().count());
        }
        if let Some(p) = progress { p.step("Placing cracks"); }
        (self.cover,self.land.cover) = cover::Cover::load(r,self.terrain.as_deref(),models)?;
        if let Some(t) = self.terrain.as_deref() && let Some(settings) = t.contact {
            if let Some(p) = progress { p.step("Baking ground contact"); }
            let moving: HashSet<_> = models.moves.iter().map(|m| m.placed).collect();
            self.contact_boxes = models.placed.iter().enumerate()
                .filter(|(i, p)| !moving.contains(i) && !models.kinds[p.kind].model.empty())
                .map(|(_, p)| (p.lo,p.hi)).collect();
            self.contact_plants = self.land.plant_reach>0.;
            self.land.set_ground_contact(r, self.cover.contact(t, &self.contact_boxes, settings, self.contact_centre, self.contact_plants));
        }
        models.cracks.upload(r, &mut self.land);
        self.crack_ceilings.clone_from(&models.cracks.ceilings);
        self.ceiling_plants.clear();
        self.sync_cracks(r);
        self.batches.truncate(self.level as usize);
        self.placements.clear();
        self.machines.clear();
        self.slots.clear();
        self.model_water = ModelWater::default();
        self.water_bodies.truncate(self.level_water);
        self.model_ranges.clone_from(&models.ranges);
        self.ends = Default::default();
        self.posed.clear();
        self.model_stats = ModelStats::default();
        self.shown = None;
        self.tints.clear();
        self.heat = models.moves.iter().filter_map(|m| Some((m.placed, m.heat.clone()?))).collect();
        self.hidden.clear();
        if let Some(p) = progress {
            p.step("Loading models");
            p.total(models.kinds.len());
        }
        let started = std::time::Instant::now();
        let (automatic, made) = lod::Automatic::all(models);
        if made > 0 { eprintln!("Coarser versions of {made} models in {:.2} s", started.elapsed().as_secs_f32()); }
        let holes = holes::find(models);
        let mut stands = vec![false; models.kinds.len()];
        for p in &models.placed { stands[p.kind] = true; }
        let corners = lod::Corners::of(models, |i| stands[i] || models.cracks.plants.get(&models.kinds[i].id).is_some_and(|v| !v.is_empty()));
        std::thread::scope(|s| {
            for _ in 0..corners.helpers() { s.spawn(|| corners.work()); }
            let _stop = corners.stop_at_end();
            self.upload_models(r, models, &automatic, &corners, &holes, progress)
        })?;
        self.place_models(r);
        self.set_movers(r, models);
        self.cell_models();
        Ok(())
    }
    fn upload_models(&mut self, r: &Renderer, models: &Models, automatic: &[lod::Automatic], corners: &lod::Corners,
        holes: &std::collections::HashSet<(usize, usize)>, progress: Option<&Progress>) -> Result<()> {
        // An owner and its parts are consecutive. Roll back the entire group
        // if texture decoding or rig preparation fails on a later part.
        let mut start = (0, 0, 0, 0);
        let mut failed = false;
        let mut by_kind = vec![vec![]; models.kinds.len()];
        for (n, p) in models.placed.iter().enumerate() { by_kind[p.kind].push((n, p.at)); }
        let mut equal = lod::Equal::default();
        // What never moves is laid in common buffers. The land's own culling draws each thing for itself.
        let join = self.terrain.is_none() && !r.is_compact() && cheaper::on("join");
        let moving: HashSet<_> = models.moves.iter().map(|m| m.placed).collect();
        let mut joiner = still::Joiner::default();
        for (i, kind) in models.kinds.iter().enumerate() {
            let owner = models.owners.get(&i).copied().unwrap_or(i);
            if owner == i {
                start = (
                    self.batches.len(), self.placements.len(),
                    self.model_water.kinds.len(), self.model_water.waters.len(),
                );
                equal.commit(&mut self.placements);
                failed = false;
            }
            if failed {
                if let Some(p) = progress { p.advance(1); }
                continue;
            }
            let mut at = std::mem::take(&mut by_kind[i]);
            if let Some(roots) = models.cracks.plants.get(&kind.id) {
                let first = models.placed.len() + models.cracks.plants.range(..kind.id.clone())
                    .map(|(_, v)| v.len()).sum::<usize>();
                for (j, plant) in roots.iter().enumerate() {
                    if plant.ceiling { self.ceiling_plants.insert(first + j); }
                    at.push((first + j, plant.at));
                }
            }
            let versions = models.lods.get(&kind.id).map_or(&[][..], Vec::as_slice);
            if at.is_empty() || (kind.model.empty() && versions.iter().all(|(_, v)| v.empty())) {
                // Keep an empty owner in Models for bindings and rides, without a GPU batch.
                if let Some(p) = progress { p.advance(1); }
                continue;
            }
            let own_light = models.own_light.get(&kind.id).copied().unwrap_or(0.);
            let upload = (|| -> Result<()> {
                match &kind.model {
                    Shape::Rigid(model) => {
                        let water = matches!(&kind.surface, Some(ModelSurface::Surface(Tiling { water: Some(_), .. })));
                        let lies = join && !water && still::Joiner::wants(model.mesh.len() / 3, &at) && !at.iter().any(|(n, _)| moving.contains(n));
                        if !lies && let Some(first) = equal.find(models, i, model, self.placements.len()) {
                            equal.pending.push((first, at));
                            return Ok(());
                        }
                        let closed: Vec<_> = versions.iter().enumerate()
                            .filter(|(n, _)| !holes.contains(&(i, *n))).map(|(_, v)| v).collect();
                        let mut batch = still::keeping(r, join && !water, || lod::rigid(r, model, kind.surface.as_ref(), &closed, &automatic[i], corners))
                            .with_context(|| format!("Model {}", kind.id))?;
                        batch.own_light = own_light;
                        batch.hiding.boxes = models.hides.get(&kind.id).cloned().unwrap_or_default();
                        batch.hiding.bounds = Some((kind.lo, kind.hi));
                        joiner.store(&mut batch);
                        if lies && batch.can_lie() {
                            for (n, a) in at {
                                self.batches.push(joiner.lay(&batch, a));
                                self.placements.push((self.batches.len() - 1, vec![(n, a)]));
                            }
                            return Ok(());
                        }
                        joiner.own(&mut batch);
                        self.batches.push(batch);
                        self.placements.push((self.batches.len() - 1, at));
                        if let Some(ModelSurface::Surface(Tiling { water: Some(water), .. })) = &kind.surface {
                            let known = self.model_water.waters.iter().position(|w| w == water);
                            let slot = known.unwrap_or_else(|| {
                                self.model_water.waters.push(water.clone());
                                self.model_water.waters.len() - 1
                            });
                            self.model_water.kinds.push((self.placements.len() - 1, slot as u16, upward(model)));
                        }
                    }
                    Shape::Skinned { still, .. } => {
                        let posed = Posed::upload(r, &mut self.batches, kind, versions, *still, at, &automatic[i])
                            .with_context(|| format!("Model {}", kind.id))?;
                        posed.set_own_light(&mut self.batches, own_light);
                        let counts = &mut self.model_stats.creatures_by_version;
                        counts.resize(counts.len().max(posed.version_count()), 0);
                        self.posed.push(posed);
                    }
                }
                Ok(())
            })();
            if let Err(e) = upload {
                if !models.zone || models.placed.iter().any(|p| p.kind == owner && p.solid) {
                    return Err(e);
                }
                eprintln!("{e:#}. Left out");
                self.batches.truncate(start.0);
                self.placements.truncate(start.1);
                equal.rollback(start.1);
                self.model_water.kinds.truncate(start.2);
                self.model_water.waters.truncate(start.3);
                failed = true;
            }
            if let Some(p) = progress { p.advance(1); }
        }
        equal.commit(&mut self.placements);
        self.stock = joiner.finish(&mut self.batches);
        for (batch, at) in &self.placements {
            for (n, a) in at { self.stock.stands(&self.batches[*batch], *a, moving.contains(n).then_some(ASTRAY)); }
        }
        Ok(())
    }
    /// Whether any model drawn plays a clip, a light flickers, water is drawn,
    /// an effect plays or the air is blending, so the view changes over time.
    pub fn animated(&self) -> bool {
        let flickers = ((self.lit || self.land.outdoor())
            && self.lighting.lamps.iter().any(|l| l.flicker > 0.))
            || (self.lit && self.lantern_on && self.lantern_spec().flicker > 0.);
        let blending = self.lit && self.air.blending();
        let water = self.wet_ground || !self.water_bodies.is_empty();
        let effects = self
            .effects
            .any_eligible(self.effects_mode, self.selected_marker, self.cut);
        flickers
            || blending
            || water
            || effects
            || self.any_moves()
            || self
                .posed
                .iter()
                .any(|p| !p.still && p.at.iter().any(|&(n, at)| self.drawn(n, at.translation.y)))
    }
    /// Draw only the placements marked true (ordinary models, then plants),
    /// or every one with `None`. Every model stays loaded, so this costs only
    /// a new list of where each stands.
    pub fn show_models(&mut self, r: &Renderer, shown: Option<Vec<bool>>) {
        if shown != self.shown {
            self.shown = shown;
            self.place_models(r);
        }
    }
    /// Multiply the colour of one placed rigid model, or give it its own back. The others of its
    /// kind stay as they are. A skinned model is left alone.
    pub fn tint_model(&mut self, r: &Renderer, placed: usize, tint: Option<[f32; 3]>) {
        for placed in self.with_parts(placed) {
            let changed = match tint {
                Some(tint) => self.tints.insert(placed, tint) != Some(tint),
                None => self.tints.remove(&placed).is_some(),
            };
            if changed && let Some(i) = self.rigid_at.get(&placed).map(|p| p.0) {
                self.place_batch(r, i);
            }
        }
    }
    /// Stop drawing one placed model, or draw it again. It stays loaded, so the change is there in
    /// the next frame.
    pub fn hide_model(&mut self, r: &Renderer, placed: usize, hide: bool) {
        let mut water = false;
        for placed in self.with_parts(placed) {
            let changed = if hide { self.hidden.insert(placed) } else { self.hidden.remove(&placed) };
            if !changed {
                continue;
            }
            match self.rigid_at.get(&placed).map(|p| p.0) {
                Some(i) => {
                    self.place_batch(r, i);
                    water |= self.model_water.kinds.iter().any(|k| k.0 == i);
                }
                None => self.show_creatures(),
            }
        }
        if water { self.sync_model_water(); }
    }
    /// Whether `hide_model` keeps this placed model from being drawn.
    pub fn is_hidden(&self, placed: usize) -> bool {
        self.hidden.contains(&placed)
    }
    /// Move one placed model without reloading the level or other models.
    pub fn move_placement(&mut self, r: &Renderer, placed: usize, pos: Vec3, yaw: f32) {
        self.forget_rooms(r);
        let affine = Affine3A::from_rotation_translation(Quat::from_rotation_y(yaw), pos);
        for i in 0..self.placements.len() {
            if let Some(entry) = self.placements[i].1.iter_mut().find(|(n, _)| *n == placed) {
                entry.1 = affine;
                self.place_batch(r, i);
                self.move_mark(r, placed, affine);
                self.sync_model_water();
                self.cell_models();
                return;
            }
        }
        for p in &mut self.posed {
            if let Some(entry) = p.at.iter_mut().find(|(n, _)| *n == placed) {
                entry.1 = affine;
                self.show_creatures();
                return;
            }
        }
        // An owner with only moving parts has no batch of its own.
        self.move_mark(r, placed, affine);
        self.cell_models();
    }
    /// Disable both level frustum culling and camera occlusion queries for comparisons.
    pub fn set_culling(&mut self, enabled: bool) {
        if self.land.culling != enabled {
            self.reset_culling();
            self.land.culling = enabled;
        }
    }
    /// Start an independent shot, even if its eye is close to the last one.
    pub fn reset_culling(&mut self) {
        if let Some(cells) = self.batches.first_mut().and_then(|b| b.cells.as_mut()) {
            cells.reset();
        }
    }
    pub fn cull_stats(&self) -> CullStats {
        self.batches.first().and_then(|b| b.cells.as_deref()).map(Cells::stats).unwrap_or_default()
    }
    // Include distant placements too, so walking across the model distance
    // threshold never invalidates the boxes or their outstanding queries.
    fn cell_models(&mut self) {
        let Some((level, models)) = self.batches.split_first_mut() else { return };
        let Some(cells) = &mut level.cells else { return };
        let cut = self.cut;
        let spheres = self.placements.iter().flat_map(|(index, at)| {
            let model = &models[*index - 1];
            at.iter().filter(move |(_, a)| cut.is_none_or(|y| a.translation.y < y))
                .map(move |(_, a)| model.model_sphere(*a))
        });
        cells.models(spheres);
    }
    /// How many placements are drawn now, below the cut, and how many there are.
    pub fn models_drawn(&self) -> (usize, usize) {
        self.count_models(None)
    }
    /// As models_drawn, including the distance filter before frustum and depth tests.
    pub fn models_in_range(&self, eye: Vec3) -> usize {
        self.count_models(Some(eye)).0
    }
    fn count_models(&self, eye: Option<Vec3>) -> (usize, usize) {
        let all = self.placements.iter().flat_map(|(_, at)| at)
            .chain(self.posed.iter().flat_map(|p| &p.at));
        all.fold((0, 0), |(drawn, total), &(n, at)| {
            let keep = self.drawn(n, at.translation.y) && (self.all_models ||
                eye.zip(self.model_ranges.get(n).copied().flatten()).is_none_or(|(eye,rule)|
                    rule.coverage(eye.distance(at.translation.into()),self.land.detail,self.land.cull_below_pixels)>0.));
            (drawn + usize::from(keep), total + 1)
        })
    }
    fn drawn(&self, placed: usize, y: f32) -> bool {
        self.rooms.model(placed) && self.cut.is_none_or(|c| y < c)
            && !self.hidden.contains(&placed)
            && !(self.hide_ceiling_cracks && self.ceiling_plants.contains(&placed))
            && self
                .shown
                .as_ref()
                .is_none_or(|s| s.get(placed).copied().unwrap_or(false))
    }
    /// Show the models standing below the cut that are shown.
    fn place_models(&mut self, r: &Renderer) {
        for i in 0..self.placements.len() {
            self.place_batch(r, i);
        }
        self.show_creatures();
        self.sync_model_water();
    }
    /// The same for the models of `placements[i]`.
    fn place_batch(&mut self, r: &Renderer, i: usize) {
        let mut slots = std::mem::take(&mut self.slots);
        if slots.len() < self.placements.len() { slots.resize_with(self.placements.len(), Vec::new); }
        let at = &self.placements[i].1;
        slots[i].clear();
        slots[i].resize(at.len(), u32::MAX);
        let mut next = 0;
        for j in self.rooms.entries(i, at.len()) {
            let (n, a) = &at[j];
            if self.drawn(*n, a.translation.y) && a.is_finite() && a.matrix3.determinant().abs() > 0. {
                slots[i][j] = next;
                next += 1;
            }
        }
        self.slots = slots;
        let (batch, at) = &self.placements[i];
        let shown = self.rooms.entries(i, at.len()).map(|j| &at[j]).filter(|(n, a)| self.drawn(*n, a.translation.y)
            && a.is_finite() && a.matrix3.determinant().abs() > 0.);
        let glow = if (self.cut.is_some() || self.machines.is_empty()) && !self.heat.is_empty() && shown.clone().any(|(n, _)| self.heat.contains_key(n)) {
            let time = self.time.unwrap_or(f64::from(self.clock));
            Some(shown.clone().map(|(n, _)| self.heat.get(n).map(|h| h.radiance(time))).collect::<Vec<_>>())
        } else { None };
        if self.tints.is_empty() || shown.clone().all(|(n, _)| !self.tints.contains_key(n)) {
            let shown: Vec<Affine3A> = shown.map(|(_, a)| *a).collect();
            self.batches[*batch].place_affine(r, &shown);
        } else {
            let shown: Vec<_> = shown.map(|(n, a)| (*a, self.tints.get(n).copied().unwrap_or([1.; 3]))).collect();
            if let Err(e) = self.batches[*batch].place_affine_tinted(r, &shown) {
                eprintln!("Models not tinted: {e:#}");
                return;
            }
        }
        if let Some(glow) = glow { self.batches[*batch].heat(&glow); }
        if self.cut.is_none() && let Some(entries) = self.machines.get(&i) {
            for &(entry, address, travel) in entries {
                let slot = self.slots[i][entry];
                if slot != u32::MAX { self.batches[*batch].machine(slot as usize, address, travel); }
            }
        }
    }
    fn show_creatures(&mut self) {
        let mut posed = std::mem::take(&mut self.posed);
        for p in &mut posed {
            p.show(|n, y| self.drawn(n, y));
        }
        self.posed = posed;
    }
    fn rebuild(&mut self, r: &Renderer, progress: Option<&Progress>) {
        let textured = !self.surfaces.is_empty() && self.paint.len() * 3 == self.mesh.len();
        let (batch, bodies) = if textured {
            match self.painted(r, progress) {
                Ok(built) => built,
                Err(e) => {
                    eprintln!("Surfaces not drawn: {e:#}");
                    (self.plain(r), vec![])
                }
            }
        } else {
            (self.plain(r), vec![])
        };
        self.level_water = bodies.len();
        self.water_bodies = bodies;
        // Build the new batch before dropping the old one, so the textures
        // they share stay loaded.
        match (batch, self.level) {
            (Some(mut batch), level) => {
                batch.place_affine(r, &[Affine3A::IDENTITY]);
                if level {
                    self.batches[0] = batch;
                } else {
                    self.batches.insert(0, batch);
                    self.level = true;
                    for (index, _) in &mut self.placements {
                        *index += 1;
                    }
                    debug_assert!(self.posed.is_empty(), "models placed before the level");
                }
            }
            // Nothing under the cut: keep the slot, drawn nowhere.
            (None, true) => {
                self.batches[0].place_affine(r, &[]);
                self.batches[0].cells = Some(Box::default());
            }
            (None, false) => {}
        }
        self.place_models(r);
        self.cell_models();
    }
    /// The level in its palette colours, under the cut. A single section,
    /// with each normal carried through clipping and sorting with its vertex.
    fn plain(&self, r: &Renderer) -> Option<Batch> {
        let smooth = self.normals.len() == self.mesh.len();
        let mut tris = Vec::with_capacity(self.mesh.len() / 3);
        for (i, t) in self.mesh.as_chunks::<3>().0.iter().enumerate() {
            let tri = std::array::from_fn(|k| {
                let [x, y, z, r, g, b] = t[k];
                let [u, v, w] = if smooth { self.normals[3 * i + k] } else { [0.; 3] };
                [x, y, z, r, g, b, u, v, w]
            });
            if let Some(cut) = self.cut {
                tris.extend(below(&tri, cut).as_chunks::<3>().0.iter().map(|t| (0, *t)));
            } else {
                tris.push((0, tri));
            }
        }
        if tris.is_empty() { return None; }
        let cells = Cells::sort(&mut tris);
        let mut kept = Vec::with_capacity(tris.len() * 3);
        let mut normals = vec![];
        for (_, tri) in tris {
            for [x, y, z, red, g, b, u, v, w] in tri {
                kept.push([x, y, z, red, g, b]);
                if smooth {
                    normals.push(if self.cut.is_some() {
                        vec3(u, v, w).normalize_or(Vec3::Y).to_array()
                    } else { [u, v, w] });
                }
            }
        }
        let mut batch = Batch::new(r, &kept).smooth(r, &normals).unwrap_or_else(|e| {
            eprintln!("Normals not drawn: {e}");
            Batch::new(r, &kept)
        });
        batch.cells = Some(cells);
        Some(batch)
    }
    /// The level with its surfaces, grouped by palette slot, under the cut.
    fn painted(&self, r: &Renderer, progress: Option<&Progress>) -> Result<(Option<Batch>, Vec<WaterBody>)> {
        let smooth = !self.normals.is_empty() && self.normals.len() == self.mesh.len();
        // Coats need height/roof depth; water needs water depth/shore distance.
        let coated = self.surfaces.slots.iter().flatten().any(|s| !s.layers.is_empty());
        let has_water = self.surfaces.slots.iter().flatten().any(|s| s.water.is_some());
        let need_uv1 = coated || has_water;
        let columns = need_uv1.then(|| Columns::new(&self.solids));
        let mut slots: Vec<(u16, [[f32; 13]; 3])> = vec![];
        let mut raw_water: Vec<(u16, [Vec3; 3])> = vec![];
        let mut sub_water: Vec<(u16, [[f32; 13]; 3])> = vec![];
        for (i, t) in self.mesh.as_chunks::<3>().0.iter().enumerate() {
            let at = |k: usize| vec3(t[k][0], t[k][1], t[k][2]);
            let face = (at(1) - at(0)).cross(at(2) - at(0)).normalize_or_zero();
            let middle = (at(0) + at(1) + at(2)) / 3.;
            let slot = self.paint[i];
            let tiling = self
                .surfaces
                .slots
                .get(slot as usize)
                .and_then(Option::as_ref);
            let is_up_water = tiling.is_some_and(|s| s.water.is_some()) && face.y > 0.5;
            let is_coated = tiling.is_some_and(|s| !s.layers.is_empty());
            let corner = |k: usize| {
                let (v, uv) = (t[k], self.uv[i * 3 + k]);
                let n = if smooth {
                    self.normals[i * 3 + k]
                } else {
                    [0.; 3]
                };
                let (colour, scale) = match tiling {
                    // The texture is drawn as it is, untinted by the palette.
                    Some(s) => (s.tint, 1. / s.size),
                    None => ([v[3], v[4], v[5]], 1.),
                };
                let [h, d] = if is_coated {
                    columns
                        .as_ref()
                        .map_or([0.; 2], |c| c.heights(&self.solids, at(k), face, middle))
                } else {
                    [0.; 2]
                };
                [
                    v[0],
                    v[1],
                    v[2],
                    colour[0],
                    colour[1],
                    colour[2],
                    uv[0] * scale,
                    uv[1] * scale,
                    n[0],
                    n[1],
                    n[2],
                    h,
                    d,
                ]
            };
            let tri = [corner(0), corner(1), corner(2)];
            let mut push = |t: [[f32; 13]; 3]| {
                if is_up_water {
                    raw_water.push((
                        slot,
                        [
                            vec3(t[0][0], t[0][1], t[0][2]),
                            vec3(t[1][0], t[1][1], t[1][2]),
                            vec3(t[2][0], t[2][1], t[2][2]),
                        ],
                    ));
                    let mut pieces = vec![];
                    subdivide_water_tri(t, 1.0, 4, &mut pieces);
                    for piece in pieces {
                        sub_water.push((slot, piece));
                    }
                } else {
                    slots.push((slot, t));
                }
            };
            match self.cut {
                None => push(tri),
                Some(cut) => {
                    for t in below(&tri, cut).as_chunks::<3>().0 {
                        push(*t);
                    }
                }
            }
        }
        let bodies = if raw_water.is_empty() {
            vec![]
        } else {
            let cols = columns.as_ref().unwrap();
            let raw_2d: Vec<(i32, [Vec2; 3])> = raw_water
                .iter()
                .map(|(_, t)| {
                    let y = (t[0].y + t[1].y + t[2].y) / 3.;
                    ((y * 1000.).round() as i32, [t[0].xz(), t[1].xz(), t[2].xz()])
                })
                .collect();
            let banks = BankEdges::build(&raw_2d, cols, &self.solids);
            for (slot, mut tri) in sub_water {
                let p = [
                    vec3(tri[0][0], tri[0][1], tri[0][2]),
                    vec3(tri[1][0], tri[1][1], tri[1][2]),
                    vec3(tri[2][0], tri[2][1], tri[2][2]),
                ];
                let middle = (p[0] + p[1] + p[2]) / 3.;
                let fixed = self.surfaces.slots[slot as usize].as_ref().and_then(|s| s.water.as_ref()?.depth);
                for k in 0..3 {
                    tri[k][11] = fixed.unwrap_or_else(|| cols.water_depth(&self.solids, p[k], middle));
                    tri[k][12] = cols.water_shore(&self.solids, p[k], &banks);
                }
                slots.push((slot, tri));
            }
            find_water_bodies(&raw_water, &self.surfaces)
        };
        if slots.is_empty() {
            return Ok((None, vec![]));
        }
        let cells = Cells::sort(&mut slots);
        let mut model = Painted::default();
        // How each material's images lie.
        let mut lay = vec![];
        let mut start = 0u32;
        for run in slots.chunk_by(|a, b| a.0 == b.0) {
            let slot = run[0].0;
            for (_, t) in run {
                for v in t {
                    model.mesh.push([v[0], v[1], v[2], v[3], v[4], v[5]]);
                    model.uv.push([v[6], v[7]]);
                    if need_uv1 {
                        model.uv1.push([v[11], v[12]]);
                    }
                    if smooth {
                        let n = if self.cut.is_some() {
                            vec3(v[8], v[9], v[10]).normalize_or(Vec3::Y).to_array()
                        } else {
                            [v[8], v[9], v[10]]
                        };
                        model.normals.push(n);
                    }
                }
            }
            let end = start + run.len() as u32 * 3;
            // Runs come sorted by slot, so each surface gets one material.
            let tiling = self
                .surfaces
                .slots
                .get(slot as usize)
                .and_then(Option::as_ref);
            let material = tiling.map(|s| {
                let offset = model.textures.len() as u32;
                let shift = |i: Option<u32>| i.map(|i| i + offset);
                model.materials.push(gw_assets::Material {
                    base: shift(s.material.base),
                    normal: shift(s.material.normal),
                    rough: shift(s.material.rough),
                    occlusion: shift(s.material.occlusion),
                    ..s.material.clone()
                });
                model.textures.extend(s.textures.iter().cloned());
                let mut laid = s.lay();
                laid.layer = laid.layer.map(|i| i + offset);
                laid.height = laid.height.map(|i| i + offset);
                lay.push(laid);
                model.materials.len() as u32 - 1
            });
            model.sections.push((start..end, material));
            start = end;
        }
        let batch = Batch::painted_laid_with_progress(r, &model, &lay, progress)?;
        let mut batch = if smooth {
            batch
                .smooth(r, &model.normals)
                .map_err(anyhow::Error::msg)?
        } else {
            batch
        };
        batch.cells = Some(cells);
        Ok((Some(batch), bodies))
    }
    /// Draw from `sight` into `target`, or the renderer's own frame for a
    /// readback when there is none.
    pub fn draw(
        &mut self,
        r: &Renderer,
        target: Option<&wgpu::Texture>,
        sight: Sight,
        dt: f32,
        paint: impl FnOnce(&mut Overlay),
    ) {
        let guests = Guests { models: &mut vec![], lights: &[], focus: sight.eye };
        self.draw_with(r, target, sight, dt, guests, paint);
    }
    /// As `draw`, with a game's own models and lights in the scene. Effects
    /// and decals play in `land.vfx`, which this advances once.
    pub fn draw_with(
        &mut self,
        r: &Renderer,
        target: Option<&wgpu::Texture>,
        sight: Sight,
        dt: f32,
        guests: Guests<'_>,
        paint: impl FnOnce(&mut Overlay),
    ) {
        self.sync_parallax();
        self.land.inside_terrain = self.terrain.as_ref().is_some_and(|t| terrain::inside(t,sight.eye));
        if !self.land.inside_terrain && let Some(t) = &self.terrain {
            let started = std::time::Instant::now();
            self.land.update_relief(r,t,sight.eye);
            self.cover.update(r,t,&mut self.land.cover,sight.eye,self.land.detail,self.land.plant_reach,self.cut);
            // Plants switched off or on again leave their shade off the ground or put it back.
            let plants = self.land.plant_reach>0.;
            if plants!=self.contact_plants && let Some(settings) = t.contact {
                self.contact_plants = plants;
                self.cover.collect(&mut self.land.cover);
                self.land.set_ground_contact(r, self.cover.contact(t, &self.contact_boxes, settings, self.contact_centre, plants));
            }
            self.streaming_ms = started.elapsed().as_secs_f32()*1000.;
            if !self.lit { self.land.limit_cover_by_haze(sight.eye); }
        }
        // A host can also draw a bare level without ever calling set_models.
        if self.terrain.as_ref().is_some_and(|t| t.light.is_some()) && self.land.daylight.is_none() {
            self.bake_daylight(r, &Models::default(), None);
        }
        self.land.lights.clear();
        let mut since = std::time::Instant::now();
        let mut lap = || {
            let now = std::time::Instant::now();
            let elapsed = now.duration_since(since).as_micros() as usize;
            since = now;
            elapsed
        };
        self.see_rooms(r, target, sight, guests.focus);
        self.land.panes.look(|at, radius| self.rooms.sphere(at, radius));
        self.cpu[0] = lap();
        self.land.advance(dt);
        self.clock += dt;
        self.turn_models(r, Some(sight));
        self.carry_riders();
        self.cpu[1] = lap();
        self.land.set_place(self.inhabitant(sight).eye - Vec3::Y * EYE, sight.eye, dt);
        let mist = self.effects.step(
            sight.eye,
            dt,
            self.cut,
            self.effects_mode,
            self.selected_marker,
            self.all_effects,
            &self.lighting,
            &mut self.land.particles,
            &mut self.land.vfx,
        );
        if self.land.flat_marks() && let Some(t) = &self.terrain {
            self.land.vfx.lay(&|p| terrain::floor_near(t, p.xz(), p.y));
        }
        self.cpu[2] = lap();
        if self.lit {
            self.light_lamps(sight);
            let air = self.air.step(self.lighting.air_at(self.inhabitant(sight).eye), dt);
            self.land.interior = Some(interior(&air));
            let media = self.land.vfx.media_light.get_or_insert_with(|| crate::vfx::MediaLight {
                ambient: air.ambient, lamps: Vec::new(),
            });
            media.ambient = air.ambient;
            media.lamps.clone_from(&self.land.lights);
        } else if self.land.outdoor() {
            // Plan lamps light the ground and nearby models in daylight too.
            self.light_lamps(sight);
            self.land.vfx.media_light = None;
        } else {
            self.land.vfx.media_light = None;
            self.land.lights.push(Light::point(
                sight.eye + Vec3::Y * 0.3,
                22.,
                vec3(2.6, 2.2, 1.7),
            ));
        }

        self.land.lights.extend_from_slice(guests.lights);
        if let Some(media) = &mut self.land.vfx.media_light {
            media.lamps.extend_from_slice(guests.lights);
        }

        self.cpu[3] = lap();
        self.range_models(sight.eye);
        self.cpu[4] = lap();
        self.pose_models(r, target, sight);
        self.cpu[5] = lap();
        let reflection = if self.water_reflection {
            // Water behind a wall would cost the whole picture a pass that shows nothing.
            let seen = self.water_bodies.iter().filter(|b| self.rooms.space(b.min, b.max));
            choose_water_reflection(seen, sight).map(WaterBody::screen_reflection)
        } else {
            None
        };
        let has_mist = mist.iter().any(|m| m.radius > 0.);
        if reflection.is_some() || has_mist || self.land.lens.is_some() {
            let lens = self.land.lens.get_or_insert_with(Default::default);
            lens.reflection = reflection;
            lens.mist = mist;
            if lens.reflection.is_none()
                && !has_mist
                && lens.water.is_none()
                && lens.indirect.is_none()
                && lens.temporal <= 0.
                && lens.shutter <= 0.
                && lens.blur_pixels <= 0.
                && lens.tilt_shift.is_none()
            {
                self.land.lens = None;
            }
        }
        let focal = 0.5 * r.extent().height as f32 / (Sight::FOV_Y * 0.5).tan() * self.land.detail;
        self.stock.tend(r, &mut self.batches, shelf::Look { eye: sight.eye, focal, reach: self.land.draw_distance.clamp(10., 16384.) });
        // One list for every pass. Guests go last, so the stage's own indices
        // hold, and leave again before anything else can see them.
        let own = self.batches.len();
        let active = self.rooms.prefix.unwrap_or(own);
        let count = guests.models.len();
        guests.models.iter_mut().for_each(|b| b.guest = true);
        self.batches.append(guests.models);
        // Slide guests over the dormant tail, leaving the level and every
        // visible model in their original order. Undo in reverse on return.
        if active < own {
            for i in 0..count { self.batches.swap(active + i, own + i); }
        }
        crate::landscape::take_work();
        self.land.draw(
            r,
            target,
            guests.focus,
            Camera::Walk {
                sight,
                models: &self.batches[..active + count],
            },
            paint,
        );
        if active < own {
            for i in (0..count).rev() { self.batches.swap(active + i, own + i); }
        }
        guests.models.extend(self.batches.drain(own..));
        let (stand_ins, small, sent) = self.land.model_counts.get();
        self.model_stats.sent = crate::landscape::take_work();
        self.model_stats.models_stand_in = stand_ins;
        // The level itself is one placement.
        self.model_stats.models_sent = sent.saturating_sub(usize::from(self.level));
        self.model_stats.models_small_culled += small;
        self.model_stats.model_draws = self.land.model_draws.get();
        self.model_stats.models_walled = self.land.models_walled.get();
    }
}

/// Metres that a moving model may be from where its mark stands, to be there when it is seen.
const ASTRAY: f32 = 24.;
/// Phase for the player's lantern, distinct from every plan lamp's `i * 2.399`.
const LANTERN_PHASE: f32 = 1.618;

/// Position of the player's lantern for a given eye and look direction:
/// `height` above the feet (`eye.y - EYE`), 0.3 m to the right of the eye and
/// 0.25 m ahead of it horizontally.
pub fn lantern_at(sight: Sight, height: f32) -> Vec3 {
    let ahead = vec3(sight.forward.x, 0., sight.forward.z).normalize_or(Vec3::NEG_Z);
    let right = ahead.cross(Vec3::Y).normalize_or(Vec3::X);
    vec3(sight.eye.x, sight.eye.y - EYE + height, sight.eye.z) + right * 0.3 + ahead * 0.25
}

fn flicker_scale(t: f32, phase: f32, flicker: f32) -> f32 {
    let wave = 0.5 + 0.25 * (t * 7.3 + phase).sin() + 0.25 * (t * 12.9 + phase * 1.7).sin();
    1. - flicker * wave
}

pub fn bounds(level: &Level) -> Result<(Vec3, Vec3)> {
    let (mut low, mut high) = if let Some(t) = &level.terrain {
        terrain::bounds(t)
    } else if level.mesh.is_empty() {
        bail!("The level has no geometry");
    } else {
        (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN))
    };
    for v in &level.mesh {
        let p = vec3(v[0], v[1], v[2]);
        low = low.min(p);
        high = high.max(p);
    }
    Ok((low, high))
}

/// The view direction for a heading and a pitch in radians. Yaw 0 looks
/// toward −Z and positive yaw turns toward +X. Positive pitch looks up.
pub fn forward(yaw: f32, pitch: f32) -> Vec3 {
    Quat::from_rotation_y(-yaw) * Quat::from_rotation_x(pitch) * Vec3::NEG_Z
}

/// The eye, yaw and pitch for a view of the whole level from above and to the
/// south, looking at its middle.
pub fn overview(low: Vec3, high: Vec3) -> (Vec3, f32, f32) {
    let centre = (low + high) * 0.5;
    let extent = (high - low).xz().max_element().max(10.);
    let eye = vec3(centre.x, high.y + extent * 0.45, high.z + extent * 0.35);
    let to = centre - eye;
    (eye, to.x.atan2(-to.z), (to.y / to.xz().length()).atan())
}

/// Axis-aligned collision box of a level or solid model, in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Solid {
    pub lo: Vec3,
    pub hi: Vec3,
}

impl Solid {
    /// Whether a square of half-size `r` around `p` in XZ overlaps this box.
    pub fn touches(&self, p: Vec2, r: f32) -> bool {
        p.x + r > self.lo.x && p.x - r < self.hi.x && p.y + r > self.lo.z && p.y - r < self.hi.z
    }
}

/// Vertical state of a walking player: foot height and downward speed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Body {
    pub feet: f32,
    pub fall: f32,
}

impl Body {
    /// Advance by `step` metres over `dt` seconds against `solids`, returning
    /// the new XZ position.
    pub fn step(&mut self, solids: &[Solid], at: Vec2, step: Vec2, dt: f32) -> Vec2 {
        step_body(solids, at, &mut self.feet, &mut self.fall, step, dt)
    }
}

/// Collision boxes of a level, ready for walking checks.
pub fn solids(level: &Level) -> Vec<Solid> {
    level
        .solids
        .iter()
        .map(|s| Solid {
            lo: Vec3::from(s.min),
            hi: Vec3::from(s.max),
        })
        .collect()
}

/// Highest box top under `p` that a body with its feet at `feet` can stand on.
pub fn ground<'a>(solids: impl IntoIterator<Item = &'a Solid>, p: Vec2, feet: f32) -> Option<f32> {
    solids
        .into_iter()
        .filter(|s| s.touches(p, RADIUS * 0.5) && s.hi.y <= feet + STEP)
        .map(|s| s.hi.y)
        .reduce(f32::max)
}

/// Whether any solid blocks a standing body at `p` with its feet at `feet`.
pub fn blocked<'a>(solids: impl IntoIterator<Item = &'a Solid>, p: Vec2, feet: f32) -> bool {
    solids
        .into_iter()
        .any(|s| s.touches(p, RADIUS) && s.hi.y > feet + STEP && s.lo.y < feet + HEIGHT)
}

/// Move a walking body by `step` metres over the ground, in slices short
/// enough not to pass through a wall, then let it fall toward the ground.
/// A move onto no ground at all, off the level's edge, is refused.
pub fn step_body(
    solids: &[Solid],
    mut at: Vec2,
    feet: &mut f32,
    fall: &mut f32,
    step: Vec2,
    dt: f32,
) -> Vec2 {
    let slices = (step.length() / 0.1).ceil().max(1.) as u32;
    for _ in 0..slices {
        for delta in [vec2(step.x, 0.), vec2(0., step.y)] {
            let next = at + delta / slices as f32;
            if delta != Vec2::ZERO
                && !blocked(solids, next, *feet)
                && let Some(g) = ground(solids, next, *feet)
            {
                at = next;
                // Climb a step at once, so the next slice sees the new floor.
                *feet = feet.max(g);
            }
        }
    }
    match ground(solids, at, *feet) {
        Some(g) if g >= *feet => {
            *feet = g;
            *fall = 0.;
        }
        Some(g) => {
            *fall += GRAVITY * dt;
            *feet = (*feet - *fall * dt).max(g);
            if *feet <= g {
                *fall = 0.;
            }
        }
        None => *fall = 0.,
    }
    at
}

/// Eye position and camera yaw for the place's start: the first `spawn`
/// marker, else the first `entry:` marker, else a standable terrain sample.
///
/// Turn 0 and yaw 0 look toward −Z; camera yaw turns clockwise toward +X,
/// so `turn` quarter turns and `yaw` degrees give `−(turn × 90° + yaw)`
/// in radians.
pub fn start(level: &Level) -> Option<(Vec3, f32)> {
    let marker = level
        .markers
        .iter()
        .find(|m| m.kind == "spawn")
        .or_else(|| level.markers.iter().find(|m| m.kind.starts_with("entry:")));
    if let Some(m) = marker {
        let mut at = Vec3::from(m.position);
        if level.terrain.is_some() {
            at.y = floor_at(level.terrain.as_deref(), &[], at.xz(), at.y).unwrap_or(at.y);
        }
        return Some((at + Vec3::Y * EYE, -m.angle()));
    }
    let g = &level.terrain.as_ref()?.ground;
    let i = g.standing_cell(0., 0.)
        .or_else(|| (0..g.height_mm.len()).find(|&i| g.walkable(i)))?;
    Some((vec3(g.origin[0] as f32 + (i % g.width) as f32,
               g.height_mm[i] as f32 * 0.001 + EYE,
               g.origin[1] as f32 + (i / g.width) as f32), 0.))
}

/// The part of a triangle at or below the height `cut`, as triangles. Every
/// vertex starts with XYZ; the rest is carried along, as colour and UV.
pub fn below<const N: usize>(t: &[[f32; N]; 3], cut: f32) -> Vec<[f32; N]> {
    let mut kept: Vec<[f32; N]> = Vec::with_capacity(4);
    for i in 0..3 {
        let (a, b) = (t[i], t[(i + 1) % 3]);
        if a[1] <= cut {
            kept.push(a);
        }
        if (a[1] <= cut) != (b[1] <= cut) {
            let f = (cut - a[1]) / (b[1] - a[1]);
            kept.push(std::array::from_fn(|k| a[k] + (b[k] - a[k]) * f));
        }
    }
    (1..kept.len().saturating_sub(1))
        .flat_map(|i| [kept[0], kept[i], kept[i + 1]])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cut_clips_walls_at_its_height() {
        let wall = [
            [0., 0., 0., 1., 0., 0.],
            [0., 4., 0., 0., 1., 0.],
            [0., 4., 2., 0., 0., 1.],
        ];
        let kept = below(&wall, 1.);
        assert_eq!(kept.len(), 3, "one triangle: the corner under the cut");
        assert!(kept.iter().all(|v| v[1] <= 1. + 1e-6));
        assert_eq!(below(&wall, 5.).len(), 3);
        assert!(below(&wall, -1.).is_empty());
        let floor = [
            [0., 0., 0., 1., 1., 1.],
            [1., 0., 0., 1., 1., 1.],
            [0., 0., 1., 1., 1., 1.],
        ];
        assert_eq!(below(&floor, 0.).len(), 3, "a floor at the cut stays");
        let lower = [
            [0., 0., 0., 1., 1., 1.],
            [2., 0., 0., 1., 1., 1.],
            [2., 4., 0., 1., 1., 1.],
        ];
        assert_eq!(
            below(&lower, 2.).len(),
            6,
            "clipped through two edges: a quad"
        );
    }

    #[test]
    fn forward_and_overview_agree() {
        assert!(forward(0., 0.).abs_diff_eq(Vec3::NEG_Z, 1e-6));
        assert!(forward(std::f32::consts::FRAC_PI_2, 0.).abs_diff_eq(Vec3::X, 1e-6));
        assert!(forward(0., 0.5).y > 0.);
        let (eye, yaw, pitch) = overview(vec3(-10., 0., -10.), vec3(10., 4., 10.));
        let looking = forward(yaw, pitch);
        let to = (Vec3::new(0., 2., 0.) - eye).normalize();
        assert!(looking.abs_diff_eq(to, 1e-4), "{looking} {to}");
    }

    const QUARRY: &str = include_str!("../../../../crates/gw/tests/data/quarry/scene/plan.json");
    const STONE: &str = include_str!("../../../../crates/gw/tests/data/quarry/scene/stone.gltf");
    const BUFFER: &[u8] = include_bytes!("../../../../crates/gw/tests/data/quarry/scene/stone.bin");

    #[test]
    fn quarry_gltf_matches_saved_glb_and_nested_lod() -> Result<()> {
        let quarry = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/gw/tests/data/quarry/scene");
        let place = read(&quarry.join("plan.json"))?;
        assert_eq!(place.models.placed.len(), 2);
        let Shape::Rigid(stone) = &place.models.kinds[0].model else { panic!("expected rigid stone") };
        assert_eq!(stone.mesh.len(), 3);
        assert!(stone.normals.is_empty(), "the quarry triangle is flat shaded");

        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let plan = root.join("plan.json");
        let glb = gw_assets::gltf_files::bundle("stone.gltf", STONE.as_bytes(), |name| {
            assert_eq!(name, "stone.bin");
            Ok(BUFFER.to_vec())
        }).map_err(anyhow::Error::msg)?;
        std::fs::write(root.join("stone.glb"), glb)?;
        std::fs::create_dir(root.join("far"))?;
        std::fs::write(root.join("far/stone.gltf"), STONE)?;
        std::fs::write(root.join("far/stone.bin"), BUFFER)?;
        let mut spec: serde_json::Value = serde_json::from_str(QUARRY)?;
        spec["models"]["slab"]["path"] = "stone.glb".into();
        spec["models"]["slab"]["lod"] = serde_json::json!([{"path":"far/stone.gltf","from":15}]);
        std::fs::write(&plan, serde_json::to_vec(&spec)?)?;
        let models = read(&plan)?.models;
        let Shape::Rigid(near) = &models.kinds[0].model else { panic!() };
        let Shape::Rigid(far) = &models.lods["slab"][0].1 else { panic!() };
        assert_eq!(stone, near);
        assert_eq!(stone, far);
        Ok(())
    }

    /// A block of matter as a glTF of its own, standing on its origin.
    fn block(dir: &Path, name: &str, size: Vec3, hides: serde_json::Value) -> Result<()> {
        let mut bin = vec![];
        for i in 0..3 {
            for sign in [-1_f32, 1.] {
                let n = Vec3::AXES[i] * sign;
                let u = Vec3::AXES[(i + 1) % 3];
                let v = n.cross(u);
                for (a, b) in [(-1_f32, -1_f32), (1., -1.), (1., 1.), (-1., -1.), (1., 1.), (-1., 1.)] {
                    let p = ((n + u * a + v * b) * 0.5 + Vec3::Y * 0.5) * size;
                    bin.extend(p.to_array().into_iter().flat_map(f32::to_le_bytes));
                }
            }
        }
        let (lo, hi) = (vec3(-0.5, 0., -0.5) * size, vec3(0.5, 1., 0.5) * size);
        std::fs::write(dir.join(format!("{name}.bin")), &bin)?;
        std::fs::write(dir.join(format!("{name}.gltf")), serde_json::json!({
            "asset":{"version":"2.0"}, "scene":0, "scenes":[{"nodes":[0]}], "nodes":[{"mesh":0}],
            "extras":{"gamewright":{"hides":hides}},
            "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],
            "accessors":[{"bufferView":0,"componentType":5126,"count":36,"type":"VEC3",
                          "min":lo.to_array(),"max":hi.to_array()}],
            "bufferViews":[{"buffer":0,"byteLength":bin.len()}],
            "buffers":[{"uri":format!("{name}.bin"),"byteLength":bin.len()}]
        }).to_string())?;
        Ok(())
    }

    #[test]
    fn a_wall_hides_the_models_behind_it() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        block(root, "crate", Vec3::ONE, serde_json::json!([]))?;
        block(root, "wall", vec3(8., 5., 1.), serde_json::json!([{"middle":[0,2.5,0],"size":[7.9,4.9,0.9]}]))?;
        let plan = root.join("p.plan.json");
        std::fs::write(&plan, r#"{"version":1,"unit":1,"palette":{"a":[0.5,0.5,0.5]},
            "models":{"crate":{"path":"crate.gltf"},"wall":{"path":"wall.gltf"}},
            "steps":[{"op":"add","min":[0,-1,0],"max":[40,0,40],"paint":"a"},
                     {"op":"mark","kind":"model:wall","at":[20,0,20]},
                     {"op":"mark","kind":"model:crate","at":[20,0,14]},
                     {"op":"mark","kind":"model:crate","at":[18,0,16]},
                     {"op":"mark","kind":"model:crate","at":[30,0,14]},
                     {"op":"mark","kind":"model:crate","at":[21,0,22]}]}"#)?;
        let place = read(&plan)?;
        let mut r = Renderer::headless()?;
        r.resize_frame(320, 200);
        let mut stage = LevelStage::new(&mut r, &place.level, Quality::Low)?;
        stage.set_models(&r, &place.models)?;
        stage.set_culling(false); // Only the wall may hide something here.
        let wall = place.models.placed.iter().position(|p| place.models.kinds[p.kind].id == "wall").unwrap();
        let at = place.models.placed[wall].at.translation;
        let sight = Sight { eye: vec3(at.x, 1.7, at.z + 6.), forward: Vec3::NEG_Z };
        let picture = |stage: &mut LevelStage, hide| -> Result<_> {
            stage.land.walls_hide = hide;
            stage.draw(&r, None, sight, 0., |_| {});
            Ok((r.readback()?, stage.model_stats().models_walled, stage.model_stats().models_sent))
        };
        let (all, none, sent) = picture(&mut stage, false)?;
        let (some, walled, left) = picture(&mut stage, true)?;
        assert_eq!((none, walled), (0, 2));
        assert_eq!(left + 2, sent);
        assert!(all == some, "the picture changed");
        // A wall that is not drawn hides nothing.
        stage.hide_model(&r, wall, true);
        assert_eq!(picture(&mut stage, true)?.1, 0);

        // Between the eye and a hero behind it the wall is cut open. One sees the crates
        // through it, so it hides nothing.
        let open = |stage: &mut LevelStage, hide: bool, cut: fn(&mut crate::landscape::Landscape)| -> Result<_> {
            stage.hide_model(&r, wall, false);
            (stage.land.cutaway, stage.land.window, stage.land.roof_cut) = (false, None, None);
            cut(&mut stage.land);
            stage.land.walls_hide = hide;
            let guests = Guests { models: &mut vec![], lights: &[], focus: vec3(at.x, 0., at.z - 6.) };
            stage.draw_with(&r, None, sight, 0., guests, |_| {});
            Ok((r.readback()?, stage.model_stats().models_walled))
        };
        let (uncut, _) = open(&mut stage, false, |_| {})?;
        assert_eq!(open(&mut stage, true, |_| {})?.1, 2);
        let cuts: [fn(&mut crate::landscape::Landscape); 3] = [|land| land.cutaway = true,
            |land| land.window = Some(crate::landscape::Window { amount: 1., ..Default::default() }),
            |land| land.roof_cut = Some(crate::landscape::RoofCut { amount: 1., ..Default::default() })];
        for (i, cut) in cuts.into_iter().enumerate() {
            let (all, _) = open(&mut stage, false, cut)?;
            let (same, walled) = open(&mut stage, true, cut)?;
            assert!(all == same, "cut {i} shows less with walls");
            assert_eq!(walled, 0, "cut {i}");
            if i == 0 { assert!(all != uncut, "the tube opens the wall"); }
        }

        // A box that reaches out of its model is left out, and the place still loads.
        block(root, "wall", vec3(8., 5., 1.), serde_json::json!([{"middle":[0,2.5,0],"size":[9,4.9,0.9]}]))?;
        assert!(read(&plan)?.models.hides.is_empty());
        block(root, "wall", vec3(8., 5., 1.), serde_json::json!(7))?;
        assert!(read(&plan)?.models.hides.is_empty());
        Ok(())
    }

    #[test]
    fn quarry_gltf_embeds_data_uri_and_external_image() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let mut doc: serde_json::Value = serde_json::from_str(STONE)?;
        let data: String = BUFFER.iter().map(|b| format!("%{b:02X}")).collect();
        doc["buffers"][0]["uri"] = format!("data:application/octet-stream,{data}").into();
        doc["images"] = serde_json::json!([{"uri":"stone.png"}]);
        std::fs::write(root.join("stone.gltf"), serde_json::to_vec(&doc)?)?;
        let png = builtin_ripple_normal_png();
        std::fs::write(root.join("stone.png"), &png)?;
        let bytes = model_glb(root, "stone.gltf").map_err(anyhow::Error::msg)?;
        assert!(bytes.windows(png.len()).any(|w| w == png));
        let asset = gw_assets::Asset::from_glb(&bytes).map_err(anyhow::Error::msg)?;
        for v in asset.roots[0].triangles[0] {
            assert!(v.normal.abs_diff_eq(Vec3::Z, 1e-6));
        }
        Ok(())
    }

    #[test]
    fn quarry_gltf_in_a_sibling_models_folder() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        std::fs::create_dir(root.join("place"))?;
        std::fs::create_dir(root.join("models"))?;
        let plan = root.join("place/plan.json");
        std::fs::write(&plan, QUARRY.replace("stone.gltf", "../models/stone.gltf"))?;
        std::fs::write(root.join("models/stone.gltf"), STONE)?;
        std::fs::write(root.join("models/stone.bin"), BUFFER)?;
        assert_eq!(read(&plan)?.models.placed.len(), 2);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn quarry_gltf_follows_a_symlinked_folder_and_parent_buffer_uri() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        std::fs::create_dir_all(root.join("library/stone"))?;
        std::os::unix::fs::symlink("library/stone", root.join("models"))?;
        let plan = root.join("plan.json");
        std::fs::write(&plan, QUARRY.replace("stone.gltf", "models/stone.gltf"))?;
        std::fs::write(root.join("library/stone/stone.gltf"), STONE.replace("stone.bin", "../stone.bin"))?;
        std::fs::write(root.join("library/stone.bin"), BUFFER)?;
        assert_eq!(read(&plan)?.models.placed.len(), 2);
        Ok(())
    }

    #[test]
    fn quarry_gltf_names_missing_and_refused_buffers() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let plan = root.join("plan.json");
        std::fs::write(&plan, QUARRY)?;
        for uri in ["stone.bin", "https://example.org/stone.bin", "/absolute.bin"] {
            std::fs::write(root.join("stone.gltf"), STONE.replace("stone.bin", uri))?;
            let error = read(&plan).err().unwrap().to_string();
            assert!(error.contains("Model slab") && error.contains("stone.gltf") && error.contains(uri), "{error}");
            if uri != "stone.bin" {
                assert!(error.contains("relative file URI"), "{error}");
            }
        }
        Ok(())
    }

    #[test]
    fn a_plan_places_its_models_turned_and_solid() {
        let dir = tempfile::tempdir().unwrap();
        let glb = include_bytes!("../bin/room/archive.glb");
        std::fs::create_dir(dir.path().join("models")).unwrap();
        std::fs::write(dir.path().join("models/archive.glb"), glb).unwrap();
        let plan = dir.path().join("p.plan.json");
        std::fs::write(
            &plan,
            r#"{"version":1,"unit":0.5,"palette":{"a":[0.5,0.5,0.5],"b":[0.2,0.2,0.2]},
            "surfaces":{"b":{"albedo":"tile.png","size":2,"tint":[0.5,0.4,0.3]}},
            "models":{"box":{"path":"models/archive.glb"},"ghost":{"path":"models/archive.glb","solid":false}},
            "steps":[{"op":"add","min":[0,-1,0],"max":[40,0,40],"paint":"a"},
            {"op":"mark","kind":"model:box","at":[10,0,10],"turn":1,"yaw":30},
            {"op":"mark","kind":"model:box","at":[30,0,30]},
            {"op":"mark","kind":"model:ghost","at":[20,0,20]}]}"#,
        )
        .unwrap();
        image::RgbImage::from_pixel(2, 2, image::Rgb([200, 200, 200]))
            .save(dir.path().join("tile.png"))
            .unwrap();
        let place = read(&plan).unwrap();
        // Surfaces sit at their palette slot, in name order.
        let slots = &place.surfaces.slots;
        assert!(slots.len() == 2 && slots[0].is_none());
        let b = slots[1].as_ref().unwrap();
        assert_eq!((b.size, b.tint, b.textures.len()), (2., [0.5, 0.4, 0.3], 1));
        assert_eq!(b.material.base, Some(0));
        let m = &place.models;
        // One read per file id, three placements.
        assert_eq!((m.kinds.len(), m.placed.len()), (2, 3));
        let first = &m.placed[0];
        assert!(
            first
                .at
                .translation
                .abs_diff_eq(vec3(5., 0., 5.).into(), 1e-5)
        );
        let turned = first.at.transform_vector3(Vec3::X);
        let angle = 120f32.to_radians();
        assert!(
            turned.abs_diff_eq(vec3(angle.cos(), 0., -angle.sin()), 1e-5),
            "{turned}"
        );
        // The solid two join the level's boxes, as their turned bounds.
        let built = serde_json::from_slice::<Plan>(&std::fs::read(&plan).unwrap())
            .unwrap()
            .build()
            .unwrap();
        assert_eq!(place.level.solids.len(), built.solids.len() + 2);
        let k = &m.kinds[0];
        let size = |p: &Placed| p.hi - p.lo;
        assert!(size(&m.placed[1]).abs_diff_eq(k.hi - k.lo, 1e-4));
        assert!(size(first).x > (k.hi - k.lo).x.min((k.hi - k.lo).z) - 1e-4);
        // A missing file names the model.
        std::fs::remove_file(dir.path().join("models/archive.glb")).unwrap();
        let e = format!("{:#}", read(&plan).err().unwrap());
        assert!(e.contains("Model box"), "{e}");
    }

    #[test]
    fn model_ranges_follow_entries_only() -> Result<()> {
        let dir = tempfile::tempdir()?;
        std::fs::write(dir.path().join("box.glb"),include_bytes!("../bin/room/archive.glb"))?;
        let path = dir.path().join("box.plan.json");
        std::fs::write(&path,r#"{"version":1,"unit":1,"palette":{"a":[0.4,0.4,0.4]},
            "models":{"tower":{"path":"box.glb","landmark":true,"draw":1},
                      "copy":{"path":"box.glb"},"lamp":{"path":"box.glb","draw":110}},
            "steps":[{"op":"add","min":[0,-1,0],"max":[20,0,20],"paint":"a"},
                     {"op":"mark","kind":"model:tower","at":[2,0,2]},
                     {"op":"mark","kind":"model:tower","at":[10,0,2]},
                     {"op":"mark","kind":"landmark","at":[2,0,8]},
                     {"op":"mark","kind":"model:copy","at":[2,0,8]},
                     {"op":"mark","kind":"model:lamp","at":[8,0,8]}]}"#)?;
        let models = read(&path)?.models;
        assert_eq!(models.placed.len(),4);
        assert!(models.ranges[..2].iter().all(|r| r.is_some_and(|rule|rule.landmark)));
        assert!(!models.has_draw_range(2));
        assert_eq!(models.ranges[3].unwrap().metres,Some(110.));
        Ok(())
    }

    #[test]
    fn ceilings_come_off_and_leave_the_walls_whole() {
        let dir = tempfile::tempdir().unwrap();
        let plan = dir.path().join("p.plan.json");
        // A room 4 cells wide with walls 4 high under a ceiling slab.
        std::fs::write(
            &plan,
            r#"{"version":1,"unit":1,"palette":{"wall":[0.5,0.5,0.5],"ceiling":[0.1,0.1,0.1]},
            "steps":[{"op":"add","min":[0,0,0],"max":[6,5,6],"paint":"wall"},
            {"op":"cut","min":[1,1,1],"max":[5,5,5]},
            {"op":"add","min":[0,5,0],"max":[6,6,6],"paint":"ceiling"}]}"#,
        )
        .unwrap();
        let place = read(&plan).unwrap();
        let ceilings = Ceilings::new(&place);
        assert!(ceilings.marked);
        let whole = ceilings.level(true).unwrap().clone();
        let open = ceilings.level(false).unwrap();
        assert_eq!(open.cells, whole.cells - 36);
        let top = |l: &Level| l.mesh.iter().map(|v| v[1]).fold(f32::MIN, f32::max);
        assert_eq!((top(&whole), top(open)), (6., 5.));
        // The walls' own tops are drawn: upward faces at 5 over the wall ring.
        let faces = open.mesh.as_chunks::<3>().0;
        let lids = faces
            .iter()
            .filter(|t| t.iter().all(|v| v[1] == 5.))
            .count();
        assert!(lids >= 4, "{lids}");
        // Walking still meets the ceiling.
        assert_eq!(place.level.solids, whole.solids);
        // Without a ceiling entry there is nothing to switch.
        let plain = Place {
            palette: vec!["wall".into()],
            ..read(&plan).unwrap()
        };
        assert!(!Ceilings::new(&plain).marked);
    }

    #[test]
    fn lights_stand_at_their_marks_turned_with_them() -> Result<()> {
        let dir = tempfile::tempdir()?;
        std::fs::write(
            dir.path().join("box.glb"),
            include_bytes!("../bin/room/archive.glb"),
        )?;
        let plan = dir.path().join("p.plan.json");
        std::fs::write(
            &plan,
            r#"{"version":1,"unit":0.5,"palette":{"a":[0.5,0.5,0.5]},
            "models":{"kiln":{"path":"box.glb","solid":false,"lights":[
                {"at":[0,1,2],"colour":[1,0.5,0.25],"strength":4,"reach":6,"flicker":0.3}]}},
            "lights":{"shaft":{"colour":[0.2,0.3,0.4],"strength":2,"reach":5,"shadow":false,
                "cone":{"toward":[1,0,0],"angle":40}}},
            "ambient":{"colour":[0.5,0.5,0.5],"strength":0.1,"fog":{"colour":[0.1,0.1,0.1],"density":0.05}},
            "steps":[{"op":"add","min":[0,-1,0],"max":[40,0,40],"paint":"a"},
            {"op":"mark","kind":"model:kiln","at":[10,0,10],"turn":1},
            {"op":"mark","kind":"light:shaft","at":[30,4,30]},
            {"op":"mark","kind":"light:shaft","at":[30,4,10],"turn":1}]}"#,
        )?;
        let lighting = read(&plan)?.lighting;
        let [kiln, a, b] = lighting.lamps.as_slice() else {
            panic!("three lights: {:?}", lighting.lamps);
        };
        // A quarter turn takes the kiln's +Z mouth to +X.
        assert_eq!(kiln.source, "kiln");
        assert!(kiln.at.abs_diff_eq(vec3(7., 1., 5.), 1e-5), "{}", kiln.at);
        assert!(kiln.color.abs_diff_eq(vec3(4., 2., 1.), 1e-5));
        assert_eq!((kiln.reach, kiln.flicker, kiln.shadow), (6., 0.3, true));
        // Two marks share one spot, each aimed in its own frame.
        assert!(a.at.abs_diff_eq(vec3(15., 2., 15.), 1e-5) && !a.shadow);
        let (toward, angle) = a.cone.unwrap();
        assert!(toward.abs_diff_eq(Vec3::X, 1e-5) && (angle - 40f32.to_radians()).abs() < 1e-5);
        assert!(
            b.cone.unwrap().0.abs_diff_eq(Vec3::NEG_Z, 1e-5),
            "{:?}",
            b.cone
        );
        assert!(
            lighting
                .ambient
                .unwrap()
                .abs_diff_eq(Vec3::splat(0.05), 1e-6)
        );
        assert_eq!(lighting.fog, Some((Vec3::splat(0.1), 0.05)));
        // Lit, the stage counts the lights under the cut.
        let mut place = read(&plan)?;
        let mut r = Renderer::headless()?;
        r.resize_frame(320, 200);
        let mut stage = LevelStage::new(&mut r, &place.level, Quality::Low)?;
        // A prop 10 cm across at 40 m can disappear without losing its lamp.
        place.models.kinds[0].model = Shape::Rigid(Painted {
            mesh: vec![[-0.05, 0., 0., 1., 1., 1.], [0.05, 0., 0., 1., 1., 1.],
                [0., 0.05, 0., 1., 1., 1.]],
            ..Default::default()
        });
        stage.set_models(&r, &place.models)?;
        stage.set_lighting(&place.lighting);
        assert!(!stage.animated(), "flat, nothing flickers");
        stage.set_lit(true);
        assert!(stage.animated(), "the kiln flickers");
        assert_eq!(stage.lights_shaded(), (3, 3));
        let sight = Sight { eye: vec3(5., 0., 45.), forward: Vec3::NEG_Z };
        stage.draw(&r, None, sight, 0., |_| {});
        assert_eq!(stage.model_stats().models_small_culled, 1);
        assert!(stage.land.lights.iter().any(|l| l.position == kiln.at));
        stage.set_cull_pixels(0.);
        stage.draw(&r, None, sight, 0., |_| {});
        assert_eq!(stage.model_stats().models_small_culled, 0);
        // The prop is one triangle more in the colour than the level alone, whose cells all
        // count while none is left out for being hidden.
        stage.set_culling(false);
        stage.draw(&r, None, sight, 0., |_| {});
        let all = stage.model_stats().sent;
        let prop = stage.placements[0].0;
        stage.batches[prop].show_triangles(0).unwrap();
        stage.draw(&r, None, sight, 0., |_| {});
        assert_eq!(all[2][1], stage.model_stats().sent[2][1] + 1, "{all:?}");
        stage.batches[prop].show_triangles(1).unwrap();
        stage.set_model_shadows(false);
        assert!(!stage.batches[prop].casts_sun_shadow && stage.batches[0].casts_sun_shadow);
        stage.set_culling(true);
        stage.set_cut(&r, Some(1.5));
        assert_eq!(stage.lights_shaded(), (1, 1));
        stage.draw(
            &r,
            None,
            Sight {
                eye: vec3(10., 5., 30.),
                forward: Vec3::NEG_Z,
            },
            0.1,
            |_| {},
        );
        Ok(())
    }

    #[test]
    fn only_the_models_shown_are_drawn_and_played() -> Result<()> {
        let dir = tempfile::tempdir()?;
        std::fs::write(
            dir.path().join("box.glb"),
            include_bytes!("../bin/room/archive.glb"),
        )?;
        std::fs::write(
            dir.path().join("fox.glb"),
            include_bytes!("../../../../crates/gw/templates/forest/fox.glb"),
        )?;
        let plan = dir.path().join("p.plan.json");
        std::fs::write(
            &plan,
            r#"{"version":1,"unit":0.5,"palette":{"a":[0.5,0.5,0.5]},
            "models":{"box":{"path":"box.glb"},"fox":{"path":"fox.glb","clip":"trot","solid":false}},
            "steps":[{"op":"add","min":[0,-1,0],"max":[40,0,40],"paint":"a"},
            {"op":"mark","kind":"model:box","at":[10,0,10]},
            {"op":"mark","kind":"model:fox","at":[20,0,20]},
            {"op":"mark","kind":"model:box","at":[30,8,30]}]}"#,
        )?;
        let place = read(&plan)?;
        let mut r = Renderer::headless()?;
        let mut stage = LevelStage::new(&mut r, &place.level, Quality::Low)?;
        stage.set_models(&r, &place.models)?;
        assert_eq!(stage.models_drawn(), (3, 3));
        assert!(stage.animated());
        // The fox hidden: nothing plays, and one box is left.
        stage.show_models(&r, Some(vec![true, false, false]));
        assert_eq!(stage.models_drawn(), (1, 3));
        assert!(!stage.animated());
        // A cut still hides what stands above it.
        stage.show_models(&r, Some(vec![true, true, true]));
        stage.set_cut(&r, Some(2.));
        assert_eq!(stage.models_drawn(), (2, 3));
        stage.set_cut(&r, None);
        stage.show_models(&r, None);
        assert_eq!(stage.models_drawn(), (3, 3));
        // Drawing with some hidden works, and new models show every one.
        stage.show_models(&r, Some(vec![false, true, false]));
        let sight = Sight {
            eye: vec3(10., 5., 30.),
            forward: Vec3::NEG_Z,
        };
        stage.draw(&r, None, sight, 0.1, |_| {});
        assert_eq!(stage.model_stats().creatures_posed, 1);
        stage.show_models(&r, Some(vec![true, false, true]));
        stage.draw(&r, None, sight, 0.1, |_| {});
        assert_eq!(stage.model_stats().creatures_posed, 0);
        stage.show_models(&r, None);
        stage.draw(&r, None, Sight { forward: Vec3::Z, ..sight }, 0.1, |_| {});
        assert_eq!(stage.model_stats().creatures_posed, 0);
        stage.set_models(&r, &place.models)?;
        assert_eq!(stage.models_drawn(), (3, 3));
        // One box turns grey, the other keeps its colour, also when it is hidden and shown again.
        const GREY: [f32; 3] = [0.3; 3];
        let tints = |stage: &LevelStage| stage.batches[stage.placements[0].0].tints().to_vec();
        stage.tint_model(&r, 2, Some(GREY));
        assert_eq!(tints(&stage), [[1.; 3], GREY]);
        stage.show_models(&r, Some(vec![true; 3]));
        assert_eq!(tints(&stage), [[1.; 3], GREY]);
        stage.draw(&r, None, sight, 0.1, |_| {});
        assert_eq!(stage.models_drawn(), (3, 3));
        stage.tint_model(&r, 2, None);
        assert!(tints(&stage).is_empty());
        // One box and the fox hidden, also when everything else is shown again, and back.
        stage.hide_model(&r, 0, true);
        stage.hide_model(&r, 1, true);
        assert_eq!((stage.models_drawn(), stage.animated()), ((1, 3), false));
        stage.show_models(&r, Some(vec![true; 3]));
        stage.draw(&r, None, sight, 0.1, |_| {});
        assert_eq!((stage.models_drawn(), stage.model_stats().creatures_posed), ((1, 3), 0));
        stage.hide_model(&r, 0, false);
        stage.hide_model(&r, 1, false);
        assert_eq!((stage.models_drawn(), stage.animated()), ((3, 3), true));
        Ok(())
    }

    #[test]
    fn lighter_versions_must_exist_and_match_their_model() {
        let dir = tempfile::tempdir().unwrap();
        let fox = include_bytes!("../../../../crates/gw/templates/forest/fox.glb");
        let spruce = include_bytes!("../../../../crates/gw/templates/forest/spruce.glb");
        std::fs::write(dir.path().join("fox.glb"), fox).unwrap();
        std::fs::write(dir.path().join("spruce.glb"), spruce).unwrap();
        let plan = dir.path().join("p.plan.json");
        let write = |lod: &str| {
            std::fs::write(
                &plan,
                format!(
                    r#"{{"version":1,"unit":0.5,"palette":{{"a":[0.5,0.5,0.5]}},
                    "models":{{"fox":{{"path":"fox.glb","clip":"trot","solid":false,"lod":{lod}}}}},
                    "steps":[{{"op":"add","min":[0,-1,0],"max":[20,0,20],"paint":"a"}},
                    {{"op":"mark","kind":"model:fox","at":[10,0,10]}}]}}"#
                ),
            )
            .unwrap();
        };
        write(r#"[{"path":"fox.glb","from":15}]"#);
        read(&plan).unwrap();
        write(r#"[{"path":"gone.glb","from":15}]"#);
        let e = format!("{:#}", read(&plan).err().unwrap());
        assert!(e.contains("cannot read lod"), "{e}");
        write(r#"[{"path":"spruce.glb","from":15}]"#);
        let e = format!("{:#}", read(&plan).err().unwrap());
        assert!(e.contains("A rigid model has no clips") || e.contains("must be skinned"), "{e}");
    }

    #[test]
    fn a_skinned_model_plays_its_clip_or_holds_its_first() {
        let dir = tempfile::tempdir().unwrap();
        let fox = include_bytes!("../../../../crates/gw/templates/forest/fox.glb");
        std::fs::write(dir.path().join("fox.glb"), fox).unwrap();
        let plan = dir.path().join("p.plan.json");
        let write = |models: &str| {
            std::fs::write(
                &plan,
                format!(
                    r#"{{"version":1,"unit":0.5,"palette":{{"a":[0.5,0.5,0.5]}},"models":{models},
                    "steps":[{{"op":"add","min":[0,-1,0],"max":[20,0,20],"paint":"a"}},
                    {{"op":"mark","kind":"model:fox","at":[10,0,10],"yaw":90}}]}}"#
                ),
            )
            .unwrap();
        };
        write(r#"{"fox":{"path":"fox.glb","clip":"trot","solid":false}}"#);
        let place = read(&plan).unwrap();
        let fox = &place.models.kinds[0];
        let Shape::Skinned { clip, still, .. } = &fox.model else {
            panic!("the fox is skinned");
        };
        assert_eq!((clip.as_str(), *still), ("trot", false));
        assert!(fox.hi.y > 0.2 && fox.lo.y > -0.05, "{} {}", fox.lo, fox.hi);
        assert!((place.models.placed[0].yaw - 90f32.to_radians()).abs() < 1e-5);
        // Not solid: the level keeps its own boxes only.
        assert_eq!(place.level.solids.len(), 1);
        // No clip named: the first one, held still.
        write(r#"{"fox":{"path":"fox.glb"}}"#);
        let place = read(&plan).unwrap();
        let Shape::Skinned { clip, still, .. } = &place.models.kinds[0].model else {
            panic!("the fox is skinned");
        };
        assert_eq!((clip.as_str(), *still), ("idle", true));
        // A clip the file lacks names the ones it has.
        write(r#"{"fox":{"path":"fox.glb","clip":"howl"}}"#);
        let e = format!("{:#}", read(&plan).err().unwrap());
        assert!(
            e.contains("No clip \"howl\"; it has idle, walk, trot, run"),
            "{e}"
        );
    }

    #[test]
    fn outline_level_keeps_normals_draws_with_cut_and_hides_outline_ceilings() -> Result<()> {
        let circle = |centre: [f64; 2], radius: f64, n: usize| -> Vec<[f64; 2]> {
            (0..n)
                .map(|i| {
                    let a = i as f64 / n as f64 * std::f64::consts::TAU;
                    [centre[0] + radius * a.cos(), centre[1] - radius * a.sin()]
                })
                .collect()
        };
        let ring = circle([0., 0.], 8., 32);
        let dir = tempfile::tempdir()?;
        image::RgbImage::from_pixel(2, 2, image::Rgb([180, 180, 180]))
            .save(dir.path().join("stone.png"))?;
        let plan_json = serde_json::json!({
            "version": 1,
            "unit": 0.5,
            "palette": {"stone": [0.5, 0.5, 0.5], "ceiling": [0.2, 0.2, 0.2]},
            "surfaces": {"stone": {"albedo": "stone.png", "size": 1.0}},
            "steps": [
                {"op": "add", "min": [-12, 0, -12], "max": [12, 8, 12], "paint": "stone"},
                {"op": "cut_outline", "outline": ring, "y": [1, 8]},
                {"op": "add_outline", "outline": ring, "y": [7, 8], "paint": "ceiling"}
            ]
        });
        let path = dir.path().join("round.plan.json");
        std::fs::write(&path, plan_json.to_string())?;
        let place = read(&path)?;
        assert!(!place.level.normals.is_empty());
        assert_eq!(place.level.normals.len(), place.level.mesh.len());

        // Plain path: stage keeps one normal per vertex and draws smooth, with
        // and without a cut.
        let mut r = Renderer::headless()?;
        let mut stage = LevelStage::new(&mut r, &place.level, Quality::Low)?;
        assert_eq!(stage.normals.len(), stage.mesh.len());
        assert!(stage.batches[0].is_smooth());
        let sight = Sight {
            eye: vec3(0., 2., 3.),
            forward: Vec3::NEG_Z,
        };
        stage.draw(&r, None, sight, 0.1, |_| {});
        stage.set_cut(&r, Some(2.0));
        assert!(stage.batches[0].is_smooth());
        stage.draw(&r, None, sight, 0.1, |_| {});

        // Textured path: smooth normals stay through surface sorting and cuts.
        stage.set_surfaces(&r, &place.surfaces);
        assert!(stage.batches[0].is_smooth());
        stage.draw(&r, None, sight, 0.1, |_| {});
        stage.set_cut(&r, None);
        assert!(stage.batches[0].is_smooth());
        stage.draw(&r, None, sight, 0.1, |_| {});

        // Outline ceilings are dropped by without_ceilings and replaced cleanly.
        let ceilings = Ceilings::new(&place);
        assert!(ceilings.marked);
        let open = ceilings.level(false)?;
        assert!(open.cells < place.level.cells);
        stage.replace(&r, open)?;
        assert_eq!(stage.normals.len(), stage.mesh.len());
        assert!(stage.batches[0].is_smooth());
        Ok(())
    }

    #[test]
    fn room_air_picks_holding_room_lowest_roof_and_blends_over_one_second() -> Result<()> {
        let ring: Vec<[f64; 2]> = (0..32)
            .map(|i| {
                let a = i as f64 / 32. * std::f64::consts::TAU;
                [8. * a.cos(), -8. * a.sin()]
            })
            .collect();
        let plan: Plan = serde_json::from_value(serde_json::json!({
            "version": 1,
            "unit": 0.5,
            "palette": {"stone": [0.5, 0.5, 0.5], "ceiling": [0.2, 0.2, 0.2]},
            "parts": {
                // Round cut_outline room with ceiling: radius 4 m, floor top 0.5 m, roof bottom 3.5 m.
                "R_ROUND": [
                    {"op": "add", "min": [-12, 0, -12], "max": [12, 8, 12], "paint": "stone"},
                    {"op": "cut_outline", "outline": ring, "y": [1, 7]},
                    {"op": "mark", "kind": "room", "at": [0, 1, 0]}
                ],
                // Plain box room with ceiling: x 10..20 m, z -4..4 m, floor top 0.5 m, roof bottom 4.5 m.
                "R_BOX": [
                    {"op": "add", "min": [0, 0, -8], "max": [20, 10, 8], "paint": "stone"},
                    {"op": "cut", "min": [1, 1, -7], "max": [19, 9, 7]},
                    {"op": "mark", "kind": "room", "at": [10, 1, 0]}
                ],
                // Smaller inner room overlapping R_BOX with a lower roof: roof bottom 2.5 m.
                "R_INNER": [
                    {"op": "add", "min": [0, 0, -4], "max": [8, 6, 4], "paint": "stone"},
                    {"op": "cut", "min": [1, 1, -3], "max": [7, 5, 3]},
                    {"op": "mark", "kind": "room", "at": [4, 1, 0]}
                ],
                // Corridor between R_ROUND (ends at x=6) and R_BOX (starts at x=10).
                "CORRIDOR": [
                    {"op": "add", "min": [0, 0, -2], "max": [8, 6, 2], "paint": "stone"},
                    {"op": "cut", "min": [0, 1, -1], "max": [8, 5, 1]}
                ],
                // Third room with no air of its own: x 24..32 m.
                "R_PLAIN": [
                    {"op": "add", "min": [0, 0, -6], "max": [16, 8, 6], "paint": "stone"},
                    {"op": "cut", "min": [1, 1, -5], "max": [15, 7, 5]},
                    {"op": "mark", "kind": "room", "at": [8, 1, 0]}
                ]
            },
            "steps": [
                {"op": "place", "part": "R_ROUND", "at": [0, 0, 0]},
                {"op": "place", "part": "CORRIDOR", "at": [12, 0, 0]},
                {"op": "place", "part": "R_BOX", "at": [20, 0, 0]},
                {"op": "place", "part": "R_INNER", "at": [24, 0, 0]},
                {"op": "place", "part": "R_PLAIN", "at": [48, 0, 0]}
            ],
            "ambient": {
                "colour": [0.1, 0.2, 0.3],
                "strength": 1.0,
                "fog": {"colour": [0.05, 0.1, 0.15], "density": 0.02},
                "rooms": [
                    {
                        "rooms": ["R_ROUND"],
                        "colour": [0.0, 0.4, 0.2],
                        "strength": 2.0,
                        "fog": {"colour": [0.0, 0.2, 0.1], "density": 0.1}
                    },
                    {
                        "rooms": ["R_BOX"],
                        "colour": [0.5, 0.1, 0.0],
                        "strength": 1.0
                    },
                    {
                        "rooms": ["R_INNER"],
                        "colour": [0.2, 0.0, 0.6],
                        "strength": 1.0,
                        "fog": {"colour": [0.1, 0.0, 0.3], "density": 0.06}
                    }
                ]
            }
        }))?;
        let level = plan.build().map_err(anyhow::Error::msg)?;
        let lighting = Lighting::load(&plan, &level);
        assert_eq!(lighting.rooms.len(), 3);

        // Inside the round room: gets R_ROUND's air.
        let round_air = lighting.air_at(vec3(0., 2., 0.));
        assert_eq!(round_air.room.as_deref(), Some("R_ROUND"));
        assert!(round_air.ambient.abs_diff_eq(vec3(0., 0.8, 0.4), 1e-6));
        let (fc, fd) = round_air.fog.unwrap();
        assert!(fc.abs_diff_eq(vec3(0., 0.2, 0.1), 1e-6) && (fd - 0.1).abs() < 1e-6);

        // Inside the plain box room (outside R_INNER): gets R_BOX's air, no fog.
        let box_air = lighting.air_at(vec3(18., 2., 0.));
        assert_eq!(box_air.room.as_deref(), Some("R_BOX"));
        assert!(box_air.ambient.abs_diff_eq(vec3(0.5, 0.1, 0.), 1e-6));
        assert_eq!(box_air.fog, None);

        // Where R_INNER overlaps R_BOX: lowest roof wins (R_INNER at 2.5 m vs R_BOX at 4.5 m).
        let inner_air = lighting.air_at(vec3(14., 1.5, 0.));
        assert_eq!(inner_air.room.as_deref(), Some("R_INNER"));
        assert!(inner_air.ambient.abs_diff_eq(vec3(0.2, 0., 0.6), 1e-6));
        // Above R_INNER's roof (3.0 m) but still under R_BOX's roof (4.5 m): R_BOX applies.
        assert_eq!(
            lighting.air_at(vec3(14., 3.5, 0.)).room.as_deref(),
            Some("R_BOX")
        );

        // Third room with no air of its own gets the place's air.
        let place_air = lighting.air_at(vec3(28., 2., 0.));
        assert_eq!(place_air.room, None);
        assert!(place_air.ambient.abs_diff_eq(vec3(0.1, 0.2, 0.3), 1e-6));
        assert_eq!(place_air.fog, Some((vec3(0.05, 0.1, 0.15), 0.02)));

        // Above a room's roof and in the corridor between rooms: the place's air.
        assert_eq!(lighting.air_at(vec3(0., 5., 0.)).room, None);
        assert_eq!(lighting.air_at(vec3(8., 1.5, 0.)).room, None);

        // Blending with explicit time steps (no wall clock):
        // First step snaps to R_ROUND.
        let mut blend = AirBlend::default();
        let a0 = blend.step(round_air.clone(), 0.);
        assert_eq!(a0, round_air);
        assert!(!blend.blending());

        // Move from R_ROUND (with fog) to R_BOX (no fog): half way at 0.5 s, fully there at 1 s.
        let half = blend.step(box_air.clone(), 0.5);
        assert!(blend.blending());
        assert!(
            half.ambient.abs_diff_eq(vec3(0.25, 0.45, 0.2), 1e-6),
            "{:?}",
            half.ambient
        );
        // Side without fog counts as density 0 with the foggy side's colour.
        let (hc, hd) = half.fog.unwrap();
        assert!(hc.abs_diff_eq(vec3(0., 0.2, 0.1), 1e-6));
        assert!((hd - 0.05).abs() < 1e-6, "{hd}");

        let done = blend.step(box_air.clone(), 0.5);
        assert!(!blend.blending());
        assert_eq!(done, box_air);

        // Move from R_BOX (no fog) to R_INNER (with fog): half way at 0.5 s, fully there at 1 s.
        let half2 = blend.step(inner_air.clone(), 0.5);
        assert!(blend.blending());
        assert!(half2.ambient.abs_diff_eq(vec3(0.35, 0.05, 0.3), 1e-6));
        let (hc2, hd2) = half2.fog.unwrap();
        assert!(hc2.abs_diff_eq(vec3(0.1, 0., 0.3), 1e-6));
        assert!((hd2 - 0.03).abs() < 1e-6, "{hd2}");

        let done2 = blend.step(inner_air.clone(), 0.5);
        assert!(!blend.blending());
        assert_eq!(done2, inner_air);
        Ok(())
    }

    #[test]
    fn start_uses_spawn_turn_and_yaw_then_entry_fallback() -> Result<()> {
        let with_spawn: Plan = serde_json::from_value(serde_json::json!({
            "version": 1,
            "unit": 0.5,
            "palette": {"stone": [0.5, 0.5, 0.5]},
            "connections": {"gate": {"leads_to": "Outside"}},
            "steps": [
                {"op": "add", "min": [0, -1, 0], "max": [20, 0, 20], "paint": "stone"},
                {"op": "mark", "kind": "entry:gate", "at": [4, 0, 4], "turn": 2},
                {"op": "mark", "kind": "spawn", "at": [10, 0, 12], "turn": 1, "yaw": 30}
            ]
        }))?;
        let (eye, yaw) = start(&with_spawn.build().map_err(anyhow::Error::msg)?).unwrap();
        assert!(eye.abs_diff_eq(vec3(5., EYE, 6.), 1e-5), "{eye}");
        let expected = -(90f32 + 30.).to_radians();
        assert!((yaw - expected).abs() < 1e-5, "{yaw} vs {expected}");

        let entry_only: Plan = serde_json::from_value(serde_json::json!({
            "version": 1,
            "unit": 0.5,
            "palette": {"stone": [0.5, 0.5, 0.5]},
            "connections": {"chute": {"leads_to": "Moor"}},
            "steps": [
                {"op": "add", "min": [0, -1, 0], "max": [20, 0, 20], "paint": "stone"},
                {"op": "mark", "kind": "entry:chute", "at": [6, 2, 8], "turn": 2, "yaw": 15}
            ]
        }))?;
        let (eye, yaw) = start(&entry_only.build().map_err(anyhow::Error::msg)?).unwrap();
        assert!(eye.abs_diff_eq(vec3(3., 1. + EYE, 4.), 1e-5), "{eye}");
        let expected = -(180f32 + 15.).to_radians();
        assert!((yaw - expected).abs() < 1e-5, "{yaw} vs {expected}");

        let neither: Plan = serde_json::from_value(serde_json::json!({
            "version": 1,
            "unit": 0.5,
            "palette": {"stone": [0.5, 0.5, 0.5]},
            "steps": [
                {"op": "add", "min": [0, -1, 0], "max": [20, 0, 20], "paint": "stone"},
                {"op": "mark", "kind": "room", "at": [10, 0, 10]}
            ]
        }))?;
        assert_eq!(start(&neither.build().map_err(anyhow::Error::msg)?), None);
        Ok(())
    }

    #[test]
    fn coat_heights_measure_from_floor_roof_and_wall_top() -> Result<()> {
        // A floor, a 3 m wall open to the sky, and a room roofed at 2 m.
        let plan: Plan = serde_json::from_value(serde_json::json!({
            "version": 1, "unit": 0.5, "palette": {"stone": [0.5, 0.5, 0.5]},
            "steps": [
                {"op": "add", "min": [0, -1, 0], "max": [20, 0, 20], "paint": "stone"},
                {"op": "add", "min": [0, 0, 0], "max": [20, 6, 2], "paint": "stone"},
                {"op": "add", "min": [10, 4, 2], "max": [20, 5, 20], "paint": "stone"}
            ]
        }))?;
        let level = plan.build().map_err(anyhow::Error::msg)?;
        let columns = Columns::new(&level.solids);
        let at = |p: Vec3| columns.heights(&level.solids, p, Vec3::Z, p);
        // The wall's face at z = 1 m, open to the sky over x < 5 m.
        let [h, d] = at(vec3(2., 0., 1.));
        assert!(h < 0.01 && (d - 3.).abs() < 0.01, "foot of the open wall: {h} {d}");
        let [h, d] = at(vec3(2., 3., 1.));
        assert!((h - 3.).abs() < 0.01 && d < 0.01, "top of the open wall: {h} {d}");
        // Under the roof the roof is nearer than the wall's top.
        let [h, d] = at(vec3(7., 1., 1.));
        assert!((h - 1.).abs() < 0.01 && (d - 1.).abs() < 0.01, "under the roof: {h} {d}");
        // Triangles on the wall's face at z = 1 m wind so their cross
        // product points out of the wall.
        let face = level
            .mesh
            .as_chunks::<3>()
            .0
            .iter()
            .find(|t| t.iter().all(|v| (v[2] - 1.).abs() < 1e-4) && t.iter().any(|v| v[1] > 2.))
            .expect("a face at z = 1 m");
        let at = |k: usize| vec3(face[k][0], face[k][1], face[k][2]);
        assert!((at(1) - at(0)).cross(at(2) - at(0)).normalize().abs_diff_eq(Vec3::Z, 1e-5));
        // A floor stands 0 above itself and has no roof over the open part.
        let [h, d] = columns.heights(&level.solids, vec3(2., 0., 5.), Vec3::Y, vec3(2., 0., 5.));
        // A corner of the open wall's face where a roofed bay meets it still
        // reads the open wall, stepping toward its face's middle.
        let corner = columns.heights(&level.solids, vec3(5., 3., 1.), Vec3::Z, vec3(2.5, 1.5, 1.));
        assert!(corner[1] < 0.1, "corner: {corner:?}");
        assert!(h < 0.06 && d >= 99., "open floor: {h} {d}");
        Ok(())
    }

    #[test]
    fn course_phase_finds_joints_lighter_or_darker_than_the_courses() -> Result<()> {
        // Four courses of 64 rows, each with speckled faces and a four-row
        // joint starting 20 rows down: light mortar, then dark.
        for (face, joint) in [(40u8, 180u8), (150, 20)] {
            let picture = image::GrayImage::from_fn(64, 256, |x, y| {
                let speckle = ((x * 7 + y * 13) % 11) as u8 * 3;
                image::Luma([if (y % 64).wrapping_sub(20) < 4 { joint } else { face + speckle }])
            });
            let mut png = vec![];
            picture.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)?;
            let phase = course_phase(&png, 4)?;
            assert!((20. / 256. ..=24. / 256.).contains(&phase), "{phase} for joint {joint}");
        }
        Ok(())
    }

    #[test]
    fn lantern_lights_lit_views_first_flickers_and_survives_light_limit() -> Result<()> {
        let plan: Plan = serde_json::from_value(serde_json::json!({
            "version": 1,
            "unit": 0.5,
            "palette": {"stone": [0.5, 0.5, 0.5]},
            "lights": {
                "lamp": {"colour": [0.2, 0.3, 0.8], "strength": 3.0, "reach": 6.0, "flicker": 0.0}
            },
            "lantern": {
                "colour": [1.0, 0.72, 0.42],
                "strength": 5.0,
                "reach": 9.0,
                "height": 1.4,
                "flicker": 0.2,
                "shadow": true
            },
            "steps": [
                {"op": "add", "min": [0, -1, 0], "max": [20, 0, 20], "paint": "stone"},
                {"op": "mark", "kind": "light:lamp", "at": [10, 4, 10]}
            ]
        }))?;
        let level = plan.build().map_err(anyhow::Error::msg)?;
        let lighting = Lighting::load(&plan, &level);
        assert_eq!(lighting.lantern, plan.lantern);

        let mut r = Renderer::headless()?;
        let mut stage = LevelStage::new(&mut r, &level, Quality::Low)?;
        stage.set_lighting(&lighting);

        let eye = vec3(4.0, 2.0 + EYE, 5.0);
        // Yaw 0 looks toward -Z (right is +X), pitch -0.4 looks down but offsets stay horizontal.
        let sight_z = Sight {
            eye,
            forward: forward(0., -0.4),
        };
        let expected_z = vec3(eye.x + 0.3, 2.0 + 1.4, eye.z - 0.25);

        // Unlit with lantern on: flat working light only, unchanged.
        stage.set_lit(false);
        stage.set_lantern(true);
        stage.draw(&r, None, sight_z, 0., |_| {});
        assert_eq!(stage.land.lights.len(), 1);
        assert!(stage.land.lights[0].position.abs_diff_eq(eye + Vec3::Y * 0.3, 1e-5));
        assert_eq!(stage.land.lights[0].range, 22.);

        // Lit with lantern off: only the plan's lamp.
        stage.set_lit(true);
        stage.set_lantern(false);
        stage.draw(&r, None, sight_z, 0., |_| {});
        assert_eq!(stage.land.lights.len(), 1);
        assert!(stage.land.lights[0].position.abs_diff_eq(vec3(5., 2., 5.), 1e-5));

        // Lit with lantern on: lantern is first at the expected point, shadow respects stage shadows.
        stage.set_lantern(true);
        stage.set_shadows(false);
        stage.draw(&r, None, sight_z, 0., |_| {});
        assert_eq!(stage.land.lights.len(), 2);
        let l0 = stage.land.lights[0];
        assert!(l0.position.abs_diff_eq(expected_z, 1e-5), "got {} expected {}", l0.position, expected_z);
        assert_eq!(l0.range, 9.0);
        assert!(l0.cone.is_none());
        assert!(!l0.shadow);

        // Shadows on + lantern.shadow true -> shadowed; lantern.shadow false -> unshadowed.
        stage.set_shadows(true);
        stage.draw(&r, None, sight_z, 0., |_| {});
        assert!(stage.land.lights[0].shadow);
        let mut no_shadow = plan.lantern.clone().unwrap();
        no_shadow.shadow = false;
        stage.set_lantern_spec(Some(no_shadow));
        stage.draw(&r, None, sight_z, 0., |_| {});
        assert!(!stage.land.lights[0].shadow);
        stage.set_lantern_spec(plan.lantern.clone());
        stage.set_shadows(false);

        // Yaw 90° looks toward +X (right is +Z).
        let sight_x = Sight {
            eye,
            forward: forward(std::f32::consts::FRAC_PI_2, 0.3),
        };
        let expected_x = vec3(eye.x + 0.25, 2.0 + 1.4, eye.z + 0.3);
        stage.draw(&r, None, sight_x, 0., |_| {});
        assert!(
            stage.land.lights[0].position.abs_diff_eq(expected_x, 1e-5),
            "got {} expected {}",
            stage.land.lights[0].position,
            expected_x
        );

        // Flicker stays within 1 ± flicker across time.
        let base = vec3(1.0, 0.72, 0.42) * 5.0;
        let flicker = 0.2;
        let mut seen_min = f32::INFINITY;
        let mut seen_max = f32::NEG_INFINITY;
        for _ in 0..200 {
            stage.draw(&r, None, sight_z, 0.05, |_| {});
            let ratio = stage.land.lights[0].color.x / base.x;
            assert!(
                (1. - flicker - 1e-5..=1. + flicker + 1e-5).contains(&ratio),
                "ratio {ratio} outside 1 ± {flicker}"
            );
            assert!(
                stage.land.lights[0].color.abs_diff_eq(base * ratio, 1e-4),
                "hue drifted"
            );
            seen_min = seen_min.min(ratio);
            seen_max = seen_max.max(ratio);
        }
        assert!(seen_max - seen_min > 0.05, "expected flicker variation: {seen_min}..{seen_max}");

        // More plan lights than LIGHTS_SHADED (even right at the eye): lantern stays first and is not dropped.
        let mut crowded = lighting.clone();
        crowded.lamps = (0..LIGHTS_SHADED + 16)
            .map(|i| Lamp {
                source: format!("l{i}"),
                at: eye + vec3(0.01 * (i as f32), 0., 0.),
                color: vec3(0.1, 0.2, 0.9),
                reach: 6.0,
                flicker: 0.,
                shadow: false,
                all_hours: false,
                cone: None,
            })
            .collect();
        stage.set_lighting(&crowded);
        stage.set_lantern(true);
        stage.draw(&r, None, sight_z, 0., |_| {});
        assert_eq!(stage.land.lights.len(), LIGHTS_SHADED);
        assert!(
            stage.land.lights[0].position.abs_diff_eq(expected_z, 1e-5),
            "lantern must be first even with {} plan lights: {:?}",
            crowded.lamps.len(),
            stage.land.lights[0]
        );
        let (_, dropped) = crate::lights::pack(&stage.land.lights, eye);
        assert_eq!(dropped, 0, "packed lights must not drop the lantern");
        Ok(())
    }

    #[test]
    fn water_depth_and_shore_measure_basin_floor_and_walls() -> Result<()> {
        // A 4 m x 4 m basin (x: 1..5 m, z: 1..5 m) surrounded by 2 m walls
        // (y: -2..2 m), a deep floor at y = -1.5 m, a shallow shelf at y = -0.5 m
        // on x: 1..2 m, and a water sheet at y = -0.5..0.0 m (top at y = 0.0 m).
        let plan: Plan = serde_json::from_value(serde_json::json!({
            "version": 1, "unit": 0.5,
            "palette": {"stone": [0.5, 0.5, 0.5], "water": [0.05, 0.1, 0.12]},
            "steps": [
                {"op": "add", "min": [0, -4, 0], "max": [12, 4, 12], "paint": "stone"},
                {"op": "cut", "min": [2, -3, 2], "max": [10, 4, 10]},
                {"op": "add", "min": [2, -3, 2], "max": [4, -1, 10], "paint": "stone"},
                {"op": "add", "min": [2, -1, 2], "max": [10, 0, 10], "paint": "water"}
            ]
        }))?;
        let level = plan.build().map_err(anyhow::Error::msg)?;
        let columns = Columns::new(&level.solids);
        let empty_banks = BankEdges::default();

        // Deep middle (x = 3 m, z = 3 m, y = 0 m): floor top is -1.5 m -> depth 1.5 m,
        // nearest wall is 2 m away.
        let mid = vec3(3., 0., 3.);
        let d_deep = columns.water_depth(&level.solids, mid, mid);
        let s_mid = columns.water_shore(&level.solids, mid, &empty_banks);
        assert!((d_deep - 1.5).abs() < 0.02, "deep center depth: {d_deep}");
        assert!((s_mid - 2.0).abs() < 0.02, "center shore distance: {s_mid}");

        // Over the shallow shelf (x = 1.5 m, z = 3 m, y = 0 m): shelf top is -0.5 m -> depth 0.5 m,
        // west wall at x = 1 m is 0.5 m away.
        let shallow = vec3(1.5, 0., 3.);
        let d_shallow = columns.water_depth(&level.solids, shallow, vec3(1.5, 0., 3.));
        let s_shallow = columns.water_shore(&level.solids, shallow, &empty_banks);
        assert!((d_shallow - 0.5).abs() < 0.02, "shallow shelf depth: {d_shallow}");
        assert!((s_shallow - 0.5).abs() < 0.02, "shallow shore distance: {s_shallow}");

        // At the east wall (x = 5 m, z = 3 m, y = 0 m): shore is 0 m, depth probed toward
        // the middle still reads the deep basin (1.5 m).
        let edge = vec3(5., 0., 3.);
        let d_edge = columns.water_depth(&level.solids, edge, mid);
        let s_edge = columns.water_shore(&level.solids, edge, &empty_banks);
        assert!((d_edge - 1.5).abs() < 0.02, "edge depth: {d_edge}");
        assert!(s_edge < 0.01, "wall edge shore: {s_edge}");
        Ok(())
    }

    #[test]
    fn water_bodies_separate_heights_and_merge_around_a_pier() -> Result<()> {
        let dir = tempfile::tempdir()?;
        image::RgbImage::from_pixel(2, 2, image::Rgb([30, 50, 40]))
            .save(dir.path().join("water.png"))?;
        // Pool 1 at y = 0 m (x: 0..6 m, z: 0..6 m) with a pier in the middle
        // (x: 2..4 m, z: 2..4 m) so water wraps around all four sides and stays one body.
        // Pool 2 at y = 2 m (x: 8..12 m, z: 0..4 m) is a separate body at another height.
        // Pool 3 at y = 0 m (x: 10..14 m, z: 8..12 m) is separate from Pool 1 at the same height.
        let plan_path = dir.path().join("pools.plan.json");
        std::fs::write(
            &plan_path,
            r#"{"version":1,"unit":0.5,
            "palette":{"stone":[0.5,0.5,0.5],"water":[0.05,0.1,0.12]},
            "surfaces":{"water":{"albedo":"water.png","size":2,"water":{"reflect":0.8,"roughness":0.05}}},
            "steps":[
                {"op":"add","min":[0,-1,0],"max":[12,0,12],"paint":"water"},
                {"op":"add","min":[4,-1,4],"max":[8,4,8],"paint":"stone"},
                {"op":"add","min":[16,3,0],"max":[24,4,8],"paint":"water"},
                {"op":"add","min":[20,-1,16],"max":[28,0,24],"paint":"water"}
            ]}"#,
        )?;
        let place = read(&plan_path)?;
        let up_water: Vec<(u16, [Vec3; 3])> = place
            .level
            .mesh
            .as_chunks::<3>()
            .0
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                let slot = place.level.paint[i];
                let is_water = place
                    .surfaces
                    .slots
                    .get(slot as usize)
                    .and_then(Option::as_ref)
                    .is_some_and(|s| s.water.is_some());
                if !is_water {
                    return None;
                }
                let p = [
                    vec3(t[0][0], t[0][1], t[0][2]),
                    vec3(t[1][0], t[1][1], t[1][2]),
                    vec3(t[2][0], t[2][1], t[2][2]),
                ];
                let face = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
                (face.y > 0.5).then_some((slot, p))
            })
            .collect();
        let bodies = find_water_bodies(&up_water, &place.surfaces);
        assert_eq!(bodies.len(), 3, "pier pool stays one; higher pool and distant pool are two more: {bodies:?}");
        // Pool 1 around the pier: 6x6 minus 2x2 pier = 32 m^2 at y = 0.
        let pierced = bodies
            .iter()
            .find(|b| b.y.abs() < 0.01 && b.min.x < 1.)
            .expect("pier pool");
        assert!((pierced.area - 32.).abs() < 0.1, "area={}", pierced.area);
        assert!((pierced.reflect - 0.8).abs() < 1e-5);
        assert!((pierced.roughness - 0.05).abs() < 1e-5);
        // Pool 2 at y = 2 m: 4x4 = 16 m^2.
        let high = bodies.iter().find(|b| (b.y - 2.).abs() < 0.01).expect("high pool");
        assert!((high.area - 16.).abs() < 0.1, "area={}", high.area);
        Ok(())
    }

    #[test]
    fn water_reflection_chooses_prominent_visible_body_for_eye() {
        let near = WaterBody {
            min: vec3(-3., 0., -8.),
            max: vec3(3., 0., -2.),
            y: 0.,
            area: 36.,
            reflect: 0.85,
            roughness: 0.04,
        };
        let far = WaterBody {
            min: vec3(-3., 0., 12.),
            max: vec3(3., 0., 18.),
            y: 0.,
            area: 36.,
            reflect: 0.85,
            roughness: 0.04,
        };
        let bodies = [near.clone(), far.clone()];

        // Looking toward -Z picks the near pool in front.
        let chosen = choose_water_reflection(
            &bodies,
            Sight {
                eye: vec3(0., 1.65, 0.),
                forward: forward(0., -0.15),
            },
        );
        assert_eq!(chosen, Some(&near));

        // Turning around toward +Z picks the other pool.
        let chosen = choose_water_reflection(
            &bodies,
            Sight {
                eye: vec3(0., 1.65, 8.),
                forward: forward(std::f32::consts::PI, -0.15),
            },
        );
        assert_eq!(chosen, Some(&far));

        // Eye below the water plane gets no reflection.
        let below = choose_water_reflection(
            &bodies,
            Sight {
                eye: vec3(0., -1., 0.),
                forward: forward(0., 0.),
            },
        );
        assert_eq!(below, None);

        // Two pools both in front: the nearer/larger on screen wins.
        let behind_near = WaterBody {
            min: vec3(-2., 0., -24.),
            max: vec3(2., 0., -20.),
            y: 0.,
            area: 16.,
            reflect: 0.85,
            roughness: 0.04,
        };
        let pair = [behind_near, near.clone()];
        let chosen = choose_water_reflection(
            &pair,
            Sight {
                eye: vec3(0., 1.65, 0.),
                forward: forward(0., -0.15),
            },
        );
        assert_eq!(chosen, Some(&near));
    }

    #[test]
    fn water_uniform_packing_round_trips_and_draws_with_builtin_normal() -> Result<()> {
        let dir = tempfile::tempdir()?;
        image::RgbImage::from_pixel(4, 4, image::Rgb([40, 60, 55]))
            .save(dir.path().join("bog.png"))?;
        let plan_path = dir.path().join("water.plan.json");
        std::fs::write(
            &plan_path,
            r#"{"version":1,"unit":0.5,
            "palette":{"stone":[0.5,0.5,0.5],"water":[0.05,0.1,0.12]},
            "surfaces":{"water":{"albedo":"bog.png","size":2.5,"water":{
                "flow":[-0.3,0.45],"colour":[0.04,0.03,0.02],"clarity":0.6,
                "ripples":0.4,"foam":0.5,"reflect":0.75,"roughness":0.08}}},
            "steps":[
                {"op":"add","min":[0,-1,0],"max":[12,0,12],"paint":"water"},
                {"op":"add","min":[0,0,0],"max":[12,4,2],"paint":"stone"}
            ]}"#,
        )?;
        let place = read(&plan_path)?;
        let water_slot = place
            .surfaces
            .slots
            .iter()
            .flatten()
            .find(|s| s.name == "water")
            .expect("water surface");
        // No normal file was given, so the built-in ripple normal was attached.
        assert!(water_slot.material.normal.is_some());
        let laid = water_slot.lay();
        assert_eq!(laid.wash[0], 0.);
        assert_eq!(laid.wash[1], 0.);
        assert_eq!(laid.wash[2], 1.);
        assert!((laid.wash[3] - 1. / 2.5).abs() < 1e-6);
        assert_eq!(&laid.wash[4..8], &[-0.3, 0.45, 0.6, 0.4]);
        assert_eq!(&laid.wash[8..12], &[0.04, 0.03, 0.02, 0.5]);
        assert_eq!(&laid.wash[12..14], &[0.75, 0.08]);

        // Builds, uploads (including negative flow in Surface::lay) and toggles reflection cleanly.
        let mut r = Renderer::headless()?;
        let mut stage = LevelStage::new(&mut r, &place.level, Quality::High)?;
        stage.set_surfaces(&r, &place.surfaces);
        assert_eq!(stage.water_bodies().len(), 1);
        assert!(stage.animated());
        let sight = Sight {
            eye: vec3(3., 1.65, 5.),
            forward: forward(0., -0.25),
        };
        stage.set_water_reflection(true);
        stage.draw(&r, None, sight, 0.05, |_| {});
        assert!(
            stage.land.lens.and_then(|l| l.reflection).is_some(),
            "reflection box set when water_reflection is on"
        );
        stage.set_water_reflection(false);
        stage.draw(&r, None, sight, 0.05, |_| {});
        assert!(
            stage.land.lens.and_then(|l| l.reflection).is_none(),
            "reflection cleared when water_reflection is off"
        );
        Ok(())
    }

    /// A model of a flat pool: two triangles up at `y`, two down below them and one side.
    fn pool(y: f32) -> Painted {
        let quad = |y: f32, up: bool| {
            let (a, b, c, d) = ([-2., y, -1.], [-2., y, 1.], [2., y, 1.], [2., y, -1.]);
            if up { [a, b, c, a, c, d] } else { [a, c, b, a, d, c] }
        };
        let side = [[2., y, 1.], [2., 0., 1.], [2., 0., -1.]];
        let mesh: Vec<[f32; 6]> = quad(y, true).into_iter().chain(quad(0., false)).chain(side)
            .map(|[x, y, z]| [x, y, z, 1., 1., 1.]).collect();
        Painted { mesh, ..Default::default() }
    }

    #[test]
    fn water_lies_on_the_upward_faces_of_a_model() -> Result<()> {
        let dir = tempfile::tempdir()?;
        image::RgbImage::from_pixel(4, 4, image::Rgb([40, 60, 55])).save(dir.path().join("bog.png"))?;
        std::fs::write(dir.path().join("pool.glb"), minimal_model_glb(false, [20, 40, 200]))?;
        let plan = dir.path().join("pool.plan.json");
        std::fs::write(&plan, r#"{"version":1,"unit":0.5,
            "palette":{"stone":[0.5,0.5,0.5],"canal":[0.05,0.1,0.12]},
            "surfaces":{"canal":{"albedo":"bog.png","size":2.5,"water":{"flow":[-0.3,0.45],"clarity":0.6,"depth":0.35}}},
            "models":{"pool":{"path":"pool.glb","surface":"canal","solid":false}},
            "steps":[{"op":"add","min":[0,0,0],"max":[12,1,12],"paint":"stone"},
                {"op":"mark","kind":"model:pool","at":[4,1,4]}]}"#)?;
        let place = read(&plan)?;
        let Some(surface @ ModelSurface::Surface(tiling)) = &place.models.kinds[0].surface else { panic!("no surface") };
        let model = pool(0.4);
        let (out, lays) = apply_model_surface(&model, surface);
        assert_eq!(lays.len(), 1);
        assert_eq!(lays[0].wash, tiling.lay().wash, "the same water as on the block-out, flow in the world's axes");
        assert!((lays[0].world - 0.4).abs() < 1e-6);
        assert!(out.materials[0].normal.is_some(), "the built-in ripples");
        assert_eq!((out.uv.len(), out.uv1.len()), (out.mesh.len(), out.mesh.len()));
        assert!(out.uv1.iter().all(|v| *v == [0.35, 100.]));
        assert_eq!(out.uv[0], [-2. / 2.5, -1. / 2.5]);
        // Without a depth it is deep. Nothing was measured under it.
        let mut deep = tiling.clone();
        deep.water.as_mut().unwrap().depth = None;
        assert_eq!(apply_model_surface(&model, &ModelSurface::Surface(deep)).0.uv1[0], [100., 100.]);

        // Only the top is water that mirrors. Two pools that touch are one body, turned as they stand.
        let up = upward(&model);
        assert_eq!(up.len(), 2);
        let turned = Affine3A::from_rotation_translation(Quat::from_rotation_y(std::f32::consts::FRAC_PI_2), vec3(10., 3., 5.));
        let beside = Affine3A::from_translation(vec3(13., 3., 5.));
        let tris: Vec<_> = [turned, beside].iter()
            .flat_map(|at| up.iter().map(|t| (0u16, t.map(|p| at.transform_point3(p))))).collect();
        let water = tiling.water.as_ref();
        let bodies = bodies_of(&tris, |_| water);
        assert_eq!(bodies.len(), 1);
        assert!((bodies[0].y - 3.4).abs() < 1e-3 && (bodies[0].area - 16.).abs() < 1e-3);
        assert!(bodies[0].min.distance(vec3(9., 3.4, 3.)) < 1e-3 && bodies[0].max.distance(vec3(15., 3.4, 7.)) < 1e-3);
        Ok(())
    }

    /// Minimal valid rigid GLB with a 2x2 PNG atlas and either one non-glowing
    /// section or one non-glowing + one glowing section.
    fn minimal_model_glb(with_glow: bool, atlas_rgb: [u8; 3]) -> Vec<u8> {
        let mut png = vec![];
        image::RgbImage::from_pixel(2, 2, image::Rgb(atlas_rgb))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let mut bin = Vec::new();
        let mut views = Vec::new();
        let mut push_view = |bytes: &[u8]| -> usize {
            while !bin.len().is_multiple_of(4) {
                bin.push(0);
            }
            let offset = bin.len();
            bin.extend_from_slice(bytes);
            views.push(serde_json::json!({
                "buffer": 0,
                "byteOffset": offset,
                "byteLength": bytes.len()
            }));
            views.len() - 1
        };
        let floats = |vals: &[f32]| -> Vec<u8> {
            vals.iter().flat_map(|v| v.to_le_bytes()).collect()
        };
        let pos0 = floats(&[0., 0., 0., 1., 0., 0., 0., 1., 0.]);
        let nrm0 = floats(&[0., 0., 1., 0., 0., 1., 0., 0., 1.]);
        let uv0 = floats(&[0., 0., 1., 0., 0., 1.]);
        let v_pos0 = push_view(&pos0);
        let v_nrm0 = push_view(&nrm0);
        let v_uv0 = push_view(&uv0);
        let v_png = push_view(&png);
        let mut accessors = vec![
            serde_json::json!({"bufferView": v_pos0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0,0,0], "max": [1,1,0]}),
            serde_json::json!({"bufferView": v_nrm0, "componentType": 5126, "count": 3, "type": "VEC3"}),
            serde_json::json!({"bufferView": v_uv0, "componentType": 5126, "count": 3, "type": "VEC2"}),
        ];
        let mut primitives = vec![serde_json::json!({
            "attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2},
            "material": 0
        })];
        let mut materials = vec![serde_json::json!({
            "pbrMetallicRoughness": {
                "baseColorTexture": {"index": 0},
                "roughnessFactor": 0.85,
                "metallicFactor": 0.0
            }
        })];
        if with_glow {
            let pos1 = floats(&[0., 1., 0., 1., 1., 0., 0., 2., 0.]);
            let v_pos1 = push_view(&pos1);
            let a_pos1 = accessors.len();
            accessors.push(serde_json::json!({"bufferView": v_pos1, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0,1,0], "max": [1,2,0]}));
            primitives.push(serde_json::json!({
                "attributes": {"POSITION": a_pos1, "NORMAL": 1, "TEXCOORD_0": 2},
                "material": 1
            }));
            materials.push(serde_json::json!({
                "pbrMetallicRoughness": {
                    "baseColorTexture": {"index": 0},
                    "roughnessFactor": 1.0,
                    "metallicFactor": 0.0
                },
                "emissiveFactor": [1.0, 0.4, 0.1]
            }));
        }
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let doc = serde_json::json!({
            "asset": {"version": "2.0"},
            "scene": 0,
            "scenes": [{"nodes": [0]}],
            "nodes": [{"mesh": 0}],
            "meshes": [{"primitives": primitives}],
            "materials": materials,
            "textures": [{"source": 0, "sampler": 0}],
            "samplers": [{"magFilter": 9729, "minFilter": 9987, "wrapS": 33071, "wrapT": 33071}],
            "images": [{"bufferView": v_png, "mimeType": "image/png"}],
            "accessors": accessors,
            "bufferViews": views,
            "buffers": [{"byteLength": bin.len()}]
        });
        let mut json_bytes = serde_json::to_vec(&doc).unwrap();
        while !json_bytes.len().is_multiple_of(4) {
            json_bytes.push(b' ');
        }
        let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(b"glTF");
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&(total as u32).to_le_bytes());
        out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&0x4E4F534Au32.to_le_bytes());
        out.extend_from_slice(&json_bytes);
        out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        out.extend_from_slice(&0x004E4942u32.to_le_bytes());
        out.extend_from_slice(&bin);
        out
    }

    #[test]
    fn height_surface_builds_parallax_and_respects_plan_and_effects_switches() -> Result<()> {
        let dir = tempfile::tempdir()?;
        image::RgbImage::from_pixel(4, 4, image::Rgb([110, 115, 120]))
            .save(dir.path().join("wall.png"))?;
        image::RgbImage::from_pixel(4, 4, image::Rgb([128, 128, 255]))
            .save(dir.path().join("wall_n.png"))?;
        image::RgbImage::from_pixel(4, 4, image::Rgb([220, 180, 0]))
            .save(dir.path().join("wall_o.png"))?;
        image::GrayImage::from_fn(4, 4, |x, y| image::Luma([((x + y) * 32) as u8]))
            .save(dir.path().join("wall_h.png"))?;

        let plan_on = dir.path().join("on.plan.json");
        std::fs::write(
            &plan_on,
            r#"{"version":1,"unit":0.5,
            "palette":{"wall":[0.5,0.5,0.5]},
            "surfaces":{"wall":{"albedo":"wall.png","normal":"wall_n.png","orm":"wall_o.png","height":"wall_h.png","depth":0.06,"size":2.0}},
            "steps":[{"op":"add","min":[0,0,0],"max":[8,6,2],"paint":"wall"}]}"#,
        )?;
        let place_on = read(&plan_on)?;
        assert!(place_on.surfaces.parallax);
        let wall = place_on.surfaces.get("wall").expect("wall surface");
        assert!(wall.height.is_some());
        assert!((wall.depth - 0.06).abs() < 1e-6);
        let laid = wall.lay();
        assert_eq!(laid.height, wall.height);
        assert!((laid.relief[0] - 0.03).abs() < 1e-6, "depth/size = 0.06/2 = 0.03: {:?}", laid.relief);

        let mut r = Renderer::headless()?;
        let mut stage = LevelStage::new(&mut r, &place_on.level, Quality::High)?;
        stage.set_surfaces(&r, &place_on.surfaces);
        assert!(stage.parallax_active());
        assert!(stage.land.parallax);

        // Effects::Off disables parallax; switching back restores it.
        stage.set_effects(Effects::Off);
        assert!(!stage.parallax_active());
        assert!(!stage.land.parallax);
        stage.set_effects(Effects::Lights);
        assert!(stage.parallax_active());
        assert!(stage.land.parallax);

        // Caller switch (level --no-parallax) disables parallax.
        stage.set_parallax(false);
        assert!(!stage.parallax_active());
        assert!(!stage.land.parallax);
        stage.set_parallax(true);
        assert!(stage.parallax_active());

        // Plan-wide "parallax": false turns parallax off even with Effects::All and set_parallax(true).
        let plan_off = dir.path().join("off.plan.json");
        std::fs::write(
            &plan_off,
            r#"{"version":1,"unit":0.5,"parallax":false,
            "palette":{"wall":[0.5,0.5,0.5]},
            "surfaces":{"wall":{"albedo":"wall.png","normal":"wall_n.png","orm":"wall_o.png","height":"wall_h.png","depth":0.06,"size":2.0}},
            "steps":[{"op":"add","min":[0,0,0],"max":[8,6,2],"paint":"wall"}]}"#,
        )?;
        let place_off = read(&plan_off)?;
        assert!(!place_off.surfaces.parallax);
        stage.set_effects(Effects::All);
        stage.set_surfaces(&r, &place_off.surfaces);
        assert!(!stage.parallax_active());
        assert!(!stage.land.parallax);

        // Smoke draw headless with parallax active.
        stage.set_surfaces(&r, &place_on.surfaces);
        stage.draw(
            &r,
            None,
            Sight {
                eye: vec3(2., 1.5, 4.),
                forward: forward(0., 0.),
            },
            0.016,
            |_| {},
        );
        Ok(())
    }

    #[test]
    fn model_surface_and_relief_share_gpu_tiles_keep_glow_and_atlas_base() -> Result<()> {
        let dir = tempfile::tempdir()?;
        image::RgbImage::from_pixel(4, 4, image::Rgb([90, 95, 100]))
            .save(dir.path().join("basalt.png"))?;
        image::RgbImage::from_pixel(4, 4, image::Rgb([130, 126, 254]))
            .save(dir.path().join("basalt_n.png"))?;
        image::RgbImage::from_pixel(4, 4, image::Rgb([200, 170, 0]))
            .save(dir.path().join("basalt_o.png"))?;
        image::GrayImage::from_pixel(4, 4, image::Luma([180]))
            .save(dir.path().join("basalt_h.png"))?;
        std::fs::write(
            dir.path().join("pier.glb"),
            minimal_model_glb(false, [20, 40, 200]),
        )?;
        std::fs::write(
            dir.path().join("kiln.glb"),
            minimal_model_glb(true, [200, 60, 40]),
        )?;
        std::fs::write(
            dir.path().join("brazier.glb"),
            minimal_model_glb(true, [40, 180, 60]),
        )?;

        let plan_path = dir.path().join("models.plan.json");
        std::fs::write(
            &plan_path,
            r#"{"version":1,"unit":0.5,
            "palette":{"basalt":[0.3,0.3,0.3]},
            "surfaces":{"basalt":{
                "albedo":"basalt.png","normal":"basalt_n.png","orm":"basalt_o.png",
                "height":"basalt_h.png","depth":0.04,"size":2.0,"tint":[0.8,0.85,0.9],
                "vary":{"tiles":"course","courses":4,"tint":0.1},
                "layers":[
                    {"tint":[0.2,0.2,0.2],"foot":1.0},
                    {"tint":[0.4,0.6,0.3],"top":1.0,"up":0.6,"noise":0.3}
                ]
            }},
            "models":{
                "pier":{"path":"pier.glb","surface":"basalt"},
                "brazier":{"path":"brazier.glb","surface":"basalt"},
                "kiln":{"path":"kiln.glb","relief":"basalt","relief_strength":0.65}
            },
            "steps":[
                {"op":"add","min":[0,0,0],"max":[12,6,2],"paint":"basalt"},
                {"op":"mark","kind":"model:pier","at":[4,0,4]},
                {"op":"mark","kind":"model:brazier","at":[6,0,4]},
                {"op":"mark","kind":"model:kiln","at":[8,0,4]}
            ]}"#,
        )?;
        let place = read(&plan_path)?;

        // Check `surface` on brazier (has both non-glowing and glowing sections).
        let brazier = place.models.kinds.iter().find(|k| k.id == "brazier").unwrap();
        let Shape::Rigid(brazier_mesh) = &brazier.model else { panic!("expected rigid") };
        let (brazier_out, brazier_lays) =
            apply_model_surface(brazier_mesh, brazier.surface.as_ref().unwrap());
        assert_eq!(brazier_out.sections.len(), 2);
        // Non-glowing section 0 gets basalt's tint, world laying (1/size = 0.5), height, and up-only layer.
        let m0 = brazier_out.sections[0].1.unwrap() as usize;
        assert_eq!(brazier_out.mesh[0][3..6], [0.8, 0.85, 0.9]);
        assert!((brazier_lays[m0].world - 0.5).abs() < 1e-6);
        assert!(brazier_lays[m0].height.is_some());
        assert!((brazier_lays[m0].relief[0] - 0.02).abs() < 1e-6);
        // foot-only layer skipped; up layer kept with foot=0, top=0, up=0.6, noise=0.3.
        assert_eq!(&brazier_lays[m0].wash[4..8], &[0., 0., 0.6, 0.3]);
        assert_eq!(&brazier_lays[m0].wash[12..16], &[0., 0., 0., 0.]);
        // Glowing section 1 keeps its own look and default Lay.
        let m1 = brazier_out.sections[1].1.unwrap() as usize;
        assert_eq!(brazier_out.materials[m1].glow_color, [1.0, 0.4, 0.1]);
        assert_eq!(brazier_lays[m1], crate::paint::Lay::default());

        // Check `relief` on kiln (keeps atlas base on non-glowing section, keeps glowing section).
        let kiln = place.models.kinds.iter().find(|k| k.id == "kiln").unwrap();
        let Shape::Rigid(kiln_mesh) = &kiln.model else { panic!("expected rigid") };
        let orig_atlas = &kiln_mesh.textures[kiln_mesh.materials[0].base.unwrap() as usize].bytes;
        let (kiln_out, kiln_lays) =
            apply_model_surface(kiln_mesh, kiln.surface.as_ref().unwrap());
        let km0 = kiln_out.sections[0].1.unwrap() as usize;
        let kept_base = &kiln_out.textures[kiln_out.materials[km0].base.unwrap() as usize].bytes;
        assert_eq!(kept_base, orig_atlas, "relief must keep the model's atlas base");
        assert!(kiln_out.materials[km0].normal.is_some());
        assert!(kiln_out.materials[km0].rough.is_some());
        assert!(kiln_out.materials[km0].occlusion.is_some());
        assert_eq!(kiln_lays[km0].world, 0.);
        assert!(kiln_lays[km0].height.is_some());
        assert!((kiln_lays[km0].relief[0] - 0.02 * 0.65).abs() < 1e-6);
        assert!((kiln_lays[km0].relief[1] - 0.5).abs() < 1e-6);
        assert!((kiln_lays[km0].relief[2] - 0.65).abs() < 1e-6);
        let km1 = kiln_out.sections[1].1.unwrap() as usize;
        assert_eq!(kiln_out.materials[km1].glow_color, [1.0, 0.4, 0.1]);
        assert_eq!(kiln_lays[km1], crate::paint::Lay::default());

        // Verify wall and models share one GPU copy of basalt's textures (no duplicate uploads).
        let mut r = Renderer::headless()?;
        let progress = Progress::new();
        let p = Some(&progress);
        let mut stage = LevelStage::new_with_progress(&mut r, &place.level, Quality::Low, p)?;
        let terrain = progress.snapshot();
        assert_eq!(terrain.step, "Painting terrain");
        assert_eq!((terrain.done, terrain.total), (6, 6));
        stage.set_surfaces_with_progress(&r, &place.surfaces, p);
        let surfaces = progress.snapshot();
        assert_eq!(surfaces.step, "Painting surfaces");
        assert!(surfaces.total > 0);
        assert_eq!(surfaces.done, surfaces.total);
        let after_wall = crate::paint::tile_stats(&r).uploads;
        assert_eq!(after_wall, 4, "basalt albedo + normal + orm + height = 4 uploads");
        stage.set_models_with_progress(&r, &place.models, p)?;
        let models = progress.snapshot();
        assert_eq!(models.step, "Loading models");
        assert_eq!(models.total, place.models.kinds.len());
        assert_eq!(models.done, models.total);
        let after_models = crate::paint::tile_stats(&r).uploads;
        // pier (no glow, surface) uploads 0; brazier (glow atlas) uploads 1; kiln (atlas base) uploads 1.
        assert_eq!(
            after_models,
            after_wall + 2,
            "wall and models must share GPU copies of basalt's 4 maps (got {after_models} vs {after_wall} + 2)"
        );
        stage.draw(
            &r,
            None,
            Sight {
                eye: vec3(3., 1.5, 6.),
                forward: forward(0., 0.),
            },
            0.016,
            |_| {},
        );
        Ok(())
    }
}
