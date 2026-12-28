//! Low-frequency radiance probes and weathering. All effects default to off.
use glam::Vec3;
#[derive(Clone, Copy, Default, Debug)]
pub struct Probe {
    pub center: Vec3,
    pub radius: f32,
    pub faces: [Vec3; 6],
}
impl Probe {
    /// Integrate a caller's linear radiance field over six cosine-weighted lobes.
    pub fn bake(
        center: Vec3,
        radius: f32,
        mut trace: impl FnMut(Vec3, Vec3) -> Vec3,
    ) -> Option<Self> {
        if !center.is_finite() || !radius.is_finite() || radius <= 0. {
            return None;
        }
        let mut sums = [Vec3::ZERO; 6];
        let mut weights = [0.; 6];
        for i in 0..256 {
            let y = (i as f32 + 0.5) / 128. - 1.;
            let (s, c) = (i as f32 * 2.3999631).sin_cos();
            let r = (1. - y * y).sqrt();
            let dir = Vec3::new(r * c, y, r * s);
            let rgb = trace(center, dir);
            if !rgb.is_finite() || rgb.min_element() < 0. || rgb.max_element() > 65504. {
                return None;
            }
            for (j, d) in [dir.x, -dir.x, dir.y, -dir.y, dir.z, -dir.z]
                .into_iter()
                .enumerate()
            {
                sums[j] += rgb * d.max(0.);
                weights[j] += d.max(0.);
            }
        }
        Some(Self {
            center,
            radius,
            faces: std::array::from_fn(|i| sums[i] / weights[i]),
        })
    }
}
#[derive(Clone, Copy, Default, Debug)]
pub struct Surface {
    pub wetness: f32,
    pub snow: f32,
    pub damage: f32,
    pub frost_line: f32,
    pub mist: f32,
    pub mist_level: f32,
    pub indirect: f32,
    pub reflection: f32,
    pub probe: Probe,
}
impl Surface {
    pub fn transition(self, next: Self, t: f32) -> Self {
        let mix = |x: f32, y: f32| x + (y - x) * t.clamp(0., 1.);
        Self {
            wetness: mix(self.wetness, next.wetness),
            snow: mix(self.snow, next.snow),
            damage: mix(self.damage, next.damage),
            frost_line: mix(self.frost_line, next.frost_line),
            mist: mix(self.mist, next.mist),
            mist_level: mix(self.mist_level, next.mist_level),
            indirect: mix(self.indirect, next.indirect),
            reflection: mix(self.reflection, next.reflection),
            probe: Probe {
                center: self.probe.center.lerp(next.probe.center, t.clamp(0., 1.)),
                radius: mix(self.probe.radius, next.probe.radius),
                faces: std::array::from_fn(|i| {
                    self.probe.faces[i].lerp(next.probe.faces[i], t.clamp(0., 1.))
                }),
            },
        }
    }
    pub(super) fn pack(self, dst: &mut [f32]) {
        let unit = |v: f32| v.clamp(0., 1.);
        dst[..8].copy_from_slice(&[
            unit(self.wetness),
            unit(self.snow),
            unit(self.damage),
            self.frost_line,
            unit(self.mist),
            self.mist_level,
            unit(self.indirect),
            unit(self.reflection),
        ]);
        dst[8..12].copy_from_slice(&self.probe.center.extend(self.probe.radius).to_array());
        for (chunk, face) in dst[12..]
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(self.probe.faces)
        {
            chunk.copy_from_slice(&face.extend(0.).to_array())
        }
        if !dst.iter().all(|v| v.is_finite()) {
            dst.fill(0.)
        }
    }
}

/// A diffuse surface seen by a probe ray. Return None for sky.
#[derive(Clone, Copy)]
pub struct Bounce {
    pub point: Vec3,
    pub normal: Vec3,
    pub albedo: Vec3,
    pub emission: Vec3,
}
impl Probe {
    /// Reintegrate a single bounce from a directional source and sky.
    /// The scene supplies nearest intersections and a sun visibility query.
    pub fn relight(
        &mut self,
        toward_sun: Vec3,
        sunlight: Vec3,
        sky: Vec3,
        mut hit: impl FnMut(Vec3, Vec3) -> Option<Bounce>,
        mut visible: impl FnMut(Vec3, Vec3) -> bool,
    ) -> Result<(), &'static str> {
        let sun = toward_sun.try_normalize().ok_or("invalid sun")?;
        if !sunlight.is_finite()
            || !sky.is_finite()
            || sunlight.min_element() < 0.
            || sky.min_element() < 0.
        {
            return Err("invalid illumination");
        }
        let next = Self::bake(self.center, self.radius, |o, d| {
            let Some(b) = hit(o, d) else { return sky };
            let Some(n) = b.normal.try_normalize() else {
                return Vec3::NAN;
            };
            if !b.point.is_finite() || !b.albedo.is_finite() || !b.emission.is_finite() {
                return Vec3::NAN;
            }
            let cosine = n.dot(sun).max(0.);
            let light = if cosine > 0. && visible(b.point + n * 0.001, sun) {
                sunlight * cosine
            } else {
                Vec3::ZERO
            };
            b.emission
                + b.albedo.clamp(Vec3::ZERO, Vec3::ONE) * (sky + light / std::f32::consts::PI)
        })
        .ok_or("invalid bounce sample")?;
        *self = next;
        Ok(())
    }
}
/// Seven additional probes blend with the surface's primary probe.
pub const EXTRA_PROBES: usize = 7;
pub(super) fn pack_probes(probes: &[Probe; EXTRA_PROBES], dst: &mut [f32]) {
    for (p, row) in probes.iter().zip(dst.chunks_exact_mut(28)) {
        if !p.center.is_finite()
            || !p.radius.is_finite()
            || p.radius <= 0.
            || p.faces
                .iter()
                .any(|v| !v.is_finite() || v.min_element() < 0. || v.max_element() > 65504.)
        {
            continue;
        }
        row[..4].copy_from_slice(&p.center.extend(p.radius).to_array());
        for (face, rgb) in p.faces.iter().zip(row[4..].chunks_exact_mut(4)) {
            rgb[..3].copy_from_slice(&face.to_array());
        }
    }
}
