//! The colours of the open air: sunlight, the fill light from the sky and the
//! ground, the sky by day, dusk and night, and the haze. A game sets
//! `Landscape::palette`, in any frame it likes. The default is the look the
//! engine always had, to the bit.
use glam::Vec3;

/// How the haze thickens between its two distances.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Curve {
    /// Slow at both ends, as the engine always did.
    #[default]
    Smooth,
    /// Evenly.
    Linear,
    /// Fast at first and levelling off: half of it by a quarter of the way.
    Exponential,
}
/// Where the haze's distances are measured from.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Origin {
    /// Along the ground from the player, as the engine always did. What
    /// stands by the player is clear however far back the camera is.
    #[default]
    Player,
    /// In a straight line from the camera, so what is near the eye is clear.
    Camera,
}
/// The fade of distant ground and models to the horizon's colour. Fog, cloud
/// and rain are separate and come on top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Haze {
    /// No haze up to here, in metres.
    pub near: f32,
    /// From here on the haze is at its `strength`.
    pub far: f32,
    /// The share of the horizon's colour at `far` and beyond: 1 is all of it,
    /// 0 is no haze.
    pub strength: f32,
    pub curve: Curve,
    pub origin: Origin,
}
impl Default for Haze {
    fn default() -> Self {
        Self {
            near: 15.,
            far: 108.,
            strength: 1.,
            curve: Curve::Smooth,
            origin: Origin::Player,
        }
    }
}
impl Haze {
    /// The share of the horizon's colour at a distance, as the shader works it out.
    pub fn at(&self, distance: f32) -> f32 {
        let [near, far, strength, _] = self.row();
        let t = ((distance - near) / (far - near)).clamp(0., 1.);
        strength
            * match self.curve {
                Curve::Smooth => t * t * (3. - 2. * t),
                Curve::Linear => t,
                Curve::Exponential => (1. - (-3. * t).exp()) / (1. - (-3f32).exp()),
            }
    }
    /// Distances that are not numbers, or not in order, fall back to the default's.
    fn row(&self) -> [f32; 4] {
        let d = Self::default();
        let sound = self.near.is_finite() && self.far.is_finite() && self.near >= 0. && self.far > self.near;
        let (near, far) = if sound { (self.near, self.far) } else { (d.near, d.far) };
        let strength = if self.strength.is_finite() { self.strength.clamp(0., 1.) } else { d.strength };
        [near, far, strength, self.curve as u8 as f32]
    }
}

/// The light that reaches a surface the sun does not: one colour from above
/// and one from below, mixed by how far the surface faces up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fill {
    pub above: Vec3,
    pub below: Vec3,
}
impl Fill {
    pub const fn even(color: Vec3) -> Self {
        Self {
            above: color,
            below: color,
        }
    }
}
/// Linear light, where 1 is display white before any post-processing. The sky
/// and haze move from their day colours through dusk to night as
/// `Landscape::twilight` goes from 0 to 1, as they always did. Sun and fill
/// keep one colour: a game that wants an orange evening sun sets it as its
/// clock moves, and `mix` blends two whole palettes for that.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    /// Sunlight on terrain that faces the sun.
    pub ground_sun: Vec3,
    /// Sunlight on models and characters. `with_sun` sets both.
    pub model_sun: Vec3,
    pub ground_fill: Fill,
    /// `with_fill` sets both.
    pub model_fill: Fill,
    /// The sky overhead by day and at night.
    pub zenith: Vec3,
    pub night_zenith: Vec3,
    /// The sky at eye level by day, at dusk and at night. Distant ground fades to it.
    pub horizon: Vec3,
    pub dusk: Vec3,
    pub night_horizon: Vec3,
    /// The sky overhead at dusk. `None` fades straight from day to night.
    pub dusk_zenith: Option<Vec3>,
    /// What night multiplies the lit scene by.
    pub night_tint: Vec3,
    /// How much of that tint night applies: 1 is all of it, 0 leaves the
    /// scene's own colours.
    pub night_tint_amount: f32,
    /// How distant ground and models fade to the horizon's colour.
    pub haze: Haze,
    /// Fog, cloud and rain haze by day and at night.
    pub air: Vec3,
    pub night_air: Vec3,
    /// How much of the scene's light full cloud and full rain take away.
    pub cloud_mute: f32,
    pub rain_mute: f32,
    /// How fast full fog and full cloud hide what is behind them, per metre
    /// from the eye: the colour left after `d` metres is `e^(-density * d)`
    /// of it, and the rest is `air`. Fog counts by its square, so half fog
    /// has a quarter of `fog_density`. Rain thickens the air as fog does.
    /// Neither has a far limit, so a game with long views lowers them.
    pub fog_density: f32,
    pub cloud_density: f32,
    /// The sky that still water mirrors when seen from above.
    pub water_sky: Vec3,
}
impl Default for Palette {
    fn default() -> Self {
        Self {
            ground_sun: Vec3::new(1.45, 1.31, 1.11),
            model_sun: Vec3::splat(1.45),
            ground_fill: Fill::even(Vec3::new(0.63, 0.72, 0.84)),
            model_fill: Fill::even(Vec3::splat(0.59)),
            zenith: Vec3::new(0.11, 0.34, 0.61),
            night_zenith: Vec3::new(0.009, 0.017, 0.06),
            horizon: Vec3::new(0.66, 0.77, 0.81),
            dusk: Vec3::new(0.80, 0.37, 0.21),
            night_horizon: Vec3::new(0.035, 0.071, 0.13),
            dusk_zenith: None,
            night_tint: Vec3::new(0.18, 0.29, 0.50),
            night_tint_amount: 1.,
            haze: Haze::default(),
            air: Vec3::new(0.59, 0.66, 0.72),
            night_air: Vec3::new(0.023, 0.038, 0.061),
            cloud_mute: 0.29,
            rain_mute: 0.21,
            fog_density: 0.115,
            cloud_density: 0.003,
            water_sky: Vec3::new(0.18, 0.42, 0.68),
        }
    }
}
/// The block the shader reads: sixteen colours and two rows for the haze,
/// four numbers each.
pub(crate) const FLOATS: usize = 72;
impl Palette {
    /// One sun colour for terrain and models.
    pub fn with_sun(mut self, color: Vec3) -> Self {
        (self.ground_sun, self.model_sun) = (color, color);
        self
    }
    /// One fill light for terrain and models: `above` on what faces the sky,
    /// `below` on what faces the ground.
    pub fn with_fill(mut self, above: Vec3, below: Vec3) -> Self {
        let fill = Fill { above, below };
        (self.ground_fill, self.model_fill) = (fill, fill);
        self
    }
    /// Part of the way from this palette to another: 0 is this one, 1 the
    /// other. A dusk sky that only one of them has fades in from the plain
    /// colour it replaces. The haze's distances and strength move with the
    /// rest. Its curve and origin cannot, and change at the half-way point.
    pub fn mix(&self, other: &Self, t: f32) -> Self {
        let t = if t.is_finite() { t.clamp(0., 1.) } else { 0. };
        if t == 0. {
            return *self;
        }
        if t == 1. {
            return *other;
        }
        let c = |a: Vec3, b: Vec3| a.lerp(b, t);
        let n = |a: f32, b: f32| a + (b - a) * t;
        let fill = |a: Fill, b: Fill| Fill {
            above: c(a.above, b.above),
            below: c(a.below, b.below),
        };
        // Without a dusk sky the zenith at mid-twilight is half day and half night.
        let plain = |p: &Self| p.dusk_zenith.unwrap_or(p.zenith.lerp(p.night_zenith, 0.5));
        Self {
            ground_sun: c(self.ground_sun, other.ground_sun),
            model_sun: c(self.model_sun, other.model_sun),
            ground_fill: fill(self.ground_fill, other.ground_fill),
            model_fill: fill(self.model_fill, other.model_fill),
            zenith: c(self.zenith, other.zenith),
            night_zenith: c(self.night_zenith, other.night_zenith),
            horizon: c(self.horizon, other.horizon),
            dusk: c(self.dusk, other.dusk),
            night_horizon: c(self.night_horizon, other.night_horizon),
            dusk_zenith: (self.dusk_zenith.is_some() || other.dusk_zenith.is_some())
                .then(|| c(plain(self), plain(other))),
            night_tint: c(self.night_tint, other.night_tint),
            night_tint_amount: n(self.night_tint_amount, other.night_tint_amount),
            haze: Haze {
                near: n(self.haze.near, other.haze.near),
                far: n(self.haze.far, other.haze.far),
                strength: n(self.haze.strength, other.haze.strength),
                curve: if t < 0.5 { self.haze.curve } else { other.haze.curve },
                origin: if t < 0.5 { self.haze.origin } else { other.haze.origin },
            },
            air: c(self.air, other.air),
            night_air: c(self.night_air, other.night_air),
            cloud_mute: n(self.cloud_mute, other.cloud_mute),
            rain_mute: n(self.rain_mute, other.rain_mute),
            fog_density: n(self.fog_density, other.fog_density),
            cloud_density: n(self.cloud_density, other.cloud_density),
            water_sky: c(self.water_sky, other.water_sky),
        }
    }
    /// A colour that is not a number, or is below zero, falls back to the default's.
    pub(crate) fn uniforms(&self) -> [f32; FLOATS] {
        let d = Self::default();
        let sound = |c: Vec3, fallback: Vec3| if c.is_finite() && c.min_element() >= 0. { c } else { fallback };
        let share = |x: f32, fallback: f32| if x.is_finite() { x.clamp(0., 1.) } else { fallback };
        let thick = |x: f32, fallback: f32| if x.is_finite() && x >= 0. { x.min(10.) } else { fallback };
        let rows = [
            sound(self.ground_sun, d.ground_sun).extend(0.),
            sound(self.model_sun, d.model_sun).extend(0.),
            sound(self.ground_fill.above, d.ground_fill.above).extend(0.),
            sound(self.ground_fill.below, d.ground_fill.below).extend(0.),
            sound(self.model_fill.above, d.model_fill.above).extend(0.),
            sound(self.model_fill.below, d.model_fill.below).extend(0.),
            sound(self.zenith, d.zenith).extend(0.),
            sound(self.night_zenith, d.night_zenith).extend(0.),
            sound(self.horizon, d.horizon).extend(0.),
            sound(self.dusk, d.dusk).extend(0.),
            sound(self.night_horizon, d.night_horizon).extend(0.),
            match self.dusk_zenith.filter(|c| c.is_finite() && c.min_element() >= 0.) {
                Some(c) => c.extend(1.),
                None => glam::Vec4::ZERO,
            },
            sound(self.night_tint, d.night_tint).extend(0.),
            sound(self.air, d.air).extend(share(self.cloud_mute, d.cloud_mute)),
            sound(self.night_air, d.night_air).extend(share(self.rain_mute, d.rain_mute)),
            sound(self.water_sky, d.water_sky).extend(0.),
            self.haze.row().into(),
            glam::Vec4::new(
                self.haze.origin as u8 as f32,
                share(self.night_tint_amount, d.night_tint_amount),
                thick(self.fog_density, d.fog_density),
                thick(self.cloud_density, d.cloud_density),
            ),
        ];
        let mut out = [0.; FLOATS];
        for (slot, row) in out.as_chunks_mut::<4>().0.iter_mut().zip(rows) {
            *slot = row.to_array();
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_default_is_the_look_the_shader_had_and_bad_colours_fall_back() {
        let block = Palette::default().uniforms();
        assert_eq!(block[..8], [1.45, 1.31, 1.11, 0., 1.45, 1.45, 1.45, 0.]);
        // The sky's fill is one colour all round, so the shader takes it as it was.
        assert_eq!(block[8..12], block[12..16]);
        assert_eq!(block[44..48], [0.; 4]);
        assert_eq!((block[55], block[59]), (0.29, 0.21));
        // The haze the shader had written into it, from the player, and all of night's tint.
        assert_eq!(block[64..], [15., 108., 1., 0., 0., 1., 0.115, 0.003]);
        let bad = Palette {
            zenith: Vec3::new(f32::NAN, 0., 0.),
            air: Vec3::new(-1., 0., 0.),
            cloud_mute: f32::INFINITY,
            rain_mute: 3.,
            dusk_zenith: Some(Vec3::splat(f32::NAN)),
            night_tint_amount: f32::NAN,
            fog_density: -0.1,
            cloud_density: f32::INFINITY,
            haze: Haze {
                near: 200.,
                far: 100.,
                strength: -2.,
                curve: Curve::Exponential,
                origin: Origin::Camera,
            },
            ..Palette::default()
        };
        let mut expected = block;
        expected[59] = 1.;
        expected[64..70].copy_from_slice(&[15., 108., 0., 2., 1., 1.]);
        assert_eq!(bad.uniforms(), expected);
    }
    #[test]
    fn haze_thickens_between_its_two_distances_by_its_curve() {
        let haze = |curve| Haze {
            near: 100.,
            far: 500.,
            strength: 0.8,
            curve,
            ..Haze::default()
        };
        for curve in [Curve::Smooth, Curve::Linear, Curve::Exponential] {
            let h = haze(curve);
            assert_eq!((h.at(0.), h.at(100.)), (0., 0.));
            assert!((h.at(500.) - 0.8).abs() < 1e-6 && (h.at(9000.) - 0.8).abs() < 1e-6);
            assert!(h.at(250.) < h.at(350.));
        }
        // A quarter of the way: smooth has barely begun, exponential is past half.
        let quarter = |curve| haze(curve).at(200.) / 0.8;
        assert!((quarter(Curve::Smooth) - 0.15625).abs() < 1e-5);
        assert!((quarter(Curve::Linear) - 0.25).abs() < 1e-6);
        assert!((quarter(Curve::Exponential) - 0.5553).abs() < 1e-3);
        // Today's haze: half the horizon's colour at 61.5 m, all of it by 108 m.
        let d = Haze::default();
        assert!((d.at(61.5) - 0.5).abs() < 1e-6 && d.at(108.) == 1. && d.at(45.) > 0.2);
        // Half-way between two hazes.
        let day = Palette::default();
        let clear = Palette {
            night_tint_amount: 0.,
            cloud_density: 0.001,
            haze: Haze {
                origin: Origin::Camera,
                ..haze(Curve::Linear)
            },
            ..day
        };
        let (before, after) = (day.mix(&clear, 0.25), day.mix(&clear, 0.5));
        assert_eq!((before.haze.near, before.haze.far, before.haze.curve, before.haze.origin), (36.25, 206., Curve::Smooth, Origin::Player));
        assert_eq!((after.haze.near, after.haze.curve, after.haze.origin, after.night_tint_amount), (57.5, Curve::Linear, Origin::Camera, 0.5));
        assert!((after.cloud_density - 0.002).abs() < 1e-7 && after.fog_density == 0.115);
    }
    #[test]
    fn two_palettes_mix_and_one_sun_and_fill_serve_ground_and_models() {
        let day = Palette::default();
        let bright = Palette {
            dusk_zenith: Some(Vec3::new(0.8, 0.4, 0.5)),
            cloud_mute: 0.09,
            ..day.with_sun(Vec3::new(1.75, 1.5, 1.1))
                .with_fill(Vec3::new(0.5, 0.7, 1.), Vec3::new(0.6, 0.5, 0.4))
        };
        assert_eq!((bright.ground_sun, bright.model_sun), (Vec3::new(1.75, 1.5, 1.1), Vec3::new(1.75, 1.5, 1.1)));
        assert_eq!(bright.ground_fill, bright.model_fill);
        assert_eq!((day.mix(&bright, 0.), day.mix(&bright, 1.)), (day, bright));
        assert_eq!(day.mix(&bright, f32::NAN), day);
        let half = day.mix(&bright, 0.5);
        assert!(half.model_sun.abs_diff_eq(Vec3::new(1.6, 1.475, 1.275), 1e-6));
        assert!((half.cloud_mute - 0.19).abs() < 1e-6);
        // The dusk sky fades in from the day-to-night blend it replaces.
        let plain = day.zenith.lerp(day.night_zenith, 0.5);
        assert!(half.dusk_zenith.unwrap().abs_diff_eq(plain.lerp(Vec3::new(0.8, 0.4, 0.5), 0.5), 1e-6));
        assert_eq!(day.mix(&day, 0.5).dusk_zenith, None);
    }
}
