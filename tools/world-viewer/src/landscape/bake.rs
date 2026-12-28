//! Bake indirect lighting and reflection probes from two-sided triangles.
//! Build the spatial index once. Bake on a worker and install on the render thread.
//! Coordinates are in the same space as the receiving Landscape probe centres.
use super::{Landscape, surface::Probe};
use glam::{Vec2, Vec3};
use std::f32::consts::{PI, TAU};

const EPS: f32 = 0.001;
const SIDE: usize = 12;
const TEXELS: usize = SIDE * SIDE;
pub(super) const FLOATS: usize = 8 * (4 + TEXELS);

#[derive(Clone, Copy, Debug)]
pub struct Triangle {
    pub vertices: [Vec3; 3],
    /// Linear diffuse reflectance between zero and one.
    pub albedo: Vec3,
    /// Emitted linear radiance.
    pub emission: Vec3,
}

#[derive(Clone, Copy, Debug)]
pub struct Lighting {
    pub toward_sun: Vec3,
    pub sunlight: Vec3,
    pub sky: Vec3,
    /// Secondary diffuse rays along each path, from zero to four.
    pub bounces: u8,
}

#[derive(Clone)]
enum Node {
    Leaf(std::ops::Range<usize>),
    Fork(usize, usize),
}

struct Bounds {
    min: Vec3,
    max: Vec3,
    node: Node,
    parent: Option<usize>,
}

/// A median-split bounding volume hierarchy. Surfaces are opaque.
pub struct BakeScene {
    faces: Vec<Triangle>,
    order: Vec<usize>,
    leaf: Vec<usize>,
    nodes: Vec<Bounds>,
}

#[derive(Clone)]
pub struct BakedProbe {
    diffuse: Probe,
    half_size: Vec3,
    pixels: [u32; TEXELS],
}

fn light(c: Vec3) -> bool {
    c.is_finite() && c.min_element() >= 0. && c.max_element() <= 65504.
}

impl BakeScene {
    fn validate(t: &Triangle) -> Result<(), &'static str> {
        let [a, b, c] = t.vertices;
        if !t.vertices.iter().all(|p| p.is_finite())
            || (b - a).cross(c - a).try_normalize().is_none()
            || !light(t.emission)
            || !light(t.albedo)
            || t.albedo.max_element() > 1.
        {
            return Err("invalid bake triangle");
        }
        Ok(())
    }

    pub fn new(faces: Vec<Triangle>) -> Result<Self, &'static str> {
        faces.iter().try_for_each(Self::validate)?;
        let count = faces.len();
        let mut scene = Self {
            faces,
            order: (0..count).collect(),
            leaf: vec![0; count],
            nodes: Vec::new(),
        };
        if count != 0 {
            scene.partition(0..count, None);
        }
        Ok(scene)
    }

    fn bounds(&self, range: std::ops::Range<usize>) -> (Vec3, Vec3) {
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = -min;
        for p in self.order[range]
            .iter()
            .flat_map(|&i| self.faces[i].vertices)
        {
            min = min.min(p);
            max = max.max(p);
        }
        (min, max)
    }

    fn partition(&mut self, range: std::ops::Range<usize>, parent: Option<usize>) -> usize {
        let (min, max) = self.bounds(range.clone());
        let index = self.nodes.len();
        self.nodes.push(Bounds {
            min,
            max,
            node: Node::Leaf(range.clone()),
            parent,
        });
        if range.len() > 6 {
            let axis = (max - min).max_position();
            let middle = range.len() / 2;
            let key = |&i: &usize| self.faces[i].vertices.iter().map(|v| v[axis]).sum::<f32>();
            self.order[range.clone()]
                .select_nth_unstable_by(middle, |a, b| key(a).total_cmp(&key(b)));
            let split = range.start + middle;
            let l = self.partition(range.start..split, Some(index));
            let r = self.partition(split..range.end, Some(index));
            self.nodes[index].node = Node::Fork(l, r);
        } else {
            for &i in &self.order[range] {
                self.leaf[i] = index;
            }
        }
        index
    }

    /// Replace moving triangles by their original indices in `new`. The last
    /// update for an index wins. Invalid batches leave the whole scene intact.
    /// Only changed leaves and their ancestors are refitted. Rebuild for topology
    /// changes or when large displacements make the original split inefficient.
    pub fn refit(&mut self, changes: &[(usize, Triangle)]) -> Result<(), &'static str> {
        for (id, face) in changes {
            if *id >= self.faces.len() {
                return Err("unknown bake triangle");
            }
            Self::validate(face)?;
        }
        let mut dirty = std::collections::BTreeSet::new();
        for &(id, face) in changes {
            self.faces[id] = face;
            let mut node = Some(self.leaf[id]);
            while let Some(i) = node {
                if !dirty.insert(i) {
                    break;
                }
                node = self.nodes[i].parent;
            }
        }
        // Preorder construction gives every child a larger index than its parent.
        for i in dirty.into_iter().rev() {
            let (min, max) = match &self.nodes[i].node {
                Node::Leaf(range) => self.bounds(range.clone()),
                Node::Fork(l, r) => {
                    let (a, b) = (&self.nodes[*l], &self.nodes[*r]);
                    (a.min.min(b.min), a.max.max(b.max))
                }
            };
            self.nodes[i].min = min;
            self.nodes[i].max = max;
        }
        Ok(())
    }

    fn visit(&self, i: usize, origin: Vec3, dir: Vec3, best: &mut (f32, usize)) {
        let b = &self.nodes[i];
        let (mut entry, mut exit) = (EPS, best.0);
        for k in 0..3 {
            if dir[k].abs() < 1e-12 {
                if origin[k] < b.min[k] || origin[k] > b.max[k] {
                    return;
                }
            } else {
                let a = (b.min[k] - origin[k]) / dir[k];
                let z = (b.max[k] - origin[k]) / dir[k];
                entry = entry.max(a.min(z));
                exit = exit.min(a.max(z));
                if entry > exit {
                    return;
                }
            }
        }
        match &b.node {
            Node::Fork(l, r) => {
                self.visit(*l, origin, dir, best);
                self.visit(*r, origin, dir, best);
            }
            Node::Leaf(range) => {
                for &index in &self.order[range.clone()] {
                    let [a, b, c] = self.faces[index].vertices;
                    let (e, f, t) = (b - a, c - a, origin - a);
                    let p = dir.cross(f);
                    let det = e.dot(p);
                    if det.abs() < 1e-9 {
                        continue;
                    }
                    let u = t.dot(p) / det;
                    if !(0.0..=1.0).contains(&u) {
                        continue;
                    }
                    let q = t.cross(e);
                    let v = dir.dot(q) / det;
                    if v < 0. || u + v > 1. {
                        continue;
                    }
                    let d = f.dot(q) / det;
                    if d > EPS && d < best.0 {
                        *best = (d, index);
                    }
                }
            }
        }
    }

    fn hit(&self, origin: Vec3, dir: Vec3) -> Option<(f32, &Triangle)> {
        if self.nodes.is_empty() {
            return None;
        }
        let mut best = (f32::INFINITY, 0);
        self.visit(0, origin, dir, &mut best);
        best.0.is_finite().then(|| (best.0, &self.faces[best.1]))
    }

    fn trace(&self, point: Vec3, ray: Vec3, sun: Lighting, seed: u32) -> Vec3 {
        self.trace_lit(point, ray, sun, seed, &[])
    }
    pub(crate) fn trace_lit(
        &self,
        mut point: Vec3,
        mut ray: Vec3,
        sun: Lighting,
        mut seed: u32,
        lamps: &[[f32; 8]],
    ) -> Vec3 {
        let mut energy = Vec3::ONE;
        let mut result = Vec3::ZERO;
        for depth in 0..=sun.bounces {
            let Some((d, t)) = self.hit(point, ray) else {
                return result + energy * sun.sky;
            };
            let [a, b, c] = t.vertices;
            let n = (b - a).cross(c - a).normalize();
            let n = if ray.dot(n) > 0. { -n } else { n };
            point += ray * d + n * EPS;
            result += energy * t.emission;
            energy *= t.albedo;
            let cosine = sun.toward_sun.dot(n);
            if cosine > 0. && self.hit(point, sun.toward_sun).is_none() {
                result += energy * sun.sunlight * (cosine / PI);
            }
            for &[x, y, z, _, r, g, b, power] in lamps {
                if power <= 0. {
                    continue;
                }
                let delta = Vec3::new(x, y, z) - point;
                let range = delta.length();
                if range <= EPS {
                    continue;
                }
                let toward = delta / range;
                let nl = n.dot(toward);
                if nl > 0. && !self.hit(point, toward).is_some_and(|(d, _)| d < range) {
                    result +=
                        energy * Vec3::new(r, g, b) * (nl * power / (PI * (1. + range * range)));
                }
            }
            if depth == sun.bounces || energy.max_element() < 0.001 {
                break;
            }
            // Cosine-weighted hemisphere sampling cancels the Lambertian PDF.
            let mut sample = || {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                (seed >> 8) as f32 / 16_777_216.
            };
            let r2 = sample();
            let (s, c) = (sample() * TAU).sin_cos();
            let (x, y) = n.any_orthonormal_pair();
            ray = n * (1. - r2).sqrt() + (x * c + y * s) * r2.sqrt();
        }
        result
    }

    /// Capture a room. The extents are half-widths along the world axes.
    /// Reflections use a 12 by 12 octahedral HDR map with four rays per texel.
    pub fn bake(
        &self,
        center: Vec3,
        half_size: Vec3,
        mut sun: Lighting,
    ) -> Result<BakedProbe, &'static str> {
        if !center.is_finite()
            || !half_size.is_finite()
            || half_size.min_element() <= EPS
            || !(center + half_size).is_finite()
            || !(center - half_size).is_finite()
            || !light(sun.sky)
            || !light(sun.sunlight)
            || sun.bounces > 4
        {
            return Err("invalid probe volume or illumination");
        }
        sun.toward_sun = sun
            .toward_sun
            .try_normalize()
            .ok_or("invalid sun direction")?;
        let mut index = 0u32;
        let mut trace = |p, dir| {
            index = index.wrapping_add(0x9e3779b9);
            self.trace(p, dir, sun, index)
        };
        let diffuse = Probe::bake(center, half_size.length(), &mut trace)
            .ok_or("probe radiance out of range")?;
        let mut pixels = [0; TEXELS];
        for (i, pixel) in pixels.iter_mut().enumerate() {
            let origin = Vec2::new((i % SIDE) as f32, (i / SIDE) as f32);
            let mut rgb = Vec3::ZERO;
            for y in [0.25, 0.75] {
                for x in [0.25, 0.75] {
                    let uv = (origin + Vec2::new(x, y)) * (2. / SIDE as f32) - Vec2::ONE;
                    let mut dir = uv.extend(1. - uv.abs().element_sum());
                    if dir.z < 0. {
                        let tmp = dir.x;
                        dir.x = (1. - dir.y.abs()) * tmp.signum();
                        dir.y = (1. - tmp.abs()) * dir.y.signum();
                    }
                    rgb += trace(center, dir.normalize()) * 0.25;
                }
            }
            if !light(rgb) {
                return Err("reflection radiance out of range");
            }
            *pixel = encode(rgb);
        }
        Ok(BakedProbe {
            diffuse,
            half_size,
            pixels,
        })
    }
}

// RGB mantissas share a biased binary exponent. The GPU decodes before filtering.
fn encode(rgb: Vec3) -> u32 {
    let exponent = rgb.max_element().log2().ceil().clamp(-24., 16.);
    let m = (rgb * (255. / exponent.exp2())).round().as_uvec3();
    m.x | (m.y << 8) | (m.z << 16) | (((exponent + 32.) as u32) << 24)
}

impl BakedProbe {
    pub fn irradiance(&self) -> Probe {
        self.diffuse
    }

    /// World point at which a reflected ray leaves the room, relative to its centre.
    pub fn projected(&self, position: Vec3, ray: Vec3) -> Option<Vec3> {
        let offset = position - self.diffuse.center;
        if !position.is_finite() || offset.abs().cmpge(self.half_size).any() {
            return None;
        }
        let ray = ray.try_normalize()?;
        let distance = (self.half_size - ray.signum() * offset) / ray.abs().max(Vec3::splat(1e-8));
        Some(offset + ray * distance.min_element())
    }
}

impl Landscape {
    /// Bind the irradiance and specular capture together. Slot zero owns the
    /// primary surface probe. Passing None clears both parts of the slot.
    pub fn set_baked_probe(
        &mut self,
        slot: usize,
        probe: Option<BakedProbe>,
    ) -> Result<(), &'static str> {
        let map = self
            .captures
            .get_mut(slot)
            .ok_or("probe index must be below eight")?;
        let diffuse = probe
            .as_ref()
            .map(BakedProbe::irradiance)
            .unwrap_or_default();
        if slot == 0 {
            self.surface.probe = diffuse;
        } else {
            self.probes[slot - 1] = diffuse;
        }
        *map = probe.map(Box::new);
        Ok(())
    }

    pub(super) fn pack_captures(&self, dst: &mut [f32]) {
        for (i, (capture, block)) in self
            .captures
            .iter()
            .zip(dst.chunks_exact_mut(4 + TEXELS))
            .enumerate()
        {
            let Some(c) = capture else {
                continue;
            };
            let p = if i == 0 {
                self.surface.probe
            } else {
                self.probes[i - 1]
            };
            // Replacing an existing probe through the older API must not
            // accidentally leave the old map bound in its place.
            if p.center != c.diffuse.center
                || p.radius != c.diffuse.radius
                || p.faces != c.diffuse.faces
            {
                continue;
            }
            block[..4].copy_from_slice(&c.half_size.extend(1.).to_array());
            for (v, color) in block[4..].iter_mut().zip(c.pixels) {
                *v = f32::from_bits(color);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::vec3;
    fn light_source() -> Lighting {
        Lighting {
            toward_sun: Vec3::Y,
            sunlight: Vec3::splat(PI),
            sky: Vec3::ZERO,
            bounces: 0,
        }
    }
    fn panel(y: f32) -> Triangle {
        Triangle {
            vertices: [vec3(-2., y, -2.), vec3(2., y, -2.), vec3(0., y, 2.)],
            albedo: vec3(0.75, 0.35, 0.25),
            emission: Vec3::ZERO,
        }
    }

    #[test]
    fn nearest_geometry_and_sun_visibility_are_independent() {
        let floor = panel(0.);
        let mut faces = vec![floor];
        faces.extend((1..=24).map(|i| panel(-i as f32)));
        let lit = BakeScene::new(faces.clone()).unwrap();
        assert_eq!(lit.hit(Vec3::Y, -Vec3::Y).unwrap().0, 1.);
        assert!(lit.hit(Vec3::X * 20., -Vec3::Y).is_none());
        let light = light_source();
        let red = lit.trace(Vec3::Y, -Vec3::Y, light, 7);
        assert!(red.abs_diff_eq(floor.albedo, 1e-5));
        faces.push(panel(3.));
        let shadow = BakeScene::new(faces).unwrap();
        assert_eq!(shadow.trace(Vec3::Y, -Vec3::Y, light, 7), Vec3::ZERO);
    }

    #[test]
    fn refit_preserves_indices_updates_ancestors_and_rejects_partial_batches() {
        let mut faces: Vec<_> = (0..64).map(|i| panel(-(i as f32))).collect();
        let mut scene = BakeScene::new(faces.clone()).unwrap();
        let mut moved = panel(1.);
        moved.vertices = moved.vertices.map(|p| p + 50. * Vec3::X);
        let observer = vec3(50., 2., 0.);
        assert!(scene.hit(observer, -Vec3::Y).is_none());
        scene
            .refit(&[(63, panel(5.)), (0, panel(-60.)), (63, moved)])
            .unwrap();
        assert_eq!(scene.hit(observer, -Vec3::Y).unwrap().0, 1.);
        assert_eq!(scene.hit(Vec3::Y, -Vec3::Y).unwrap().0, 2.);
        assert!(scene.refit(&[(63, panel(0.)), (64, moved)]).is_err());
        assert!(
            scene
                .refit(&[(63, panel(0.)), (1, panel(f32::NAN))])
                .is_err()
        );
        assert_eq!(scene.hit(observer, -Vec3::Y).unwrap().0, 1.);
        faces[0] = panel(-60.);
        faces[63] = moved;
        let rebuilt = BakeScene::new(faces).unwrap();
        for origin in [observer, Vec3::Y] {
            let probe = |s: &BakeScene| s.bake(origin, Vec3::ONE, light_source()).unwrap();
            let (a, b) = (probe(&scene), probe(&rebuilt));
            assert_eq!(a.pixels, b.pixels);
            assert_eq!(a.diffuse.faces, b.diffuse.faces);
        }
        scene.refit(&[(63, panel(-63.))]).unwrap();
        assert!(scene.hit(observer, -Vec3::Y).is_none());
        assert_eq!(scene.nodes[0].max.x, 2.);
    }

    #[test]
    fn successive_bounces_transfer_colour_and_remain_deterministic() {
        let floor = panel(0.);
        let mut ceiling = panel(2.);
        ceiling.emission = Vec3::new(0., 3., 1.);
        ceiling.vertices = ceiling.vertices.map(|p| p * vec3(100., 1., 100.));
        let scene = BakeScene::new(vec![floor, ceiling]).unwrap();
        let mut lighting = light_source();
        assert_eq!(scene.trace(Vec3::Y, -Vec3::Y, lighting, 31), Vec3::ZERO);
        lighting.bounces = 1;
        let returned = scene.trace(Vec3::Y, -Vec3::Y, lighting, 31);
        assert!(returned.abs_diff_eq(floor.albedo * ceiling.emission, 1e-6));
        let a = scene.bake(Vec3::Y, Vec3::ONE, lighting).unwrap();
        let b = scene.bake(Vec3::Y, Vec3::ONE, lighting).unwrap();
        assert_eq!(a.diffuse.faces, b.diffuse.faces);
        assert_eq!(a.pixels, b.pixels);
        assert!(a.pixels.iter().any(|&x| x != a.pixels[0]));
    }

    #[test]
    fn local_projection_and_bad_inputs() {
        let scene = BakeScene::new(vec![]).unwrap();
        let center = vec3(17., 2., -3.);
        let half = vec3(3., 4., 5.);
        let mut sun = light_source();
        sun.sky = Vec3::splat(4.);
        let probe = scene.bake(center, half, sun).unwrap();
        assert_eq!(
            probe.projected(center + Vec3::Y, Vec3::X),
            Some(vec3(3., 1., 0.))
        );
        assert_eq!(probe.projected(center, -Vec3::Z), Some(-Vec3::Z * 5.));
        assert!(probe.projected(center + half, Vec3::ONE).is_none());
        assert!(probe.projected(center, Vec3::ZERO).is_none());
        assert!(probe.pixels.iter().all(|&x| x == encode(sun.sky)));
        assert!(scene.bake(center, Vec3::ZERO, sun).is_err());
        sun.bounces = 5;
        assert!(scene.bake(center, half, sun).is_err());
        let mut broken = panel(1.);
        broken.vertices[1] = broken.vertices[0];
        assert!(BakeScene::new(vec![broken]).is_err());
        assert!(BakeScene::new(vec![panel(f32::NAN)]).is_err());
    }
}
