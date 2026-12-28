//! Analytic game sky and persistent surface water in millimetres.
use super::{Fall, Sample};
use crate::landscape::Landscape;
use glam::Vec3;
#[derive(Debug, Clone, Copy)]
pub struct Sky {
    pub sun: Vec3,
    pub moon: Vec3,
}
impl Sky {
    /// Local solar hours. Latitude in degrees north. Day zero is the
    /// northern spring equinox. Moon age is in days since new moon.
    /// +X east, -Z north. Circular orbits, no lunar inclination.
    pub fn at(latitude: f32, day: f32, hours: f32, age: f32) -> Self {
        use std::f32::consts::TAU;
        let (sl, cl) = latitude.clamp(-90., 90.).to_radians().sin_cos();
        let longitude = day * TAU / 365.25;
        let hour = (hours - 12.) * TAU / 24.;
        let (tilt, flat) = 23.44_f32.to_radians().sin_cos();
        let asc = |a: f32| (a.sin() * flat).atan2(a.cos());
        let direction = |a: f32| {
            let (sh, ch) = (hour + asc(longitude) - asc(a)).sin_cos();
            let sd = tilt * a.sin();
            let cd = (1. - sd * sd).sqrt();
            Vec3::new(-sh * cd, sl * sd + cl * cd * ch, sl * cd * ch - cl * sd)
        };
        Self {
            sun: direction(longitude),
            moon: direction(longitude + age * TAU / 29.53059),
        }
    }
    pub fn apply(self, scene: &mut Landscape) {
        scene.celestial = Some(self);
        scene.twilight = ((0.14 - self.sun.y) / 0.32).clamp(0., 1.);
        scene.night = scene.twilight >= 0.99;
        scene.key_direction = if self.sun.y > 0. { self.sun } else { self.moon };
    }
}
#[derive(Debug, Clone, Copy, Default)]
pub struct Climate {
    /// Liquid retained on the ground and frozen water equivalent.
    pub water: f32,
    pub ice: f32,
    pub flash: f32,
}
impl Climate {
    pub fn strike(&mut self, intensity: f32) {
        self.flash = intensity.clamp(0., 4.);
    }
    /// Integrate precipitation, thaw and drainage. Game weather clock in seconds.
    pub fn advance(
        &mut self,
        sample: Sample,
        degrees_c: f32,
        seconds: f32,
    ) -> Result<(), &'static str> {
        if !sample.valid() || !degrees_c.is_finite() || !(0.0..=86400.).contains(&seconds) {
            return Err("invalid climate step");
        }
        let h = seconds / 3600.;
        let amount = sample.rate_mm_h * h;
        match sample.kind {
            Fall::Snow | Fall::Hail => self.ice += amount,
            Fall::Sleet => {
                self.ice += amount * 0.5;
                self.water += amount * 0.5;
            }
            Fall::Rain | Fall::Drizzle => self.water += amount,
            Fall::Dry => {}
        }
        let melt = (degrees_c * 0.3 * h).clamp(-self.water, self.ice);
        self.ice = (self.ice - melt).min(2000.);
        self.water = (self.water + melt - h * (0.35 + degrees_c.max(0.) * 0.04)).clamp(0., 30.);
        self.flash *= (-seconds * 12.).exp();
        Ok(())
    }
    pub fn apply(self, scene: &mut Landscape) {
        scene.surface.snow = (self.ice / 6.).min(1.);
        scene.surface.wetness = (self.water / 1.5).min(1.);
        scene.puddles = ((self.water - 1.) / 6.).clamp(0., 1.);
        scene.lightning = self.flash;
    }
}
#[test]
fn equinox_and_solstice() {
    let noon = Sky::at(0., 0., 12., 0.);
    assert!(noon.sun.y > 0.999 && noon.sun.dot(noon.moon) > 0.999);
    let arctic = Sky::at(70., 91., 0., 14.765);
    assert!(arctic.sun.y > 0. && arctic.moon.y < 0.);
    assert!(Sky::at(45., 0., 6., 0.).sun.x > 0.99);
    assert!(Sky::at(45., 0., 18., 0.).sun.x < -0.99);
}
#[test]
fn winter_thaw_and_drainage() {
    let mut c = Climate::default();
    c.advance(
        Sample {
            kind: Fall::Snow,
            rate_mm_h: 10.,
            ..Default::default()
        },
        -2.,
        3600.,
    )
    .unwrap();
    assert_eq!((c.ice, c.water), (10., 0.));
    c.strike(1.);
    c.advance(Sample::default(), 15., 3600.).unwrap();
    assert!(c.water > 3. && c.ice == 5.5 && c.flash < 0.001);
    c.advance(Sample::default(), 22., 86400.).unwrap();
    assert_eq!((c.ice, c.water), (0., 0.));
}
