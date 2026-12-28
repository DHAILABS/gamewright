//! Pontoons on the shared world surface.
pub use gw_scene::water::*;
impl crate::World {
    pub fn float_on(
        &mut self,
        water: &Water,
        id: &str,
        points: &[crate::vehicle::Pontoon],
        density: f32,
        drag: f32,
        time: f32,
        wakes: &[Wake],
    ) -> Result<f32, &'static str> {
        if !water.valid()
            || !time.is_finite()
            || wakes
                .iter()
                .any(|w| !w.center.is_finite() || !w.start.is_finite() || !w.amplitude.is_finite())
        {
            return Err("invalid water");
        }
        self.buoyancy_field(id, points, density, drag, |p| {
            water
                .sample(glam::Vec2::new(p[0], p[2]), time, wakes)
                .map(|s| (s.level, s.velocity.into()))
        })
    }
}
