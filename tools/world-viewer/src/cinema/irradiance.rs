//! Incrementally relight directional probes against the level's triangle BVH.
use super::*;
use crate::landscape::{
    bake::{BakeScene, Lighting},
    surface::Probe,
};
use glam::Vec3;

pub struct ProbeVolume {
    probes: Vec<Irradiance>,
    initialized: [bool; PROBES],
    next: usize,
}
impl ProbeVolume {
    pub fn new(centers: &[(Vec3, f32)]) -> Result<Self> {
        ensure!(
            (1..=PROBES).contains(&centers.len()),
            "expected 1..={PROBES} probes"
        );
        ensure!(
            centers
                .iter()
                .all(|(c, r)| c.is_finite() && r.is_finite() && *r > 0.),
            "invalid probe bounds"
        );
        Ok(Self {
            probes: centers
                .iter()
                .map(|&(center, radius)| Irradiance {
                    center,
                    radius,
                    ..Default::default()
                })
                .collect(),
            initialized: [false; PROBES],
            next: 0,
        })
    }
    /// Budget in probes, each tracing 256 cosine-weighted directions. The
    /// first capture is immediate. Later captures converge by blend per visit.
    pub fn update(
        &mut self,
        level: &BakeScene,
        frame: &Frame,
        budget: usize,
        bounces: u8,
        blend: f32,
    ) -> Result<()> {
        let env = frame.environment;
        ensure!(
            bounces <= 4 && (0.0..=1.).contains(&blend),
            "invalid light update"
        );
        let sun = Lighting {
            toward_sun: env.toward_sun.try_normalize().context("sun direction")?,
            sunlight: env.sunlight,
            sky: env.sky,
            bounces,
        };
        for _ in 0..budget.min(self.probes.len()) {
            let id = self.next;
            let probe = &mut self.probes[id];
            let mut seed = 0u32;
            let sample = Probe::bake(probe.center, probe.radius, |p, d| {
                seed = seed.wrapping_add(0x9e3779b9);
                level.trace_lit(p, d, sun, seed, &frame.lamps)
            })
            .context("invalid probe radiance")?;
            for (face, new) in probe.faces.iter_mut().zip(sample.faces) {
                *face = if self.initialized[id] {
                    face.lerp(new, blend)
                } else {
                    new
                };
            }
            self.initialized[id] = true;
            self.next = (id + 1) % self.probes.len();
        }
        Ok(())
    }
    pub fn apply(&self, env: &mut Environment) {
        env.probes.fill(Irradiance::default());
        for (i, probe) in self.probes.iter().enumerate() {
            if self.initialized[i] {
                env.probes[i] = *probe;
            }
        }
    }
}
