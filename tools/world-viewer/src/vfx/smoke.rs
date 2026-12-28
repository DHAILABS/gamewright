//! A rising smoke as it is seen from afar: a few large puffs, placed by the clock alone. No
//! particle is kept for it, it throws no light and it needs no volume pass.
use super::{Effect, Shape, Vfx, Volume, smoothstep};
use crate::effects::{EffectMesh, EffectVertex};
use glam::{Mat4, Vec3, Vec4Swizzles, vec2, vec3};

/// Puffs of one smoke, alive at the same time.
pub(super) const PUFFS: u8 = 6;
/// The slowest that far smoke rises, in metres a second, and the longest that a puff lasts.
const RISE: f32 = 0.5;
const LONGEST: f32 = 8.;
/// The far form comes in and the near one goes out while the eye crosses these distances. The
/// near form is gone where placed effects stop (`EFFECTS_NEAR`).
const COMES: [f32; 2] = [28., 38.];
const GOES: [f32; 2] = [32., 40.];
/// The last part of the way to `Volume::far` in which it fades out.
const LAST: f32 = 0.15;
/// How much longer than wide a puff is, along its way, so that they run together as one plume.
const LONG: f32 = 1.4;
/// What a volume's shading makes of its colour on average (volume.wgsl).
const SHADE: f32 = 0.67;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Smoke {
    foot: Vec3,
    offset: Vec3,
    drift: Vec3,
    /// Half the width of a puff as it leaves and as it ends.
    radius: [f32; 2],
    life: f32,
    color: Vec3,
    alpha: f32,
    far: f32,
    pub strength: f32,
    seconds: f64,
    seed: u32,
}

/// The colour in which the near form of `effect` is seen: its volume's, and through that the
/// colour of the mist that rises in it, as far as the mist fills it.
fn seen_color(effect: &Effect, v: &Volume) -> Vec3 {
    let cloud = v.color * SHADE;
    let (mut sum, mut weight, mut wide) = (Vec3::ZERO, 0f32, 0f32);
    for l in effect.parts().0.layers.iter().filter(|l| l.shape == Shape::Mist) {
        for (c, size) in l.color.iter().zip(l.size) {
            sum += c.xyz() * c.w;
            weight += c.w;
            wide = wide.max(size);
        }
    }
    if weight <= 0. { return cloud; }
    // The mist rises in the middle: half the cloud is before it.
    let through = (-0.35 * v.density * v.radius.x).exp() * (wide / v.radius.x).min(1.);
    cloud.lerp(sum / weight, through)
}

impl Smoke {
    /// The far form of a recipe: of its first volume with a `far`, none without one.
    pub fn of(effect: &Effect) -> Option<Self> {
        let v = effect.parts().1.volumes.iter().find(|v| v.far > 0.)?;
        Some(Self::like(effect, v, v.far))
    }

    /// The smoke of `effect` as it is seen from afar, up to `far`: a recipe that has a volume and
    /// says nothing of its own about how far it is seen.
    pub fn lent(effect: &Effect, far: f32) -> Option<Self> {
        let volumes = &effect.parts().1.volumes;
        if volumes.iter().any(|v| v.far > 0.) { return None; }
        volumes.first().map(|v| Self::like(effect, v, far))
    }

    /// How many metres away it is seen.
    pub fn reach(&self) -> f32 {
        self.far
    }

    fn like(effect: &Effect, v: &Volume, far: f32) -> Self {
        let still = Self {
            foot: Vec3::ZERO,
            offset: v.offset,
            drift: v.drift,
            radius: [v.radius.x; 2],
            life: v.life,
            color: seen_color(effect, v),
            alpha: 0.95 * (1. - (-0.7 * v.density * v.radius.x).exp()),
            far,
            strength: 0.,
            seconds: 0.,
            seed: 0,
        };
        if v.drift.y * v.life < v.radius.y {
            // A cloud that stands over its place, as tall as the whole smoke. From afar the puffs
            // rise through it, from its foot and along its lean.
            let way = if v.offset.y > 0. { v.offset / v.offset.y } else { Vec3::Y };
            let half = v.radius.y;
            let life = (half * 2.).clamp(1., LONGEST);
            return Self {
                offset: v.offset - way * half,
                drift: way * (half * 2. / life),
                radius: [v.radius.x * 0.7, v.end_radius.x * 1.4],
                life,
                // It does not thin out on its way as a cloud that leaves does.
                alpha: still.alpha.sqrt(),
                ..still
            };
        }
        // A slow smoke would be a cloud at its foot from afar. It rises faster, along the same way.
        let drift = v.drift * (RISE / v.drift.y.max(0.01)).max(1.);
        let life = (v.life * 2.).min(LONGEST);
        let radius = v.radius.y * 0.8;
        Self {
            drift,
            // No wider than a quarter of its height, or a slow smoke would be a ball.
            radius: [radius, (v.end_radius.y * 1.7).min(drift.length() * life * 0.25).max(radius)],
            life,
            ..still
        }
    }

    /// This smoke over `foot` in one frame.
    pub fn over(&self, foot: Vec3, seconds: f64, seed: u32, strength: f32) -> Self {
        Self { foot, seconds, seed, strength, ..*self }
    }

    /// How much of the far form shows to an eye `distance` away. `volumes`: the near form's own
    /// smoke is drawn. Without it the puffs stay up close too.
    pub fn shown(&self, distance: f32, volumes: bool) -> f32 {
        let comes = if volumes { smoothstep(COMES[0], COMES[1], distance) } else { 1. };
        comes * (1. - smoothstep(self.far * (1. - LAST), self.far, distance))
    }

    /// How much of the near form shows.
    pub fn near(distance: f32) -> f32 {
        1. - smoothstep(GOES[0], GOES[1], distance)
    }

    /// Where its puffs are, how large, how dense, and their own number.
    fn puffs(&self, count: u32) -> impl Iterator<Item = (Vec3, f32, f32, u32)> + '_ {
        (0..count).map(move |k| {
            let turn = self.seconds / f64::from(self.life)
                + f64::from(k) / f64::from(count)
                + f64::from(self.seed % 997) / 997.;
            let own = (turn.floor() as i64 as u32).wrapping_mul(count).wrapping_add(k)
                .wrapping_add(self.seed).wrapping_mul(2_654_435_761);
            let u = turn.fract() as f32;
            let radius = self.radius[0] + (self.radius[1] - self.radius[0]) * u;
            let (sin, cos) = ((own >> 16) as f32 * 1e-4 + u * 3.).sin_cos();
            let at = self.foot + self.offset + self.drift * (u * self.life)
                + vec3(cos, 0., sin) * (0.35 * radius * u);
            let alpha = self.alpha * smoothstep(0., 0.16, u) * (1. - u).powf(1.2) * self.strength;
            (at, radius, alpha, own)
        })
    }
}

/// A smoke that a game sets itself, frame by frame (`Vfx::plumes`): only the far form, near too.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plume {
    pub foot: Vec3,
    /// Half its width at the foot, and how high it rises, in metres.
    pub wide: f32,
    pub tall: f32,
    /// Its colour in the light of the hour.
    pub color: Vec3,
    pub alpha: f32,
    /// How many metres away it is seen.
    pub far: f32,
    /// How much of it there is, from 0 to 1.
    pub strength: f32,
    pub seed: u32,
}

impl Vfx {
    /// Set the smokes of this frame, in place of the last frame's. An empty set takes them away.
    pub fn plumes(&mut self, eye: Vec3, seconds: f64, plumes: impl IntoIterator<Item = Plume>) {
        self.smokes.clear();
        for p in plumes {
            // A tall one takes its time: from afar a fast one looks like a fountain.
            let life = (p.tall / 0.7).clamp(1., LONGEST.max(p.tall / 2.5));
            let smoke = Smoke {
                foot: p.foot,
                offset: Vec3::ZERO,
                drift: vec3(0.3, 1., 0.1) * (p.tall / life),
                radius: [p.wide, (p.tall * 0.2).max(p.wide)],
                life,
                color: p.color,
                alpha: p.alpha,
                far: p.far,
                strength: 0.,
                seconds,
                seed: p.seed,
            };
            let strength = p.strength * smoke.shown(p.foot.distance(eye), false);
            if strength > 0.002 { self.smokes.push(Smoke { strength, ..smoke }); }
        }
    }
    pub(crate) fn smoking(&self) -> bool {
        !self.smokes.is_empty()
    }

    /// Draw the far smokes, the farthest first and before what the mesh holds already.
    pub(crate) fn smoke_quads(&self, view: Mat4, proj: Mat4, reduced: bool, mesh: &mut EffectMesh) {
        let planes = crate::scene::frustum(proj * view)
            .map(|p| p / p.truncate().length().max(f32::MIN_POSITIVE));
        let eye = view.inverse().w_axis.truncate();
        let (right, up) = (view.row(0).truncate(), view.row(1).truncate());
        let normal = right.cross(up);
        let mut puffs: Vec<(f32, Vec3, [Vec3; 2], [f32; 4], [f32; 4])> = Vec::with_capacity(self.smokes.len() * PUFFS as usize);
        for smoke in &self.smokes {
            let light = self.media_light.as_ref().map_or(Vec3::ONE, |m| m.at(smoke.foot + smoke.offset));
            let color = smoke.color * light;
            let way = (smoke.drift - normal * smoke.drift.dot(normal)).normalize_or(up);
            let side = way.cross(normal);
            for (at, radius, alpha, own) in smoke.puffs(u32::from(self.mist_layers.min(PUFFS))) {
                if alpha <= 0.002 || planes.iter().any(|p| p.dot(at.extend(1.)) < -radius * LONG * 1.5) {
                    continue;
                }
                // The still picture's rules are the other sprites': no churning, less of it.
                let (time, alpha) = if reduced { (0., alpha * 0.45) } else { ((smoke.seconds * 0.12).rem_euclid(512.) as f32, alpha) };
                let cell = [time, (own % 628) as f32 * 0.01, 1., 0.];
                puffs.push((at.distance_squared(eye), at, [side * radius, way * (radius * LONG)], color.extend(alpha).to_array(), cell));
            }
        }
        puffs.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut indices = Vec::with_capacity(puffs.len() * 6 + mesh.indices.len());
        for (_, at, [across, along], color, cell) in puffs {
            let first = mesh.vertices.len() as u32;
            for (x, y) in [(-1., 1.), (1., 1.), (1., -1.), (-1., -1.)] {
                mesh.vertices.push(EffectVertex {
                    pos: (at + across * x + along * y).to_array(),
                    uv: vec2(x * 0.5 + 0.5, 0.5 - y * 0.5).to_array(),
                    color,
                    cell,
                    // Shape::Mist (draw.rs).
                    mode_layer: [10., 0.],
                });
            }
            indices.extend([0, 1, 2, 0, 2, 3].map(|i| first + i));
        }
        mesh.alpha_indices += indices.len() as u32;
        indices.append(&mut mesh.indices);
        mesh.indices = indices;
    }
}
