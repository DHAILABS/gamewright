//! Closed paths and heat curves. The clock is in seconds, including the offset.
use super::{Period, about, ease, is_origin, is_zero};
use glam::{Affine3A, DVec4, Vec3};
use serde::{Deserialize, Deserializer, Serialize, de::Error};
use std::{f64::consts::TAU, sync::Mutex};

fn up() -> [f32; 3] { [0., 1., 0.] }

fn check_clock(period: Period, from: f64) -> Result<(), &'static str> {
    if !period.valid() { return Err("period needs positive seconds or a fraction of positive numbers"); }
    if !from.is_finite() { return Err("from must be a finite number of seconds"); }
    Ok(())
}

fn check_frame(axis: [f32; 3], hinge: [f32; 3]) -> Result<(), &'static str> {
    let length = Vec3::from(axis).length();
    if !length.is_finite() || length <= 1e-6 { return Err("axis must be a finite, nonzero direction"); }
    if !Vec3::from(hinge).is_finite() { return Err("hinge must be three finite numbers of metres"); }
    Ok(())
}

fn check_stops(times: impl Iterator<Item = f64>, period: Period) -> Result<(), &'static str> {
    let mut last = None;
    for at in times {
        if !(0.0..=period.seconds()).contains(&at) { return Err("stop at must be between zero and period"); }
        if last.is_some_and(|prev| prev >= at) { return Err("stop times must strictly increase"); }
        last = Some(at);
    }
    last.ok_or("stops must not be empty").map(|_| ())
}

/// Find the two stops on either side, including the interval across zero.
fn span<T>(stops: &[T], at: impl Fn(&T) -> f64, period: Period, time: f64) -> (&T, &T, f64) {
    let now = period.elapsed(time);
    let now = if now >= period.seconds() { 0. } else { now };
    let next = stops.partition_point(|s| at(s) <= now);
    let a = &stops[(next + stops.len() - 1) % stops.len()];
    let b = &stops[next % stops.len()];
    let start = at(a) - if next == 0 { period.seconds() } else { 0. };
    let end = at(b) + if next == stops.len() { period.seconds() } else { 0. };
    (a, b, (now - start) / (end - start))
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stop {
    at: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    by: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    turn: Option<f64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    straight: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    jump: bool,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cycle {
    period: Period,
    #[serde(default, skip_serializing_if = "is_zero")]
    from: f64,
    #[serde(default = "up")]
    axis: [f32; 3],
    #[serde(default, skip_serializing_if = "is_origin")]
    hinge: [f32; 3],
    stops: Vec<Stop>,
    #[serde(skip)]
    pub(super) reach: f32,
}

// Motion is a Copy value in the rigid importer. Intern immutable paths for the life of
// the client, including across reloads. Sampling never needs the lock or a lookup.
fn intern<T: PartialEq + 'static>(tables: &Mutex<Vec<&'static T>>, value: T) -> &'static T {
    let mut tables = tables.lock().unwrap();
    if let Some(&known) = tables.iter().find(|&&known| *known == value) { return known; }
    let table: &'static T = Box::leak(Box::new(value));
    tables.push(table);
    table
}

pub(super) fn cycle<'de, D: Deserializer<'de>>(d: D) -> Result<&'static Cycle, D::Error> {
    static TABLES: Mutex<Vec<&Cycle>> = Mutex::new(Vec::new());
    let mut c = Cycle::deserialize(d)?;
    check_clock(c.period, c.from).map_err(D::Error::custom)?;
    check_frame(c.axis, c.hinge).map_err(D::Error::custom)?;
    check_stops(c.stops.iter().map(|s| s.at), c.period).map_err(D::Error::custom)?;
    let (mut by, mut turn) = ([0.; 3], 0.);
    for s in &mut c.stops {
        if s.jump && s.straight { return Err(D::Error::custom("a stop cannot be both straight and jump")); }
        by = *s.by.get_or_insert(by);
        turn = *s.turn.get_or_insert(turn);
        if !Vec3::from(by).is_finite() || !turn.is_finite() {
            return Err(D::Error::custom("stop by and turn must be finite"));
        }
        c.reach = c.reach.max(Vec3::from(by).length());
    }
    c.reach += 2. * Vec3::from(c.hinge).length();
    Ok(intern(&TABLES, c))
}

// Cycle intervals stay between stops. A track stays inside the convex hull of
// its Bézier controls, even when it passes beyond the authored samples.
fn swept_path(lo: Vec3, hi: Vec3, axis: [f32; 3], hinge: [f32; 3],
    controls: impl Iterator<Item = DVec4>) -> (Vec3, Vec3) {
    let (min, max) = controls.fold((DVec4::ZERO, DVec4::ZERO), |(a, b), p| (a.min(p), b.max(p)));
    let (mut low, mut high) = (lo, hi);
    for degrees in [min.w, max.w] {
        if degrees == 0. { continue; }
        let (a, b) = super::Motion::swept_arc(lo, hi, axis, hinge, degrees.to_radians() as f32);
        low = low.min(a);
        high = high.max(b);
    }
    (low + min.truncate().as_vec3(), high + max.truncate().as_vec3())
}

impl Cycle {
    pub(super) fn swept(&self, lo: Vec3, hi: Vec3) -> (Vec3, Vec3) {
        let stops = self.stops.iter().map(|s| Vec3::from(s.by.unwrap()).as_dvec3().extend(s.turn.unwrap()));
        swept_path(lo, hi, self.axis, self.hinge, stops)
    }

    pub(super) fn pose(&self, seconds: f64) -> Affine3A {
        let (a, b, t) = span(&self.stops[..], |s| s.at, self.period, seconds + self.from);
        // A jump holds the previous stop right up to the arrival time.
        let t = if b.jump { 0. } else if b.straight { t } else { ease(t) };
        let by = Vec3::from(a.by.unwrap()).lerp(b.by.unwrap().into(), t as f32);
        let turn = a.turn.unwrap() * (1. - t) + b.turn.unwrap() * t;
        Affine3A::from_translation(by) * about(self.axis, self.hinge, (turn % 360.).to_radians())
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Places {
    period: Period,
    #[serde(default, skip_serializing_if = "is_zero")]
    from: f64,
    #[serde(default = "up")]
    axis: [f32; 3],
    #[serde(default, skip_serializing_if = "is_origin")]
    hinge: [f32; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    by: Option<Vec<[f32; 3]>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    turn: Option<Vec<f64>>,
}

/// One quintic Bézier segment per sample. XYZ in metres, W in degrees.
#[derive(Debug, PartialEq, Serialize)]
pub struct Track {
    #[serde(flatten)]
    places: Places,
    #[serde(skip)]
    segments: Vec<[DVec4; 6]>,
    #[serde(skip)]
    pub(super) reach: f32,
}

pub(super) fn track<'de, D: Deserializer<'de>>(d: D) -> Result<&'static Track, D::Error> {
    static TABLES: Mutex<Vec<&Track>> = Mutex::new(Vec::new());
    let p = Places::deserialize(d)?;
    check_clock(p.period, p.from).map_err(D::Error::custom)?;
    check_frame(p.axis, p.hinge).map_err(D::Error::custom)?;
    let n = p.by.as_ref().map(Vec::len).or_else(|| p.turn.as_ref().map(Vec::len)).unwrap_or(0);
    if !(8..=256).contains(&n) { return Err(D::Error::custom("track needs 8 to 256 places in by or turn")); }
    if p.turn.as_ref().is_some_and(|t| t.len() != n) {
        return Err(D::Error::custom("track by and turn must have equal lengths"));
    }
    if let Some(&known) = TABLES.lock().unwrap().iter().find(|t| t.places == p) {
        return Ok(known);
    }
    let mut points = Vec::with_capacity(n);
    let angle = |i: usize| p.turn.as_ref().map_or(0., |t| t[i]);
    let mut turn = angle(0) % 360.;
    for i in 0..n {
        let by = p.by.as_ref().map_or(Vec3::ZERO, |v| Vec3::from(v[i]));
        if !by.is_finite() || !turn.is_finite() { return Err(D::Error::custom("track by and turn must be finite")); }
        points.push(by.as_dvec3().extend(turn));
        // Unwrap even across the seam, e.g. 315 to 0 on a revolving crank.
        let delta = angle((i + 1) % n) % 360. - angle(i) % 360.;
        turn += (delta + 180.).rem_euclid(360.) - 180.;
    }
    let winding = DVec4::W * (turn - points[0].w);
    let segments = closed_curve(&points, winding);
    // Each segment stays in the convex hull of its controls, including overshoot.
    let reach = segments.iter().flatten().map(|v| v.truncate().length()).fold(0., f64::max) as f32
        + 2. * Vec3::from(p.hinge).length();
    Ok(intern(&TABLES, Track { places: p, segments, reach }))
}

/// Take tangents and accelerations from the periodic Fourier interpolant. This gives
/// the exact derivatives of a crank even at eight places. Do the sums only at load,
/// leaving a smooth join and constant work per frame. Remove whole turns first.
fn closed_curve(points: &[DVec4], winding: DVec4) -> Vec<[DVec4; 6]> {
    let n = points.len();
    let drift = winding / n as f64;
    let mut speed = vec![drift; n];
    let mut accel = vec![DVec4::ZERO; n];
    for k in 1..=n / 2 {
        let frequency = TAU * k as f64 / n as f64;
        let weight = (if k * 2 == n { 1. } else { 2. }) / n as f64;
        let (mut sine, mut cosine) = (DVec4::ZERO, DVec4::ZERO);
        for (i, &point) in points.iter().enumerate() {
            let (s, c) = (frequency * i as f64).sin_cos();
            let v = (point - drift * i as f64) * weight;
            sine += v * s;
            cosine += v * c;
        }
        for i in 0..n {
            let (s, c) = (frequency * i as f64).sin_cos();
            speed[i] += (sine * c - cosine * s) * frequency;
            accel[i] -= (cosine * c + sine * s) * frequency * frequency;
        }
    }
    (0..n).map(|i| {
        let j = (i + 1) % n;
        let a = points[i];
        let b = if j == 0 { points[0] + winding } else { points[j] };
        let u = speed[i] / 5.;
        let v = speed[j] / 5.;
        [a, a + u, a + u * 2. + accel[i] / 20., b - v * 2. + accel[j] / 20., b - v, b]
    }).collect()
}

impl Track {
    pub(super) fn swept(&self, lo: Vec3, hi: Vec3) -> (Vec3, Vec3) {
        swept_path(lo, hi, self.places.axis, self.places.hinge, self.segments.iter().flatten().copied())
    }

    pub(super) fn pose(&self, seconds: f64) -> Affine3A {
        let p = &self.places;
        let n = self.segments.len();
        let phase = p.period.elapsed(seconds + p.from) / p.period.seconds() * n as f64;
        let [a, b, c, d, e, f] = self.segments[phase as usize % n];
        let t = phase.fract();
        let s = 1. - t;
        let v = a * s.powi(5) + b * (5. * s.powi(4) * t) + c * (10. * s.powi(3) * t * t)
            + d * (10. * t.powi(3) * s * s) + e * (5. * t.powi(4) * s) + f * t.powi(5);
        Affine3A::from_translation(v.truncate().as_vec3()) * about(p.axis, p.hinge, (v.w % 360.).to_radians())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Heat {
    period: Period,
    #[serde(default, skip_serializing_if = "is_zero")]
    from: f64,
    stops: std::sync::Arc<[HeatStop]>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct HeatStop {
    at: f64,
    heat: f32,
}

impl Heat {
    pub fn check(&self) -> Result<(), &'static str> {
        check_clock(self.period, self.from)?;
        check_stops(self.stops.iter().map(|s| s.at), self.period)?;
        if self.stops.iter().any(|s| !(0.0..=1.).contains(&s.heat)) {
            return Err("heat must be between 0 and 1");
        }
        Ok(())
    }

    pub fn at(&self, seconds: f64) -> f32 {
        let (a, b, t) = span(&self.stops[..], |s| s.at, self.period, seconds + self.from);
        a.heat + (b.heat - a.heat) * ease(t) as f32
    }

    /// Linear RGB relative to white heat, shared by self-light and any lamp it carries.
    pub fn radiance(&self, seconds: f64) -> Vec3 {
        let h = self.at(seconds);
        let dull = Vec3::new(0.055, 0.001, 0.);
        let red = Vec3::new(0.42, 0.013, 0.002);
        let yellow = Vec3::new(0.86, 0.54, 0.018);
        if h < 0.2 { dull * (h / 0.2) }
        else if h < 0.45 { dull.lerp(red, (h - 0.2) / 0.25) }
        else if h < 0.75 { red.lerp(yellow, (h - 0.45) / 0.3) }
        else { yellow.lerp(Vec3::ONE, (h - 0.75) / 0.25) }
    }
}

/// Immutable, resolved samples for renderers. Inheritance and angle unwrapping
/// have already happened in the importer. Angles here are in degrees.
impl Cycle {
    pub fn frame(&self) -> (Period, f64, [f32; 3], [f32; 3]) {
        (self.period, self.from, self.axis, self.hinge)
    }
    pub fn stops(&self) -> impl ExactSizeIterator<Item = (f64, [f32; 3], f64, bool, bool)> + '_ {
        self.stops.iter().map(|s| (s.at, s.by.unwrap(), s.turn.unwrap(), s.straight, s.jump))
    }
}
impl Track {
    pub fn frame(&self) -> (Period, f64, [f32; 3], [f32; 3]) {
        let p = &self.places;
        (p.period, p.from, p.axis, p.hinge)
    }
    pub fn segments(&self) -> &[[DVec4; 6]] { &self.segments }
}
impl Heat {
    pub fn clock(&self) -> (Period, f64) { (self.period, self.from) }
    pub fn stops(&self) -> impl ExactSizeIterator<Item = (f64, f32)> + '_ {
        self.stops.iter().map(|s| (s.at, s.heat))
    }
}
