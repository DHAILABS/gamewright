//! Rigid mesh simplification and conservative, authored occlusion.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

/// Cluster a triangle list on a uniform spatial grid. Retain per-corner colour
/// seams and pin the outer planes of the mesh. Intended for solid, rigid props.
/// For thin leaves, authored UVs or open silhouettes use an authored stand-in.
pub fn simplify(mesh: &[[f32; 6]], cells: u16) -> Result<Vec<[f32; 6]>, &'static str> {
    cluster(mesh, cells, |_| 0, |_| {})
}

// Keep a single spatial grid across materials to avoid cracks. Report the
// surviving source triangles so per-corner attributes can be transferred.
fn cluster(
    mesh: &[[f32; 6]],
    cells: u16,
    section: impl Fn(usize) -> usize,
    mut keep: impl FnMut(usize),
) -> Result<Vec<[f32; 6]>, &'static str> {
    if cells < 2
        || mesh.is_empty()
        || !mesh.len().is_multiple_of(3)
        || !mesh.iter().flatten().all(|x| x.is_finite())
    {
        return Err("expected finite triangles and at least two cells");
    }
    let mut lo = Vec3::splat(f32::MAX);
    let mut hi = Vec3::splat(f32::MIN);
    for v in mesh {
        let p = Vec3::from_slice(v);
        lo = lo.min(p);
        hi = hi.max(p);
    }
    let extent = (hi - lo).max_element();
    if !extent.is_finite() || extent <= 0. {
        return Err("mesh has no usable extent");
    }
    let index = |p: Vec3| {
        ((p - lo) / extent * f32::from(cells - 1))
            .round()
            .as_uvec3()
            .to_array()
    };
    let mut bins = BTreeMap::new();
    for v in mesh {
        let p = Vec3::from_slice(v);
        let (mean, n) = bins.entry(index(p)).or_insert((Vec3::ZERO, 0usize));
        *n += 1;
        *mean += (p - *mean) / (*n as f32);
    }
    let snap = |p: Vec3| {
        let q = bins[&index(p)].0;
        Vec3::select(p.cmpeq(lo) | p.cmpeq(hi), p, q)
    };
    let mut seen = BTreeSet::new();
    let mut out = vec![];
    for (index, face) in mesh.chunks_exact(3).enumerate() {
        let mut tri = [face[0], face[1], face[2]];
        let [a, b, c] = tri.map(|v| Vec3::from_slice(&v));
        let [u, v, w] = [a, b, c].map(snap);
        if (v - u).cross(w - u).dot((b - a).cross(c - a)) <= 0. {
            continue;
        }
        let mut key = [u, v, w].map(|p| p.to_array().map(f32::to_bits));
        let first = if key[1] < key[0] && key[1] < key[2] {
            1
        } else if key[2] < key[0] {
            2
        } else {
            0
        };
        key.rotate_left(first);
        if !seen.insert((section(index * 3), key)) {
            continue;
        }
        for (vertex, p) in tri.iter_mut().zip([u, v, w]) {
            vertex[..3].copy_from_slice(&p.to_array());
        }
        keep(index * 3);
        out.extend(tri);
    }
    if out.is_empty() {
        return Err("all triangles collapsed");
    }
    Ok(out)
}
fn reduce_painted(
    model: &gw_assets::rigid::Painted,
    cells: u16,
) -> anyhow::Result<gw_assets::rigid::Painted> {
    let n = model.mesh.len();
    anyhow::ensure!(
        (model.uv.len() == n || (!model.textured() && model.uv.is_empty()))
            && (model.uv1.is_empty() || model.uv1.len() == n)
            && (model.normals.is_empty() || model.normals.len() == n),
        "painted mesh needs matching per-corner streams"
    );
    let mut end = 0;
    for (span, _) in &model.sections {
        anyhow::ensure!(
            span.start == end && span.end >= end && span.end.is_multiple_of(3),
            "painted sections must be contiguous triangles"
        );
        end = span.end;
    }
    anyhow::ensure!(
        model.sections.is_empty() || end as usize == n,
        "incomplete section ranges"
    );
    let section = |i: usize| model.sections.partition_point(|(s, _)| s.end as usize <= i);
    let mut kept = Vec::new();
    let mut far = gw_assets::rigid::Painted::default();
    far.mesh =
        cluster(&model.mesh, cells, section, |i| kept.push(i)).map_err(anyhow::Error::msg)?;
    for &i in &kept {
        if !model.uv.is_empty() {
            far.uv.extend_from_slice(&model.uv[i..i + 3]);
        }
        if !model.uv1.is_empty() {
            far.uv1.extend_from_slice(&model.uv1[i..i + 3]);
        }
        if !model.normals.is_empty() {
            far.normals.extend_from_slice(&model.normals[i..i + 3]);
        }
    }
    let mut first = 0;
    for (span, material) in &model.sections {
        let last = 3 * kept.partition_point(|&v| v < span.end as usize) as u32;
        if last > first {
            far.sections.push((first..last, *material));
        }
        first = last;
    }
    Ok(far)
}

impl Batch {
    /// Build two levels sharing textures and material parameters. A single
    /// spatial grid retains section boundaries, UV sets and corner normals.
    pub fn painted_auto_lod(
        r: &Renderer,
        model: &gw_assets::rigid::Painted,
        cells: u16,
        below_pixels: f32,
    ) -> anyhow::Result<Self> {
        Self::painted_levels(r, model, reduce_painted(model, cells)?, below_pixels)
    }

    /// Choose the grid before uploading either mesh. Start with two triangles per
    /// square on six faces, then coarsen for busier silhouettes until only a quarter
    /// of the triangles remain. For `Batch::rigid_prop`.
    pub(crate) fn prop_mesh(model: &gw_assets::rigid::Painted, laid: bool) -> Option<gw_assets::rigid::Painted> {
        let triangles = model.mesh.len() / 3;
        if laid || triangles <= 2000 {
            return None;
        }
        let mut cells = ((triangles as f32 / 48.).sqrt() as u16).max(2);
        loop {
            let far = reduce_painted(model, cells).ok()?;
            if far.mesh.len() <= model.mesh.len() / 4 {
                return Some(far);
            }
            if cells == 2 {
                return None;
            }
            cells = (cells - cells.div_ceil(3)).max(2);
        }
    }

    fn painted_levels(
        r: &Renderer,
        model: &gw_assets::rigid::Painted,
        far: gw_assets::rigid::Painted,
        below_pixels: f32,
    ) -> anyhow::Result<Self> {
        let surfaces = crate::paint::load(r, &model.materials, &model.textures)?;
        let upload = |m: &gw_assets::rigid::Painted| -> anyhow::Result<Self> {
            let mut batch = Self::new(r, &m.mesh);
            if m.textured() {
                batch = batch
                    .paint_uvs(r, &m.uv, &m.uv1, &sections(&m.sections, &surfaces)?)
                    .map_err(anyhow::Error::msg)?;
            }
            batch.smooth(r, &m.normals).map_err(anyhow::Error::msg)
        };
        let near = upload(model)?;
        if far.mesh.len() < model.mesh.len() {
            Ok(near.with_stand_in(upload(&far)?, below_pixels))
        } else {
            Ok(near)
        }
    }

    /// Build a full-detail batch with an automatically simplified stand-in.
    pub fn auto_lod(
        r: &Renderer,
        mesh: &[[f32; 6]],
        cells: u16,
        below_pixels: f32,
    ) -> Result<Self, &'static str> {
        let far = simplify(mesh, cells)?;
        let batch = Self::new(r, mesh);
        Ok(if far.len() < mesh.len() {
            batch.with_stand_in(Self::new(r, &far), below_pixels)
        } else {
            batch
        })
    }
    /// Let the last level come this many pixels below its threshold, where shadows and
    /// picking already have it. The change itself runs in time.
    pub fn fade_pixels(mut self, pixels: f32) -> Self {
        if let Some(last) = self.stand_ins.last_mut() {
            last.fade = if pixels.is_finite() {
                pixels.clamp(0., last.below_pixels)
            } else {
                0.
            };
        }
        self
    }
}

/// An opaque parallelogram given by its centre and two half-edge vectors.
/// Keep it inside actual solid geometry. Remove it when a wall breaks or fades.
#[derive(Clone, Copy, Debug)]
pub struct Occluder(Barrier);
#[derive(Clone, Copy, Debug)]
enum Barrier {
    Face([Vec3; 4]),
    /// A box's middle and its three half edges.
    Solid(Vec3, [Vec3; 3]),
}
/// What a placed model hides, and where it can be hidden.
#[derive(Clone, Debug, Default)]
pub(crate) struct Hiding {
    /// Disjoint index spans of a continuous, rigid landscape mesh.
    pub tiles: Vec<(Vec3, Vec3, std::ops::Range<u32>)>,
    /// Boxes of solid matter within the model: the unit cube from -1 to 1, moved.
    pub boxes: Vec<glam::Affine3A>,
    /// Bounds of every version of the model, about its origin. Tighter than
    /// the sphere, which is used where they are unknown.
    pub bounds: Option<(Vec3, Vec3)>,
}
/// Nearer than this a wall may be cut by the near plane, and one sees past it.
const TOO_NEAR: f32 = 0.5;
/// Conservative clearance for culling walls near the sight line. The fragment
/// shader decides which rays actually meet the character.
pub(super) const OPENED: f32 = 1.9;
/// Boxes used in a frame, those that cover most of the view first.
pub(super) const WALLS: usize = 48;
impl Occluder {
    pub fn new(center: Vec3, u: Vec3, v: Vec3) -> Result<Self, &'static str> {
        let points = [
            center - u - v,
            center + u - v,
            center + u + v,
            center - u + v,
        ];
        if points.iter().any(|p| !p.is_finite()) || u.cross(v).try_normalize().is_none() {
            return Err("occluder needs finite, independent edges");
        }
        Ok(Self(Barrier::Face(points)))
    }
    /// A box of solid matter, the cube from -1 to 1 under `at`.
    pub(crate) fn solid(at: glam::Affine3A) -> Self {
        let m = at.matrix3;
        Self(Barrier::Solid(at.translation.into(), [m.x_axis.into(), m.y_axis.into(), m.z_axis.into()]))
    }
    /// Whether the line from `a` to `b` passes a box within `metres`. It may also say so of
    /// one a little farther off its edges.
    pub(super) fn near_line(&self, a: Vec3, b: Vec3, metres: f32) -> bool {
        let Barrier::Solid(middle, edges) = self.0 else { return false };
        let (mut from, mut to) = (0_f32, 1_f32);
        for edge in edges {
            // A flat box hides nothing anyway.
            let Some(axis) = edge.try_normalize() else { return true };
            let (start, step) = ((a - middle).dot(axis), (b - a).dot(axis));
            let reach = edge.length() + metres;
            if step.abs() < 1e-6 {
                if start.abs() > reach { return false; }
                continue;
            }
            let (s, t) = ((-reach - start) / step, (reach - start) / step);
            from = from.max(s.min(t));
            to = to.min(s.max(t));
        }
        from <= to
    }
    /// A sphere round it, and roughly how much of the view it takes.
    pub(super) fn weight(&self, eye: Vec3) -> ((Vec3, f32), f32) {
        let (middle, radius, area) = match self.0 {
            Barrier::Face([a, b, c, d]) => {
                let middle = (a + c) * 0.5;
                (middle, a.distance(middle).max(b.distance(middle)), (b - a).cross(d - a).length())
            }
            Barrier::Solid(middle, [u, v, w]) => {
                let to = (middle - eye).normalize_or_zero();
                let area = [u.cross(v), v.cross(w), w.cross(u)].map(|n| n.dot(to).abs()).iter().sum::<f32>() * 4.;
                (middle, (u.length_squared() + v.length_squared() + w.length_squared()).sqrt(), area)
            }
        };
        ((middle, radius), area / middle.distance_squared(eye).max(1.))
    }
    pub(super) fn project(self, eye: Vec3, vp: Mat4) -> Option<Occlusion> {
        let face = match self.0 {
            Barrier::Face(face) => face,
            Barrier::Solid(middle, edges) => return shadow(eye, middle, edges),
        };
        // Never trust an occluder intersecting or behind the near plane.
        if face.iter().any(|p| {
            let clip = vp * p.extend(1.);
            clip.z >= clip.w
        }) {
            return None;
        }
        let [a, b, c, d] = face;
        let n = (b - a).cross(d - a).try_normalize()?;
        let eye_dist = (eye - a).dot(n);
        if eye_dist.abs() < 1e-4 {
            return None;
        }
        let back = -n * eye_dist.signum();
        let mut planes = [back.extend(-back.dot(a)); 5];
        for (i, (p, q)) in [(a, b), (b, c), (c, d), (d, a)].into_iter().enumerate() {
            let side = (p - eye).cross(q - eye).try_normalize()?;
            let normal = side * side.dot((a + c) * 0.5 - eye).signum();
            planes[i + 1] = normal.extend(-normal.dot(eye));
        }
        Some(Occlusion(planes.to_vec()))
    }
}
/// The space behind a box, seen from `eye`: past the faces turned to the eye
/// and within the planes through the eye and the box's outline.
fn shadow(eye: Vec3, middle: Vec3, edges: [Vec3; 3]) -> Option<Occlusion> {
    let half = edges.map(Vec3::length);
    if half.iter().any(|h| !(*h > 1e-3 && h.is_finite())) { return None; }
    let axes: [Vec3; 3] = std::array::from_fn(|i| edges[i] / half[i]);
    // Placements turn and scale. A sheared box is not one.
    if (0..3).any(|i| axes[i].dot(axes[(i + 1) % 3]).abs() > 1e-3) { return None; }
    let from: [f32; 3] = std::array::from_fn(|i| (eye - middle).dot(axes[i]));
    let outside: f32 = (0..3).map(|i| (from[i].abs() - half[i]).max(0.).powi(2)).sum();
    if !(outside.is_finite() && outside > TOO_NEAR * TOO_NEAR) { return None; }
    let turned = |i: usize, sign: f32| from[i] * sign > half[i];
    let mut planes = Vec::with_capacity(9);
    for i in 0..3 {
        for sign in [-1., 1.] {
            if turned(i, sign) {
                let n = -sign * axes[i];
                planes.push(n.extend(-n.dot(middle + sign * edges[i])));
            }
        }
        // The four edges along axis k, each between a face of i and one of j.
        let (j, k) = ((i + 1) % 3, (i + 2) % 3);
        for (a, b) in [(-1., -1.), (-1., 1.), (1., -1.), (1., 1.)] {
            if turned(i, a) == turned(j, b) { continue; }
            let corner = middle + a * edges[i] + b * edges[j];
            let side = axes[k].cross(corner - eye).try_normalize()?;
            let n = side * side.dot(middle - eye).signum();
            planes.push(n.extend(-n.dot(eye)));
        }
    }
    Some(Occlusion(planes))
}
#[derive(Clone, PartialEq)]
pub(super) struct Occlusion(Vec<glam::Vec4>);
impl Occlusion {
    pub(super) fn hides(&self, center: Vec3, r: f32) -> bool {
        self.0
            .iter()
            .all(|plane| plane.dot(center.extend(1.)) > r + 1e-4)
    }
    /// The same for a placed model's bounds, with a hand's breadth to spare.
    pub(super) fn hides_bounds(&self, body: &Body) -> bool {
        self.0.iter().all(|plane| {
            let n = plane.truncate();
            let r: f32 = body.edges.iter().map(|edge| n.dot(*edge).abs()).sum();
            plane.dot(body.middle) > r + 0.1
        })
    }
}
/// A placed model's bounds: the middle and three half edges.
pub(super) struct Body {
    middle: glam::Vec4,
    edges: [Vec3; 3],
}
impl Body {
    pub(super) fn bounds(&self) -> (Vec3, Vec3) {
        let radius = self.edges[0].abs() + self.edges[1].abs() + self.edges[2].abs();
        (self.middle.truncate() - radius, self.middle.truncate() + radius)
    }
    pub(super) fn new(at: glam::Affine3A, (lo, hi): (Vec3, Vec3)) -> Self {
        let half = (hi - lo) * 0.5;
        Self {
            middle: at.transform_point3((lo + hi) * 0.5).extend(1.),
            edges: [Vec3::from(at.matrix3.x_axis) * half.x, Vec3::from(at.matrix3.y_axis) * half.y,
                Vec3::from(at.matrix3.z_axis) * half.z],
        }
    }
}

#[test]
fn a_line_past_a_box_is_near_it_by_metres() {
    let turn = glam::Quat::from_rotation_y(0.5);
    let wall = Occluder::solid(glam::Affine3A::from_scale_rotation_translation(
        Vec3::new(4., 3., 0.5), turn, Vec3::new(1., 3., -10.)));
    let near = |a: Vec3, b: Vec3| wall.near_line(Vec3::new(1., 3., -10.) + turn * a, Vec3::new(1., 3., -10.) + turn * b, OPENED);
    assert!(near(Vec3::new(0., 0., 6.), Vec3::new(0., 0., -6.)), "through it");
    assert!(near(Vec3::new(5.5, 0., 6.), Vec3::new(5.5, 0., -6.)), "past its end");
    assert!(!near(Vec3::new(6.5, 0., 6.), Vec3::new(6.5, 0., -6.)));
    assert!(near(Vec3::new(0., 0., 6.), Vec3::new(0., 0., 2.)), "up to it");
    assert!(!near(Vec3::new(0., 0., 6.), Vec3::new(0., 0., 3.)), "ends before it");
    assert!(!near(Vec3::new(-9., 0., 3.), Vec3::new(9., 0., 3.)), "along it");
}

#[test]
fn a_solid_box_hides_exactly_what_lies_behind_it() {
    let turn = glam::Quat::from_rotation_y(0.6);
    let half = Vec3::new(4., 3., 0.6);
    let middle = Vec3::new(2., 3., -10.);
    let at = glam::Affine3A::from_scale_rotation_translation(half, turn, middle);
    // Whether the way from the eye to a point goes through the box.
    let crosses = |eye: Vec3, p: Vec3| {
        let (a, b) = (turn.inverse() * (eye - middle), turn.inverse() * (p - middle));
        let (mut from, mut to) = (0_f32, 1_f32);
        for i in 0..3 {
            let d = b[i] - a[i];
            let (s, t) = ((-half[i] - a[i]) / d, (half[i] - a[i]) / d);
            from = from.max(s.min(t));
            to = to.min(s.max(t));
        }
        from < to
    };
    let mut seed = 7_u32;
    let mut random = |size: f32| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        ((seed >> 8) as f32 / 16777216. - 0.5) * size
    };
    let mut hidden = 0;
    for _ in 0..200 {
        let eye = middle + Vec3::new(random(40.), random(20.), random(40.));
        let Some(shade) = Occluder::solid(at).project(eye, Mat4::IDENTITY) else { continue };
        for _ in 0..200 {
            let p = middle + Vec3::new(random(60.), random(30.), random(60.));
            if shade.hides(p, 0.) {
                hidden += 1;
                assert!(crosses(eye, p), "{p} is not behind the box from {eye}");
            } else if crosses(eye, p) {
                // Inside the box, or within rounding of its outline.
                let q = (turn.inverse() * (p - middle)).abs() - half;
                assert!(q.max_element() < 1e-3 || shade.hides(p, -0.02), "{p} should be hidden from {eye}");
            }
        }
    }
    assert!(hidden > 500, "{hidden}");
    // From within, or close enough for the near plane, it hides nothing.
    for eye in [middle, middle + turn * Vec3::new(0., 0., 1.)] {
        assert!(Occluder::solid(at).project(eye, Mat4::IDENTITY).is_none());
    }
}

#[test]
fn bounds_must_lie_wholly_behind_the_box() {
    let wall = Occluder::solid(glam::Affine3A::from_scale_rotation_translation(
        Vec3::new(5., 4., 0.5), glam::Quat::IDENTITY, Vec3::new(0., 4., -10.)));
    let shade = wall.project(Vec3::new(0., 2., 0.), Mat4::IDENTITY).unwrap();
    let piece = (Vec3::new(-2., 0., -1.), Vec3::new(2., 6., 1.));
    let at = |x: f32, z: f32| glam::Affine3A::from_translation(Vec3::new(x, 0.1, z));
    assert!(shade.hides_bounds(&Body::new(at(0., -20.), piece)));
    // Its sphere about the origin reaches below the wall's foot.
    assert!(!shade.hides(Vec3::new(0., 0.1, -20.), 6.4));
    assert!(!shade.hides_bounds(&Body::new(at(9., -20.), piece)));
    assert!(!shade.hides_bounds(&Body::new(at(0., -5.), piece)));
    assert!(!shade.hides_bounds(&Body::new(at(0., -10.), piece)));
}

#[test]
fn painted_lod_keeps_separate_materials_and_uv_seams() {
    let triangle = [
        [0., 0., 0., 1., 1., 1.],
        [1., 0., 0., 1., 1., 1.],
        [0., 1., 0., 1., 1., 1.],
    ];
    let mut model = gw_assets::rigid::Painted {
        mesh: triangle.repeat(3),
        sections: vec![(0..6, Some(0)), (6..9, Some(1))],
        uv: (0..9).map(|i| [i as f32, 0.]).collect(),
        uv1: (0..9).map(|i| [0., i as f32]).collect(),
        normals: vec![[0., 0., 1.]; 9],
        ..Default::default()
    };
    let far = reduce_painted(&model, 4).unwrap();
    assert_eq!(far.sections, [(0..3, Some(0)), (3..6, Some(1))]);
    assert_eq!(far.uv[3], model.uv[6]);
    assert_eq!(far.uv1[4], model.uv1[7]);
    assert_eq!(far.normals.len(), 6);
    model.uv1.pop();
    assert!(reduce_painted(&model, 4).is_err());
}
