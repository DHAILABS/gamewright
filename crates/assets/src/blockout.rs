//! Ordered solid operations, reusable parts and grid placement on an integer lattice.
//! Local Y is up. Boxes use inclusive lower and exclusive upper corners.
use crate::motion::{Heat, Motion, Period};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

mod cover;
pub use cover::*;
mod cracks;
pub use cracks::*;
pub mod environment;
pub use environment::Environment;
mod export;
mod ground;
pub mod index;
pub mod light;
mod mesh;
pub mod notes;
mod outline;
mod profile;
mod play;
pub use play::{read_zone, read_zone_bytes};
mod rooms;
mod sections;
mod terrain;
pub use terrain::{Contact, GroundVary, Rock, SceneGrid, Terrain, TerrainData, TerrainMaterial};
pub mod tweak;

pub use rooms::{RoomBox, rooms, rooms_at, standing_on};
pub use sections::lowest_section_outline;
pub use tweak::{Read, read};

/// Fast non-cryptographic hasher for integer lattice keys.
#[derive(Default)]
struct FastHash(u64);

impl Hasher for FastHash {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(5) ^ b as u64).wrapping_mul(0x517cc1b727220a95);
        }
    }
    #[inline]
    fn write_i32(&mut self, i: i32) {
        self.0 = (self.0.rotate_left(5) ^ i as u32 as u64).wrapping_mul(0x517cc1b727220a95);
    }
    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.0 = (self.0.rotate_left(5) ^ i as u64).wrapping_mul(0x517cc1b727220a95);
    }
    #[inline]
    fn write_i64(&mut self, i: i64) {
        self.0 = (self.0.rotate_left(5) ^ i as u64).wrapping_mul(0x517cc1b727220a95);
    }
    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(0x517cc1b727220a95);
    }
}

type FastMap<K, V> = HashMap<K, V, BuildHasherDefault<FastHash>>;
type FastSet<K> = HashSet<K, BuildHasherDefault<FastHash>>;

type Point = [i32; 3];
type LayerCells = FastMap<[i32; 2], u16>;
type Cells = BTreeMap<i32, LayerCells>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub version: u32,
    /// Metres per cell.
    pub unit: f32,
    /// One metre per cell, independent of unit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terrain: Option<Terrain>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<Environment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub haze_start: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub haze_full: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(alias = "far_distance")]
    pub draw_distance: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub haze_colour: Option<[f32; 3]>,
    /// Linear RGB. A later addition replaces the paint in an overlap.
    pub palette: BTreeMap<String, [f32; 3]>,
    #[serde(default)]
    pub parts: BTreeMap<String, Vec<Step>>,
    pub steps: Vec<Step>,
    /// Model files by id, for markers of kind `model:ID`.
    #[serde(default, deserialize_with = "model_files", skip_serializing_if = "BTreeMap::is_empty")]
    pub models: BTreeMap<String, ModelFile>,
    /// Tiling textures by palette name, for views that draw them. The palette
    /// colour stays for everything else.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub surfaces: BTreeMap<String, Surface>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub cracks: BTreeMap<String, CrackStyle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cracks_on: Option<bool>,
    /// The ways in, out and between floors, by the id their `entry:`,
    /// `exit:` and `link:` marks share.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub connections: BTreeMap<String, Connection>,
    /// Lights standing on their own, by the id their `light:ID` marks share.
    /// Several marks may share one.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lights: BTreeMap<String, Light>,
    /// Visual effects placed by `effect:ID` marks or named by a light's
    /// `effect` field. Views draw them; the compiled GLB is unchanged.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub effects: BTreeMap<String, Effect>,
    /// The light everywhere, when a view draws the place lit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ambient: Option<Ambient>,
    /// The player's carried lantern, for lit walk and tour views.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lantern: Option<Lantern>,
    /// Tweak file, relative to the plan's directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tweaks: Option<String>,
    /// Notes file, relative to the plan's directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// Requests the generator promises to act on when it next runs.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub handles: BTreeMap<String, Handle>,
    /// Command Design Mode runs to rebuild the plan from its sources.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub regenerate: Option<Regenerate>,
    /// Whether surfaces with height pictures use parallax occlusion mapping
    /// (default on). Views draw it; the compiled GLB is unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parallax: Option<bool>,
}

/// A named request a view draws over rooms for the generator to absorb.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Handle {
    pub label: String,
    pub kind: HandleKind,
    pub value: HandleValue,
    /// Top-level placed rooms a view draws the request over. When empty, the
    /// part of the handle's name before its first `.`, if that is a room.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rooms: Vec<String>,
}

/// What a handle changes when the generator absorbs a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HandleKind {
    /// A height in cells.
    Height,
    /// `[x, z]` in cells where the room's `place` step stands.
    Move,
    /// `[width, depth]` in cells.
    Size,
}

/// Current value or delta of a handle, in cells.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum HandleValue {
    Scalar(f64),
    Pair([f64; 2]),
}

impl HandleValue {
    /// Whether every number is finite.
    pub fn is_finite(self) -> bool {
        match self {
            Self::Scalar(v) => v.is_finite(),
            Self::Pair([x, z]) => x.is_finite() && z.is_finite(),
        }
    }
    /// Whether this value's shape matches `kind`.
    pub fn matches_kind(self, kind: HandleKind) -> bool {
        matches!(
            (kind, self),
            (HandleKind::Height, Self::Scalar(_))
                | (HandleKind::Move | HandleKind::Size, Self::Pair(_))
        )
    }
    /// Sum of two values of matching shape.
    pub fn checked_add(self, other: Self) -> Option<Self> {
        match (self, other) {
            (Self::Scalar(a), Self::Scalar(b)) => Some(Self::Scalar(a + b)),
            (Self::Pair([ax, az]), Self::Pair([bx, bz])) => Some(Self::Pair([ax + bx, az + bz])),
            _ => None,
        }
    }
    /// Whether every component is within `1e-6` of zero.
    pub fn is_zero(self) -> bool {
        match self {
            Self::Scalar(v) => v.abs() <= 1e-6,
            Self::Pair([x, z]) => x.abs() <= 1e-6 && z.abs() <= 1e-6,
        }
    }
    /// Whether two values have the same shape and agree within `1e-6`.
    pub fn approx_eq(self, other: Self) -> bool {
        match (self, other) {
            (Self::Scalar(a), Self::Scalar(b)) => (a - b).abs() <= 1e-6,
            (Self::Pair([ax, az]), Self::Pair([bx, bz])) => {
                (ax - bx).abs() <= 1e-6 && (az - bz).abs() <= 1e-6
            }
            _ => false,
        }
    }
}

/// How Design Mode regenerates a plan from its generator's sources.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Regenerate {
    pub command: Vec<String>,
    /// Working directory relative to the plan's directory (default `.`).
    #[serde(default = "dot", skip_serializing_if = "is_dot")]
    pub dir: String,
}

fn dot() -> String {
    ".".into()
}
fn is_dot(s: &str) -> bool {
    s == "."
}

/// A light at a mark: a `light:ID` mark of its own, or every mark of a model
/// whose entry lists it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Light {
    /// Metres from the mark, in its frame: turned with it.
    #[serde(default, skip_serializing_if = "is_origin")]
    pub at: [f32; 3],
    /// Linear RGB: the hue.
    pub colour: [f32; 3],
    /// Brightness one metre away. It falls with the square of the distance.
    pub strength: f32,
    /// Metres at which it ends.
    pub reach: f32,
    /// How much of the strength wavers, from 0 to 1, each light on its own
    /// phase.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub flicker: f32,
    /// Models and the level block it. A view casts shadows from the few such
    /// lights nearest the eye.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub shadow: bool,
    /// Keeps its full strength at every hour, for a place no daylight reaches.
    /// Otherwise it follows the plan's `environment.lamps`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub all_hours: bool,
    /// Makes it a spot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cone: Option<Cone>,
    /// Optional id in `Plan.effects` played at this light's position for every
    /// mark of the light (or model).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<String>,
}

/// A visual effect placed at an `effect:ID` mark or at a light naming it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Effect {
    /// A VFX preset name, `"flame"`, `"drip"`, `"shaft"`, `"falls"`, or a path to a
    /// recipe JSON relative to the plan (ending in `.json`).
    pub effect: String,
    /// Size multiplier, finite and above 0 (default 1).
    #[serde(default = "one_metre", skip_serializing_if = "is_one")]
    pub scale: f32,
    /// Aim point in metres from the mark, in its frame (turned with it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<[f32; 3]>,
    /// Falls only. Optional chute displacement in the same frame as `to`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<[f32; 3]>,
    /// Shaft only. Multiplier for the mist and dust (default 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strength: Option<f32>,
    /// Falls only. Sheet width at the lip in metres (default 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
    /// Falls only. Amount of spray and mist (default 0.5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mist: Option<f32>,
    /// Falls only. Forward speed at the lip in metres per second (default 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub throw: Option<f32>,
    /// Seed varying the cast (default 0); each mark also mixes in a hash of
    /// its own id.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub seed: u32,
    /// Flame only: deep orange-red fire (`Flame::embers()`), default false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub embers: bool,
    /// Presets and recipes that end by themselves: play once every so many seconds of the world's
    /// time, as steam puffs. Without it they play again as soon as they end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub period: Option<Period>,
    /// How many seconds into the period it is at the beginning of time.
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub from: f64,
}

impl Effect {
    /// Whether this effect names a recipe JSON file relative to the plan.
    pub fn is_recipe(&self) -> bool {
        self.effect.ends_with(".json")
    }
    /// Why its values cannot play as written, if so.
    fn fault(&self) -> Option<&'static str> {
        if self.effect.trim().is_empty() {
            Some("effect name or recipe path must not be empty")
        } else if !(self.scale.is_finite() && self.scale > 0.) {
            Some("scale must be a finite number above 0")
        } else if self.to.is_some_and(|t| !t.iter().all(|v| v.is_finite())) {
            Some("to must be three finite numbers of metres")
        } else if self.run.is_some() && self.effect != "falls" {
            Some("run is only valid for \"falls\"")
        } else if self.strength.is_some() && self.effect != "shaft" {
            Some("strength is only valid for \"shaft\"")
        } else if self.run.is_some_and(|r| !r.iter().all(|v| v.is_finite())) {
            Some("run must be three finite numbers of metres")
        } else if self
            .run
            .is_some_and(|[x, y, z]| !(0.1..=50.).contains(&x.hypot(y).hypot(z)))
        {
            Some("run length must be 0.1 to 50 metres")
        } else if self.strength.is_some_and(|v| !(0.0..=2.).contains(&v)) {
            Some("strength must be 0 to 2")
        } else if self.width.is_some() && self.effect != "falls" {
            Some("width is only valid for \"falls\"")
        } else if self.mist.is_some() && self.effect != "falls" {
            Some("mist is only valid for \"falls\"")
        } else if self.throw.is_some() && self.effect != "falls" {
            Some("throw is only valid for \"falls\"")
        } else if self.width.is_some_and(|v| !(0.1..=20.).contains(&v)) {
            Some("width must be 0.1 to 20 metres")
        } else if self.mist.is_some_and(|v| !(0.0..=1.).contains(&v)) {
            Some("mist must be 0 to 1")
        } else if self.throw.is_some_and(|v| !(0.0..=10.).contains(&v)) {
            Some("throw must be 0 to 10 metres per second")
        } else if self.period.is_some() && matches!(self.effect.as_str(), "flame" | "drip" | "shaft" | "falls") {
            Some("period is only for presets and recipes")
        } else if self.period.is_some_and(|p| !(p.valid() && p.seconds() >= 0.5)) || !self.from.is_finite() {
            Some("period must be 0.5 seconds or more, and from a number of seconds")
        } else if self.from != 0. && self.period.is_none() {
            Some("from needs a period")
        } else if self.embers && self.effect != "flame" {
            Some("embers is only valid for \"flame\"")
        } else {
            None
        }
    }
}

/// A spot light's aim, in the frame of its mark.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cone {
    pub toward: [f32; 3],
    /// The full width of the beam in degrees, edge to edge.
    pub angle: f32,
}

/// Light from no one place: linear RGB times a strength, and the air.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ambient {
    pub colour: [f32; 3],
    pub strength: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fog: Option<Fog>,
    /// Ambient light and fog of their own for named rooms.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rooms: Vec<RoomAir>,
}

/// The player's carried lantern, drawn in lit walk and tour views.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lantern {
    /// Linear RGB: the hue.
    #[serde(default = "lantern_colour")]
    pub colour: [f32; 3],
    /// Brightness one metre away. It falls with the square of the distance.
    #[serde(default = "lantern_strength")]
    pub strength: f32,
    /// Metres at which it ends.
    #[serde(default = "lantern_reach")]
    pub reach: f32,
    /// Metres above the player's feet.
    #[serde(default = "lantern_height")]
    pub height: f32,
    /// How much of the strength wavers, from 0 to 1.
    #[serde(default = "lantern_flicker")]
    pub flicker: f32,
    /// Models and the level block it when shadows are on.
    #[serde(default = "yes")]
    pub shadow: bool,
}

fn lantern_colour() -> [f32; 3] {
    [1.0, 0.72, 0.42]
}
fn lantern_strength() -> f32 {
    10.0
}
fn lantern_reach() -> f32 {
    8.0
}
fn lantern_height() -> f32 {
    1.4
}
fn lantern_flicker() -> f32 {
    0.05
}

impl Default for Lantern {
    fn default() -> Self {
        Self {
            colour: lantern_colour(),
            strength: lantern_strength(),
            reach: lantern_reach(),
            height: lantern_height(),
            flicker: lantern_flicker(),
            shadow: true,
        }
    }
}

impl Lantern {
    /// Why its values cannot light anything as written, if so.
    pub fn fault(&self) -> Option<&'static str> {
        if !self.colour.iter().all(|c| c.is_finite() && *c >= 0.) {
            Some("colour must be three numbers of 0 or more")
        } else if !(self.strength.is_finite() && self.strength >= 0.) {
            Some("strength must be 0 or more")
        } else if !(self.reach.is_finite() && self.reach > 0. && self.reach <= 50.) {
            Some("reach must be above 0 and at most 50 metres")
        } else if !(self.height.is_finite() && (0.5..=2.5).contains(&self.height)) {
            Some("height must be from 0.5 to 2.5 metres")
        } else if !(self.flicker.is_finite() && (0.0..=1.0).contains(&self.flicker)) {
            Some("flicker must be from 0 to 1")
        } else {
            None
        }
    }
}

/// Ambient light and fog for a set of rooms.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomAir {
    /// Names of top-level placed room parts sharing this air.
    pub rooms: Vec<String>,
    pub colour: [f32; 3],
    pub strength: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fog: Option<Fog>,
}

/// Air that thickens with distance from the eye.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fog {
    /// Linear RGB that distant surfaces give way to.
    pub colour: [f32; 3],
    /// Per metre: after `1 / density` metres about two thirds of a surface's
    /// colour has given way to the fog's.
    pub density: f32,
}

impl Light {
    /// Why its values cannot light anything as written, if so.
    fn fault(&self) -> Option<&'static str> {
        let all = |v: &[f32]| v.iter().all(|x| x.is_finite());
        if !all(&self.at) {
            Some("at must be three numbers of metres")
        } else if !all(&self.colour) || self.colour.iter().any(|&c| c < 0.) {
            Some("colour must be three numbers of 0 or more")
        } else if !(self.strength.is_finite() && self.strength >= 0.) {
            Some("strength must be 0 or more")
        } else if !(self.reach.is_finite() && self.reach > 0. && self.reach <= 1000.) {
            Some("reach must be above 0 and at most 1000 metres")
        } else if !(0.0..=1.0).contains(&self.flicker) {
            Some("flicker must be from 0 to 1")
        } else if self.cone.as_ref().is_some_and(|c| {
            !all(&c.toward)
                || c.toward.iter().all(|&v| v == 0.)
                || !(c.angle > 0. && c.angle < 180.)
        }) {
            Some("a cone needs a direction toward and an angle above 0 and under 180 degrees")
        } else {
            None
        }
    }
}

fn is_origin(v: &[f32; 3]) -> bool {
    *v == [0.; 3]
}

/// A way into, out of or within a place. Its marks stand where the player
/// stands at each end.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Connection {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Travel runs one way only: into the place for an entry, out for an
    /// exit, toward `leads_to` for a link.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub one_way: bool,
    /// For an entry or exit, the other place. For a link, the room its far
    /// end stands in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leads_to: Option<String>,
}

/// What a connection mark is: the end of an entry, an exit or a link.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Way {
    Entry,
    Exit,
    Link,
}

impl Way {
    pub const ALL: [(Way, &str); 3] = [
        (Way::Entry, "entry:"),
        (Way::Exit, "exit:"),
        (Way::Link, "link:"),
    ];
}

/// A tiling texture set for one palette entry. Paths are relative to the plan
/// file. The images are PNG or JPEG.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Surface {
    /// sRGB colour, drawn as it is rather than tinted by the palette.
    pub albedo: String,
    /// Linear RGB multiplying the albedo, so one grey set serves several
    /// stones. None leaves it as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<[f32; 3]>,
    /// Tangent-space normals, +Y up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal: Option<String>,
    /// Occlusion in red, roughness in green and metalness in blue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orm: Option<String>,
    /// Height picture for parallax occlusion mapping: 8-bit grey, light high.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<String>,
    /// Metres of apparent depth for the height picture's full range (default
    /// 0.03, 0 to 0.15).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<f32>,
    /// Metres per repeat of the images.
    #[serde(default = "one_metre")]
    pub size: f32,
    /// How the images lie on faces.
    #[serde(default, skip_serializing_if = "Projection::is_uv")]
    pub projection: Projection,
    /// A broken repeat and large patches, so a wall does not read as one
    /// picture tiled. Views draw it; the level is unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vary: Option<Vary>,
    /// Up to two coats over the surface where its masks say: damp feet,
    /// streaks from the top, growth on ledges. Views draw them; the level is
    /// unchanged.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<Layer>,
    /// Upward faces draw as moving, reflecting water. Cannot be combined with
    /// `layers`. Views draw it; the level is unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub water: Option<Water>,
}

impl Surface {
    /// Default apparent depth in metres for a surface's height picture.
    pub const DEFAULT_DEPTH: f32 = 0.03;
    /// Apparent depth in metres for the height picture's full range.
    pub fn depth(&self) -> f32 {
        self.depth.unwrap_or(Self::DEFAULT_DEPTH)
    }
}

/// Moving, reflecting water on a surface's upward faces.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Water {
    /// Flow speed in metres per second along X and Z; `[0, 0]` for a still pool.
    #[serde(default, skip_serializing_if = "is_zero_flow")]
    pub flow: [f32; 2],
    /// Deep water colour, linear RGB.
    #[serde(
        default = "default_water_colour",
        skip_serializing_if = "is_default_water_colour"
    )]
    pub colour: [f32; 3],
    /// Metres of depth over which the bed's colour fades into `colour`.
    #[serde(
        default = "default_water_clarity",
        skip_serializing_if = "is_default_water_clarity"
    )]
    pub clarity: f32,
    /// Metres of depth everywhere, in place of what is measured down to the
    /// block-out floor below. On a model nothing is measured: without it the
    /// water there is deep and shows only `colour`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<f32>,
    /// Strength of moving ripple normals, from 0 to 1.
    #[serde(
        default = "default_water_ripples",
        skip_serializing_if = "is_default_water_ripples"
    )]
    pub ripples: f32,
    /// Strength of foam where water meets stone and in fast flow, from 0 to 1.
    #[serde(
        default = "default_water_foam",
        skip_serializing_if = "is_default_water_foam"
    )]
    pub foam: f32,
    /// Strength of reflections, from 0 to 1.
    #[serde(
        default = "default_water_reflect",
        skip_serializing_if = "is_default_water_reflect"
    )]
    pub reflect: f32,
    /// Surface roughness, from 0.01 to 0.5.
    #[serde(
        default = "default_water_roughness",
        skip_serializing_if = "is_default_water_roughness"
    )]
    pub roughness: f32,
}

impl Default for Water {
    fn default() -> Self {
        Self {
            flow: [0., 0.],
            colour: default_water_colour(),
            clarity: default_water_clarity(),
            depth: None,
            ripples: default_water_ripples(),
            foam: default_water_foam(),
            reflect: default_water_reflect(),
            roughness: default_water_roughness(),
        }
    }
}

fn is_zero_flow(v: &[f32; 2]) -> bool {
    *v == [0., 0.]
}
fn default_water_colour() -> [f32; 3] {
    [0.018, 0.018, 0.013]
}
fn is_default_water_colour(v: &[f32; 3]) -> bool {
    *v == default_water_colour()
}
fn default_water_clarity() -> f32 {
    0.4
}
fn is_default_water_clarity(v: &f32) -> bool {
    *v == default_water_clarity()
}
fn default_water_ripples() -> f32 {
    0.45
}
fn is_default_water_ripples(v: &f32) -> bool {
    *v == default_water_ripples()
}
fn default_water_foam() -> f32 {
    0.45
}
fn is_default_water_foam(v: &f32) -> bool {
    *v == default_water_foam()
}
fn default_water_reflect() -> f32 {
    0.85
}
fn is_default_water_reflect(v: &f32) -> bool {
    *v == default_water_reflect()
}
fn default_water_roughness() -> f32 {
    0.04
}
fn is_default_water_roughness(v: &f32) -> bool {
    *v == default_water_roughness()
}

impl Water {
    /// Why its values cannot be drawn, if so.
    fn fault(&self) -> Option<&'static str> {
        let unit = |v: f32| (0.0..=1.0).contains(&v);
        if !self
            .flow
            .iter()
            .all(|v| v.is_finite() && (-100.0..=100.0).contains(v))
        {
            Some("water: flow must be two numbers from -100 to 100 m/s")
        } else if !self.colour.iter().all(|c| (0.0..=1.0).contains(c)) {
            Some("water: colour must be three numbers from 0 to 1")
        } else if !(self.clarity.is_finite() && self.clarity > 0. && self.clarity <= 100.) {
            Some("water: clarity must be above 0 and at most 100 metres")
        } else if self.depth.is_some_and(|d| !(0.0..=100.0).contains(&d)) {
            Some("water: depth must be from 0 to 100 metres")
        } else if !unit(self.ripples) || !unit(self.foam) || !unit(self.reflect) {
            Some("water: ripples, foam and reflect must be from 0 to 1")
        } else if !(0.01..=0.5).contains(&self.roughness) {
            Some("water: roughness must be from 0.01 to 0.5")
        } else {
            None
        }
    }
}

/// A coat over a surface: another surface's albedo, or only a tint and damp,
/// laid where its masks reach. Masks add; each left at 0 is off.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Coat {
    /// A key of `surfaces` whose albedo and size the coat takes, laid by
    /// world position. It need not be a palette entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<String>,
    /// Linear RGB multiplying the coat: the surface beneath when the coat has
    /// no `surface`, so `[0.2, 0.17, 0.14]` stains it dark.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<[f32; 3]>,
    /// How dark and glossy the coat makes what it covers, from 0 to 1.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub damp: f32,
    /// Metres up from the floor below that walls are covered.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub foot: f32,
    /// Metres down from the roof above that walls are covered, in streaks of
    /// uneven length.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub top: f32,
    /// How much of the faces turned up, as ledges and floors, the coat
    /// covers, from 0 to 1.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub up: f32,
    /// How ragged and broken the coat is, from 0 to 1.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub noise: f32,
}

impl Coat {
    /// Why it cannot be drawn, if so.
    fn fault(&self) -> Option<&'static str> {
        let unit = |v: f32| (0.0..=1.0).contains(&v);
        let metres = |v: f32| v.is_finite() && (0.0..=100.0).contains(&v);
        if self.surface.is_none() && self.tint.is_none() && self.damp == 0. {
            Some("layer: give a surface, a tint or damp")
        } else if self.surface.as_ref().is_some_and(|s| s.trim().is_empty()) {
            Some("layer: name a surface")
        } else if self
            .tint
            .is_some_and(|t| !t.iter().all(|c| c.is_finite() && *c >= 0.))
        {
            Some("layer: tint must be 0 or more")
        } else if !metres(self.foot) || !metres(self.top) {
            Some("layer: foot and top must be from 0 to 100 metres")
        } else if !unit(self.damp) || !unit(self.up) || !unit(self.noise) {
            Some("layer: damp, up and noise must be from 0 to 1")
        } else if self.foot == 0. && self.top == 0. && self.up == 0. {
            Some("layer: give foot, top or up, so it covers something")
        } else {
            None
        }
    }
}

/// How a surface varies over its faces.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vary {
    /// How the repeat is broken, if at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tiles: Option<Tiles>,
    /// For `shift`: the most, in degrees either way, the pictures turn as
    /// well as move. 0, the default, keeps a grain or bedding level; up to
    /// 180 for pictures with none, as gravel or moss.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub angle: f32,
    /// For `course`: the courses one picture holds, each sliding on its own.
    #[serde(default = "one_course", skip_serializing_if = "is_one_course")]
    pub courses: u32,
    /// For `course`: slides are whole multiples of this many pictures, so
    /// joints that must line up do; 0 slides by any amount.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub step: f32,
    /// For `course`: where in the picture, from its top edge as a fraction
    /// of its height, a joint between courses runs. Found from the picture
    /// when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<f32>,
    /// Metres across the large patches.
    #[serde(default = "patch_metres")]
    pub scale: f32,
    /// How far patches lighten and darken the surface, from 0 to 1.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub tint: f32,
    /// How much of the surface patches make dark and glossy as if damp, from
    /// 0 to 1.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub damp: f32,
}

/// How a surface breaks the repeat of its pictures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tiles {
    /// The pictures moved, and turned up to `angle`, by amounts that change
    /// over a few repeats, blended where they meet: for rock, rubble, peat
    /// and earth, which have no courses.
    Shift,
    /// Each course slides along its length and nothing turns: for brick,
    /// ashlar, flags, timber and plate, whose courses must stay level.
    Course,
}

fn one_course() -> u32 {
    1
}
fn is_one_course(v: &u32) -> bool {
    *v == 1
}
fn patch_metres() -> f32 {
    8.
}

impl Vary {
    /// Why its values cannot be drawn, if so.
    fn fault(&self) -> Option<&'static str> {
        if !(1..=64).contains(&self.courses) {
            Some("vary: courses must be from 1 to 64")
        } else if !(self.angle.is_finite() && (0.0..=180.0).contains(&self.angle)) {
            Some("vary: angle must be from 0 to 180 degrees")
        } else if !(self.step.is_finite() && (0.0..=1.0).contains(&self.step)) {
            Some("vary: step must be from 0 to 1 pictures")
        } else if self.phase.is_some_and(|p| !(0.0..1.0).contains(&p)) {
            Some("vary: phase must be from 0 to below 1")
        } else if !(self.scale.is_finite() && self.scale > 0. && self.scale <= 1000.) {
            Some("vary: scale must be above 0 and at most 1000 metres")
        } else if !(0.0..=1.0).contains(&self.tint) || !(0.0..=1.0).contains(&self.damp) {
            Some("vary: tint and damp must be from 0 to 1")
        } else {
            None
        }
    }
}

fn one_metre() -> f32 {
    1.
}

/// How a surface's images lie on the faces painted with it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Projection {
    /// By the faces' own texture coordinates, which follow walls round their
    /// bends: for brick and dressed stone, whose courses should run with the
    /// wall.
    #[default]
    Uv,
    /// By world position, from the three sides square to X, Y and Z, blended
    /// by the face's normal, so domes and lumps show no seam or stretch: for
    /// rock and earth with no grain to follow. Views draw it; the level's
    /// texture coordinates are unchanged.
    World,
}

impl Projection {
    fn is_uv(&self) -> bool {
        *self == Projection::Uv
    }
}

// Name the model even for a malformed field that fails before Plan::build.
fn model_files<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeMap<String, ModelFile>, D::Error> {
    use serde::de::{Error, MapAccess, Visitor};
    struct Files;
    impl<'de> Visitor<'de> for Files {
        type Value = BTreeMap<String, ModelFile>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("models by id")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut files = BTreeMap::new();
            while let Some(id) = map.next_key::<String>()? {
                let file = map.next_value().map_err(|e| A::Error::custom(format!("model {id}: {e}")))?;
                files.insert(id, file);
            }
            Ok(files)
        }
    }
    d.deserialize_map(Files)
}

/// A model a plan places with `model:ID` markers: a GLB in metres, Y up, its
/// origin on the floor under its middle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelFile {
    /// Relative to the plan file.
    pub path: String,
    /// Its turned bounding box blocks walking. Off for what a player passes
    /// under or through.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub solid: bool,
    /// The share of `environment.people`'s extra light that this model gets,
    /// from 0 to 1. For doors and the like, so that they stand off their wall.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own_light: Option<f32>,
    /// For a skinned model: the clip it plays, looped. Without one it holds
    /// the first frame of its first clip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
    /// Lights every mark of it gives, such as a lamp's flame or a kiln's mouth.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lights: Vec<Light>,
    /// Name of a key in `surfaces` laid on this model's non-glowing materials
    /// by world position. Cannot be given with `relief`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<String>,
    /// Name of a key in `surfaces` whose normal, roughness, occlusion and
    /// height (parallax) are laid over this model's base colour by world
    /// position. Cannot be given with `surface`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relief: Option<String>,
    /// Strength of `relief`, from 0 to 1 (default 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relief_strength: Option<f32>,
    /// No placement is hidden by distance before the far plane. Its version
    /// follows distance like any other model.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub landmark: bool,
    /// Override the model's projected-size cutoff in metres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draw: Option<f32>,
    /// Lighter versions drawn from a distance on, nearest first. A skinned
    /// model's versions carry its skeleton and clips.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lod: Vec<ModelLod>,
    /// How every mark of it moves, without one of its own. Drawing only: what blocks walking
    /// stays where the model stands. Parts that move by themselves are named in the model's
    /// file (`rigid::moves`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion: Option<Motion>,
    /// Heat of the model, including parts without their own curve.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heat: Option<Heat>,
}

/// A lighter version of a model, drawn from `from` metres on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelLod {
    /// Relative to the plan file.
    pub path: String,
    /// Metres from the eye, in a picture 1280 pixels wide.
    pub from: f32,
}

impl ModelFile {
    /// Effective strength of `relief`, from 0 to 1 (default 1).
    pub fn relief_strength(&self) -> f32 {
        self.relief_strength.unwrap_or(1.)
    }
}

fn is_zero_f64(v: &f64) -> bool {
    *v == 0.
}
fn yes() -> bool {
    true
}
fn is_yes(v: &bool) -> bool {
    *v
}
fn is_zero(v: &f32) -> bool {
    *v == 0.
}
fn is_one(v: &f32) -> bool {
    *v == 1.
}
fn is_zero_u8(v: &u8) -> bool {
    *v == 0
}
fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

/// Surface a mark sits on, used by editors to keep dragged things on it.
/// A model's front is its local +Z, so a wall thing faces out of its wall at
/// yaw 0 when the wall's face looks toward +Z.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Snap {
    #[default]
    Floor,
    Wall,
    Ceiling,
}

fn is_floor(s: &Snap) -> bool {
    *s == Snap::Floor
}

/// The marker kind prefix that places a model.
pub const MODEL: &str = "model:";
/// The marker kind prefix that places one of the plan's lights.
pub const LIGHT: &str = "light:";
/// The marker kind prefix that places one of the plan's effects.
pub const EFFECT: &str = "effect:";
/// The marker kind prefix of a waypoint on a foe's route: `route:ID`, or
/// `route:ID:pause=SECONDS` where the foe waits. A waypoint's place along its
/// route comes from its mark id, `ID.wp.N`.
pub const ROUTE: &str = "route:";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, tag = "op", rename_all = "lowercase")]
pub enum Step {
    Add {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        min: Point,
        max: Point,
        paint: String,
    },
    Cut {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        min: Point,
        max: Point,
    },
    /// Intersect the accumulated solid with this box.
    Keep {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        min: Point,
        max: Point,
    },
    Place {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        part: String,
        at: Point,
        #[serde(default, skip_serializing_if = "is_zero_u8")]
        turn: u8,
    },
    /// Rows advance along local +Z. A dot skips a tile.
    Grid {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        at: Point,
        pitch: [i32; 2],
        rows: Vec<String>,
        legend: BTreeMap<char, Tile>,
    },
    Mark {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        kind: String,
        at: [f64; 3],
        #[serde(default, skip_serializing_if = "is_zero_u8")]
        turn: u8,
        /// Degrees about +Y in the sense of `turn`, after the quarter turns.
        #[serde(default, skip_serializing_if = "is_zero")]
        yaw: f32,
        /// Surface this mark sits on, for editors.
        #[serde(default, skip_serializing_if = "is_floor")]
        snap: Snap,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        width: Option<f32>,
        /// For `model:ID`: how this one moves, instead of the model's own motion. In the mark's frame.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        motion: Option<Motion>,
        /// Overrides the heat of this model for this mark.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        heat: Option<Heat>,
        /// The mark of the same part that carries this mark: `ID`, or `ID/NODE`
        /// for one moving part of its model. This one is written where it stands while its carrier
        /// is at its start, and has its own motion beside.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rides: Option<String>,
    },
    /// Fill a closed outline between two heights. Its points are X and Z in
    /// cells, fractions allowed, the last joining the first; `y` is the lower
    /// and upper height in whole cells, as a box's.
    #[serde(rename = "add_outline")]
    AddOutline {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        outline: Vec<[f64; 2]>,
        y: [i32; 2],
        paint: String,
    },
    /// Empty a closed outline between two heights.
    #[serde(rename = "cut_outline")]
    CutOutline {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        outline: Vec<[f64; 2]>,
        y: [i32; 2],
    },
    /// Fill a lofted shape through two or more horizontal sections, smoothly
    /// skinned between them. Each section gives its own outline or an inset
    /// and shift applied to the step's optional `outline`.
    #[serde(rename = "add_sections")]
    AddSections {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        sections: Vec<Section>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        outline: Option<Vec<[f64; 2]>>,
        paint: String,
    },
    /// Empty a lofted shape through two or more horizontal sections.
    #[serde(rename = "cut_sections")]
    CutSections {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        sections: Vec<Section>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        outline: Option<Vec<[f64; 2]>>,
    },
    /// Fill a closed outline from `y[0]` up to a smooth uneven surface at
    /// `y[1] + rise(x, z)`.
    #[serde(rename = "add_ground")]
    AddGround {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        outline: Vec<[f64; 2]>,
        y: [i32; 2],
        paint: String,
        rise: Rise,
    },
    /// Cut a smooth-lined passage of any closed simple 2D profile through the
    /// finished level, applied after every other step.
    #[serde(rename = "cut_profile")]
    CutProfile {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        at: [f64; 3],
        #[serde(default, skip_serializing_if = "is_zero")]
        yaw: f32,
        through: [f64; 2],
        profile: Vec<[f64; 2]>,
        paint: String,
    },
}

impl Step {
    /// This step's optional id.
    pub fn id(&self) -> Option<&str> {
        match self {
            Self::Add { id, .. }
            | Self::Cut { id, .. }
            | Self::Keep { id, .. }
            | Self::Place { id, .. }
            | Self::Grid { id, .. }
            | Self::Mark { id, .. }
            | Self::AddOutline { id, .. }
            | Self::CutOutline { id, .. }
            | Self::AddSections { id, .. }
            | Self::CutSections { id, .. }
            | Self::AddGround { id, .. }
            | Self::CutProfile { id, .. } => id.as_deref(),
        }
    }
    /// Mutable handle to this step's optional id.
    pub fn id_mut(&mut self) -> &mut Option<String> {
        match self {
            Self::Add { id, .. }
            | Self::Cut { id, .. }
            | Self::Keep { id, .. }
            | Self::Place { id, .. }
            | Self::Grid { id, .. }
            | Self::Mark { id, .. }
            | Self::AddOutline { id, .. }
            | Self::CutOutline { id, .. }
            | Self::AddSections { id, .. }
            | Self::CutSections { id, .. }
            | Self::AddGround { id, .. }
            | Self::CutProfile { id, .. } => id,
        }
    }
}

/// Height grid in cells for `add_ground`, evaluated in the part's own frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rise {
    /// Spacing between grid samples in cells, at least 1.
    pub step: f64,
    /// Origin `[x, z]` of `heights[0][0]` in local cells.
    pub at: [f64; 2],
    /// Heights in cells: `heights[row][col]` lies at `at + [col * step, row * step]`.
    pub heights: Vec<Vec<f64>>,
}

/// One horizontal cross-section of an `add_sections` or `cut_sections` step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Section {
    /// Height in cells; the lowest and highest sections must be whole cells.
    pub y: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<Vec<[f64; 2]>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inset: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shift: Option<[f64; 2]>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tile {
    pub part: String,
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub turn: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Marker {
    pub kind: String,
    pub position: [f32; 3],
    /// Positive quarter turns about +Y.
    pub turn: u8,
    /// Degrees about +Y in the sense of `turn`, after the quarter turns, in
    /// 0..360.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub yaw: f32,
    /// Surface this mark sits on, for editors.
    #[serde(default, skip_serializing_if = "is_floor")]
    pub snap: Snap,
    /// View-only width in metres on the first point of a crack.
    #[serde(skip)]
    pub width: Option<f32>,
    /// How the model of this mark moves, where the mark says so itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion: Option<Motion>,
    /// Heat of the model, including parts without their own curve.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heat: Option<Heat>,
    /// What carries it along.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rides: Option<Rides>,
}

/// The carrier of a mark that rides on another.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rides {
    /// Index into `Level::markers`, of a mark that places a model.
    pub on: usize,
    /// A moving part of that model by its node's name, else the whole of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
}

/// The most carriers one above the other that a mark can have.
pub const RIDES_DEEP: usize = 4;

impl Marker {
    /// The id of the model this marker places, for kind `model:ID`.
    pub fn model(&self) -> Option<&str> {
        self.kind.strip_prefix(MODEL)
    }
    /// The connection this marker is an end of, for `entry:ID`, `exit:ID`
    /// and `link:ID`.
    pub fn way(&self) -> Option<(Way, &str)> {
        Way::ALL
            .iter()
            .find_map(|(way, prefix)| Some((*way, self.kind.strip_prefix(prefix)?)))
    }
    /// The id of the plan's light this marker places, for kind `light:ID`.
    pub fn light(&self) -> Option<&str> {
        self.kind.strip_prefix(LIGHT)
    }
    /// The id of the plan's effect this marker places, for kind `effect:ID`.
    pub fn effect(&self) -> Option<&str> {
        self.kind.strip_prefix(EFFECT)
    }
    /// The route this marker is a waypoint of, and how long a foe waits there
    /// in seconds if it does, for kind `route:ID` or `route:ID:pause=SECONDS`.
    /// A pause that is not a number of seconds reads as none.
    pub fn route(&self) -> Option<(&str, Option<f32>)> {
        let rest = self.kind.strip_prefix(ROUTE)?;
        let (id, pause) = match rest.split_once(":pause=") {
            Some((id, pause)) => (
                id,
                pause
                    .parse::<f32>()
                    .ok()
                    .filter(|p| p.is_finite() && *p >= 0.),
            ),
            None => (rest, None),
        };
        (!id.is_empty()).then_some((id, pause))
    }
    /// Its whole turn about +Y in radians: quarter turns, then `yaw`.
    pub fn angle(&self) -> f32 {
        (self.turn as f32 * 90. + self.yaw).to_radians()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Collider {
    pub min: [f32; 3],
    pub max: [f32; 3],
}

/// Where a marker in a built `Level` came from, for editors that write tweaks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkerSource {
    /// Tweak path (`PART/ID` or `ID`), or `None` when the `mark` step has no id.
    pub path: Option<String>,
    /// Which placed one it is: `PLACEMENT/ID`, or `ID` outside parts. A placement without an id goes
    /// by its part's name.
    pub named: Option<String>,
    /// Offset in cells of the frame the `mark` step was written in.
    pub at: [i32; 3],
    /// Accumulated quarter turns (0..4) of the frame the `mark` step was written in.
    pub turn: u8,
    /// Surface this mark sits on, as written on the `mark` step.
    pub snap: Snap,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Level {
    /// Loaded by Plan::build_in. Kept out of the block-out mesh and its GLB.
    pub terrain: Option<std::sync::Arc<TerrainData>>,
    /// Outward triangles. Each vertex is XYZ followed by linear RGB.
    pub mesh: crate::rigid::Mesh,
    /// One planar UV per vertex. One repeat per metre.
    pub uv: Vec<[f32; 2]>,
    /// Disjoint boxes covering exactly the occupied cells.
    pub solids: Vec<Collider>,
    pub markers: Vec<Marker>,
    /// Where each marker came from, parallel to `markers`. Empty for a level
    /// read from a GLB.
    pub marker_sources: Vec<MarkerSource>,
    pub cells: usize,
    /// The palette entry of each triangle, by its place in the palette's name
    /// order. Empty for a level read from a GLB.
    pub paint: Vec<u16>,
    /// A normal per vertex, smoothing walls that bend by shallow angles, when
    /// the level has outlines. Empty when every face is flat.
    pub normals: Vec<[f32; 3]>,
}

/// A foe's route through a level: its waypoint markers in walking order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    pub id: String,
    /// Indices into `Level::markers`, ordered by the `N` of each mark id
    /// `ID.wp.N`, then by marker order for waypoints without one.
    pub points: Vec<usize>,
}

/// A waypoint's place along its route from its tweak path: `N` in a mark id
/// ending `.wp.N`, under any part.
pub fn waypoint_index(path: &str) -> Option<u32> {
    let id = path.rsplit('/').next()?;
    id.rsplit_once(".wp.")?.1.parse().ok()
}

impl Level {
    /// Every route the level's `route:` markers trace, by route id.
    pub fn routes(&self) -> Vec<Route> {
        let mut by_id: BTreeMap<&str, Vec<(Option<u32>, usize)>> = BTreeMap::new();
        for (i, m) in self.markers.iter().enumerate() {
            if let Some((id, _)) = m.route() {
                let n = self
                    .marker_sources
                    .get(i)
                    .and_then(|s| s.path.as_deref())
                    .and_then(waypoint_index);
                by_id.entry(id).or_default().push((n, i));
            }
        }
        by_id
            .into_iter()
            .map(|(id, mut points)| {
                points.sort_by_key(|&(n, i)| (n.is_none(), n, i));
                Route {
                    id: id.to_owned(),
                    points: points.into_iter().map(|(_, i)| i).collect(),
                }
            })
            .collect()
    }
}

const LIMIT: i32 = 1_000_000;
const MAX_CELLS: usize = 1024 * 1024;
/// Triangles a level may draw.
const MAX_TRIANGLES: usize = 800_000;
fn valid(p: Point) -> bool {
    p.iter().all(|v| (-LIMIT..=LIMIT).contains(v))
}

#[derive(Default, Clone, Copy)]
struct Pose {
    at: Point,
    turn: u8,
}
impl Pose {
    fn point(self, p: Point) -> Result<Point, String> {
        if !valid(p) {
            return Err("coordinate out of range".into());
        }
        let [x, y, z] = p;
        let local = match self.turn {
            0 => p,
            1 => [z, y, -x],
            2 => [-x, y, -z],
            _ => [-z, y, x],
        };
        let v = std::array::from_fn(|i| self.at[i] + local[i]);
        if !valid(v) {
            return Err("placement out of range".into());
        }
        Ok(v)
    }
    fn child(self, at: Point, turn: u8) -> Result<Self, String> {
        if turn > 3 {
            return Err("turn must be 0, 1, 2 or 3".into());
        }
        Ok(Self {
            at: self.point(at)?,
            turn: (turn + self.turn) % 4,
        })
    }
    fn point_f64(self, p: [f64; 3]) -> Result<[f64; 3], String> {
        let limit = LIMIT as f64;
        if !p
            .iter()
            .all(|v| v.is_finite() && (-limit..=limit).contains(v))
        {
            return Err("coordinate out of range".into());
        }
        let [x, y, z] = p;
        let local = match self.turn {
            0 => p,
            1 => [z, y, -x],
            2 => [-x, y, -z],
            _ => [-z, y, x],
        };
        let v = std::array::from_fn(|i| self.at[i] as f64 + local[i]);
        if !v
            .iter()
            .all(|c| c.is_finite() && (-limit..=limit).contains(c))
        {
            return Err("placement out of range".into());
        }
        Ok(v)
    }
}
struct Builder<'a> {
    plan: &'a Plan,
    slots: BTreeMap<&'a str, u16>,
    // Definition names identify tweak targets, placement IDs identify instances.
    stack: Vec<(&'a str, Option<&'a str>)>,
    instances: Option<&'a mut index::Instances>,
    cells: Cells,
    cell_count: usize,
    /// The cells outlines fill only in part, with the exact part.
    pieces: outline::Pieces,
    /// Every outline's edges, to measure along the walls they make.
    lines: outline::Lines,
    /// Smooth skins from `add_sections` and `cut_sections` steps.
    skins: sections::Skins,
    /// Uneven ground remainders from `add_ground` steps.
    grounds: ground::Grounds,
    /// Profile cuts collected in plan order and applied after `mesh::compile`.
    profile_cuts: Vec<profile::ProfileCut>,
    markers: Vec<Marker>,
    marker_sources: Vec<MarkerSource>,
    /// The placement being expanded, a number of its own for each, and how many there were.
    scope: usize,
    scopes: usize,
    /// The marks with an id, by their placement, and those that ride: index, placement, carrier.
    named: HashMap<(usize, &'a str), usize>,
    riding: Vec<(usize, usize, &'a str)>,
    work: usize,
    steps: usize,
}
impl Plan {
    /// Whether surfaces with height pictures use parallax occlusion mapping
    /// (default on).
    pub fn parallax(&self) -> bool {
        self.parallax.unwrap_or(true)
    }
    /// The plan with only this one step, to build or measure a single part.
    /// Connections, `entry:`, `exit:` and `link:` marks and ambient are left
    /// out, since other parts and rooms are elsewhere.
    pub fn alone(&self, step: &Step) -> Plan {
        let keep = |s: &Step| !matches!(s, Step::Mark { kind, .. } if Way::ALL.iter().any(|(_, p)| kind.starts_with(p)));
        Plan {
            parts: self
                .parts
                .iter()
                .map(|(k, steps)| {
                    (
                        k.clone(),
                        steps.iter().filter(|s| keep(s)).cloned().collect(),
                    )
                })
                .collect(),
            steps: std::iter::once(step)
                .filter(|s| keep(s))
                .cloned()
                .map(|mut s| {
                    // Its carrier is not here either.
                    if let Step::Mark { rides, .. } = &mut s { *rides = None; }
                    s
                })
                .collect(),
            terrain: None,
            environment: None,
            connections: Default::default(),
            ambient: None,
            handles: Default::default(),
            ..self.clone()
        }
    }
    fn surface_paths(&self) -> impl Iterator<Item = (&str, &str, &str)> {
        let maps = self.surfaces.iter().flat_map(|(name, s)| {
            std::iter::once(&s.albedo)
                .chain(&s.normal)
                .chain(&s.orm)
                .chain(&s.height)
                .map(move |file| ("surface", name.as_str(), file.as_str()))
        });
        maps.chain(self.cracks.iter().flat_map(|(name, s)| {
            s.pictures()
                .into_iter()
                .flatten()
                .map(move |file| ("crack", name.as_str(), file))
        }))
    }

    /// Every image the surfaces name, relative to the directory holding the
    /// plan, checked to exist.
    pub fn surface_files(&self, dir: &std::path::Path) -> Result<(), String> {
        for (kind, name, file) in self.surface_paths() {
            let path = dir.join(file);
            if !path.is_file() {
                return Err(format!("{kind} {name}: no file at {}", path.display()));
            }
        }
        Ok(())
    }

    fn model_paths(&self) -> impl Iterator<Item = (&String, &String)> {
        self.models.iter().flat_map(|(id, m)| {
            std::iter::once(&m.path)
                .chain(m.lod.iter().map(|l| &l.path))
                .map(move |path| (id, path))
        })
    }

    /// Each model's file, relative to the directory holding the plan, checked
    /// to exist.
    pub fn model_files(
        &self,
        dir: &std::path::Path,
    ) -> Result<Vec<(String, std::path::PathBuf)>, String> {
        self.model_paths()
            .map(|(id, file)| {
                let path = dir.join(file);
                if path.is_file() {
                    Ok((id.clone(), path))
                } else {
                    Err(format!("model {id}: no file at {}", path.display()))
                }
            })
            .collect()
    }
    fn effect_paths(&self) -> impl Iterator<Item = (&String, &String)> {
        self.effects
            .iter()
            .filter(|(_, fx)| fx.is_recipe())
            .map(|(id, fx)| (id, &fx.effect))
    }

    /// Each recipe JSON file named by `effects`, relative to the directory
    /// holding the plan, checked to exist.
    pub fn effect_files(
        &self,
        dir: &std::path::Path,
    ) -> Result<Vec<(String, std::path::PathBuf)>, String> {
        let mut out = vec![];
        for (id, file) in self.effect_paths() {
            let path = dir.join(file);
            if path.is_file() {
                out.push((id.clone(), path));
            } else {
                return Err(format!("effect {id}: no file at {}", path.display()));
            }
        }
        Ok(out)
    }
}

impl Plan {
    /// Validations shared by full builds and standalone per-part solid builds
    /// (everything except `ambient`, `handles` and `connections`).
    fn validate_common(&self, allow_duplicates: bool) -> Result<(), String> {
        if self.version != 1 || !(0.001..=1000.).contains(&self.unit) {
            return Err("expected level version 1 and unit in 0.001..=1000 metres".into());
        }
        self.validate_terrain()?;
        self.validate_cracks()?;
        for (name, surface) in &self.surfaces {
            self.validate_surface(name, surface)?;
        }
        for (id, fx) in &self.effects {
            if id.trim().is_empty() {
                return Err("an effect needs an id".into());
            }
            if let Some(fault) = fx.fault() {
                return Err(format!("effect {id}: {fault}"));
            }
        }
        for (id, model) in &self.models {
            self.validate_model(id, model)?;
        }
        for (id, light) in &self.lights {
            if id.trim().is_empty() {
                return Err("a light needs an id".into());
            }
            if let Some(fault) = light.fault() {
                return Err(format!("light {id}: {fault}"));
            }
            if let Some(fx) = &light.effect
                && !self.effects.contains_key(fx)
            {
                return Err(format!(
                    "light {id}: no effect {fx:?} in the plan's effects"
                ));
            }
        }
        if let Some(lantern) = &self.lantern
            && let Some(fault) = lantern.fault()
        {
            return Err(format!("lantern: {fault}"));
        }
        self.check_step_ids(allow_duplicates)?;
        if let Some(regen) = &self.regenerate
            && (regen.command.is_empty() || regen.command[0].trim().is_empty())
        {
            return Err("regenerate: command must not be empty".into());
        }
        if self.palette.is_empty()
            || self.palette.len() > 4096
            || self
                .palette
                .iter()
                .any(|(k, c)| k.trim().is_empty() || c.iter().any(|v| !(0.0..=1.0).contains(v)))
        {
            return Err("expected 1..4096 named linear RGB colours in 0..=1".into());
        }
        Ok(())
    }

    fn validate_surface(&self, name: &str, s: &Surface) -> Result<(), String> {
        // A surface only a layer takes its pictures from needs no palette entry.
        let coat = |name: &str| {
            self.surfaces
                .values()
                .flat_map(|s| &s.layers)
                .filter_map(Layer::coat)
                .any(|l| l.surface.as_deref() == Some(name))
        };
        if (!self.palette.contains_key(name) && !coat(name))
                || s.albedo.trim().is_empty()
                || !(s.size.is_finite() && s.size > 0.)
                || s.tint
                    .is_some_and(|t| !t.iter().all(|c| c.is_finite() && *c >= 0.))
        {
            return Err(format!(
                "surface {name:?}: name a palette entry and give an albedo, a size above 0 and a tint of 0 or more"
            ));
        }
        if s.height.as_ref().is_some_and(|h| h.trim().is_empty()) {
            return Err(format!("surface {name:?}: height path must not be empty"));
        }
        if let Some(depth) = s.depth
            && !(depth.is_finite() && (0.0..=0.15).contains(&depth))
        {
            return Err(format!(
                "surface {name:?}: depth must be from 0 to 0.15 metres"
            ));
        }
        if let Some(fault) = s.vary.as_ref().and_then(Vary::fault) {
            return Err(format!("surface {name:?}: {fault}"));
        }
        if let Some(water) = &s.water {
            if !s.layers.is_empty() {
                return Err(format!(
                    "surface {name:?}: water: cannot be combined with layers"
                ));
            }
            if let Some(fault) = water.fault() {
                return Err(format!("surface {name:?}: {fault}"));
            }
        }
        if s.layers.iter().filter_map(Layer::coat).count() > 2 {
            return Err(format!("surface {name:?}: at most two layers"));
        }
        if s.layers
            .iter()
            .filter_map(Layer::coat)
            .filter(|l| l.surface.is_some())
            .count()
            > 1
        {
            return Err(format!(
                "surface {name:?}: only one layer may take another surface's pictures"
            ));
        }
        for layer in &s.layers {
            let layer = match layer {
                Layer::Coat(c) => c,
                Layer::Cracks(c) => {
                    c.validate(self)
                        .map_err(|e| format!("surface {name:?}: {e}"))?;
                    continue;
                }
            };
            if let Some(fault) = layer.fault() {
                return Err(format!("surface {name:?}: {fault}"));
            }
            if let Some(other) = &layer.surface
                && (other == name || !self.surfaces.contains_key(other))
            {
                return Err(format!(
                    "surface {name:?}: layer surface {other:?} must be another key of surfaces"
                ));
            }
        }
        Ok(())
    }

    fn validate_model(&self, id: &str, model: &ModelFile) -> Result<(), String> {
        if id.trim().is_empty() || model.path.trim().is_empty()
            || model.clip.as_ref().is_some_and(|c| c.trim().is_empty())
        {
            return Err(format!("model {id:?}: give an id, a path and a clip name if any"));
        }
        if model.draw.is_some_and(|d| !d.is_finite() || d <= 0.) {
            return Err(format!(
                "model {id}: draw must be a positive distance in metres"
            ));
        }
        if let Some(fault) = model.motion.as_ref().and_then(Motion::fault) {
            return Err(format!("model {id}: {fault}"));
        }
        if let Some(heat) = &model.heat {
            heat.check().map_err(|e| format!("model {id}: heat: {e}"))?;
        }
        let mut nearest = 0.;
        for lod in &model.lod {
            if lod.path.trim().is_empty() {
                return Err(format!("model {id}: every lod needs a path"));
            }
            if !(lod.from.is_finite() && lod.from > nearest) {
                return Err(format!(
                    "model {id}: lod distances must be above 0 and rise, nearest first"
                ));
            }
            nearest = lod.from;
        }
        if model.lod.len() > 4 {
            return Err(format!("model {id}: at most 4 lod versions"));
        }
        if model.surface.is_some() && model.relief.is_some() {
            return Err(format!("model {id}: cannot give both surface and relief"));
        }
        if let Some(strength) = model.relief_strength {
            if model.relief.is_none() {
                return Err(format!("model {id}: relief_strength requires relief"));
            }
            if !(strength.is_finite() && (0.0..=1.0).contains(&strength)) {
                return Err(format!("model {id}: relief_strength must be from 0 to 1"));
            }
        }
        if model.own_light.is_some_and(|share| !(0.0..=1.0).contains(&share)) {
            return Err(format!("model {id}: own_light must be from 0 to 1"));
        }
        if let Some(surf_name) = &model.surface {
            if surf_name.trim().is_empty() {
                return Err(format!("model {id}: surface name must not be empty"));
            }
            if !self.surfaces.contains_key(surf_name) {
                return Err(format!(
                    "model {id}: no surface {surf_name:?} in the plan's surfaces"
                ));
            }
        }
        if let Some(surf_name) = &model.relief {
            if surf_name.trim().is_empty() {
                return Err(format!("model {id}: relief name must not be empty"));
            }
            let Some(surf) = self.surfaces.get(surf_name) else {
                return Err(format!(
                    "model {id}: no surface {surf_name:?} in the plan's surfaces"
                ));
            };
            if surf.water.is_some() {
                return Err(format!(
                    "model {id}: relief {surf_name:?} is water, which has no relief to lay on a model"
                ));
            }
        }
        for (i, light) in model.lights.iter().enumerate() {
            if let Some(fault) = light.fault() {
                return Err(format!("model {id}: light {i}: {fault}"));
            }
            if let Some(fx) = &light.effect
                && !self.effects.contains_key(fx)
            {
                return Err(format!(
                    "model {id}: light {i}: no effect {fx:?} in the plan's effects"
                ));
            }
        }
        Ok(())
    }

    /// Build only collision boxes and non-way markers for a single top-level
    /// step, matching `plan.alone(step).build()` without cloning the plan or
    /// compiling meshes.
    pub(super) fn build_step_solids(
        &self,
        step: &Step,
        slots: &BTreeMap<&str, u16>,
    ) -> Result<(Vec<Collider>, Vec<Marker>), String> {
        let mut b = Builder {
            plan: self,
            slots: slots.clone(),
            stack: vec![],
            instances: None,
            cells: Cells::new(),
            cell_count: 0,
            pieces: Default::default(),
            lines: Default::default(),
            skins: Default::default(),
            grounds: Default::default(),
            profile_cuts: vec![],
            markers: vec![],
            marker_sources: vec![],
            scope: 0,
            scopes: 0,
            named: HashMap::new(),
            riding: vec![],
            work: 8_000_000,
            steps: 100_000,
        };
        b.apply(std::slice::from_ref(step), Pose::default())?;
        if b.cell_count == 0 {
            return Err("empty level".into());
        }
        let surviving = b.grounds.filter(&b.cells);
        let (mut solids, _) = mesh::compile_solids(b.cells, &b.pieces, &surviving, self.unit);
        if !b.profile_cuts.is_empty() {
            profile::clip_all_solids(&mut solids, &b.profile_cuts, self.unit);
        }
        b.markers.retain(|m| m.way().is_none());
        Ok((solids, b.markers))
    }

    /// For the ground and material planes beside the plan, use [Self::build_in].
    pub fn build(&self) -> Result<Level, String> {
        let b = self.resolve(None)?;
        self.compile(b)
    }

    fn resolve<'a>(
        &'a self,
        instances: Option<&'a mut index::Instances>,
    ) -> Result<Builder<'a>, String> {
        self.resolve_for(instances, false)
    }

    fn resolve_for<'a>(
        &'a self,
        instances: Option<&'a mut index::Instances>,
        allow_missing_art: bool,
    ) -> Result<Builder<'a>, String> {
        self.validate_common(instances.is_some())?;
        if let Some(a) = &self.ambient {
            let air_fault = |c: &[f32; 3], strength: f32, fog: &Option<Fog>| {
                let ok = |v: &[f32; 3]| v.iter().all(|x| x.is_finite() && *x >= 0.);
                if !(ok(c) && strength.is_finite() && strength >= 0.) {
                    Some("colour and strength must be numbers of 0 or more")
                } else if fog.as_ref().is_some_and(|f| {
                    !(ok(&f.colour) && f.density.is_finite() && (0.0..=10.).contains(&f.density))
                }) {
                    Some("fog needs a colour of 0 or more and a density from 0 to 10 per metre")
                } else {
                    None
                }
            };
            if let Some(fault) = air_fault(&a.colour, a.strength, &a.fog) {
                return Err(format!("ambient: {fault}"));
            }
            if !a.rooms.is_empty() {
                let known = self.room_names();
                let mut seen = HashSet::new();
                for entry in &a.rooms {
                    if entry.rooms.is_empty() {
                        return Err("ambient: a room air entry needs at least one room".into());
                    }
                    for name in &entry.rooms {
                        if !known.contains(name.as_str()) {
                            return Err(format!("ambient: no room {name}"));
                        }
                        if !seen.insert(name.as_str()) {
                            return Err(format!("ambient: room {name} has two airs"));
                        }
                    }
                    if let Some(fault) = air_fault(&entry.colour, entry.strength, &entry.fog) {
                        return Err(format!(
                            "ambient: rooms {}: {fault}",
                            entry.rooms.join(", ")
                        ));
                    }
                }
            }
        }
        if !self.handles.is_empty() {
            let known = self.room_names();
            for (name, handle) in &self.handles {
                if name.trim().is_empty() {
                    return Err("a handle needs a name".into());
                }
                if handle.label.trim().is_empty() {
                    return Err(format!("handle {name}: label must not be empty"));
                }
                if !handle.value.is_finite() {
                    return Err(format!("handle {name}: value must be finite"));
                }
                if !handle.value.matches_kind(handle.kind) {
                    return Err(format!("handle {name}: value does not match kind"));
                }
                for room in &handle.rooms {
                    if !known.contains(room.as_str()) {
                        return Err(format!("handle {name}: no room {room}"));
                    }
                }
            }
        }
        let mut b = Builder {
            plan: self,
            slots: self
                .palette
                .keys()
                .enumerate()
                .map(|(i, k)| (k.as_str(), i as u16))
                .collect(),
            stack: vec![],
            instances,
            cells: Cells::new(),
            cell_count: 0,
            pieces: Default::default(),
            lines: Default::default(),
            skins: Default::default(),
            grounds: Default::default(),
            profile_cuts: vec![],
            markers: vec![],
            marker_sources: vec![],
            scope: 0,
            scopes: 0,
            named: HashMap::new(),
            riding: vec![],
            work: 8_000_000,
            steps: 100_000,
        };
        b.apply(&self.steps, Pose::default())?;
        b.mount(allow_missing_art)?;
        if b.instances.is_none() && b.cell_count == 0 && self.terrain.is_none() {
            return Err("empty level".into());
        }
        self.check_connections(&b.markers)?;
        Ok(b)
    }

    fn compile(&self, b: Builder<'_>) -> Result<Level, String> {
        self.compile_with_walls(b, None)
    }

    /// Build a packaged block level and keep the solid cores of its walls.
    /// No sampled outline cells, model bounds or uneven ground.
    pub fn build_enclosed(&self) -> Result<(Level, Vec<Collider>), String> {
        if self.terrain.is_some() {
            return Err("terrain requires build_scene".into());
        }
        let mut walls = Vec::new();
        let level = self.compile_with_walls(self.resolve_for(None, true)?, Some(&mut walls))?;
        Ok((level, walls))
    }

    fn compile_with_walls(&self, b: Builder<'_>, walls: Option<&mut Vec<Collider>>) -> Result<Level, String> {
        let colors: Vec<[f32; 3]> = self.palette.values().copied().collect();
        let (mut level, full) = mesh::compile(
            b.cells,
            b.cell_count,
            &b.pieces,
            &b.lines,
            &b.skins,
            &b.grounds,
            self.unit,
            &colors,
            b.markers,
            b.marker_sources,
        )?;
        if let Some(walls) = walls {
            walls.extend_from_slice(&level.solids[..full]);
            // A loft's smooth surface need not follow its mid-layer collision polygon.
            if !b.skins.is_empty() {
                b.skins.exclude_bands(walls, self.unit);
            }
            profile::clip_walls(walls, &b.profile_cuts, self.unit);
        }
        if !b.profile_cuts.is_empty() {
            profile::apply(&mut level, &b.profile_cuts, self.unit, &colors)?;
        }
        for crack in level.cracks() {
            for &i in &crack.points[1..] {
                let point = &level.markers[i];
                if point.crack() != Some(&crack.style) || point.width.is_some() {
                    return Err(format!(
                        "crack {}: use one style and give width only on the first point",
                        crack.id
                    ));
                }
            }
        }
        Ok(level)
    }
    /// Check step ids across every part and the top-level steps.
    fn check_step_ids(&self, allow_duplicates: bool) -> Result<(), String> {
        let check_list = |scope: &str, steps: &[Step]| -> Result<(), String> {
            let mut seen = HashSet::new();
            for step in steps {
                let Some(id) = step.id() else { continue };
                if id.is_empty() || id.len() > 64 {
                    return Err(format!("{scope}: id {id:?} must be 1 to 64 characters"));
                }
                if !id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
                {
                    return Err(format!(
                        "{scope}: id {id:?} may hold only letters, digits, _ - and ."
                    ));
                }
                if !allow_duplicates && !seen.insert(id) {
                    return Err(format!("{scope}: two steps with id {id}"));
                }
            }
            Ok(())
        };
        for (part, steps) in &self.parts {
            check_list(&format!("part {part}"), steps)?;
        }
        check_list("steps", &self.steps)
    }
    /// Top-level placed rooms a handle draws over: its `rooms` list if
    /// non-empty, else the part of `name` before its first `.` if that is a room.
    pub fn handle_rooms<'a>(&'a self, name: &'a str) -> Vec<&'a str> {
        let Some(handle) = self.handles.get(name) else {
            return vec![];
        };
        if !handle.rooms.is_empty() {
            return handle.rooms.iter().map(String::as_str).collect();
        }
        let prefix = name.split('.').next().unwrap_or(name);
        if self.room_names().contains(prefix) {
            vec![prefix]
        } else {
            vec![]
        }
    }
    /// Links have two ends. A local terrain transfer pairs one exit with one entry.
    fn check_connections(&self, markers: &[Marker]) -> Result<(), String> {
        let mut ends = BTreeMap::<&str, (Way, usize)>::new();
        let mut paired = std::collections::BTreeSet::new();
        for m in markers {
            let Some((way, id)) = m.way() else { continue };
            if !self.connections.contains_key(id) {
                return Err(format!(
                    "marker {}: no connection {id:?} in the plan's connections",
                    m.kind
                ));
            }
            let end = ends.entry(id).or_insert((way, 0));
            if self.terrain.is_some()
                && end.0 != way
                && end.1 == 1
                && end.0 != Way::Link
                && way != Way::Link
                && self.connections[id].leads_to.is_none()
            {
                paired.insert(id);
            } else if paired.contains(id) || end.0 != way {
                return Err(format!(
                    "connection {id}: its marks are of more than one kind"
                ));
            }
            end.1 += 1;
        }
        for id in self.connections.keys() {
            match ends.get(id.as_str()) {
                None => {
                    return Err(format!(
                        "connection {id}: no entry:, exit: or link: mark has it"
                    ));
                }
                Some((Way::Link, n)) if *n != 2 => {
                    return Err(format!(
                        "connection {id}: a link needs two marks, it has {n}"
                    ));
                }
                Some((Way::Link, _))
                    if self.connections[id].one_way && self.connections[id].leads_to.is_none() =>
                {
                    return Err(format!("connection {id}: a one-way link needs leads_to"));
                }
                _ => {}
            }
        }
        Ok(())
    }
    /// Whether `name` holds a `room` mark, directly or in a nested `place` step.
    fn part_has_room<'a>(&'a self, name: &'a str, stack: &mut Vec<&'a str>) -> bool {
        if stack.contains(&name) || stack.len() >= 32 {
            return false;
        }
        let Some(steps) = self.parts.get(name) else {
            return false;
        };
        stack.push(name);
        let found = steps.iter().any(|step| match step {
            Step::Mark { kind, .. } => kind == "room",
            Step::Place { part, .. } => self.part_has_room(part, stack),
            _ => false,
        });
        stack.pop();
        found
    }
    /// Names of top-level `place` steps whose part holds a `room` mark.
    fn room_names(&self) -> HashSet<&str> {
        let mut stack = vec![];
        self.steps
            .iter()
            .filter_map(|step| match step {
                Step::Place { part, .. } if self.part_has_room(part, &mut stack) => {
                    Some(part.as_str())
                }
                _ => None,
            })
            .collect()
    }
}

impl<'a> Builder<'a> {
    fn part(&mut self, name: &'a str, instance: Option<&'a str>, pose: Pose) -> Result<(), String> {
        if self.stack.iter().any(|&(part, _)| part == name) || self.stack.len() >= 32 {
            return Err(format!("cyclic or too deeply nested part {name}"));
        }
        let ops = self
            .plan
            .parts
            .get(name)
            .ok_or_else(|| format!("unknown part {name}"))?;
        self.stack.push((name, instance));
        let result = self
            .apply(ops, pose)
            .map_err(|e| format!("part {name}: {e}"));
        self.stack.pop();
        result
    }
    fn charge(&mut self, n: usize) -> Result<(), String> {
        self.work = self
            .work
            .checked_sub(n)
            .ok_or("level work budget exceeded")?;
        Ok(())
    }
    /// Find what every riding mark rides on.
    fn mount(&mut self, allow_missing_art: bool) -> Result<(), String> {
        for &(rider, scope, carrier) in &self.riding {
            let say = |why: String| {
                let id = self.marker_sources[rider].path.as_deref();
                format!("marker {}: {why}", id.unwrap_or(&self.markers[rider].kind))
            };
            let (id, node) = carrier.split_once('/').map_or((carrier, None), |(id, node)| (id, Some(node.to_owned())));
            let on = self.named.get(&(scope, id)).copied();
            let fault = match on {
                None => say(format!("rides on {id:?}, and no mark beside it has that id")),
                Some(on) if self.markers[on].model().is_none() =>
                    say(format!("rides on {id:?}, which places no model")),
                Some(on) => {
                    self.markers[rider].rides = Some(Rides { on, node });
                    continue;
                }
            };
            if !allow_missing_art { return Err(fault); }
            eprintln!("{fault}. Ride left out");
        }
        for &(rider, ..) in &self.riding {
            let mut at = rider;
            for deep in 0.. {
                let Some(rides) = &self.markers[at].rides else { break };
                at = rides.on;
                let id = self.marker_sources[rider].path.as_deref().unwrap_or(&self.markers[rider].kind);
                let fault = if at == rider {
                    format!("marker {id}: rides on itself, by what it rides on")
                } else if deep == RIDES_DEEP {
                    format!("marker {id}: rides on more than {RIDES_DEEP} marks one above the other")
                } else {
                    continue;
                };
                if !allow_missing_art { return Err(fault); }
                eprintln!("{fault}. Ride left out");
                self.markers[rider].rides = None;
                break;
            }
        }
        Ok(())
    }
    fn apply(&mut self, ops: &'a [Step], pose: Pose) -> Result<(), String> {
        let outer = self.scope;
        self.scope = self.scopes;
        self.scopes += 1;
        let done = self.apply_steps(ops, pose);
        self.scope = outer;
        done
    }
    fn apply_steps(&mut self, ops: &'a [Step], pose: Pose) -> Result<(), String> {
        for (index, op) in ops.iter().enumerate() {
            self.steps = self
                .steps
                .checked_sub(1)
                .ok_or("level step limit exceeded")?;
            self.step(op, pose)
                .map_err(|e| format!("step {index}: {e}"))?;
        }
        Ok(())
    }
    fn step(&mut self, op: &'a Step, pose: Pose) -> Result<(), String> {
        if let Some(instances) = &mut self.instances {
            instances.visit(op, self.stack.last().map(|(_, id)| *id));
        }
        match op {
            Step::Place { part, at, turn, id } => {
                self.part(part, id.as_deref(), pose.child(*at, *turn)?)?
            }
            Step::Mark {
                id,
                kind,
                at,
                turn,
                yaw,
                snap,
                width,
                motion,
                heat,
                rides,
            } => {
                if let Some(carrier) = rides {
                    self.riding.push((self.markers.len(), self.scope, carrier.as_str()));
                }
                if let Some(id) = id {
                    self.named.insert((self.scope, id.as_str()), self.markers.len());
                }
                if let Some(heat) = heat {
                    if !kind.starts_with(MODEL) {
                        return Err(format!("marker {kind}: heat is only for models"));
                    }
                    heat.check().map_err(|e| format!("marker {kind}: heat: {e}"))?;
                }
                if let Some(motion) = motion {
                    if !kind.starts_with(MODEL) {
                        return Err(format!("marker {kind}: motion is only for models"));
                    }
                    if let Some(fault) = motion.fault() {
                        return Err(format!("marker {kind}: {fault}"));
                    }
                }
                if let Some(style) = kind.strip_prefix(CRACK) {
                    self.plan.check_crack(style)?;
                    if id.is_none() {
                        return Err(format!("marker {kind}: a crack point needs an id"));
                    }
                    if width.is_some_and(|w| !valid_width(w)) {
                        return Err(format!(
                            "marker {kind}: width must be from 0.02 to 2 metres"
                        ));
                    }
                } else if width.is_some() {
                    return Err(format!("marker {kind}: width is only for cracks"));
                }
                if kind.trim().is_empty() || kind.len() > 256 {
                    return Err("invalid marker name".into());
                }
                if !yaw.is_finite() {
                    return Err(format!("marker {kind}: yaw must be a number of degrees"));
                }
                if *turn > 3 {
                    return Err("turn must be 0, 1, 2 or 3".into());
                }
                if let Some(id) = kind.strip_prefix(MODEL)
                    && !self.plan.models.contains_key(id)
                {
                    return Err(format!(
                        "marker {kind}: no model {id:?} in the plan's models"
                    ));
                }
                if let Some(id) = kind.strip_prefix(LIGHT)
                    && !self.plan.lights.contains_key(id)
                {
                    return Err(format!(
                        "marker {kind}: no light {id:?} in the plan's lights"
                    ));
                }
                if let Some(id) = kind.strip_prefix(EFFECT)
                    && !self.plan.effects.contains_key(id)
                {
                    return Err(format!(
                        "marker {kind}: no effect {id:?} in the plan's effects"
                    ));
                }
                let at = pose.point_f64(*at)?;
                let position = at.map(|v| {
                    let c = v as f32 * self.plan.unit;
                    if c == 0. { 0. } else { c }
                });
                self.markers.push(Marker {
                    kind: kind.clone(),
                    position,
                    turn: (*turn + pose.turn) % 4,
                    yaw: yaw.rem_euclid(360.),
                    snap: *snap,
                    width: *width,
                    motion: *motion,
                    heat: heat.clone(),
                    rides: None,
                });
                let path = id.as_deref().map(|id| match self.stack.last() {
                    Some((part, _)) => format!("{part}/{id}"),
                    None => id.to_owned(),
                });
                let named = id.as_deref().map(|id| match self.stack.last() {
                    Some((part, placed)) => format!("{}/{id}", placed.unwrap_or(part)),
                    None => id.to_owned(),
                });
                self.marker_sources.push(MarkerSource {
                    path,
                    named,
                    at: pose.at,
                    turn: pose.turn,
                    snap: *snap,
                });
            }
            Step::Grid {
                at,
                pitch,
                rows,
                legend,
                ..
            } => {
                let cols = rows.first().map_or(0, |s| s.chars().count());
                if cols == 0
                    || legend.contains_key(&'.')
                    || pitch.iter().any(|n| !(1..=LIMIT).contains(n))
                {
                    return Err("expected nonempty grid, positive pitch and reserved '.'".into());
                }
                let base = pose.child(*at, 0)?;
                for (j, row) in rows.iter().enumerate() {
                    self.charge(row.len())?;
                    if row.chars().count() != cols {
                        return Err(format!("ragged grid row {j}"));
                    }
                    for (i, ch) in row.chars().enumerate() {
                        if ch == '.' {
                            continue;
                        }
                        let tile = legend
                            .get(&ch)
                            .ok_or_else(|| format!("unknown tile {ch} at {i},{j}"))?;
                        let mul = |n: usize, p: i32| {
                            i32::try_from(n)
                                .ok()
                                .and_then(|n| n.checked_mul(p))
                                .ok_or("grid too large")
                        };
                        let pos = [mul(i, pitch[0])?, 0, mul(j, pitch[1])?];
                        self.part(&tile.part, None, base.child(pos, tile.turn)?)
                            .map_err(|e| format!("grid {i},{j}: {e}"))?;
                    }
                }
            }
            Step::Add { min, max, .. }
            | Step::Cut { min, max, .. }
            | Step::Keep { min, max, .. } => {
                if (0..3).any(|i| min[i] >= max[i]) {
                    return Err("box needs increasing corners".into());
                }
                let a = pose.point(*min)?;
                let b = pose.point(*max)?;
                let lo: Point = std::array::from_fn(|i| a[i].min(b[i]));
                let hi: Point = std::array::from_fn(|i| a[i].max(b[i]));
                let within_xz =
                    |p: &[i32; 2]| lo[0] <= p[0] && p[0] < hi[0] && lo[2] <= p[1] && p[1] < hi[2];
                if matches!(op, Step::Keep { .. }) {
                    self.charge(self.cell_count)?;
                    self.cells.retain(|&y, layer| {
                        if lo[1] <= y && y < hi[1] {
                            layer.retain(|p, _| within_xz(p));
                            !layer.is_empty()
                        } else {
                            false
                        }
                    });
                    self.cell_count = self.cells.values().map(HashMap::len).sum();
                    self.pieces.retain(|&y, layer| {
                        if lo[1] <= y && y < hi[1] {
                            layer.retain(|p, _| within_xz(p));
                            !layer.is_empty()
                        } else {
                            false
                        }
                    });
                    return Ok(());
                }
                let slot = if let Step::Add { paint, .. } = op {
                    Some(
                        *self
                            .slots
                            .get(paint.as_str())
                            .ok_or_else(|| format!("unknown paint {paint}"))?,
                    )
                } else {
                    None
                };
                let n = (0..3)
                    .try_fold(1usize, |n, i| n.checked_mul((hi[i] - lo[i]) as usize))
                    .ok_or("box too large")?;
                self.charge(n)?;
                if n > MAX_CELLS && slot.is_some() {
                    return Err("too many occupied cells".into());
                }
                // A box fills or empties its cells whole.
                for y in lo[1]..hi[1] {
                    if let Some(id) = slot {
                        let layer = self.cells.entry(y).or_default();
                        let mut lp = self.pieces.get_mut(&y);
                        for x in lo[0]..hi[0] {
                            for z in lo[2]..hi[2] {
                                if layer.insert([x, z], id).is_none() {
                                    self.cell_count += 1;
                                    if self.cell_count > MAX_CELLS {
                                        return Err("too many occupied cells".into());
                                    }
                                } else if let Some(lp) = lp.as_deref_mut() {
                                    lp.remove(&[x, z]);
                                }
                            }
                        }
                    } else if let Some(layer) = self.cells.get_mut(&y) {
                        let mut lp = self.pieces.get_mut(&y);
                        for x in lo[0]..hi[0] {
                            for z in lo[2]..hi[2] {
                                if layer.remove(&[x, z]).is_some() {
                                    self.cell_count -= 1;
                                    if let Some(lp) = lp.as_deref_mut() {
                                        lp.remove(&[x, z]);
                                    }
                                }
                            }
                        }
                        if layer.is_empty() {
                            self.cells.remove(&y);
                            self.pieces.remove(&y);
                        }
                    }
                }
            }
            Step::AddOutline {
                outline, y, paint, ..
            } => self.outline(outline, *y, Some(paint), pose)?,
            Step::CutOutline { outline, y, .. } => self.outline(outline, *y, None, pose)?,
            Step::AddSections {
                sections,
                outline,
                paint,
                ..
            } => self.sections(sections, outline.as_deref(), Some(paint), pose)?,
            Step::CutSections {
                sections, outline, ..
            } => self.sections(sections, outline.as_deref(), None, pose)?,
            Step::AddGround {
                outline,
                y,
                paint,
                rise,
                ..
            } => self.ground(outline, *y, paint, rise, pose)?,
            Step::CutProfile {
                at,
                yaw,
                through,
                profile,
                paint,
                ..
            } => self.cut_profile(*at, *yaw, *through, profile, paint, pose)?,
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests;
