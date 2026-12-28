use super::*;
use crate::lights::Light;

fn sample(p: &Particle, l: &Layer) -> (f32, Vec4) {
    let t = (p.age / p.life).min(1.) * 2.;
    let i = usize::from(t >= 1.);
    let f = t - i as f32;
    (
        l.size[i] + (l.size[i + 1] - l.size[i]) * f,
        l.color[i].lerp(l.color[i + 1], f),
    )
}
impl Vfx {
    pub(crate) fn active(&self) -> bool {
        !self.casts.is_empty() || !self.motes.is_empty()
    }
    /// The effects' own light, from those nearest to `focus`.
    pub(crate) fn lights(&self, lights: &mut Vec<Light>, focus: Vec3, reduced: bool) {
        if reduced {
            return;
        }
        let mut near: Vec<_> = self
            .casts
            .iter()
            .flat_map(|c| c.particles.iter().map(move |p| (p, &c.effect.0.layers[p.layer], c.strength)))
            .filter(|(_, l, strength)| l.light * strength > 0.)
            .collect();
        near.sort_by(|(a, ..), (b, ..)| a.p.distance_squared(focus).total_cmp(&b.p.distance_squared(focus)));
        for (p, l, strength) in near.into_iter().take(self.light_budget) {
            let (_, v) = sample(p, l);
            lights.push(Light::point(
                p.p + Vec3::Y * 0.42,
                self.light_reach,
                v.truncate() * v.w * l.light * strength,
            ));
        }
    }
    pub(crate) fn instances(
        &self,
        view: glam::Mat4,
        proj: glam::Mat4,
        reduced: bool,
    ) -> Vec<[[f32; 4]; 4]> {
        self.partitioned(view, proj, reduced, None)
    }
    pub(crate) fn partitioned(
        &self, view: glam::Mat4, proj: glam::Mat4, reduced: bool,
        mut soft: Option<(f32, &mut Vec<[[f32; 4]; 4]>)>,
    ) -> Vec<[[f32; 4]; 4]> {
        let planes = crate::scene::frustum(proj * view)
            .map(|p| p / p.truncate().length().max(f32::MIN_POSITIVE));
        let right = view.row(0).truncate();
        let up = view.row(1).truncate();
        let mut instances = Vec::with_capacity(self.stats().alive);
        let normal = right.cross(up);
        for c in &self.casts {
            for p in &c.particles {
                let l = &c.effect.0.layers[p.layer];
                // Spread the chosen layers across the plume. The first is
                // always drawn, including a single puff from a short vent.
                if p.mist_slot != 0 && self.mist_layers < smoke::PUFFS
                    && p.mist_slot * self.mist_layers % smoke::PUFFS >= self.mist_layers { continue; }
                if reduced && (l.detail || l.shape == Shape::Bolt) {
                    continue;
                }
                let (s, mut color) = sample(p, l);
                color.w *= c.strength;
                if s <= 0. || color.w <= 0. {
                    continue;
                }
                let mut center = p.p;
                let peak = l.size[0].max(l.size[1]).max(l.size[2]);
                // Radius of the picture's height at this depth, over the layer's own largest.
                let depth = -view.transform_point3(center).z;
                let s = s * (l.seen * 2. * depth.max(0.) / proj.y_axis.y.abs() / peak).max(1.);
                let time = if reduced {
                    color.w *= 0.45;
                    0.
                } else {
                    p.age
                };
                let (sin, cos) = (time * l.spin).sin_cos();
                let (x, y, mode) = match l.shape {
                    Shape::Bolt | Shape::Beam => {
                        let axis = (c.from - center) * 0.5;
                        center += axis;
                        (
                            axis.cross(normal).normalize_or(right) * s,
                            axis,
                            if l.shape == Shape::Beam { 11. } else { 9. },
                        )
                    }
                    Shape::Spark => {
                        let v = p.v - normal * p.v.dot(normal);
                        let dir = v.normalize_or(up);
                        (
                            dir.cross(normal) * s,
                            dir * (s + v.length() * l.stretch),
                            4.,
                        )
                    }
                    Shape::Ball | Shape::Shard => {
                        let way = if l.follow && l.anchor == Anchor::Flight { c.way() } else { p.v };
                        let mut way = way.normalize_or(up);
                        // Something thrown turns end over end.
                        if l.spin != 0. && l.orbit == 0. {
                            let side = way.cross(Vec3::Y).normalize_or(right);
                            way = glam::Quat::from_axis_angle(side, -time * l.spin) * way;
                        }
                        let flat = way - normal * way.dot(normal);
                        let front = flat.normalize_or(up);
                        // Only the length shortens when it flies away from the eye, and never to nothing:
                        // the head keeps its shape and trails something from every side.
                        let mut long = l.stretch.max(1.) - 1.;
                        if l.shape == Shape::Ball && l.follow && l.anchor == Anchor::Flight {
                            // No tail is longer than the way behind it: what has just left is only a head.
                            long = long.min(0.42 * c.from.distance(p.p) / s);
                        }
                        let half = 1. + long * flat.length().max(0.38);
                        center -= front * (s * (half - 1.));
                        (
                            front.cross(normal) * s,
                            -front * (s * half),
                            if l.shape == Shape::Ball { 12. } else { 13. },
                        )
                    }
                    Shape::Wave | Shape::Sigil => {
                        let x = Vec3::new(cos, 0., sin) * s;
                        // A ring that flies stands across its flight.
                        let plane = if l.follow && l.anchor == Anchor::Flight {
                            glam::Quat::from_rotation_arc(Vec3::Y, c.way().normalize_or(Vec3::Y))
                        } else {
                            c.plane
                        };
                        (
                            plane * x,
                            plane * x.cross(Vec3::Y),
                            if l.shape == Shape::Wave { 6. } else { 7. },
                        )
                    }
                    _ => (
                        (right * cos + up * sin) * s,
                        (up * cos - right * sin) * s,
                        match l.shape {
                            Shape::Star => 8.,
                            Shape::Plasma => 5.,
                            Shape::Mist => 10.,
                            _ => 4.,
                        },
                    ),
                };
                let radius = (x.length_squared() + y.length_squared()).sqrt();
                if planes
                    .iter()
                    .any(|plane| plane.dot(center.extend(1.)) < -radius)
                {
                    continue;
                }
                // Keep cues, sparks and fine detail at the scene resolution.
                // A glow needs samples across its core, mist across its noise.
                let mut out = &mut instances;
                if !c.cue && matches!(l.shape, Shape::Mist | Shape::Glow)
                    && let Some((height, broad)) = &mut soft {
                    let diameter = s * proj.y_axis.y.abs() * *height;
                    let features = if l.shape == Shape::Mist { 2. * 2.3 * 2.1_f32.powi(3) } else { 4. };
                    if diameter >= 2. * features * depth {
                        out = &mut **broad;
                    }
                }
                out.push([
                    center.extend(mode).to_array(),
                    x.extend(time).to_array(),
                    y.extend(p.phase).to_array(),
                    color.to_array(),
                ]);
            }
        }
        instances
    }
}

impl Vfx {
    pub(crate) fn fields(&self, vp: glam::Mat4, rows: &mut Vec<[[f32; 4]; 4]>) {
        let mut left = self.field_budget.min(1024);
        if !self.detail || left == 0 {
            return;
        }
        let planes =
            crate::scene::frustum(vp).map(|p| p / p.truncate().length().max(f32::MIN_POSITIVE));
        rows.extend(self.motes.iter().filter(|m| {
            let [x, y, z, _] = m[0];
            let reach = m[2][0].abs().hypot(m[2][2]);
            planes.iter().all(|p| p.dot(Vec4::new(x, y, z, 1.)) >= -reach)
        }));
        for c in &self.casts {
            if c.stopped {
                continue;
            }
            for (i, f) in c.effect.0.fields.iter().enumerate() {
                let t = c.tick as f32 * DT - f.delay;
                if !(0.0..f.duration).contains(&t) {
                    continue;
                }
                let origin = c.to + f.offset;
                let radius = f.spread + f.drift.length() * f.cycle + 2. * f.curl + 2. * f.radius;
                if planes.iter().any(|p| p.dot(origin.extend(1.)) < -radius) {
                    continue;
                }
                let mut color = f.color;
                color.w *= (t.min(f.duration - t) * 4.).clamp(0., 1.) * c.strength;
                // Keep cyclic shader time precise during long sessions.
                let phase = if f.duration.is_infinite() {
                    ((f64::from(c.tick) / f64::from(HZ) - f64::from(f.delay))
                        .rem_euclid(f64::from(f.cycle))) as f32
                } else { t };
                // A negative radius flags shaft dust for vs_field. Other
                // recipes keep their authored sizes even at close range.
                let size = if c.shaft_dust { -f.radius } else { f.radius };
                for j in 0..f.blocks {
                    let seed = (c.field_seed.wrapping_mul(2654435761) >> 10) + i as u32 * 1024 + j;
                    rows.push([
                        origin.extend(phase).to_array(),
                        f.drift.extend(seed as f32).to_array(),
                        [f.spread, f.cycle, f.curl, size],
                        color.to_array(),
                    ]);
                    left -= 1;
                    if left == 0 {
                        return;
                    }
                }
            }
        }
    }
}
