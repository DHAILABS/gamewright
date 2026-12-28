//! Nested cues are flattened and validated once before playback.
use super::{Effect, Handle, MAX_SYSTEMS, Vec3, Vfx};
use anyhow::{Result, ensure};
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Quality {
    Low,
    Medium,
    #[default]
    High,
}
impl Vfx {
    /// Set global caps, preserving active casts. Apply at a frame boundary.
    pub fn quality(&mut self, quality: Quality) {
        (
            self.field_budget,
            self.volume_budget,
            self.volume_steps,
            self.debris_budget,
        ) = match quality {
            Quality::Low => (16, 0, 4, 0),
            Quality::Medium => (96, 3, 10, 8192),
            Quality::High => (256, 8, 20, 32768),
        };
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Parameters {
    pub delay: f32,
    pub tint: Vec3,
    pub scale: f32,
    pub density: f32,
}
impl Default for Parameters {
    fn default() -> Self {
        Self {
            delay: 0.,
            tint: Vec3::ONE,
            scale: 1.,
            density: 1.,
        }
    }
}
impl Parameters {
    fn combine(self, child: Self) -> Result<Self> {
        ensure!(
            child.delay >= 0.
                && child.scale > 0.
                && child.density >= 0.
                && child.tint.is_finite()
                && child.tint.min_element() >= 0.,
            "invalid cue parameters"
        );
        let p = Self {
            delay: self.delay + child.delay,
            tint: self.tint * child.tint,
            scale: self.scale * child.scale,
            density: self.density * child.density,
        };
        ensure!(
            p.delay <= 120.
                && (0.001..=100.).contains(&p.scale)
                && p.density <= 16.
                && p.tint.max_element() <= 128.,
            "cue parameters outside range"
        );
        Ok(p)
    }
}
/// Children inherit the parent's relative start, linear tint, size and density.
#[derive(Default, Clone)]
pub struct Cue {
    pub params: Parameters,
    pub effect: Option<Effect>,
    pub children: Vec<Cue>,
}
impl Cue {
    pub fn preset(name: &str, delay: f32) -> Result<Self> {
        Ok(Self {
            params: Parameters {
                delay,
                ..Default::default()
            },
            effect: Some(Effect::preset(name)?),
            children: vec![],
        })
    }
    pub fn compile(&self, quality: Quality, distance: f32) -> Result<Score> {
        ensure!(
            distance.is_finite() && distance >= 0.,
            "invalid view distance"
        );
        let density = match quality {
            Quality::Low => 0.25,
            Quality::Medium => 0.55,
            Quality::High => 1.,
        } / (1. + (distance / 32.).powi(2));
        let mut effects = vec![];
        self.flatten(
            Parameters {
                density,
                ..Default::default()
            },
            0,
            &mut effects,
        )?;
        ensure!(!effects.is_empty(), "empty cue");
        Ok(Score(effects))
    }
    fn flatten(&self, parent: Parameters, depth: u8, out: &mut Vec<(Effect, f32)>) -> Result<()> {
        ensure!(
            depth < 16 && out.len() < MAX_SYSTEMS,
            "cue exceeds depth or cast limit"
        );
        let p = parent.combine(self.params)?;
        if let Some(fx) = &self.effect {
            let tint = p.tint.extend(1.);
            let count = |n: u32| {
                if n == 0 {
                    0
                } else {
                    ((n as f32 * p.density).round() as u32).max(1)
                }
            };
            out.push((
                fx.tuned(|r, a| {
                    r.height *= p.scale;
                    for l in &mut r.layers {
                        if l.anchor != super::Anchor::Contact {
                            l.delay += p.delay;
                        }
                        l.offset *= p.scale;
                        l.spread *= p.scale;
                        l.scatter *= p.scale;
                        l.velocity *= p.scale;
                        l.radial *= p.scale;
                        l.gravity *= p.scale;
                        for v in &mut l.size {
                            *v *= p.scale;
                        }
                        for c in &mut l.color {
                            *c *= tint;
                        }
                        l.burst = count(l.burst);
                        l.rate *= p.density;
                    }
                    for f in &mut r.fields {
                        f.delay += p.delay;
                        f.blocks = count(f.blocks);
                        f.color *= tint;
                        f.offset *= p.scale;
                        f.spread *= p.scale;
                        f.drift *= p.scale;
                        f.radius *= p.scale;
                    }
                    for v in &mut a.volumes {
                        v.delay += p.delay;
                        v.color *= p.tint;
                        v.radius *= p.scale;
                        v.end_radius *= p.scale;
                        v.offset *= p.scale;
                        v.drift *= p.scale;
                    }
                    for d in &mut a.decals {
                        d.delay += p.delay;
                        d.color *= tint;
                        d.radius *= p.scale;
                        d.depth *= p.scale;
                        d.material.relief *= p.scale;
                        d.material.emission *= p.tint;
                    }
                    if let Some(d) = &mut a.debris {
                        d.delay += p.delay;
                        d.count = count(d.count);
                        d.color *= p.tint;
                        d.radius *= p.scale;
                        d.speed *= p.scale;
                        d.offset *= p.scale;
                        d.lift *= p.scale;
                    }
                })?,
                p.delay,
            ));
        }
        for child in &self.children {
            child.flatten(p, depth + 1, out)?;
        }
        Ok(())
    }
}
pub struct Score(Vec<(Effect, f32)>);
impl Score {
    /// Cast all layers or none. Carry the returned handles to retarget or stop the group.
    pub fn play(&self, v: &mut Vfx, from: Vec3, to: Vec3, seed: u32) -> Option<Vec<Handle>> {
        if !from.is_finite() || !to.is_finite() || self.0.len() > v.ordinary_slots() {
            return None;
        }
        self.0
            .iter()
            .enumerate()
            .map(|(i, (fx, start))| {
                let id = v.play(fx, from, to, seed.wrapping_add(i as u32))?;
                v.casts.last_mut()?.flight_start = *start;
                Some(id)
            })
            .collect()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inheritance_distance_and_limits() -> Result<()> {
        let mut parent = Cue::preset("ward", 0.2)?;
        parent.params.scale = 2.;
        parent.params.tint = Vec3::new(1., 0.25, 0.5);
        parent.children.push(Cue::preset("shatter", 0.3)?);
        parent.children.push(Cue::preset("molten_cracks", 0.4)?);
        let close = parent.compile(Quality::High, 0.)?;
        let cracks = &close.0[2].0.1.decals[0];
        let original = &parent.children[1].effect.as_ref().unwrap().1.decals[0];
        assert_eq!(
            cracks.material.emission,
            original.material.emission * parent.params.tint
        );
        assert_eq!(
            cracks.material.relief,
            original.material.relief * parent.params.scale
        );
        let far = parent.compile(Quality::Low, 75.)?;
        let debris = |s: &Score| s.0[1].0.1.debris.clone().unwrap();
        assert_eq!(
            debris(&close).delay,
            0.5 + parent.children[0]
                .effect
                .as_ref()
                .unwrap()
                .1
                .debris
                .as_ref()
                .unwrap()
                .delay
        );
        assert!(debris(&far).count < debris(&close).count);
        assert_eq!(close.0[0].0.0.layers[0].size[1], 3.88);
        assert_eq!(close.0[0].0.0.layers[0].color[0].y, 0.75);
        let mut v = Vfx::default();
        v.quality(Quality::Low);
        let ids = close.play(&mut v, Vec3::ZERO, Vec3::X, 3).unwrap();
        v.advance(0.15);
        assert_eq!(v.stats().alive, 0);
        v.advance(0.2);
        assert!(v.stats().alive > 0);
        for id in ids {
            v.stop(id, true);
        }
        for _ in 0..127 {
            v.play(&close.0[0].0, Vec3::ZERO, Vec3::X, 1);
        }
        assert!(close.play(&mut v, Vec3::ZERO, Vec3::X, 3).is_none());
        assert_eq!(v.stats().systems, 127);
        Ok(())
    }
}

#[test]
fn delayed_flight_begins_at_source() {
    let cue = Cue::preset("sunshot", 0.7)
        .unwrap()
        .compile(Quality::High, 0.)
        .unwrap();
    let mut v = Vfx::default();
    cue.play(&mut v, Vec3::ZERO, Vec3::X * 10., 4).unwrap();
    v.advance(0.5);
    v.advance(0.22);
    assert!(v.casts[0].particles[0].p.x < 1.);
}
