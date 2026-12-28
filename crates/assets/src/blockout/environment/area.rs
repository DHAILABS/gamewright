//! Places in a zone with light and air of their own. An area names an outline, a
//! range of heights and only what it changes. The zone's own light holds outside.
use super::*;

pub const MAX_AREAS: usize = 32;

/// Small lights that drift in the air round whoever looks.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Motes {
    /// Linear light, may go over 1.
    pub colour: [f32; 3],
    /// How many float in a thousand cubic metres.
    pub number: f32,
    /// Radius in metres. Far ones stay about a pixel wide.
    pub size: f32,
    /// Metres a second: east, up and south.
    #[serde(default)]
    pub drift: [f32; 3],
    /// The heights between which they float. Everywhere if left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<[f32; 2]>,
}

impl Motes {
    pub(super) fn fault(&self) -> Option<&'static str> {
        let speed = glam::Vec3::from(self.drift).length();
        (!colour(self.colour)
            || !(0. ..=500.).contains(&self.number)
            || !(0.001..=0.5).contains(&self.size)
            || !(0. ..=5.).contains(&speed)
            || self.height.is_some_and(|[a, b]| !a.is_finite() || !positive(b - a)))
        .then_some("motes needs non-negative colour, number 0..500, size 0.001..0.5, drift of at most 5 and rising heights")
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Area {
    pub id: String,
    /// Corners in metres, x and z. The last joins the first.
    pub outline: Vec<[f32; 2]>,
    /// Lowest and highest metre, at the feet. Every height if left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<[f32; 2]>,
    /// Metres outside the outline over which its air goes over into what lies there.
    #[serde(default = "border")]
    pub border: f32,
    /// The same above and below its heights.
    #[serde(default = "border_height")]
    pub border_height: f32,
    pub environment: Change,
}

fn border() -> f32 {
    20.
}
fn border_height() -> f32 {
    2.
}

/// What an area changes: the fields of `Environment`, all optional. What it leaves
/// out stays the zone's, or that of an earlier area it lies in. What it names holds
/// at every hour, unless its own `times` say otherwise. The sun never turns.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Change {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sun: Option<HourSun>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ambient: Option<Ambient>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sky: Option<HourSky>,
    /// Its own distances, which need not be the zone's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub haze: Option<Vec<HazeStop>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub haze_open: Option<HazeOpen>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub air: Option<Air>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bounce: Option<Bounce>,
    /// In place of the zone's layers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height_fog: Option<Vec<HeightFog>>,
    /// Beside the zone's banks. One with the id of an earlier bank takes its place.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub banks: Vec<Bank>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grade: Option<HourGrade>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub occlusion: Option<Occlusion>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clouds: Option<Clouds>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grass: Option<Grass>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub people: Option<People>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fog: Option<[f32; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lamps: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub motes: Option<Motes>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub times: Option<Times>,
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl Area {
    /// How much of the area's air holds at `p`: one inside, none beyond its border.
    pub fn weight(&self, p: [f32; 3]) -> f32 {
        let up = self.height.map_or(0., |[low, high]| (low - p[1]).max(p[1] - high).max(0.));
        if up >= self.border_height && up > 0. {
            return 0.;
        }
        let at = glam::vec2(p[0], p[2]);
        let (mut inside, mut nearest) = (false, f32::MAX);
        let mut a = glam::Vec2::from(self.outline[self.outline.len() - 1]);
        for b in self.outline.iter().copied().map(glam::Vec2::from) {
            if (a.y > at.y) != (b.y > at.y) && at.x < a.x + (b.x - a.x) * (at.y - a.y) / (b.y - a.y) {
                inside = !inside;
            }
            let side = b - a;
            let t = ((at - a).dot(side) / side.length_squared().max(1e-6)).clamp(0., 1.);
            nearest = nearest.min(at.distance(a + side * t));
            a = b;
        }
        let away = if inside { 0. } else { nearest };
        if away >= self.border && away > 0. {
            return 0.;
        }
        let share = |d: f32, over: f32| if d > 0. { smooth(1. - d / over) } else { 1. };
        share(away, self.border) * share(up, self.border_height)
    }

    pub(super) fn validate(&self, zone: &Environment, plan: &Plan) -> Result<(), String> {
        if self.outline.len() < 3 || !self.outline.iter().flatten().all(|v| v.is_finite()) {
            return Err("outline needs three finite corners or more".into());
        }
        if self.height.is_some_and(|[a, b]| !a.is_finite() || !positive(b - a)) {
            return Err("height needs a lower and a higher metre".into());
        }
        if !(0. ..=500.).contains(&self.border) || !(0. ..=100.).contains(&self.border_height) {
            return Err("border needs 0..500 and border_height 0..100 metres".into());
        }
        let c = &self.environment;
        c.fits(zone)?;
        // The view takes the nearest banks of all, so an area may have as many as the zone.
        let mut seen = c.over(zone);
        seen.banks = c.banks.clone();
        seen.validate(plan)?;
        for (name, hour) in c.times.iter().flat_map(Times::named) {
            let own = Change::of_hour(hour);
            own.fits(zone).map_err(|e| format!("times.{name}: {e}"))?;
            own.over(&seen).validate(plan).map_err(|e| format!("times.{name}: {e}"))?;
        }
        Ok(())
    }
}

impl Times {
    fn named(&self) -> impl Iterator<Item = (&'static str, &Hour)> {
        [("dawn", &self.dawn), ("dusk", &self.dusk), ("night", &self.night)]
            .into_iter()
            .filter_map(|(name, hour)| Some((name, hour.as_ref()?)))
    }
}

impl Change {
    fn of_hour(h: &Hour) -> Self {
        Self {
            sun: h.sun,
            ambient: h.ambient,
            sky: h.sky,
            haze: h.haze.clone(),
            fog: h.fog,
            air: h.air,
            grade: h.grade,
            people: h.people,
            lamps: h.lamps,
            ..Self::default()
        }
    }

    /// What has no neutral value to come from must be named by the zone, or it would jump.
    fn fits(&self, zone: &Environment) -> Result<(), String> {
        let sky = zone.sky.as_ref();
        for (name, asked, there) in [
            ("sun", self.sun.is_some(), zone.sun.is_some()),
            ("ambient", self.ambient.is_some(), zone.ambient.is_some()),
            ("air", self.air.is_some(), zone.air.is_some()),
            ("haze", self.haze.is_some(), zone.haze.is_some()),
            ("sky", self.sky.is_some(), sky.is_some()),
            ("sky.zenith", self.sky.is_some_and(|s| s.zenith.is_some()), sky.is_some_and(|s| s.zenith.is_some())),
            ("sky.horizon", self.sky.is_some_and(|s| s.horizon.is_some()), sky.is_some_and(|s| s.horizon.is_some())),
        ] {
            if asked && !there {
                return Err(format!("{name} needs {name} in the zone's own environment"));
            }
        }
        Ok(())
    }

    /// `env` with what this changes. The hours and areas of `env` are not carried on.
    pub fn over(&self, env: &Environment) -> Environment {
        let hour = Hour {
            sun: self.sun,
            ambient: self.ambient,
            sky: self.sky,
            haze: self.haze.clone(),
            fog: self.fog,
            air: self.air,
            grade: self.grade,
            people: self.people,
            lamps: self.lamps,
        };
        let mut out = env.clone();
        out.times = None;
        out.areas = vec![];
        if self.grade.is_some() {
            out.grade.get_or_insert_default();
        }
        let mut out = out.with_hour(&hour);
        out.haze_open = self.haze_open.or(out.haze_open);
        out.bounce = self.bounce.or(out.bounce);
        out.occlusion = self.occlusion.or(out.occlusion);
        out.clouds = self.clouds.or(out.clouds);
        out.grass = self.grass.or(out.grass);
        out.motes = self.motes.or(out.motes);
        if let Some(layers) = &self.height_fog {
            out.height_fog = layers.clone();
        }
        for bank in &self.banks {
            match out.banks.iter_mut().find(|b| b.id == bank.id) {
                Some(old) => *old = bank.clone(),
                None => out.banks.push(bank.clone()),
            }
        }
        out
    }
}

/// The hour of some times that is asked for.
type Pick = fn(&Times) -> Option<&Hour>;

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| mix(a[i], b[i], t))
}
/// Both there: mixed by `f`. One missing: `none` makes its neutral value from the other.
fn mixed<T: Copy>(a: Option<T>, b: Option<T>, none: impl Fn(T) -> T, f: impl Fn(T, T) -> T) -> Option<T> {
    match (a, b) {
        (None, None) => None,
        (Some(a), None) => Some(f(a, none(a))),
        (None, Some(b)) => Some(f(none(b), b)),
        (Some(a), Some(b)) => Some(f(a, b)),
    }
}

/// Haze at a distance, as the shader reads it.
fn haze_at(stops: &[HazeStop], at: f32) -> HazeStop {
    let i = stops.partition_point(|s| s.at < at);
    let (Some(b), Some(a)) = (stops.get(i), i.checked_sub(1).map(|i| stops[i])) else {
        return HazeStop { at, ..stops[i.min(stops.len() - 1)] };
    };
    let t = (at - a.at) / (b.at - a.at);
    HazeStop { at, colour: mix3(a.colour, b.colour, t), amount: mix(a.amount, b.amount, t) }
}

fn mix_haze(a: &[HazeStop], b: &[HazeStop], t: f32) -> Vec<HazeStop> {
    let mut at: Vec<f32> = a.iter().chain(b).map(|s| s.at).collect();
    at.sort_by(f32::total_cmp);
    at.dedup();
    while at.len() > MAX_HAZE {
        let close = (1..at.len() - 1).min_by(|&i, &j| (at[i + 1] - at[i - 1]).total_cmp(&(at[j + 1] - at[j - 1])));
        at.remove(close.unwrap_or(1));
    }
    at.into_iter()
        .map(|d| {
            let (a, b) = (haze_at(a, d), haze_at(b, d));
            HazeStop { at: d, colour: mix3(a.colour, b.colour, t), amount: mix(a.amount, b.amount, t) }
        })
        .collect()
}

impl Environment {
    /// `t` of the way from this light to `to`, every number in a straight line. The two
    /// come from one zone, so what cannot be mixed (the kind of sky, its picture) is alike.
    fn toward(&self, to: &Self, t: f32) -> Self {
        if t <= 0. {
            return self.clone();
        }
        if t >= 1. {
            return to.clone();
        }
        let m = |a: f32, b: f32| mix(a, b, t);
        let m3 = |a: [f32; 3], b: [f32; 3]| mix3(a, b, t);
        let mut out = to.clone();
        out.sun = mixed(self.sun, to.sun, |s| s, |a, b| Sun { colour: m3(a.colour, b.colour), strength: m(a.strength, b.strength), ..b });
        out.ambient = mixed(self.ambient, to.ambient, |s| s, |a, b| Ambient {
            upper: m3(a.upper, b.upper),
            lower: m3(a.lower, b.lower),
            strength: m(a.strength, b.strength),
        });
        if let (Some(a), Some(b)) = (&self.sky, out.sky.as_mut()) {
            b.zenith = mixed(a.zenith, b.zenith, |c| c, m3);
            b.horizon = mixed(a.horizon, b.horizon, |c| c, m3);
            b.paint = mixed(a.paint, b.paint, |_| [1.; 3], m3);
        }
        if let (Some(a), Some(b)) = (&self.haze, &to.haze) && a != b {
            out.haze = Some(mix_haze(a, b, t));
        }
        out.haze_open = mixed(self.haze_open, to.haze_open, |h| HazeOpen { scale: 1., ..h }, |a, b| HazeOpen {
            from: m(a.from, b.from),
            to: m(a.to, b.to),
            scale: m(a.scale, b.scale),
        });
        out.air = mixed(self.air, to.air, |a| a, |a, b| Air { lit: m3(a.lit, b.lit), shade: m3(a.shade, b.shade), forward: m(a.forward, b.forward) });
        out.bounce = mixed(self.bounce, to.bounce, |_| Bounce { strength: 0., sky: 0. }, |a, b| Bounce {
            strength: m(a.strength, b.strength),
            sky: m(a.sky, b.sky),
        });
        let layer = |a: HeightFog, b: HeightFog| HeightFog {
            floor: m(a.floor, b.floor),
            density: m(a.density, b.density),
            falloff: m(a.falloff, b.falloff),
            colour: m3(a.colour, b.colour),
        };
        let thin = |f: HeightFog| HeightFog { density: 0., ..f };
        out.height_fog = (0..self.height_fog.len().max(to.height_fog.len()))
            .filter_map(|i| mixed(self.height_fog.get(i).copied(), to.height_fog.get(i).copied(), thin, layer))
            .collect();
        // A bank stays where it is and only grows thicker or thinner.
        for bank in &mut out.banks {
            let before = self.banks.iter().find(|b| b.id == bank.id);
            if before != Some(bank) {
                bank.density *= t;
            }
        }
        for bank in &self.banks {
            if !to.banks.contains(bank) {
                out.banks.push(Bank { density: bank.density * (1. - t), ..bank.clone() });
            }
        }
        out.grade = mixed(self.grade, to.grade, |_| Grade::default(), |a, b| Grade {
            exposure: m(a.exposure, b.exposure),
            contrast: m(a.contrast, b.contrast),
            saturation: m(a.saturation, b.saturation),
            vignette: m(a.vignette, b.vignette),
            curve: b.curve,
        });
        out.occlusion = mixed(self.occlusion, to.occlusion, |o| o, |a, b| Occlusion { radius: m(a.radius, b.radius), reach: m(a.reach, b.reach) });
        out.clouds = mixed(self.clouds, to.clouds, |c| Clouds { take: 0., ..c }, |a, b| Clouds {
            take: m(a.take, b.take),
            // Another size or drift would sweep the shadows over the land.
            ..if self.clouds.is_some() { a } else { b }
        });
        out.grass = mixed(self.grass, to.grass, |g| Grass { far: 0., shade: 0., ..g }, |a, b| Grass {
            far: m(a.far, b.far),
            shade: m(a.shade, b.shade),
            from: m(a.from, b.from),
            to: m(a.to, b.to),
        });
        out.people = mixed(self.people, to.people, |p| People { sky: 0., edge: 0., ..p }, |a, b| People {
            sky: m(a.sky, b.sky),
            edge: m(a.edge, b.edge),
            in_sun: m(a.in_sun, b.in_sun),
        });
        out.fog = mixed(self.fog, to.fog, |_| [1.; 3], m3);
        out.lamps = mixed(self.lamps, to.lamps, |_| 1., m);
        out
    }

    /// The light at these weights of the hours where so much of each area holds. An
    /// area lies over the earlier ones. With no area shown this is `at`, number for number.
    pub fn at_place(&self, hours: Weights, areas: &[f32]) -> Self {
        if areas.iter().all(|&w| w <= 0.) {
            let mut out = self.at(hours);
            out.areas = vec![];
            return out;
        }
        let there = |hour: Option<Pick>| {
            let own = |times: &Option<Times>| times.as_ref().zip(hour).and_then(|(t, f)| f(t)).cloned();
            let mut out = own(&self.times).map_or_else(|| self.clone(), |h| self.with_hour(&h));
            out.times = None;
            out.areas = vec![];
            for (area, &w) in self.areas.iter().zip(areas).filter(|(_, w)| **w > 0.) {
                let mut full = area.environment.over(&out);
                if let Some(h) = own(&area.environment.times) {
                    full = Change::of_hour(&h).over(&full);
                }
                out = out.toward(&full, w);
            }
            out
        };
        let mut out: Option<Self> = None;
        let mut so_far = 0.;
        let pick: [Option<Pick>; 4] =
            [None, Some(|t| t.dawn.as_ref()), Some(|t| t.dusk.as_ref()), Some(|t| t.night.as_ref())];
        for (hour, share) in pick.into_iter().zip(hours.as_array()) {
            if share <= 0. {
                continue;
            }
            so_far += share;
            let seen = there(hour);
            out = Some(match out {
                None => seen,
                Some(before) => before.toward(&seen, share / so_far),
            });
        }
        out.unwrap_or_else(|| there(None))
    }

    /// The motes in the air where so much of each area holds, each with its share. They
    /// are never mixed with one another: one kind goes as the next comes.
    pub fn motes_at(&self, areas: &[f32]) -> Vec<(Motes, f32)> {
        let mut out: Vec<(Motes, f32)> = self.motes.iter().map(|&m| (m, 1.)).collect();
        for (area, &w) in self.areas.iter().zip(areas) {
            if let Some(own) = area.environment.motes.filter(|_| w > 0.) {
                for (_, share) in &mut out {
                    *share *= 1. - w;
                }
                out.push((own, w));
            }
        }
        out.retain(|(m, share)| *share > 0. && m.number > 0.);
        out
    }
}
