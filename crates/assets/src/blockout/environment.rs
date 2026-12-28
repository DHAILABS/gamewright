//! Outdoor lighting and air. All positions, including the heights, are world metres.
use super::Plan;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    io::Read,
    path::{Path, PathBuf},
};

mod area;
pub use area::{Area, Change, MAX_AREAS, Motes};

pub const MAX_BANKS: usize = 8;
pub const MAX_HEIGHT_FOG: usize = 2;
pub const MAX_HAZE: usize = 32;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Environment {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sun: Option<Sun>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ambient: Option<Ambient>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sky: Option<Sky>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub haze: Option<Vec<HazeStop>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub haze_open: Option<HazeOpen>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub air: Option<Air>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bounce: Option<Bounce>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub height_fog: Vec<HeightFog>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub banks: Vec<Bank>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grade: Option<Grade>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub occlusion: Option<Occlusion>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub light: Option<Light>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub mist: Vec<Mist>,
    /// Soft cloud shadows that wander over the land.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clouds: Option<Clouds>,
    /// Grass that loses its green far off and in shade.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grass: Option<Grass>,
    /// Extra sky light on people and on what a plan marks with `own_light`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub people: Option<People>,
    /// A factor on the colours of height_fog, banks and mist.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fog: Option<[f32; 3]>,
    /// A factor on the strength of the plan's own lamps in the outdoor view. One
    /// marked `all_hours` does not follow it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lamps: Option<f32>,
    /// Small lights that drift in the air.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub motes: Option<Motes>,
    /// What dawn, dusk and night change. `Environment` itself is the day.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub times: Option<Times>,
    /// Places with light and air of their own, a later one over the earlier.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub areas: Vec<Area>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clouds {
    /// The share of the sun that a cloud takes.
    pub take: f32,
    /// Metres of one patch of cloud.
    pub size: f32,
    /// Metres a second over the land, x and z.
    pub drift: [f32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grass {
    /// Share of its green that grass loses far off.
    pub far: f32,
    /// Share of its green that grass loses in shade.
    pub shade: f32,
    /// Metres from the eye where the loss begins and where it is full.
    pub from: f32,
    pub to: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct People {
    /// How much more sky light falls on them, as a factor of the sky's own.
    pub sky: f32,
    /// A thin edge of sky light on the side away from the eye.
    pub edge: f32,
    /// The share of both that stays where the sun reaches.
    pub in_sun: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Times {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dawn: Option<Hour>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dusk: Option<Hour>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub night: Option<Hour>,
}

/// What one hour changes. What it leaves out is the day's. It never turns the sun.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Hour {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sun: Option<HourSun>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ambient: Option<Ambient>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sky: Option<HourSky>,
    /// The same stops as the day's, at the same distances.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub haze: Option<Vec<HazeStop>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fog: Option<[f32; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub air: Option<Air>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grade: Option<HourGrade>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub people: Option<People>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lamps: Option<f32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct HourSun {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub colour: Option<[f32; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strength: Option<f32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct HourSky {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zenith: Option<[f32; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub horizon: Option<[f32; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paint: Option<[f32; 3]>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct HourGrade {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exposure: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contrast: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saturation: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vignette: Option<f32>,
}

/// How much of each hour shows. The four sum to one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weights {
    pub day: f32,
    pub dawn: f32,
    pub dusk: f32,
    pub night: f32,
}

impl Weights {
    pub const DAY: Self = Self { day: 1., dawn: 0., dusk: 0., night: 0. };

    /// From how dark it is (0 full day, 1 night) and how far the day has turned
    /// to evening (0 the morning's side, 1 the evening's).
    pub fn of(dark: f32, evening: f32) -> Self {
        let dark = dark.clamp(0., 1.);
        let evening = evening.clamp(0., 1.);
        let day = (1. - 2. * dark).max(0.);
        let night = (2. * dark - 1.).max(0.);
        let twilight = (1. - day - night).max(0.);
        Self { day, dawn: twilight * (1. - evening), dusk: twilight * evening, night }
    }

    pub fn as_array(self) -> [f32; 4] {
        [self.day, self.dawn, self.dusk, self.night]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sun {
    pub bearing: f32,
    pub elevation: f32,
    pub colour: [f32; 3],
    pub strength: f32,
}
impl Sun {
    /// Unit vector from the surface towards the key light.
    pub fn direction(self) -> [f32; 3] {
        let (s, c) = self.bearing.to_radians().sin_cos();
        let (y, h) = self.elevation.to_radians().sin_cos();
        [s * h.max(0.), y, -c * h.max(0.)]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ambient {
    pub upper: [f32; 3],
    pub lower: [f32; 3],
    pub strength: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkyKind {
    Open,
    Overcast,
    Vault,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sky {
    pub kind: SkyKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zenith: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub horizon: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panorama: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lens: Option<VaultLens>,
    /// A factor on the painted sky.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paint: Option<[f32; 3]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VaultLens {
    pub strength: f32,
    /// Elevation above the horizon, in degrees.
    pub height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HazeStop {
    pub at: f32,
    pub colour: [f32; 3],
    pub amount: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HazeOpen {
    pub from: f32,
    pub to: f32,
    pub scale: f32,
}

impl HazeOpen {
    pub fn at(self, eye_y: f32) -> f32 {
        let t = ((eye_y - self.from) / (self.to - self.from)).clamp(0., 1.);
        1. + (self.scale - 1.) * t * t * (3. - 2. * t)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Air {
    pub lit: [f32; 3],
    pub shade: [f32; 3],
    pub forward: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bounce {
    pub strength: f32,
    pub sky: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeightFog {
    pub floor: f32,
    pub density: f32,
    pub falloff: f32,
    pub colour: [f32; 3],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bank {
    pub id: String,
    pub centre: [f32; 3],
    pub radii: [f32; 3],
    #[serde(default)]
    pub yaw: f32,
    pub density: f32,
    pub edge: f32,
    pub colour: [f32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Grade {
    /// Stops relative to unit exposure.
    pub exposure: f32,
    pub contrast: f32,
    pub saturation: f32,
    pub vignette: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub curve: Option<[f32; 5]>,
}

impl Default for Grade {
    fn default() -> Self {
        Self {
            exposure: 0.,
            contrast: 1.,
            saturation: 1.,
            vignette: 0.,
            curve: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Occlusion {
    pub radius: f32,
    pub reach: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Light {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub breaks: Option<PathBuf>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shafts: Vec<Shaft>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shaft {
    pub at: [f32; 3],
    pub toward: [f32; 3],
    pub radius: f32,
    pub length: f32,
    pub colour: [f32; 3],
    pub strength: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mist {
    pub line: Vec<[f32; 2]>,
    pub height: f32,
    pub thickness: f32,
    pub width: f32,
    pub density: f32,
    pub colour: [f32; 3],
}

pub(super) fn positive(x: f32) -> bool {
    x.is_finite() && x > 0. && x.recip().is_finite()
}
fn nonnegative(x: f32) -> bool {
    x.is_finite() && x >= 0.
}
fn colour(rgb: [f32; 3]) -> bool {
    rgb.into_iter().all(nonnegative)
}
pub(super) fn powered(rgb: [f32; 3], strength: f32) -> bool {
    colour(rgb) && nonnegative(strength) && colour(rgb.map(|v| v * strength))
}

impl Environment {
    pub(super) fn validate(&self, plan: &Plan) -> Result<(), String> {
        if let Some(a) = self.ambient
            && (!powered(a.upper, a.strength) || !powered(a.lower, a.strength))
        {
            return Err("ambient needs non-negative upper, lower and strength".into());
        }
        if let Some(s) = &self.sky
            && ![s.zenith, s.horizon].into_iter().flatten().all(colour)
        {
            return Err("sky colours must be non-negative".into());
        }
        if let Some(path) = self.sky.as_ref().and_then(|s| s.panorama.as_ref())
            && (path.is_absolute() || path.to_string_lossy().trim().is_empty())
        {
            return Err("sky.panorama requires a non-empty relative path".into());
        }
        if let Some(s) = &self.sky
            && let Some(lens) = s.lens
            && (s.kind != SkyKind::Vault
                || s.panorama.is_none()
                || !(0. ..=1.).contains(&lens.strength)
                || !positive(lens.height)
                || lens.height > 90.)
        {
            return Err("sky.lens requires a vault panorama, strength 0..1 and height in (0,90] degrees".into());
        }
        if let Some(stops) = &self.haze {
            if plan.haze_start.is_some() || plan.haze_full.is_some() || plan.haze_colour.is_some() {
                return Err(
                    "haze cannot be combined with haze_start, haze_full or haze_colour".into(),
                );
            }
            if !(2..=MAX_HAZE).contains(&stops.len()) {
                return Err(format!("haze needs 2 to {MAX_HAZE} stops"));
            }
            let mut prev = -1.;
            for (i, s) in stops.iter().enumerate() {
                if !nonnegative(s.at)
                    || s.at <= prev
                    || !(0. ..=1.).contains(&s.amount)
                    || !colour(s.colour)
                {
                    return Err(format!(
                        "haze[{i}] needs rising non-negative at, non-negative colour and amount in 0..1"
                    ));
                }
                prev = s.at;
            }
        }
        if let Some(h) = self.haze_open
            && (!positive(h.to - h.from) || !h.scale.is_finite() || h.scale < 1.)
        {
            return Err("haze_open needs from < to and scale >= 1".into());
        }
        if let Some(a) = self.air
            && (!colour(a.lit) || !colour(a.shade) || !(0. ..=0.95).contains(&a.forward))
        {
            return Err("air needs non-negative lit and shade and forward in 0..0.95".into());
        }
        if let Some(b) = self.bounce
            && (!(0. ..=2.).contains(&b.strength) || !(0. ..=2.).contains(&b.sky))
        {
            return Err("bounce needs strength and sky in 0..2".into());
        }
        if self.height_fog.len() > MAX_HEIGHT_FOG {
            return Err(format!("at most {MAX_HEIGHT_FOG} height_fog layers"));
        }
        for (i, f) in self.height_fog.iter().enumerate() {
            if !f.floor.is_finite()
                || !positive(f.falloff)
                || !nonnegative(f.density)
                || !colour(f.colour)
            {
                return Err(format!(
                    "height_fog[{i}] needs finite floor, positive falloff and non-negative density and colour"
                ));
            }
        }
        if self.banks.len() > MAX_BANKS {
            return Err(format!("at most {MAX_BANKS} banks"));
        }
        let mut ids = HashSet::new();
        for b in &self.banks {
            if b.id.trim().is_empty() || !ids.insert(&b.id) {
                return Err(format!("empty or duplicate bank id {:?}", b.id));
            }
            if !b.centre.into_iter().all(f32::is_finite)
                || !b.radii.into_iter().all(positive)
                || !b.yaw.is_finite()
                || !nonnegative(b.density)
                || !(0. ..=1.).contains(&b.edge)
                || !colour(b.colour)
            {
                return Err(format!(
                    "bank {:?} needs finite centre and yaw, positive radii, non-negative density and colour and edge in 0..1",
                    b.id
                ));
            }
        }
        if let Some(g) = self.grade
            && (!g.exposure.is_finite()
                || g.exposure > 6.
                || !(0.25..=4.).contains(&g.contrast)
                || !(0. ..=2.).contains(&g.saturation)
                || g.curve
                    .is_some_and(|c| c.iter().any(|v| !(0. ..=1.).contains(v)))
                || !(0. ..=1.).contains(&g.vignette))
        {
            return Err("grade needs exposure <= 6 stops, contrast 0.25..4, saturation 0..2, vignette 0..1 and five curve targets in 0..1".into());
        }
        if let Some(o) = self.occlusion
            && ((o.radius != 0. && !(0.05..=8.).contains(&o.radius))
                || (o.reach != 0. && !(1. ..=4000.).contains(&o.reach)))
        {
            return Err("occlusion needs radius 0.05..8 and reach 1..4000, or 0 to disable".into());
        }
        self.validate_light(plan.terrain.is_some())?;
        self.validate_moving(plan)
    }

    /// Clouds, grass, people, fog, the painted sky and what the hours change.
    fn validate_moving(&self, plan: &Plan) -> Result<(), String> {
        let share = |x: f32| (0. ..=1.).contains(&x);
        if let Some(c) = self.clouds
            && (!share(c.take) || !positive(c.size) || !c.drift.into_iter().all(f32::is_finite))
        {
            return Err("clouds needs take 0..1, positive size and finite drift".into());
        }
        if let Some(g) = self.grass
            && (!share(g.far) || !share(g.shade) || !nonnegative(g.from) || !(g.to > g.from) || !g.to.is_finite())
        {
            return Err("grass needs far and shade 0..1 and from < to".into());
        }
        if let Some(p) = self.people
            && (!nonnegative(p.sky) || !nonnegative(p.edge) || !share(p.in_sun))
        {
            return Err("people needs non-negative sky and edge and in_sun 0..1".into());
        }
        if self.fog.is_some_and(|c| !colour(c)) {
            return Err("fog needs a non-negative colour factor".into());
        }
        if self.lamps.is_some_and(|v| !nonnegative(v)) {
            return Err("lamps needs a non-negative factor".into());
        }
        if self.sky.as_ref().and_then(|s| s.paint).is_some_and(|c| !colour(c)) {
            return Err("sky.paint needs a non-negative colour factor".into());
        }
        if let Some(fault) = self.motes.as_ref().and_then(Motes::fault) {
            return Err(fault.into());
        }
        if self.areas.len() > MAX_AREAS {
            return Err(format!("at most {MAX_AREAS} areas"));
        }
        let mut ids = HashSet::new();
        for area in &self.areas {
            if area.id.trim().is_empty() || !ids.insert(&area.id) {
                return Err(format!("empty or duplicate area id {:?}", area.id));
            }
            area.validate(self, plan).map_err(|e| format!("area {:?}: {e}", area.id))?;
        }
        let Some(times) = &self.times else { return Ok(()) };
        for (name, hour) in [("dawn", &times.dawn), ("dusk", &times.dusk), ("night", &times.night)] {
            let Some(hour) = hour else { continue };
            let by_day = |missing: &str| Err(format!("times.{name}.{missing} needs {missing} by day"));
            if hour.sun.is_some() && self.sun.is_none() { return by_day("sun"); }
            if hour.ambient.is_some() && self.ambient.is_none() { return by_day("ambient"); }
            if hour.sky.is_some() && self.sky.is_none() { return by_day("sky"); }
            if hour.air.is_some() && self.air.is_none() { return by_day("air"); }
            if hour.grade.is_some() && self.grade.is_none() { return by_day("grade"); }
            if hour.people.is_some() && self.people.is_none() { return by_day("people"); }
            if let Some(stops) = &hour.haze {
                let Some(day) = &self.haze else { return by_day("haze") };
                if day.len() != stops.len() || day.iter().zip(stops).any(|(a, b)| a.at != b.at) {
                    return Err(format!("times.{name}.haze needs the same `at` as the day's haze"));
                }
            }
            let mut seen = self.with_hour(hour);
            seen.times = None;
            seen.areas = vec![];
            seen.validate(plan).map_err(|e| format!("times.{name}: {e}"))?;
        }
        Ok(())
    }

    /// The day with what this hour changes.
    fn with_hour(&self, hour: &Hour) -> Self {
        let mut out = self.clone();
        if let (Some(sun), Some(new)) = (out.sun.as_mut(), hour.sun) {
            sun.colour = new.colour.unwrap_or(sun.colour);
            sun.strength = new.strength.unwrap_or(sun.strength);
        }
        out.ambient = hour.ambient.or(out.ambient);
        if let (Some(sky), Some(new)) = (out.sky.as_mut(), hour.sky) {
            sky.zenith = new.zenith.or(sky.zenith);
            sky.horizon = new.horizon.or(sky.horizon);
            sky.paint = new.paint.or(sky.paint);
        }
        if let Some(haze) = &hour.haze { out.haze = Some(haze.clone()); }
        out.fog = hour.fog.or(out.fog);
        out.air = hour.air.or(out.air);
        if let (Some(grade), Some(new)) = (out.grade.as_mut(), hour.grade) {
            grade.exposure = new.exposure.unwrap_or(grade.exposure);
            grade.contrast = new.contrast.unwrap_or(grade.contrast);
            grade.saturation = new.saturation.unwrap_or(grade.saturation);
            grade.vignette = new.vignette.unwrap_or(grade.vignette);
        }
        out.people = hour.people.or(out.people);
        out.lamps = hour.lamps.or(out.lamps);
        out
    }

    /// The light at these weights: every number mixed in a straight line. A sky
    /// colour that neither the day nor the hour names stays unnamed.
    pub fn at(&self, weights: Weights) -> Self {
        let Some(times) = &self.times else { return self.clone() };
        let hours = [&times.dawn, &times.dusk, &times.night].map(|h| {
            h.as_ref().map_or_else(|| self.clone(), |h| self.with_hour(h))
        });
        let seen = [self, &hours[0], &hours[1], &hours[2]];
        let w = weights.as_array();
        let one = |f: &dyn Fn(&Self) -> f32| (0..4).map(|i| w[i] * f(seen[i])).sum::<f32>();
        let three = |f: &dyn Fn(&Self) -> [f32; 3]| std::array::from_fn(|c| one(&|e| f(e)[c]));
        let mut out = self.clone();
        out.times = None;
        if let Some(sun) = out.sun.as_mut() {
            sun.colour = three(&|e| e.sun.map_or(sun.colour, |s| s.colour));
            sun.strength = one(&|e| e.sun.map_or(sun.strength, |s| s.strength));
        }
        if let Some(a) = self.ambient {
            out.ambient = Some(Ambient {
                upper: three(&|e| e.ambient.unwrap_or(a).upper),
                lower: three(&|e| e.ambient.unwrap_or(a).lower),
                strength: one(&|e| e.ambient.unwrap_or(a).strength),
            });
        }
        if let Some(sky) = out.sky.as_mut() {
            let named = |f: fn(&Sky) -> Option<[f32; 3]>, spare: [f32; 3]| {
                seen.iter().all(|e| e.sky.as_ref().and_then(f).is_some())
                    .then(|| three(&|e| e.sky.as_ref().and_then(f).unwrap_or(spare)))
            };
            sky.zenith = named(|s| s.zenith, [0.; 3]).or(sky.zenith);
            sky.horizon = named(|s| s.horizon, [0.; 3]).or(sky.horizon);
            if seen.iter().any(|e| e.sky.as_ref().is_some_and(|s| s.paint.is_some())) {
                sky.paint = Some(three(&|e| e.sky.as_ref().and_then(|s| s.paint).unwrap_or([1.; 3])));
            }
        }
        if let Some(day) = &self.haze {
            out.haze = Some(day.iter().enumerate().map(|(i, stop)| {
                let at = |e: &Self| e.haze.as_ref().and_then(|h| h.get(i)).copied().unwrap_or(*stop);
                HazeStop {
                    at: stop.at,
                    colour: three(&|e| at(e).colour),
                    amount: one(&|e| at(e).amount),
                }
            }).collect());
        }
        if seen.iter().any(|e| e.fog.is_some()) {
            out.fog = Some(three(&|e| e.fog.unwrap_or([1.; 3])));
        }
        if seen.iter().any(|e| e.lamps.is_some()) {
            out.lamps = Some(one(&|e| e.lamps.unwrap_or(1.)));
        }
        if let Some(a) = self.air {
            out.air = Some(Air {
                lit: three(&|e| e.air.unwrap_or(a).lit),
                shade: three(&|e| e.air.unwrap_or(a).shade),
                forward: one(&|e| e.air.unwrap_or(a).forward),
            });
        }
        if let Some(g) = out.grade.as_mut() {
            let day = *g;
            g.exposure = one(&|e| e.grade.unwrap_or(day).exposure);
            g.contrast = one(&|e| e.grade.unwrap_or(day).contrast);
            g.saturation = one(&|e| e.grade.unwrap_or(day).saturation);
            g.vignette = one(&|e| e.grade.unwrap_or(day).vignette);
        }
        if let Some(p) = self.people {
            out.people = Some(People {
                sky: one(&|e| e.people.unwrap_or(p).sky),
                edge: one(&|e| e.people.unwrap_or(p).edge),
                in_sun: one(&|e| e.people.unwrap_or(p).in_sun),
            });
        }
        out
    }

    pub(super) fn paths(&self) -> impl Iterator<Item = &PathBuf> {
        self.sky
            .iter()
            .filter_map(|s| s.panorama.as_ref())
            .chain(self.light.iter().filter_map(|l| l.breaks.as_ref()))
    }

    // Check the header before the viewer allocates texture memory. The viewer
    // decodes the image when preparing the scene.
    pub(super) fn resolve(&self, dir: &Path) -> Result<Self, String> {
        let mut out = self.clone();
        if let Some(path) = out.sky.as_mut().and_then(|s| s.panorama.as_mut()) {
            *path = dir.join(&*path);
            let [w, h] = png_header(path)?;
            if w != 2 * h {
                return Err(format!(
                    "environment.sky.panorama {}: expected 2:1 PNG",
                    path.display()
                ));
            }
        }
        if let Some(path) = out.light.as_mut().and_then(|s| s.breaks.as_mut()) {
            *path = dir.join(&*path);
        }
        Ok(out)
    }
}

fn png_header(path: &Path) -> Result<[usize; 2], String> {
    let mut header = [0; 26];
    std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut header))
        .map_err(|e| format!("environment {}: {e}", path.display()))?;
    let dims = [16, 20].map(|i| u32::from_be_bytes(header[i..i + 4].try_into().unwrap()) as usize);
    if &header[..16] != b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR" || dims.contains(&0) {
        return Err(format!("environment {}: expected PNG", path.display()));
    }
    Ok(dims)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn plan(env: Value) -> Plan {
        serde_json::from_value(json!({
            "version":1,"unit":0.25,"palette":{"peat":[0.1,0.1,0.1]},
            "terrain":{"file":"test.ground","materials":["peat"]},"steps":[],
            "environment": env
        }))
        .unwrap()
    }

    #[test]
    fn environment_reaches_ground_and_roundtrips() {
        let p = plan(json!({
            "sun":{"bearing":90,"elevation":0,"colour":[1,1,1],"strength":2},
            "ambient":{"upper":[1,1,1],"lower":[0,0,0],"strength":1},
            "sky":{"kind":"vault"},
            "haze":[{"at":5,"colour":[0,0,0],"amount":0},{"at":100,"colour":[1,1,1],"amount":1}],
            "haze_open":{"from":10,"to":20,"scale":3},
            "height_fog":[{"floor":-3,"density":0.1,"falloff":2,"colour":[0,1,2]}],
            "banks":[{"id":"loch","centre":[1,0,0],"radii":[1,2,3],"yaw":45,"edge":0,"density":1,"colour":[1,0,0]}],
            "grade":{"exposure":-1,"contrast":1,"saturation":1,"vignette":0.2},
            "occlusion":{"radius":0.6,"reach":0},
            "light":{"shafts":[{"at":[0,1,0],"toward":[0,-1,0],"radius":1,"length":5,"strength":4,"colour":[1,1,1]}]},
            "mist":[{"line":[[0,0],[1,2]],"height":1,"thickness":4,"width":10,"density":0.4,"colour":[1,1,1]}]
        }));
        let bytes = include_bytes!("../../tests/data/ground-sample-v1.ground");
        let t = p
            .build_with_ground(Path::new("."), Some(bytes))
            .unwrap()
            .terrain
            .unwrap();
        assert_eq!(t.distances, [5., 100., 240.]);
        assert_eq!(
            serde_json::from_value::<Plan>(serde_json::to_value(&p).unwrap()).unwrap(),
            p
        );
        assert_eq!(t.environment, p.environment);
        let e = t.environment.as_ref().unwrap();
        let light = t.light.as_ref().unwrap();
        assert!(light.bake);
        assert_eq!(light.sun, e.sun);
        assert_eq!(light.shafts, e.light.as_ref().unwrap().shafts);
        assert_eq!(light.mist, e.mist);
        let sun = e.sun.unwrap();
        assert!((glam::Vec3::from(sun.direction()) - glam::Vec3::X).length() < 1e-6);
        assert_eq!(Sun { bearing: 0., ..sun }.direction(), [0., 0., -1.]);
        assert_eq!(
            Sun {
                elevation: 90.,
                ..sun
            }
            .direction(),
            [0., 1., 0.]
        );
        assert_eq!(
            [0., 15., 30.].map(|h| e.haze_open.unwrap().at(h)),
            [1., 2., 3.]
        );
    }

    #[test]
    fn sunlit_air_bounce_and_grade() {
        let p = plan(json!({
            "air":{"shade":[0.15,0.2,0.3],"lit":[2,1.5,1],"forward":0.95},
            "bounce":{"strength":2,"sky":0},
            "grade":{"curve":[0,0.03,0.2,0.6,1]}
        }));
        let bytes = include_bytes!("../../tests/data/ground-sample-v1.ground");
        let t = p
            .build_with_ground(Path::new("."), Some(bytes))
            .unwrap()
            .terrain
            .unwrap();
        assert!(t.light.as_ref().unwrap().bake);
        assert_eq!(
            t.environment.as_ref().unwrap().grade.unwrap().saturation,
            1.
        );
        assert_eq!(
            serde_json::from_value::<Plan>(serde_json::to_value(&p).unwrap()).unwrap(),
            p
        );
        for env in [
            json!({"grade":{"curve":[0,0.1,0.2,0.6]}}),
            json!({"grade":{"curve":[0,0.1,0.2,0.6,1],"tint":2}}),
            json!({"air":{"shade":[0,0,0],"lit":[1,1,1],"forward":0,"tint":2}}),
            json!({"bounce":{"strength":1,"sky":1,"tint":2}}),
        ] {
            assert!(serde_json::from_value::<Environment>(env).is_err());
        }
    }

    #[test]
    fn vault_lens_is_optional_and_bounded() {
        let mut p = plan(json!({"sky":{"kind":"vault","panorama":"vault.png"}}));
        let mut e = p.environment.take().unwrap();
        assert!(e.sky.as_ref().unwrap().lens.is_none());
        for (strength, height, valid) in [
            (0., 90., true), (0.6, 26., true), (1., 12., true),
            (-0.1, 12., false), (1.1, 12., false), (1., 0., false), (1., 91., false),
        ] {
            e.sky.as_mut().unwrap().lens = Some(VaultLens { strength, height });
            assert_eq!(e.validate(&p).is_ok(), valid);
        }
        let sky = e.sky.as_mut().unwrap();
        sky.lens = Some(VaultLens { strength: 0.6, height: 26. });
        sky.kind = SkyKind::Open;
        assert!(e.validate(&p).is_err());
        e.sky.as_mut().unwrap().kind = SkyKind::Vault;
        e.sky.as_mut().unwrap().panorama = None;
        assert!(e.validate(&p).is_err());
        assert!(serde_json::from_value::<VaultLens>(json!({"strength":1,"height":2,"bad":3})).is_err());
    }

    #[test]
    fn lamps_follow_the_hours() {
        let p = plan(json!({"lamps":0.25,"times":{"dawn":{"lamps":0.75},"dusk":{"lamps":0.75},"night":{"lamps":1}}}));
        let e = p.environment.as_ref().unwrap();
        e.validate(&p).unwrap();
        for (dark, wanted) in [(0., 0.25), (0.25, 0.5), (0.5, 0.75), (0.75, 0.875), (1., 1.)] {
            for evening in [0., 1.] {
                assert_eq!(e.at(Weights::of(dark, evening)).lamps, Some(wanted));
            }
        }
        // Only the night named: the day burns as the plan says. Only the day: it holds all round.
        let night = plan(json!({"times":{"night":{"lamps":0.5}}})).environment.unwrap();
        assert_eq!([0., 1.].map(|d| night.at(Weights::of(d, 0.)).lamps), [Some(1.), Some(0.5)]);
        let day = plan(json!({"lamps":0.5,"times":{"night":{}}})).environment.unwrap();
        assert_eq!(day.at(Weights::of(1., 0.)).lamps, Some(0.5));
        // None named: nothing to multiply by, at any hour, and nothing new in the file.
        let none = plan(json!({"times":{"night":{"fog":[1,1,1]}}})).environment.unwrap();
        assert!([0., 0.3, 1.].iter().all(|&d| none.at(Weights::of(d, 1.)).lamps.is_none()));
        assert!(!serde_json::to_string(&none).unwrap().contains("lamps"));
        for wrong in [json!({"lamps":-1}), json!({"times":{"dusk":{"lamps":-0.1}}})] {
            let p = plan(wrong);
            assert!(p.environment.as_ref().unwrap().validate(&p).unwrap_err().contains("lamps"));
        }
    }

    #[test]
    fn curve_or_shorthand() {
        let mut p = plan(
            json!({"haze":[{"at":0,"colour":[0,0,0],"amount":0},{"at":30,"colour":[1,1,1],"amount":1}]}),
        );
        p.haze_start = Some(0.);
        assert!(p.build().unwrap_err().contains("cannot be combined"));
        p.haze_start = None;
        p.haze_full = Some(220.);
        assert!(p.build().unwrap_err().contains("cannot be combined"));
        p.haze_full = None;
        p.haze_colour = Some([1.; 3]);
        assert!(p.build().unwrap_err().contains("cannot be combined"));
        p.haze_colour = None;
        let h = p.environment.as_mut().unwrap().haze.as_mut().unwrap();
        h[1].at = 0.;
        assert!(p.build().unwrap_err().contains("rising"));
        let h = p.environment.as_mut().unwrap().haze.as_mut().unwrap();
        h[1].at = 12.;
        h[1].amount = 1.1;
        assert!(p.build().unwrap_err().contains("amount"));
        assert!(plan(json!({"haze":[]})).build().is_err());
    }

    #[test]
    fn rejects_faults_and_unknown_fields() {
        let bank = json!({"id":"one","centre":[0,0,0],"radii":[1,2,3],"edge":1,"density":0.1,"colour":[0,0,0]});
        let fog = json!({"floor":0,"density":1,"falloff":1,"colour":[1,1,1]});
        let shaft = json!({"at":[0,1,0],"toward":[0,-1,0],"radius":1,"length":1,"strength":1,"colour":[1,1,1]});
        for (env, key) in [
            (
                json!({"air":{"lit":[1,1,1],"shade":[1,1,1],"forward":0.951}}),
                "air",
            ),
            (
                json!({"air":{"lit":[1,1,1],"shade":[-1,1,1],"forward":0}}),
                "air",
            ),
            (json!({"bounce":{"strength":-1,"sky":1}}), "bounce"),
            (json!({"bounce":{"strength":1,"sky":2.1}}), "bounce"),
            (json!({"grade":{"curve":[0,0.1,0.2,0.6,1.1]}}), "grade"),
            (json!({"grade":{"saturation":2.01}}), "grade"),
            (json!({"banks":[bank,bank]}), "duplicate"),
            (json!({"banks":vec![bank.clone();9]}), "at most"),
            (json!({"height_fog":[fog,fog,fog]}), "at most"),
            (json!({"light":{"shafts":vec![shaft;13]}}), "at most"),
            (
                json!({"sun":{"bearing":370,"elevation":0,"colour":[1,1,1],"strength":1}}),
                "sun",
            ),
            (
                json!({"haze_open":{"from":2,"to":2,"scale":3}}),
                "haze_open",
            ),
            (
                json!({"mist":[{"line":[[0,0],[0,0]],"height":1,"thickness":4,"width":2,"density":1,"colour":[1,1,1]}]}),
                "mist",
            ),
            (json!({"occlusion":{"radius":-1,"reach":80}}), "occlusion"),
            (
                json!({"grade":{"exposure":0,"contrast":1,"saturation":1,"vignette":2}}),
                "grade",
            ),
            (
                json!({"sky":{"kind":"vault","panorama":"/abs.png"}}),
                "relative",
            ),
        ] {
            assert!(plan(env).build().unwrap_err().contains(key));
        }
        for (key, value) in [
            ("edge", json!(1.1)),
            ("radii", json!([1, 0, 1])),
            ("colour", json!([-1, 0, 1])),
            ("density", json!(-1)),
        ] {
            let mut bad = bank.clone();
            bad[key] = value;
            assert!(plan(json!({"banks":[bad]})).build().is_err());
        }
        for env in [
            json!({"unknown":1}),
            json!({"sky":{"kind":"blue"}}),
            json!({"light":{"break":""}}),
        ] {
            assert!(serde_json::from_value::<Environment>(env).is_err());
        }
    }
}
