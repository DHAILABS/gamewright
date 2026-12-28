//! Rings and circles on the ground as thin bands of their own, for the simple lighting, whose
//! ground program has no marks. They cost the points of their ink and nothing else: neither the
//! ground nor what stands on it is drawn again. They lie on the floor that is walked on, and
//! don't climb what stands there. Only `Target`, `Arcs`, `Studs` and `Hoop` have this form;
//! a mark with another pattern names one of them in `Decal::flat`.
use super::{DT, Pattern, Vfx, decal::Decal};
use crate::effects::{EffectMesh, EffectVertex};
use glam::{Mat4, Vec2, Vec3, vec2, vec3};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, TAU};

/// So high over the floor the bands lie, and so much nearer to the eye than they are, along the
/// line of sight: small bumps don't break them, and they don't move in the picture.
const LIFT_M: f32 = 0.03;
const NEARER_M: f32 = 0.08;
/// A floor farther than this from the mark's own plane, or than the mark is deep, is another floor.
const STEP_M: f32 = 0.5;
/// As many marks as the ground's program takes.
const MOST: usize = 16;

/// Pictures after which a mark that lies partly over nothing asks again, for land that came since.
const AGAIN: u8 = 30;

/// The floor under one mark, all the way round, over its middle. NaN where there is none.
#[derive(Clone, Debug)]
pub(crate) struct Laid {
    decal: usize,
    at: Vec3,
    normal: Vec3,
    heights: Vec<f32>,
    /// Pictures since the floor was asked for. Only counted while a height is missing.
    since: u8,
}

/// Where the line of a mark's flat form runs, as a part of its radius. None for one without this form.
fn line(d: &Decal) -> Option<f32> {
    match d.flat_form()? {
        Pattern::Target => Some(0.83),
        Pattern::Arcs | Pattern::Studs => Some(0.8),
        Pattern::Hoop => Some((0.985 - 0.05 / d.radius).max(0.2)),
        _ => None,
    }
}
fn pieces(radius: f32) -> usize {
    ((radius * 16.) as usize).clamp(64, 192)
}
/// How the plane of a mark rises towards +X and +Z.
fn slope(normal: Vec3) -> Vec2 {
    -vec2(normal.x, normal.z) / normal.y.max(0.3)
}

impl Vfx {
    /// Lay the flat marks on the floor. `floor` gives the height of the floor under a point that is
    /// nearest to the point's own height. Once a frame; marks that stay where they are ask nothing,
    /// but now and then while they lie partly over nothing.
    pub fn lay(&mut self, floor: &dyn Fn(Vec3) -> Option<f32>) {
        for c in &mut self.casts {
            for (i, d) in c.effect.1.decals.iter().enumerate() {
                let Some(r) = line(d) else { continue };
                let normal = c.normal.unwrap_or(d.normal).normalize();
                let old = c.laid.iter().position(|l| l.decal == i);
                if let Some(o) = old {
                    let l = &mut c.laid[o];
                    if l.at.distance_squared(c.to) < 1e-4 && l.normal.dot(normal) > 0.9999 {
                        if !l.heights.iter().any(|h| h.is_nan()) { continue; }
                        l.since += 1;
                        if l.since < AGAIN { continue; }
                    }
                }
                let (n, slope) = (pieces(d.radius), slope(normal));
                let heights = (0..n).map(|k| {
                    let out = Vec2::from_angle(k as f32 * TAU / n as f32) * (r * d.radius);
                    let plane = slope.dot(out);
                    floor(c.to + vec3(out.x, 0., out.y)).map(|y| y - c.to.y)
                        .filter(|y| (y - plane).abs() <= d.depth.max(STEP_M))
                        .unwrap_or(f32::NAN)
                }).collect();
                let laid = Laid { decal: i, at: c.to, normal, heights, since: 0 };
                match old {
                    Some(o) => c.laid[o] = laid,
                    None => c.laid.push(laid),
                }
            }
        }
    }

    /// Whether any mark has this form.
    pub(crate) fn rings(&self) -> bool {
        self.casts.iter().any(|c| !c.stopped && c.effect.1.decals.iter().any(|d| line(d).is_some()))
    }

    /// The bands of all marks, before what `mesh` has. `pixel` is the size of a pixel a metre away.
    pub(crate) fn flat_marks(&self, eye: Vec3, vp: Mat4, pixel: f32, mesh: &mut EffectMesh) {
        let planes = crate::scene::frustum(vp).map(|p| p / p.truncate().length().max(f32::MIN_POSITIVE));
        let (mut indices, mut count) = (Vec::new(), 0);
        for c in self.casts.iter().rev().filter(|c| !c.stopped) {
            for (i, d) in c.effect.1.decals.iter().enumerate().rev() {
                let age = c.tick as f32 * DT - d.delay;
                let Some(line) = line(d) else { continue };
                if age < 0. || (d.life > 0. && age >= d.life) || count == MOST
                    || planes.iter().any(|p| p.dot(c.to.extend(1.)) < -d.radius.hypot(d.depth))
                {
                    continue;
                }
                count += 1;
                let mut color = d.color;
                if d.life > 0. && d.fade > 0. {
                    color.w *= ((d.life - age) / d.fade.min(d.life)).min(1.);
                }
                let laid = c.laid.iter().find(|l| l.decal == i);
                Pen {
                    eye, pixel, at: c.to, radius: d.radius, line, color: color.to_array(),
                    turn: d.rotation + age * d.spin,
                    slope: slope(c.normal.unwrap_or(d.normal).normalize()),
                    heights: laid.map_or(&[], |l| &l.heights),
                    vertices: &mut mesh.vertices, indices: &mut indices,
                }.draw(d.flat_form().unwrap_or(&d.pattern));
            }
        }
        // They lie on the ground: smoke and all else is drawn over them.
        mesh.alpha_indices += indices.len() as u32;
        indices.append(&mut mesh.indices);
        mesh.indices = indices;
    }
}

/// Draws one mark. Angles are the pattern's own and lengths are parts of its radius.
struct Pen<'a> {
    eye: Vec3,
    pixel: f32,
    at: Vec3,
    radius: f32,
    line: f32,
    color: [f32; 4],
    turn: f32,
    slope: Vec2,
    heights: &'a [f32],
    vertices: &'a mut Vec<EffectVertex>,
    indices: &'a mut Vec<u32>,
}
impl Pen<'_> {
    /// The forms of decal.wgsl.
    fn draw(&mut self, pattern: &Pattern) {
        let metre = 1. / self.radius;
        match pattern {
            Pattern::Target => {
                self.arc([0., TAU], 0.83, |_| 0.0165, 1.03, 1.);
                self.arc([0., TAU], 0.76, |_| 0.006, 1.03, 1.);
                for k in 0..12 {
                    self.tooth(k as f32 * TAU / 12., [0.71, 0.91], 0.0163);
                }
            }
            Pattern::Hoop => {
                self.arc([0., TAU], self.line, |_| metre * 0.032, 0.22, 1.);
                self.arc([0., TAU], self.line - metre * 0.12, |_| metre * 0.014, 0.22, 0.6);
            }
            _ => {
                let arcs = *pattern == Pattern::Arcs;
                for k in 0..4 {
                    let corner = FRAC_PI_4 + k as f32 * FRAC_PI_2;
                    if arcs {
                        // It swells towards its middle and leaves room for the diamonds.
                        self.arc([corner + 0.36, corner + FRAC_PI_2 - 0.36], self.line, |t| {
                            let s = (2. * t.min(1. - t)).clamp(0., 1.);
                            0.04 + 0.058 * s * s * (3. - 2. * s)
                        }, 0.22, 1.);
                    }
                    self.diamond(corner, if arcs { 0.17 } else { 0.12 });
                }
            }
        }
    }
    fn point(&self, angle: f32, r: f32) -> Vec3 {
        let angle = angle - self.turn;
        let out = Vec2::from_angle(angle) * (r * self.radius);
        let y = if self.heights.is_empty() { self.slope.dot(out) } else {
            let n = self.heights.len();
            let k = (angle / TAU).rem_euclid(1.) * n as f32;
            let (a, b) = (self.heights[k as usize % n], self.heights[(k as usize + 1) % n]);
            let line = Vec2::from_angle(angle) * (self.line * self.radius);
            a + (b - a) * k.fract() + self.slope.dot(out - line)
        };
        self.at + vec3(out.x, y + LIFT_M, out.y)
    }
    /// A pixel at `p`, measured on the floor along `way`, as a part of the radius.
    fn pixel_at(&self, p: Vec3, way: Vec3) -> f32 {
        let to = self.eye - p;
        let along = to.normalize_or(Vec3::Y).dot(way.normalize_or(Vec3::X));
        self.pixel * to.length() / (1. - along * along).max(0.).sqrt().max(0.1) / self.radius
    }
    fn vertex(&mut self, p: Vec3, across: f32, alpha: f32) -> u32 {
        let to = self.eye - p;
        let far = to.length().max(1e-4);
        let [r, g, b, a] = self.color;
        self.vertices.push(EffectVertex {
            pos: (p + to * ((NEARER_M / far).min(0.5))).to_array(),
            uv: [0., across],
            color: [r, g, b, a * alpha],
            cell: [0.; 4],
            // MODE_SOFT_STRIP: full in the middle, nothing at both edges.
            mode_layer: [0., 0.],
        });
        self.vertices.len() as u32 - 1
    }
    /// A band through `columns`, each four points across it. It breaks where there is no floor.
    fn strip(&mut self, columns: impl IntoIterator<Item = ([Vec3; 4], f32)>) {
        let mut last: Option<[u32; 4]> = None;
        for (points, alpha) in columns {
            if points.iter().any(|p| !p.is_finite()) {
                last = None;
                continue;
            }
            let now = [0, 1, 2, 3].map(|i| self.vertex(points[i], [0., 0.5, 0.5, 1.][i], alpha));
            if let Some(last) = last {
                for i in 0..3 {
                    self.indices.extend([last[i], now[i], now[i + 1], last[i], now[i + 1], last[i + 1]]);
                }
            }
            last = Some(now);
        }
    }
    /// Offsets of a line `half` wide to each side whose edge is `soft` parts of that, and its
    /// strength. It stays about a pixel wide far away.
    fn stroke(half: f32, soft: f32, pixel: f32) -> ([f32; 4], f32) {
        let soft = pixel.max(half * soft);
        let (inner, outer) = ((half - soft * 0.5).max(0.), half + soft * 0.5);
        ([-outer, -inner, inner, outer], (half * 2. / pixel.max(1e-5)).min(1.))
    }
    fn arc(&mut self, [from, to]: [f32; 2], r: f32, half: impl Fn(f32) -> f32, soft: f32, alpha: f32) {
        let n = ((to - from) / TAU * pieces(self.radius) as f32).ceil().max(2.) as usize;
        let columns: Vec<_> = (0..=n).map(|k| {
            let t = k as f32 / n as f32;
            let angle = from + (to - from) * t;
            let p = self.point(angle, r);
            let (off, thin) = Self::stroke(half(t), soft, self.pixel_at(p, self.point(angle, r + 0.05) - p));
            (off.map(|o| self.point(angle, (r + o).max(0.))), alpha * thin)
        }).collect();
        self.strip(columns);
    }
    fn tooth(&mut self, angle: f32, radii: [f32; 2], half: f32) {
        let columns = radii.map(|r| {
            let p = self.point(angle, r);
            let (off, thin) = Self::stroke(half, 1.03, self.pixel_at(p, self.point(angle + 0.05, r) - p));
            (off.map(|o| self.point(angle + o / r, r)), thin)
        });
        self.strip(columns);
    }
    fn diamond(&mut self, angle: f32, half: f32) {
        let r = self.line;
        let p = self.point(angle, r);
        let half = half.max(self.pixel_at(p, self.point(angle, r + 0.05) - p)).min(r * 0.9);
        let side = (half / r).asin();
        let points = [(0., half), (side, 0.), (0., -half), (-side, 0.)].map(|(a, o)| self.point(angle + a, r + o));
        if points.iter().all(|p| p.is_finite()) {
            let [a, b, c, d] = points.map(|p| self.vertex(p, 0.5, 1.));
            self.indices.extend([a, b, c, a, c, d]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vfx::Effect;

    const EYE: Vec3 = Vec3::new(0., 40., 0.);
    fn mark(pattern: Pattern, radius: f32) -> Effect {
        Effect::preset("target").unwrap().tuned(|_, a| {
            let d = &mut a.decals[0];
            (d.pattern, d.radius, d.life, d.fade, d.depth) = (pattern.clone(), radius, 0., 0., 0.32);
        }).unwrap()
    }
    fn see(v: &Vfx) -> EffectMesh {
        let vp = Mat4::perspective_rh(1., 1., 0.1, 100.) * Mat4::look_to_rh(EYE, -Vec3::Y, Vec3::Z);
        let mut mesh = EffectMesh::default();
        v.flat_marks(EYE, vp, 0.001, &mut mesh);
        assert_eq!(mesh.alpha_indices as usize, mesh.indices.len());
        assert!(mesh.indices.iter().all(|&i| (i as usize) < mesh.vertices.len()));
        mesh
    }
    /// The corners as they lie, without the step towards the eye.
    fn corners(mesh: &EffectMesh) -> Vec<Vec3> {
        mesh.vertices.iter().map(|v| {
            let p = Vec3::from(v.pos);
            p + (p - EYE).normalize() * NEARER_M
        }).collect()
    }

    #[test]
    fn flat_rings_lie_on_the_floor_that_is_walked_on() {
        let mut v = Vfx::default();
        let scorch = v.play(&mark(Pattern::Scorch, 1.), Vec3::ZERO, Vec3::ZERO, 0).unwrap();
        assert!(!v.rings() && see(&v).indices.is_empty());
        v.stop(scorch, true);
        for (pattern, radius, least, most) in [(Pattern::Target, 0.9, 0.70, 0.93), (Pattern::Arcs, 0.9, 0.62, 0.98),
            (Pattern::Studs, 0.9, 0.67, 0.93), (Pattern::Hoop, 6., 0.95, 0.99)] {
            let at = vec3(1., 3., 0.);
            let id = v.play(&mark(pattern.clone(), radius), at, at, 0).unwrap();
            assert!(v.rings());
            // Bare, it lies in its plane.
            for p in corners(&see(&v)) {
                let out = vec2(p.x - at.x, p.z - at.z).length() / radius;
                assert!((least..=most).contains(&out), "{pattern:?}: {out}");
                assert!((p.y - at.y - LIFT_M).abs() < 1e-3);
            }
            // Of the ground and a floor over it, it takes its own. Beyond z = 0.3 that goes a step up.
            v.lay(&|p| {
                let floors = [0., if p.z > 0.3 { 3.2 } else { 3. }];
                floors.into_iter().min_by(|a, b| (a - p.y).abs().total_cmp(&(b - p.y).abs()))
            });
            let mesh = see(&v);
            assert!(mesh.indices.len() / 3 < 1300);
            for p in corners(&mesh) {
                assert!((2.99..3.24).contains(&p.y), "{pattern:?}: {p}");
                if p.z > 0.8 { assert!((p.y - 3.2 - LIFT_M).abs() < 1e-3); }
            }
            // Where the floor ends it stops, and no band hangs over the edge.
            v.retarget(id, at - Vec3::X, at - Vec3::X);
            v.lay(&|p| (p.x < 0.2).then_some(3.).or(Some(-5.)));
            let mesh = see(&v);
            assert!(!mesh.indices.is_empty());
            assert!(corners(&mesh).iter().all(|p| p.x < 0.35 && p.y > 2.9), "{pattern:?}");
            v.stop(id, true);
            assert!(!v.rings() && see(&v).indices.is_empty());
        }
    }

    #[test]
    fn a_painted_mark_is_drawn_in_the_flat_form_it_names() {
        let shown = |pattern: Pattern, flat: Option<Pattern>| {
            let fx = mark(Pattern::Target, 0.9).tuned(|_, a| {
                // Another pattern without a flat form stands for an image, which needs its picture.
                (a.decals[0].pattern, a.decals[0].flat) = (pattern, flat);
            })?;
            let fx = Effect::parse(&fx.to_json()?)?;
            let mut v = Vfx::default();
            v.play(&fx, Vec3::ZERO, Vec3::ZERO, 0).unwrap();
            let mesh = see(&v);
            anyhow::Ok((v.rings(), corners(&mesh)))
        };
        let (none, bare) = shown(Pattern::Runes, None).unwrap();
        assert!(!none && bare.is_empty());
        for form in [Pattern::Target, Pattern::Arcs, Pattern::Studs, Pattern::Hoop] {
            let (rings, corners) = shown(Pattern::Runes, Some(form.clone())).unwrap();
            assert!(rings && !corners.is_empty());
            assert_eq!(corners, shown(form, None).unwrap().1);
        }
        assert!(shown(Pattern::Runes, Some(Pattern::Scorch)).is_err(), "scorch has no flat form");
    }

    #[test]
    fn a_laid_ring_asks_for_the_floor_only_when_it_moves() {
        let asked = std::cell::Cell::new(0);
        let floor = |_: Vec3| { asked.set(asked.get() + 1); Some(0.) };
        let mut v = Vfx::default();
        let id = v.play(&mark(Pattern::Target, 0.9), Vec3::ZERO, Vec3::ZERO, 0).unwrap();
        v.lay(&floor);
        v.lay(&floor);
        assert_eq!(asked.get(), 64);
        v.retarget(id, Vec3::X, Vec3::X);
        v.lay(&floor);
        assert_eq!(asked.get(), 128);
    }

    #[test]
    fn a_ring_over_an_edge_asks_for_the_floor_only_now_and_then() {
        let asked = std::cell::Cell::new(0);
        let edge = |p: Vec3| { asked.set(asked.get() + 1); (p.x < 0.2).then_some(0.) };
        let mut v = Vfx::default();
        let id = v.play(&mark(Pattern::Target, 0.9), Vec3::ZERO, Vec3::ZERO, 0).unwrap();
        for _ in 0..AGAIN { v.lay(&edge); }
        assert_eq!(asked.get(), 64);
        let broken = see(&v).indices.len();
        // Then once more. By now the land beyond the edge is there, and the ring closes.
        let whole = |_: Vec3| { asked.set(asked.get() + 1); Some(0.) };
        v.lay(&whole);
        assert_eq!(asked.get(), 128);
        assert!(see(&v).indices.len() > broken);
        for _ in 0..3 * AGAIN { v.lay(&whole); }
        assert_eq!(asked.get(), 128);
        // One that moves asks at once, gap or not.
        for x in [1., 2.] {
            v.retarget(id, Vec3::X * x, Vec3::X * x);
            v.lay(&edge);
        }
        assert_eq!(asked.get(), 256);
    }
}
