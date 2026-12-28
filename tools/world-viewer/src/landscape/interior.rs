//! A place under a roof: no sky, its own light and its own air.
use glam::Vec3;

/// How the air thickens with distance from the eye.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fog {
    /// Exponential, as Godot's fog density: after `1 / per_metre` metres about
    /// two thirds of a surface's colour has given way to the fog colour.
    Density { color: Vec3, per_metre: f32 },
    /// Clear up to `start` metres, then evenly thicker until nothing shows at `end`.
    Between { color: Vec3, start: f32, end: f32 },
}

/// Set on `Landscape::interior` when the player enters a cave, hall or burial
/// chamber, and clear it on the way out. While set, the sky, the time of day,
/// the night shading and the weather are not drawn. Lamps and the scene's
/// lights work as they do outside.
///
/// Colours are linear RGB. `Vec3::from(overlay::srgb(0x17141a))` converts the
/// hex colour an art tool shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Interior {
    /// Drawn wherever no surface is.
    pub background: Vec3,
    /// Light that reaches every surface from all sides: colour times strength.
    pub ambient: Vec3,
    /// Share of the outdoor sun, with its shadows, that still comes in. 0 for none.
    pub sun: f32,
    pub fog: Option<Fog>,
}
impl Interior {
    /// No sun and no fog.
    pub fn new(background: Vec3, ambient: Vec3) -> Self {
        Self {
            background,
            ambient,
            sun: 0.,
            fog: None,
        }
    }
    pub fn with_fog(mut self, fog: Fog) -> Self {
        self.fog = Some(fog);
        self
    }
    /// Whether the sun's shadow map is needed at all.
    pub(crate) fn sunlit(&self) -> bool {
        self.sun.is_finite() && self.sun > 0.
    }
    /// Four vectors for the shader: ambient and a marker, background and sun
    /// share, fog colour and kind, fog measures. A number that cannot be used
    /// counts as zero, and a fog that cannot thicken is left out.
    pub(crate) fn uniforms(&self) -> [f32; 16] {
        let colour = |c: Vec3| {
            c.to_array()
                .map(|v| if v.is_finite() { v.max(0.) } else { 0. })
        };
        let mut out = [0.; 16];
        out[..3].copy_from_slice(&colour(self.ambient));
        out[3] = 1.;
        out[4..7].copy_from_slice(&colour(self.background));
        out[7] = if self.sunlit() { self.sun } else { 0. };
        match self.fog {
            Some(Fog::Density { color, per_metre }) if per_metre.is_finite() && per_metre > 0. => {
                out[8..11].copy_from_slice(&colour(color));
                out[11] = 1.;
                out[12] = per_metre;
            }
            Some(Fog::Between { color, start, end })
                if start.is_finite() && end.is_finite() && end > 0. =>
            {
                let start = start.max(0.);
                out[8..11].copy_from_slice(&colour(color));
                out[11] = 2.;
                out[12] = start;
                // A wall of fog still needs a width to divide by.
                out[13] = end.max(start + 0.001);
            }
            _ => {}
        }
        out
    }
}

#[test]
fn unusable_numbers_never_reach_the_shader() {
    let grey = Vec3::splat(0.5);
    let plain = Interior::new(Vec3::new(0.1, f32::NAN, -2.), grey).uniforms();
    assert_eq!(plain[..8], [0.5, 0.5, 0.5, 1., 0.1, 0., 0., 0.]);
    assert_eq!(plain[8..], [0.; 8]);
    let mut lit = Interior::new(grey, grey);
    lit.sun = 0.4;
    assert_eq!(lit.uniforms()[7], 0.4);
    lit.sun = f32::INFINITY;
    assert!(!lit.sunlit() && lit.uniforms()[7] == 0.);
    let dense = |per_metre| Interior::new(grey, grey).with_fog(Fog::Density { color: grey, per_metre });
    assert_eq!(dense(0.25).uniforms()[8..14], [0.5, 0.5, 0.5, 1., 0.25, 0.]);
    for bad in [0., -1., f32::NAN] {
        assert_eq!(dense(bad).uniforms()[8..], [0.; 8]);
    }
    let between = |start, end| Interior::new(grey, grey).with_fog(Fog::Between { color: grey, start, end });
    assert_eq!(between(4., 30.).uniforms()[11..14], [2., 4., 30.]);
    assert_eq!(between(-3., 30.).uniforms()[11..14], [2., 0., 30.]);
    assert_eq!(between(8., 2.).uniforms()[11..14], [2., 8., 8.001]);
    assert_eq!(between(0., 0.).uniforms()[8..], [0.; 8]);
}

/// World-space oriented footprint in XZ, with absolute Y bounds in metres.
/// Install alongside Interior while the building is visible from either side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InteriorCover {
    pub centre: glam::Vec2,
    pub axis: glam::Vec2,
    pub half: glam::Vec2,
    pub bottom: f32,
    pub top: f32,
    /// The pitched roof over it, its ridge along `axis`: the absolute height of the ridge's
    /// underside and the slope's fall per metre. Its outer side takes the weather's light and air.
    pub roof: Option<[f32; 2]>,
}
impl InteriorCover {
    /// The room's two spare lanes: the ridge and the fall, a fall of zero for no roof.
    pub(crate) fn pitch(self) -> [f32; 2] {
        self.roof.filter(|r| r[0].is_finite() && r[1].is_finite() && r[1] > 0.).unwrap_or_default()
    }
    pub(crate) fn pack(self) -> Option<[f32;8]> {
        let axis = self.axis.try_normalize()?;
        (self.centre.is_finite() && self.half.is_finite() && self.half.min_element()>0.
            && self.bottom.is_finite() && self.top.is_finite() && self.top>self.bottom)
            .then_some([self.centre.x,self.centre.y,axis.x,axis.y,self.half.x,self.half.y,self.bottom,self.top])
    }
}
