//! Optional layers with independent GPU budgets. Plain Recipe literals stay source-compatible.
use super::*;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Advanced {
    #[serde(default)]
    pub decals: Vec<Decal>,
    #[serde(default)]
    pub volumes: Vec<Volume>,
    #[serde(default)]
    pub debris: Option<Debris>,
}

/// An animated, world-space participating medium. Radius is the half extent on each axis.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Volume {
    #[serde(default)]
    pub delay: f32,
    pub life: f32,
    pub offset: Vec3,
    pub drift: Vec3,
    pub radius: Vec3,
    pub end_radius: Vec3,
    pub density: f32,
    pub color: Vec3,
    #[serde(default)]
    pub heat: f32,
    #[serde(default)]
    pub refraction: f32,
    #[serde(default)]
    pub swirl: f32,
    /// Placed in a level, its smoke is seen this many metres away: past the 40 m in which effects
    /// play, as a few large puffs. 0: only while it plays.
    #[serde(default)]
    pub far: f32,
}

/// One burst of tumbling, solid fragments simulated on the GPU.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Debris {
    #[serde(default)]
    pub delay: f32,
    pub life: f32,
    pub count: u32,
    /// Spread births through this many seconds of the burst life.
    #[serde(default)]
    pub emission: f32,
    pub speed: f32,
    pub lift: f32,
    pub radius: f32,
    pub color: Vec3,
    pub bounce: f32,
    #[serde(default)]
    pub wind: Vec3,
    #[serde(default)]
    pub vortex: f32,
    #[serde(default)]
    pub offset: Vec3,
}
fn color_ok(c: Vec3) -> bool {
    c.is_finite() && c.min_element() >= 0. && c.max_element() <= 128.
}
impl Advanced {
    pub(super) fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(self.decals.iter().all(Decal::valid), "invalid decal");
        for v in &self.volumes {
            anyhow::ensure!(
                (0.0..=120.).contains(&v.delay)
                    && (DT..=120.).contains(&v.life)
                    && v.offset.length() <= 1000.
                    && v.drift.length() <= 100.
                    && [v.radius, v.end_radius].iter().all(|r| r.is_finite()
                        && r.min_element() >= 0.01
                        && r.max_element() <= 100.)
                    && (0.0..=50.).contains(&v.density)
                    && color_ok(v.color)
                    && (0.0..=50.).contains(&v.heat)
                    && (0.0..=0.1).contains(&v.refraction)
                    && v.swirl.abs() <= 20.
                    && (v.far == 0. || (50.0..=1000.).contains(&v.far)),
                "invalid volume"
            );
        }
        if let Some(d) = &self.debris {
            anyhow::ensure!(
                (0.0..=120.).contains(&d.delay)
                    && (DT..=8.).contains(&d.life)
                    && (0.0..=d.life).contains(&d.emission)
                    && (1..=16384).contains(&d.count)
                    && (0.0..=100.).contains(&d.speed)
                    && d.lift.abs() <= 100.
                    && (0.001..=1.).contains(&d.radius)
                    && color_ok(d.color)
                    && (0.0..=1.).contains(&d.bounce)
                    && d.wind.length() <= 100.
                    && d.vortex.abs() <= 100.
                    && d.offset.length() <= 1000.,
                "invalid debris"
            );
        }
        Ok(())
    }
    pub(super) fn pending(&self, t: f32) -> bool {
        self.decals
            .iter()
            .any(|d| d.life == 0. || t < d.life + d.delay)
            || self.volumes.iter().any(|v| t < v.delay + v.life)
            || self.debris.as_ref().is_some_and(|d| t < d.delay + d.life)
    }
}
