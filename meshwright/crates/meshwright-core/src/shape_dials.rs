//! Slice 27b: shape dials. Five dials of `mw.look(...)` that change geometry, at 0 meaning "as
//! the script says": `wobble`, `chunkiness`, `softness`, `faceting` and `detail_scale`.
//!
//! They act on the asset before any style pipeline sees it ([`shape_asset`]), so they work the
//! same in every look, the four presets' own pipelines included:
//!
//! - **detail_scale** finds rows of repeated sibling pieces (same primitive, same turn, centres on
//!   one line at an even spacing: boards stacked in a wall, rivets down a strap) and replaces
//!   `n` pieces by fewer, bigger ones over the same span. The count is continuous: the piece that
//!   is going away shrinks to nothing while the others grow, so the silhouette never jumps.
//! - **chunkiness** thickens thin dimensions (box sides, rod and tube radii, walls, extrusion
//!   depth, sweep outlines) toward a share of the asset's middle extent, at most 2.5x, never
//!   into a part it stands beside; parts resting on a thickened face are carried out with it.
//! - **softness** grows real bevels on boxes and extrusions (geometry), shaded with weighted
//!   normals so the bevel reads as a rounded edge.
//! - **faceting** lowers the sides of round parts and blends every vertex normal toward its face
//!   normal (flat, low-poly shading).
//! - **wobble** maps the whole asset through one seeded, piecewise-linear warp ([`WarpField`]):
//!   meshes are sliced along a coarse lattice and their vertices moved, so straight edges bend
//!   and posts lean. One map for every part keeps parts that touch touching, exactly, and joint
//!   pivots and sockets move with it, so a lid still closes on its chest. Nothing on the ground
//!   leaves it.
//!
//! The mesh-level work (slicing, the warp, flat shading) is a [`ShapePost`] attached to each
//! part (`PartGameMeta::shape_post`) and applied when the part's mesh is built, so joints,
//! moved views, filmstrips and every pipeline see the same geometry.
//!
//! The dials keep the asset's budget ([`fit_budget`]) and its contacts: a part that a dial
//! would pull off what it touched is left as the script made it (but for wobble), and the
//! report lists it ([`shape_asset`]).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::curves::DetailLevel;
use crate::look::DialSpec;
use crate::math::{Aabb, Mat3, Vec3};
use crate::scene::{Asset, Group, Joint, Part, PartMesh, Primitive, SceneNode, Socket, Triangle};

/// The five shape dials, each 0..1 with 0 meaning "as the script says".
pub const SHAPE_DIALS: &[DialSpec] = &[
    DialSpec {
        name: "wobble",
        min: 0.0,
        max: 1.0,
        default: 0.0,
        switch_point: None,
        description: "Nothing perfectly straight: edges bow, posts lean, boards uneven; joints and contacts kept (seeded)",
    },
    DialSpec {
        name: "chunkiness",
        min: 0.0,
        max: 1.0,
        default: 0.0,
        switch_point: None,
        description: "Thin parts (rods, handles, legs, rims, straps) thicken toward a minimum share of the asset's size",
    },
    DialSpec {
        name: "softness",
        min: 0.0,
        max: 1.0,
        default: 0.0,
        switch_point: None,
        description: "Real rounded bevels on hard edges, from crisp to soft like a toy",
    },
    DialSpec {
        name: "faceting",
        min: 0.0,
        max: 1.0,
        default: 0.0,
        switch_point: None,
        description: "Low-poly: fewer sides on round parts and flat shading",
    },
    DialSpec {
        name: "detail_scale",
        min: 0.0,
        max: 1.0,
        default: 0.0,
        switch_point: None,
        description: "Fewer, bigger repeated pieces (boards, rivets, rows of copies) over the same span",
    },
];

pub fn shape_dial_spec(name: &str) -> Option<&'static DialSpec> {
    let norm = name.trim().to_ascii_lowercase().replace('-', "_");
    SHAPE_DIALS.iter().find(|d| d.name == norm)
}

/// The shape dial values of a look.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ShapeDials {
    pub wobble: f64,
    pub chunkiness: f64,
    pub softness: f64,
    pub faceting: f64,
    pub detail_scale: f64,
}

impl ShapeDials {
    /// True when any shape dial is turned (all zero leaves every build byte for byte as before).
    pub fn any(&self) -> bool {
        self.wobble > 0.0
            || self.chunkiness > 0.0
            || self.softness > 0.0
            || self.faceting > 0.0
            || self.detail_scale > 0.0
    }

    pub fn get(&self, name: &str) -> Option<f64> {
        match name.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "wobble" => Some(self.wobble),
            "chunkiness" => Some(self.chunkiness),
            "softness" => Some(self.softness),
            "faceting" => Some(self.faceting),
            "detail_scale" => Some(self.detail_scale),
            _ => None,
        }
    }

    /// Set one shape dial with range validation; `Ok(false)` when `name` is not a shape dial.
    pub fn set(&mut self, name: &str, val: f64) -> Result<bool, String> {
        let Some(spec) = shape_dial_spec(name) else {
            return Ok(false);
        };
        if !val.is_finite() || val < spec.min || val > spec.max {
            return Err(format!(
                "{}: invalid value {}; must be in [{}, {}]",
                spec.name, val, spec.min, spec.max
            ));
        }
        match spec.name {
            "wobble" => self.wobble = val,
            "chunkiness" => self.chunkiness = val,
            "softness" => self.softness = val,
            "faceting" => self.faceting = val,
            "detail_scale" => self.detail_scale = val,
            _ => unreachable!(),
        }
        Ok(true)
    }

    pub fn validate(&self) -> Result<(), String> {
        for spec in SHAPE_DIALS {
            let v = self.get(spec.name).unwrap_or(0.0);
            if !v.is_finite() || v < spec.min || v > spec.max {
                return Err(format!(
                    "{}: invalid value {}; must be in [{}, {}]",
                    spec.name, v, spec.min, spec.max
                ));
            }
        }
        Ok(())
    }

    pub fn lerp(a: &Self, b: &Self, t: f64) -> Self {
        let l = |x: f64, y: f64| x + (y - x) * t;
        Self {
            wobble: l(a.wobble, b.wobble),
            chunkiness: l(a.chunkiness, b.chunkiness),
            softness: l(a.softness, b.softness),
            faceting: l(a.faceting, b.faceting),
            detail_scale: l(a.detail_scale, b.detail_scale),
        }
    }

    /// The turned dials (non-zero), rounded, for `report["look"]["shape"]` and saved looks.
    pub fn to_map(&self) -> BTreeMap<String, f64> {
        let mut m = BTreeMap::new();
        for spec in SHAPE_DIALS {
            let v = self.get(spec.name).unwrap_or(0.0);
            if v > 0.0 {
                m.insert(spec.name.to_string(), crate::math::round4(v));
            }
        }
        m
    }
}

// ---------------------------------------------------------------------------------------------
// Tuning: every amount as a share of the asset's size `S` (its largest bounding-box extent).
// ---------------------------------------------------------------------------------------------

/// Thickness every thin dimension is pulled toward at `chunkiness` 1, and how far (a share of
/// the way, so different thicknesses stay different).
const CHUNK_MIN_THICKNESS: f64 = 0.06;
const CHUNK_PULL: f64 = 0.7;
/// A thin dimension grows at most to this multiple of itself.
const CHUNK_MAX_GROWTH: f64 = 1.5;
/// Largest bevel `softness` 1 gives, and its share of the part's smallest dimension.
const SOFT_MAX_BEVEL: f64 = 0.035;
const SOFT_BEVEL_OF_MIN_DIM: f64 = 0.42;
/// Sides a round part goes down to at `faceting` 1.
const FACET_MIN_SIDES: f64 = 6.0;
/// Wobble: each of the warp's curves is a few sine waves, a broad band (leans and bows) and a
/// fine band (uneven boards). Amplitudes are a share of the asset's size, waves its multiples.
const WOBBLE_BROAD_AMP: f64 = 0.06;
const WOBBLE_BROAD_WAVE: f64 = 1.8;
const WOBBLE_FINE_AMP: f64 = 0.012;
const WOBBLE_FINE_WAVE: f64 = 0.55;
/// Spacing of the wobble lattice, as a share of the asset's size (finest level; coarser if the
/// budget says).
pub const WOBBLE_CELL: f64 = 0.34;
/// The lean the budget falls back to when even the coarsest lattice does not fit: horizontal
/// shift per metre of height at `wobble` 1.
const WOBBLE_LEAN: f64 = 0.03;

/// Mesh-level shape work applied to a part when its mesh is built.
#[derive(Debug, Clone, PartialEq)]
pub struct ShapePost {
    pub warp: Option<WarpField>,
    /// Slice the mesh along the warp's lattice so the warp is exact (false: move the vertices
    /// only, for far forms, where a close silhouette is enough).
    pub exact: bool,
    /// Blend of every vertex normal toward its face normal (faceting).
    pub flat: f64,
}

/// The warp's five curves: `x` shift by height and by depth, `z` shift by height and by width,
/// `y` shift by height.
const CURVE_X_BY_Y: usize = 0;
const CURVE_X_BY_Z: usize = 1;
const CURVE_Z_BY_Y: usize = 2;
const CURVE_Z_BY_X: usize = 3;
const CURVE_Y_BY_Y: usize = 4;
const CURVES: usize = 5;
/// Waves per curve: two broad, one fine.
const CURVE_WAVES: usize = 3;

/// The wobble warp: one seeded map of asset space onto itself, the same for every part, so two
/// surfaces that touch before it touch after it, exactly.
///
/// It is a sum of five curves, each a function of one coordinate, sampled at whole multiples
/// of the lattice spacing `cell` and joined by straight lines: `x` shifts by height and by
/// depth and `z` by height and by width (posts lean and bend, edges bow in plan), and `y` by
/// height (boards stack unevenly; zero on the ground, so nothing standing on it leaves it).
/// So the map is affine between the planes `x`, `y` and `z` at whole multiples of the cell: a
/// mesh sliced along those planes and warped vertex by vertex is the map's exact image, so no
/// gaps open between parts and no refinement or push is needed. The shading normals follow
/// the same curves made smooth.
///
/// What it leaves out, on purpose: vertical shifts by width or depth (sagging top edges) would
/// move the ground contact, and pinning them to the ground needs diagonal cuts that cost more
/// triangles than a game prop's budget holds; a smooth field, or a full 3D lattice, would need
/// a fine mesh everywhere to keep contacts.
/// With `cell` infinite the map is the fallback lean, `y * (a, 0, b)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WarpField {
    pub seed: i64,
    pub size: f64,
    pub amount: f64,
    /// Lattice spacing in metres; `f64::INFINITY` for the lean only.
    pub cell: f64,
    /// Per curve, `[wavenumber, phase, amplitude]` of each wave.
    waves: [[[f64; 3]; CURVE_WAVES]; CURVES],
    /// The fallback lean's `(a, b)` at `amount` 1.
    lean: [f64; 2],
}

impl WarpField {
    /// `size` sets the waves' lengths, `amp_size` their heights (the asset's middle extent, so
    /// a long, low asset does not sway past its own footprint).
    pub fn new(seed: i64, size: f64, amp_size: f64, amount: f64, cell: f64) -> Self {
        let mut rng = crate::math::DetRng::new(seed);
        let mut waves = [[[0.0; 3]; CURVE_WAVES]; CURVES];
        for curve in waves.iter_mut() {
            for (i, w) in curve.iter_mut().enumerate() {
                let (wave, amp, share) = if i < 2 {
                    (WOBBLE_BROAD_WAVE, WOBBLE_BROAD_AMP, std::f64::consts::FRAC_1_SQRT_2)
                } else {
                    (WOBBLE_FINE_WAVE, WOBBLE_FINE_AMP, 1.0)
                };
                let k = std::f64::consts::TAU / (wave * size * rng.uniform(0.8, 1.25));
                let phase = rng.uniform(0.0, std::f64::consts::TAU);
                *w = [k, phase, amp * share * amp_size * rng.uniform(0.7, 1.3)];
            }
        }
        let th = rng.uniform(0.0, std::f64::consts::TAU);
        Self {
            seed,
            size,
            amount,
            cell,
            waves,
            lean: [WOBBLE_LEAN * th.cos(), WOBBLE_LEAN * th.sin()],
        }
    }

    /// Whether this warp is the lattice (and meshes must be sliced along it).
    pub fn is_lattice(&self) -> bool {
        self.cell.is_finite() && self.cell > 0.0
    }

    /// The smooth curve `c` at coordinate `s`, times the amount.
    fn curve(&self, c: usize, s: f64) -> f64 {
        let mut v = 0.0;
        for w in &self.waves[c] {
            v += w[2] * self.band_limit(w[0]) * (w[0] * s + w[1]).sin();
        }
        v * self.amount
    }

    /// Slice 27c: the lattice joins its samples with straight lines, so a wave it samples
    /// fewer than about five times per length bends long thin parts in kinks at the lattice
    /// planes (a park bench's slats read as broken). Such waves fade out: none under 2.5
    /// samples per wave, full from 5.
    fn band_limit(&self, k: f64) -> f64 {
        if !self.is_lattice() || k <= 0.0 {
            return 1.0;
        }
        let n = std::f64::consts::TAU / k / self.cell;
        let t = ((n - 2.5) / 2.5).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    /// The curve's sample at lattice node `i` (the height curve is zero on the ground).
    fn node(&self, c: usize, i: f64) -> f64 {
        if c == CURVE_Y_BY_Y && i <= 0.0 {
            return 0.0;
        }
        self.curve(c, i * self.cell)
    }

    /// The curve's lattice samples joined by straight lines.
    fn curve_pl(&self, c: usize, s: f64) -> f64 {
        let u = s / self.cell;
        let i = u.floor();
        let f = u - i;
        let a = self.node(c, i);
        if f == 0.0 {
            return a;
        }
        a + (self.node(c, i + 1.0) - a) * f
    }

    /// The warp's displacement at `p`.
    pub fn displacement(&self, p: Vec3) -> Vec3 {
        if self.amount <= 0.0 {
            return Vec3::ZERO;
        }
        if !self.is_lattice() {
            let a = self.amount;
            return Vec3::new(p.y * self.lean[0] * a, 0.0, p.y * self.lean[1] * a);
        }
        Vec3::new(
            self.curve_pl(CURVE_X_BY_Y, p.y) + self.curve_pl(CURVE_X_BY_Z, p.z),
            self.curve_pl(CURVE_Y_BY_Y, p.y),
            self.curve_pl(CURVE_Z_BY_Y, p.y) + self.curve_pl(CURVE_Z_BY_X, p.x),
        )
    }

    pub fn apply(&self, p: Vec3) -> Vec3 {
        p.add(self.displacement(p))
    }

    /// The map the shading normals follow: the same curves made smooth (and the lean itself).
    fn shading_apply(&self, p: Vec3) -> Vec3 {
        if !self.is_lattice() || self.amount <= 0.0 {
            return self.apply(p);
        }
        p.add(Vec3::new(
            self.curve(CURVE_X_BY_Y, p.y) + self.curve(CURVE_X_BY_Z, p.z),
            if p.y <= 0.0 { 0.0 } else { self.curve(CURVE_Y_BY_Y, p.y) },
            self.curve(CURVE_Z_BY_Y, p.y) + self.curve(CURVE_Z_BY_X, p.x),
        ))
    }

    /// Bounds of the box `b` after the warp, exactly: the map is affine between the lattice
    /// planes, so the extremes are at the corners of the box cut along them.
    pub fn warped_bounds(&self, b: Aabb) -> Aabb {
        let axis = |lo: f64, hi: f64| -> Vec<f64> {
            let mut v = vec![lo, hi];
            if self.is_lattice() && hi > lo {
                let k0 = (lo / self.cell).ceil() as i64;
                let k1 = (hi / self.cell).floor() as i64;
                if k1 - k0 < 64 {
                    for k in k0..=k1 {
                        v.push(k as f64 * self.cell);
                    }
                }
            }
            v
        };
        let (xs, ys, zs) = (axis(b.min.x, b.max.x), axis(b.min.y, b.max.y), axis(b.min.z, b.max.z));
        let mut pts = Vec::with_capacity(xs.len() * ys.len() * zs.len());
        for &x in &xs {
            for &y in &ys {
                for &z in &zs {
                    pts.push(self.apply(Vec3::new(x, y, z)));
                }
            }
        }
        Aabb::from_points(&pts)
    }

    /// Jacobian of the shading map by central differences.
    fn jacobian(&self, p: Vec3) -> Mat3 {
        let h = 1e-4 * self.size.max(1e-3);
        let col = |e: Vec3| {
            let a = self.shading_apply(p.add(e.scale(h)));
            let b = self.shading_apply(p.sub(e.scale(h)));
            a.sub(b).scale(0.5 / h)
        };
        Mat3::from_columns(
            col(Vec3::new(1.0, 0.0, 0.0)),
            col(Vec3::new(0.0, 1.0, 0.0)),
            col(Vec3::new(0.0, 0.0, 1.0)),
        )
    }

    /// Carry a normal through the warp (inverse transpose of the Jacobian).
    fn warp_normal(&self, p: Vec3, n: Vec3) -> Vec3 {
        let j = self.jacobian(p);
        let det = j.determinant();
        if det.abs() < 1e-12 {
            return n;
        }
        // Cofactor matrix = det * inverse transpose.
        let m = j.m;
        let c = |r0: usize, c0: usize, r1: usize, c1: usize| m[r0][c0] * m[r1][c1] - m[r0][c1] * m[r1][c0];
        let cof = Mat3 {
            m: [
                [c(1, 1, 2, 2), -c(1, 0, 2, 2), c(1, 0, 2, 1)],
                [-c(0, 1, 2, 2), c(0, 0, 2, 2), -c(0, 0, 2, 1)],
                [c(0, 1, 1, 2), -c(0, 0, 1, 2), c(0, 0, 1, 1)],
            ],
        };
        let out = cof.mul_vec(n).scale(det.signum());
        if out.length() > 1e-12 {
            out.normalize()
        } else {
            n
        }
    }
}

/// Apply a part's [`ShapePost`] to its freshly built rest-pose mesh (asset space).
pub fn apply_post(post: &ShapePost, pm: &mut PartMesh) {
    if pm.triangles.is_empty() {
        return;
    }
    if let Some(field) = post.warp {
        // Slicing changes the triangle list, so only where nothing else is stored per triangle
        // or per vertex that the slicer would not carry (elsewhere the vertices are warped as
        // they are, which is close but not exact).
        let can_slice = post.exact
            && field.is_lattice()
            && pm.morph_targets.is_empty()
            && pm.tri_cover_blend.is_empty()
            && pm.soft_meta.is_none()
            && pm.skin_data.is_none()
            && pm.merged_covers.is_none()
            && (pm.tri_material.is_empty() || pm.tri_material.len() == pm.triangles.len())
            && is_closed_enough(&pm.triangles);
        if can_slice {
            slice_along_lattice(pm, field.cell, SLICE_SNAP * field.size);
        }
        warp_triangles(&mut pm.triangles, &field, pm.is_smooth);
        for p in &mut pm.pinch_points {
            *p = field.apply(*p);
        }
        if let Some(ref hi) = pm.bake_source {
            let mut hi_mesh = (**hi).clone();
            warp_triangles(&mut hi_mesh.triangles, &field, true);
            recompute_bounds(&mut hi_mesh);
            pm.bake_source = Some(Arc::new(hi_mesh));
        }
        recompute_bounds(pm);
    }
    if post.flat > 0.0 {
        let t = post.flat.clamp(0.0, 1.0);
        for tri in &mut pm.triangles {
            let f = tri.normal;
            for k in 0..3 {
                let n = tri.v_normals[k].scale(1.0 - t).add(f.scale(t));
                tri.v_normals[k] = if n.length() > 1e-12 { n.normalize() } else { f };
            }
        }
    }
}

/// A vertex this close to a lattice plane (share of the asset's size) counts as on it: no
/// slivers, and the warp's error there is far below a millimetre.
const SLICE_SNAP: f64 = 2e-4;

/// Whether a mesh is closed: every edge (positions to 10 micrometres, as `inside_out` reads
/// them) met once each way. Open shells (covers, cards, cloth) are not sliced: slicing would
/// shrink their share of open edges, and `inside_out` would then read their winding as a
/// volume's.
fn is_closed_enough(tris: &[Triangle]) -> bool {
    let q = |v: Vec3| ((v.x * 1e5).round() as i64, (v.y * 1e5).round() as i64, (v.z * 1e5).round() as i64);
    let mut dir: std::collections::HashMap<((i64, i64, i64), (i64, i64, i64)), i64> = std::collections::HashMap::new();
    for t in tris {
        let k = [q(t.v[0]), q(t.v[1]), q(t.v[2])];
        for e in 0..3 {
            let (a, b) = (k[e], k[(e + 1) % 3]);
            if a != b {
                *dir.entry((a, b)).or_insert(0) += 1;
            }
        }
    }
    !dir.is_empty() && dir.iter().all(|(&(a, b), &n)| dir.get(&(b, a)).copied().unwrap_or(0) == n)
}

fn warp_triangles(tris: &mut [Triangle], field: &WarpField, smooth: bool) {
    for tri in tris {
        let old = tri.v;
        tri.v = old.map(|p| field.apply(p));
        let n = tri.v[1].sub(tri.v[0]).cross(tri.v[2].sub(tri.v[0]));
        if n.length() > 1e-18 {
            tri.normal = n.normalize();
        }
        if smooth {
            for k in 0..3 {
                tri.v_normals[k] = field.warp_normal(old[k], tri.v_normals[k]);
            }
        } else {
            tri.v_normals = [tri.normal; 3];
        }
    }
}

fn recompute_bounds(pm: &mut PartMesh) {
    let pts: Vec<Vec3> = pm.triangles.iter().flat_map(|t| t.v).collect();
    if !pts.is_empty() {
        pm.bounds = Aabb::from_points(&pts);
    }
}

/// Slice every triangle along the planes `x`, `y` and `z` at whole multiples of `cell`, where
/// the warp bends, so it is affine on each piece. Conforming: a cut on an edge is decided by
/// the edge's two ends alone and computed from them in a fixed order, so both triangles on an
/// edge cut it at the same point and a closed part stays closed. A vertex within `eps` of a
/// plane counts as on it (no slivers).
pub fn slice_along_lattice(pm: &mut PartMesh, cell: f64, eps: f64) {
    let has_tri_mat = !pm.tri_material.is_empty();
    let mut tris: Vec<(Triangle, Option<usize>)> = pm
        .triangles
        .iter()
        .enumerate()
        .map(|(i, t)| (*t, if has_tri_mat { pm.tri_material[i] } else { None }))
        .collect();
    for n in [Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0)] {
        let mut next = Vec::with_capacity(tris.len() + tris.len() / 2);
        for (t, m) in tris {
            let d = t.v.map(|p| n.dot(p));
            let lo = d[0].min(d[1]).min(d[2]);
            let hi = d[0].max(d[1]).max(d[2]);
            let k0 = ((lo + eps) / cell).ceil() as i64;
            let k1 = ((hi - eps) / cell).floor() as i64;
            if k0 > k1 {
                next.push((t, m));
                continue;
            }
            let mut pieces = vec![t];
            for k in k0..=k1 {
                let off = k as f64 * cell;
                let mut cut = Vec::with_capacity(pieces.len() + 2);
                for p in &pieces {
                    cut_by_plane(p, n, off, eps, &mut cut);
                }
                pieces = cut;
            }
            next.extend(pieces.into_iter().map(|p| (p, m)));
        }
        tris = next;
    }
    pm.triangles = tris.iter().map(|(t, _)| *t).collect();
    if has_tri_mat {
        pm.tri_material = tris.iter().map(|(_, m)| *m).collect();
    }
}

#[derive(Clone, Copy)]
struct Corner {
    p: Vec3,
    n: Vec3,
    uv: [f64; 2],
    c: Option<[f32; 3]>,
}

fn corner(t: &Triangle, k: usize) -> Corner {
    Corner {
        p: t.v[k],
        n: t.v_normals[k],
        uv: t.uv[k],
        c: t.vertex_colors.map(|vc| vc[k]),
    }
}

/// The point where the plane `n . p = off` cuts the edge `a`-`b`, with everything carried.
/// The ends are put in a fixed order first so either triangle on the edge gets the same bits.
fn cut_edge(a: &Corner, b: &Corner, n: Vec3, off: f64) -> Corner {
    let (lo, hi) = if (a.p.x, a.p.y, a.p.z) <= (b.p.x, b.p.y, b.p.z) { (a, b) } else { (b, a) };
    let dl = n.dot(lo.p) - off;
    let dh = n.dot(hi.p) - off;
    let t = (dl / (dl - dh)).clamp(0.0, 1.0);
    let l = |x: f64, y: f64| x + (y - x) * t;
    let nn = lo.n.scale(1.0 - t).add(hi.n.scale(t));
    Corner {
        p: Vec3::new(l(lo.p.x, hi.p.x), l(lo.p.y, hi.p.y), l(lo.p.z, hi.p.z)),
        n: if nn.length() > 1e-12 { nn.normalize() } else { lo.n },
        uv: [l(lo.uv[0], hi.uv[0]), l(lo.uv[1], hi.uv[1])],
        c: match (lo.c, hi.c) {
            (Some(x), Some(y)) => {
                let lf = |a: f32, b: f32| a + (b - a) * t as f32;
                Some([lf(x[0], y[0]), lf(x[1], y[1]), lf(x[2], y[2])])
            }
            _ => None,
        },
    }
}

fn make_tri(src: &Triangle, c: [Corner; 3]) -> Triangle {
    let mut t = *src;
    t.v = [c[0].p, c[1].p, c[2].p];
    t.v_normals = [c[0].n, c[1].n, c[2].n];
    t.uv = [c[0].uv, c[1].uv, c[2].uv];
    if src.vertex_colors.is_some() {
        t.vertex_colors = Some([
            c[0].c.unwrap_or([1.0; 3]),
            c[1].c.unwrap_or([1.0; 3]),
            c[2].c.unwrap_or([1.0; 3]),
        ]);
    }
    // The face normal of a planar split is the parent's.
    t.normal = src.normal;
    t
}

/// Cut one triangle by the plane `n . p = off`, keeping its winding.
fn cut_by_plane(t: &Triangle, n: Vec3, off: f64, eps: f64, out: &mut Vec<Triangle>) {
    let s = t.v.map(|p| {
        let d = n.dot(p) - off;
        if d > eps {
            1i8
        } else if d < -eps {
            -1
        } else {
            0
        }
    });
    if !(s.contains(&1) && s.contains(&-1)) {
        out.push(*t);
        return;
    }
    let c = [corner(t, 0), corner(t, 1), corner(t, 2)];
    if let Some(z) = s.iter().position(|&x| x == 0) {
        // One corner on the plane, the other two on either side.
        let a = c[z];
        let b = c[(z + 1) % 3];
        let o = c[(z + 2) % 3];
        let m = cut_edge(&b, &o, n, off);
        out.push(make_tri(t, [a, b, m]));
        out.push(make_tri(t, [a, m, o]));
        return;
    }
    // The lone corner `i` on its side; the edges from it are cut.
    let i = (0..3).find(|&i| s[i] != s[(i + 1) % 3] && s[i] != s[(i + 2) % 3]).unwrap_or(0);
    let a = c[i];
    let b = c[(i + 1) % 3];
    let o = c[(i + 2) % 3];
    let m1 = cut_edge(&a, &b, n, off);
    let m2 = cut_edge(&o, &a, n, off);
    out.push(make_tri(t, [a, m1, m2]));
    // The quad m1-b-o-m2 along its shorter diagonal.
    if o.p.sub(m1.p).length_sq() <= b.p.sub(m2.p).length_sq() {
        out.push(make_tri(t, [m1, b, o]));
        out.push(make_tri(t, [m1, o, m2]));
    } else {
        out.push(make_tri(t, [m1, b, m2]));
        out.push(make_tri(t, [b, o, m2]));
    }
}
// ---------------------------------------------------------------------------------------------
// The asset pass
// ---------------------------------------------------------------------------------------------

/// What [`shape_asset`] did, for `report["shape"]`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ShapeSummary {
    /// Rows of repeated pieces `detail_scale` found, as (first piece's name, pieces before, after).
    pub rows: Vec<(String, usize, usize)>,
    pub thickened: usize,
    pub softened: usize,
    pub faceted: usize,
    pub warped: usize,
    /// Spacing of the wobble lattice (metres); 0 without wobble or when the budget left only
    /// the lean.
    pub wobble_cell: f64,
    /// The warp used, for the far form ([`shape_far`]).
    pub warp: Option<WarpField>,
    /// Why wobble was left out, when it was.
    pub wobble_note: Option<String>,
    /// Parts left as the script made them (but for wobble) because shaping them opened a
    /// contact.
    pub kept: Vec<String>,
}

/// One row `detail_scale` changed, in `report["shape"]["rows"]`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ShapeRowReport {
    pub part: String,
    pub pieces: usize,
    pub now: usize,
}

/// `report["shape"]`: what the shape dials did to the asset (by addition, slice 27b).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ShapeReport {
    pub dials: BTreeMap<String, f64>,
    pub rows: Vec<ShapeRowReport>,
    pub thickened_parts: usize,
    pub softened_parts: usize,
    pub faceted_parts: usize,
    pub warped_parts: usize,
    /// Spacing of the wobble lattice (metres): the length over which edges bend. 0 without
    /// wobble, or when the budget left room only for a lean (the whole asset sheared).
    pub wobble_cell_m: f64,
    /// Why wobble was left out, when it was turned but did nothing.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub wobble_note: Option<String>,
    /// Parts left as the script made them (but for wobble) because thickening, rounding,
    /// faceting or regrouping them opened a contact.
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub kept_parts: Vec<String>,
}

impl ShapeSummary {
    pub fn to_report(&self, dials: &ShapeDials) -> ShapeReport {
        ShapeReport {
            dials: dials.to_map(),
            rows: self
                .rows
                .iter()
                .map(|(p, a, b)| ShapeRowReport {
                    part: p.clone(),
                    pieces: *a,
                    now: *b,
                })
                .collect(),
            thickened_parts: self.thickened,
            softened_parts: self.softened,
            faceted_parts: self.faceted,
            warped_parts: self.warped,
            wobble_cell_m: (self.wobble_cell * 1e6).round() / 1e6,
            wobble_note: self.wobble_note.clone(),
            kept_parts: self.kept.clone(),
        }
    }
}

/// Levels the budget fitting can lower.
#[derive(Debug, Clone, Copy)]
struct Levels {
    /// Multiplier on the wobble lattice's spacing (`f64::INFINITY`: the lean only).
    cell_scale: f64,
    /// Whether softness may bevel boxes that had no bevel.
    new_bevels: bool,
}

struct Ctx<'a> {
    dials: &'a ShapeDials,
    size: f64,
    /// The asset's middle extent: what chunkiness measures thickness against.
    mid_size: f64,
    detail: Option<DetailLevel>,
    warp: Option<WarpField>,
    levels: Levels,
    protected: &'a [String],
    /// Parts left as the script made them (but for wobble): shaping them opened a contact.
    keep: &'a [String],
    /// Bounds of cloth parts: nothing near them grows or regroups (they were draped as made).
    cloth: Vec<Aabb>,
    faceted_names: Vec<String>,
    faceted_unnamed: bool,
    /// Every part's name and bounds as the script made them, and which touch which (for
    /// detail_scale only).
    all_bounds: Vec<(Option<String>, Aabb)>,
    touching: Vec<Vec<usize>>,
    summary: ShapeSummary,
    /// Rows and thickening already done by [`thicken_and_carry`].
    pre_done: bool,
}

fn asset_size(asset: &Asset) -> f64 {
    let b = asset.bounds();
    let (x, y, z) = b.size();
    x.max(y).max(z).max(1e-3)
}

/// The middle of the asset's three bounding extents (for a long fence its height, for a
/// table its depth): thickness reads against it better than against the longest.
fn asset_mid_size(asset: &Asset) -> f64 {
    let (x, y, z) = asset.bounds().size();
    let mut e = [x, y, z];
    e.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    e[1].max(1e-3)
}

fn name_seed(name: &str) -> i64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in name.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    (h >> 1) as i64
}

/// Apply the shape dials to an asset, returning the shaped asset (or `None` when no dial is
/// turned) and what was done. Deterministic: same asset and dials, same result.
pub fn shape_asset(asset: &Asset, dials: &ShapeDials) -> Result<Option<(Asset, ShapeSummary)>, String> {
    if !dials.any() {
        return Ok(None);
    }
    dials.validate()?;
    // Wobble keeps every contact exactly; the other dials change parts' sizes and edges, which
    // can open a contact the script made (a rounded edge that a panel stood on). Parts that
    // come apart are left as the script made them (wobble still bends them), up to three rounds.
    let reshapes = dials.chunkiness > 0.0 || dials.softness > 0.0 || dials.faceting > 0.0 || dials.detail_scale > 0.0;
    let apart_before = if reshapes { apart(asset) } else { BTreeSet::new() };
    let mut keep: Vec<String> = Vec::new();
    for round in 0..3 {
        let (out, mut summary) = fit_budget(asset, dials, &keep)?;
        let still: Vec<String> = if reshapes {
            apart(&out).difference(&apart_before).cloned().collect()
        } else {
            Vec::new()
        };
        let mut lost: Vec<String> = still.iter().filter(|n| !keep.contains(n)).cloned().collect();
        if lost.is_empty() && !still.is_empty() {
            // Kept, and still apart: what they touched changed too, so keep that as well.
            lost = touching_names(asset, &still).into_iter().filter(|n| !keep.contains(n)).collect();
        }
        if lost.is_empty() || round == 2 {
            summary.kept = keep;
            return Ok(Some((out, summary)));
        }
        keep.extend(lost);
    }
    unreachable!()
}

/// Names of the parts whose bounds touch (within 1 mm) those of the parts named `names`.
fn touching_names(asset: &Asset, names: &[String]) -> Vec<String> {
    let mine: Vec<Aabb> = asset.parts.iter().filter(|q| named_in(q, names)).map(|q| q.bounds()).collect();
    let mut out: Vec<String> = asset
        .parts
        .iter()
        .filter(|q| !named_in(q, names))
        .filter(|q| {
            let b = q.bounds();
            mine.iter().any(|m| aabb_gap(*m, b) <= 1e-3)
        })
        .filter_map(|q| q.name.clone())
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Parts not in the largest touching cluster, at rest and with joints moved.
fn apart(asset: &Asset) -> BTreeSet<String> {
    fn small(clusters: Vec<crate::checks::ClusterInfo>, out: &mut BTreeSet<String>) {
        let Some(big) = clusters.iter().map(|c| c.parts.len()).max() else {
            return;
        };
        let mut skipped = false;
        for c in clusters {
            if !skipped && c.parts.len() == big {
                skipped = true;
                continue;
            }
            out.extend(c.parts);
        }
    }
    let mut out = BTreeSet::new();
    let scene = asset.build_scene_mesh();
    small(crate::checks::find_contact_clusters(&scene), &mut out);
    if scene.has_joints() {
        small(crate::checks::find_contact_clusters(&asset.build_moved_scene_mesh()), &mut out);
    }
    out
}

/// The shaped asset within its budget: a coarser wobble lattice first, then the lean alone
/// (no slicing), then no new bevels, until it fits (when the script's own build fits).
fn fit_budget(asset: &Asset, dials: &ShapeDials, keep: &[String]) -> Result<(Asset, ShapeSummary), String> {
    let mut levels = Levels {
        cell_scale: 1.0,
        new_bevels: true,
    };
    let (mut out, mut summary) = shape_at(asset, dials, levels, keep)?;
    if let Some(budget) = asset.budget {
        let base = budget_count(asset);
        if base <= budget {
            let ladder: [(f64, bool); 5] = [
                (1.5, true),
                (2.25, true),
                (3.4, true),
                (f64::INFINITY, true),
                (f64::INFINITY, false),
            ];
            for step in ladder {
                if budget_count(&out) <= budget {
                    break;
                }
                if summary.warp.is_none() && step.1 {
                    continue;
                }
                levels = Levels {
                    cell_scale: step.0,
                    new_bevels: step.1,
                };
                let (o, s) = shape_at(asset, dials, levels, keep)?;
                out = o;
                summary = s;
            }
        }
    }
    Ok((out, summary))
}

thread_local! {
    /// Slice 27c: the look the shaped asset is built in, so the budget ladder counts the
    /// triangles that look builds (covers resolve per look: a snowy roof was 4 over in painted).
    static BUDGET_LOOK: std::cell::RefCell<Option<crate::look::LookConfig>> = const { std::cell::RefCell::new(None) };
}

/// [`shape_asset`] for a build in `look` (its shape dials at 0): the budget ladder counts the
/// triangles as that look builds them.
pub fn shape_asset_for_look(
    asset: &Asset,
    dials: &ShapeDials,
    look: &crate::look::LookConfig,
) -> Result<Option<(Asset, ShapeSummary)>, String> {
    BUDGET_LOOK.with(|b| *b.borrow_mut() = Some(look.clone()));
    let out = shape_asset(asset, dials);
    BUDGET_LOOK.with(|b| *b.borrow_mut() = None);
    out
}

/// Triangles as the budget check counts them (each scattered copy's mesh once).
fn budget_count(asset: &Asset) -> usize {
    let look = BUDGET_LOOK.with(|b| b.borrow().clone());
    let built = look.as_ref().map(|lk| match lk.exact_legacy {
        Some(kind) => asset.build_scene_mesh_for_style(kind),
        None => asset.build_scene_mesh_for_look(lk),
    });
    let scene = match built {
        Some(Ok((sc, _))) => sc,
        _ => asset.build_scene_mesh(),
    };
    let all = scene.total_triangles();
    all - crate::scatter_checks::repeated_copy_triangles(&scene).min(all)
}

/// The far form of a shaped asset: the near form's wobble, moving vertices only (a far form
/// needs a close silhouette, not exact contacts). The other dials leave far forms alone.
pub fn shape_far(far: &Asset, near: &ShapeSummary) -> Option<Asset> {
    let warp = near.warp?;
    fn walk(nodes: &[SceneNode], w: &WarpField) -> Vec<SceneNode> {
        nodes
            .iter()
            .map(|n| match n {
                SceneNode::Part(p) => {
                    let mut part = p.clone();
                    if let Some(ref mut j) = part.joint {
                        j.pivot = w.apply(j.pivot);
                    }
                    part.game.shape_post = Some(Arc::new(ShapePost {
                        warp: Some(*w),
                        exact: false,
                        flat: 0.0,
                    }));
                    SceneNode::Part(part)
                }
                SceneNode::Group(g) => SceneNode::Group(Group {
                    name: g.name.clone(),
                    children: walk(&g.children, w),
                    joint: g.joint.as_ref().map(|j| {
                        let mut j = j.clone();
                        j.pivot = w.apply(j.pivot);
                        j
                    }),
                    ridge_line: g.ridge_line.map(|(a, b)| (w.apply(a), w.apply(b))),
                }),
                other => other.clone(),
            })
            .collect()
    }
    let mut out = far.clone();
    out.children = walk(&far.children, &warp);
    out.parts = collect_parts(&out.children);
    Some(out)
}

fn shape_at(asset: &Asset, dials: &ShapeDials, levels: Levels, keep: &[String]) -> Result<(Asset, ShapeSummary), String> {
    let size = asset_size(asset);
    let cell = WOBBLE_CELL * size * levels.cell_scale;
    // A walk clip's planted feet were solved on the bones as the script made them; bent bones
    // would make the feet slide, so walkers keep their shape.
    let walker = asset.clips.iter().any(|c| c.walk_meta.is_some());
    let warp = (dials.wobble > 0.0 && !walker).then(|| {
        WarpField::new(name_seed(&asset.name), size, asset_mid_size(asset), dials.wobble, cell)
    });
    let wobble_cell = if warp.is_some() && cell.is_finite() { cell } else { 0.0 };
    // Parts named by the script's expectations and allowances keep their identity.
    let mut protected: Vec<String> = Vec::new();
    for e in &asset.expectations {
        let refs = match e {
            crate::expect::ExpectationSpec::Contact { a, b, .. }
            | crate::expect::ExpectationSpec::Gap { a, b, .. } => vec![a, b],
            crate::expect::ExpectationSpec::Within { inner, outer, .. } => vec![inner, outer],
        };
        protected.extend(refs.into_iter().filter_map(|r| r.explicit_name.clone()));
    }
    for a in &asset.allowances {
        protected.extend(a.parts.iter().cloned());
    }
    protected.extend(keep.iter().cloned());
    let all_bounds: Vec<(Option<String>, Aabb)> = asset.parts.iter().map(|q| (q.name.clone(), q.bounds())).collect();
    let mut ctx = Ctx {
        dials,
        size,
        mid_size: asset_mid_size(asset),
        detail: asset.detail,
        warp,
        levels,
        protected: &protected,
        keep,
        cloth: asset
            .parts
            .iter()
            .filter(|q| matches!(q.primitive, Primitive::Cloth(_)))
            .map(|q| q.bounds())
            .collect(),
        faceted_names: Vec::new(),
        faceted_unnamed: false,
        all_bounds: all_bounds.clone(),
        touching: if dials.detail_scale > 0.0 { touching(&all_bounds) } else { Vec::new() },
        summary: ShapeSummary {
            wobble_cell,
            warp,
            wobble_note: (dials.wobble > 0.0 && walker)
                .then(|| "wobble left out: the asset has a walk clip, whose planted feet need its bones as made".to_string()),
            ..ShapeSummary::default()
        },
        pre_done: false,
    };
    let children = if dials.chunkiness > 0.0 {
        let c = thicken_and_carry(&asset.children, &mut ctx);
        ctx.pre_done = true;
        c
    } else {
        asset.children.clone()
    };
    let children = shape_children(&children, &mut ctx)?;
    let mut out = asset.clone();
    out.children = children;
    out.skeletons = asset.skeletons.iter().map(|sk| warp_skeleton(sk, &ctx)).collect();
    out.parts = collect_parts(&out.children);
    out.triangles = out.parts.iter().map(|p| p.triangle_count_at(out.detail)).sum();
    // Fewer sides on round parts is what faceting is for: say so, rather than warn about it.
    if ctx.summary.faceted > 0 || dials.faceting >= 0.5 {
        // From half way the whole asset reads low-poly: every part may show its facets.
        let parts = if ctx.faceted_unnamed || dials.faceting >= 0.5 { Vec::new() } else { ctx.faceted_names.clone() };
        out.allowances.push(crate::expect::AllowanceSpec::new(
            "faceted_curve",
            parts,
            "faceting dial: fewer sides on round parts, on purpose",
        )?);
    }
    Ok((out, ctx.summary))
}

fn collect_parts(nodes: &[SceneNode]) -> Vec<Part> {
    let mut out = Vec::new();
    fn walk(n: &SceneNode, out: &mut Vec<Part>) {
        match n {
            SceneNode::Part(p) => out.push(p.clone()),
            SceneNode::Group(g) => g.children.iter().for_each(|c| walk(c, out)),
            _ => {}
        }
    }
    nodes.iter().for_each(|n| walk(n, &mut out));
    out
}

fn shape_children(nodes: &[SceneNode], ctx: &mut Ctx) -> Result<Vec<SceneNode>, String> {
    let nodes = if ctx.dials.detail_scale > 0.0 && !ctx.pre_done {
        regroup_rows(nodes, ctx)
    } else {
        nodes.to_vec()
    };
    let mut out = Vec::with_capacity(nodes.len());
    for n in &nodes {
        out.push(match n {
            SceneNode::Part(p) => SceneNode::Part(shape_part(p, ctx)),
            SceneNode::Group(g) => SceneNode::Group(Group {
                name: g.name.clone(),
                children: shape_children(&g.children, ctx)?,
                joint: g.joint.as_ref().map(|j| warp_joint(j, ctx)),
                ridge_line: g.ridge_line.map(|(a, b)| (warp_point(a, ctx), warp_point(b, ctx))),
            }),
            SceneNode::Socket(s) => SceneNode::Socket(Socket {
                position: warp_point(s.position, ctx),
                ..s.clone()
            }),
            SceneNode::Skeleton(sk) => SceneNode::Skeleton(warp_skeleton(sk, ctx)),
            other => other.clone(),
        });
    }
    Ok(out)
}

fn warp_point(p: Vec3, ctx: &Ctx) -> Vec3 {
    match ctx.warp {
        Some(w) => w.apply(p),
        None => p,
    }
}

fn warp_skeleton(sk: &crate::rig::Skeleton, ctx: &Ctx) -> crate::rig::Skeleton {
    let mut out = sk.clone();
    for b in &mut out.bones {
        b.head = warp_point(b.head, ctx);
        b.tail = warp_point(b.tail, ctx);
    }
    out
}

fn warp_joint(j: &Joint, ctx: &Ctx) -> Joint {
    let mut out = j.clone();
    out.pivot = warp_point(j.pivot, ctx);
    out
}

// ---------------------------------------------------------------------------------------------
// Per part: chunkiness, softness, faceting, and the mesh-level post
// ---------------------------------------------------------------------------------------------

/// A thin dimension `d` grown by chunkiness `c` toward `target`: strictly increasing in `d`, so
/// two parts of different thickness never end up the same (their faces would coincide).
fn grow(d: f64, c: f64, target: f64) -> f64 {
    if c <= 0.0 || d <= 0.0 {
        return d;
    }
    d + (c * CHUNK_PULL * (target - d).max(0.0)).min(c * CHUNK_MAX_GROWTH * d)
}

#[cfg(test)]
pub(crate) fn grow_for_tests(d: f64, c: f64, target: f64) -> f64 {
    grow(d, c, target)
}

#[cfg(test)]
pub(crate) fn row_weights_for_tests(n: usize, d: f64) -> Vec<f64> {
    row_weights(n, d)
}

/// [`grow`], by at most `room`.
fn grow_in(d: f64, c: f64, target: f64, room: f64) -> f64 {
    grow(d, c, target).min(d + room.max(0.0))
}

/// The world axis a part's local axis `k` lies closest to.
fn world_axis(rot: &Mat3, k: usize) -> usize {
    let col = [rot.m[0][k].abs(), rot.m[1][k].abs(), rot.m[2][k].abs()];
    (0..3).max_by(|&i, &j| col[i].partial_cmp(&col[j]).unwrap_or(std::cmp::Ordering::Equal)).unwrap_or(k)
}

fn shape_part(p: &Part, ctx: &mut Ctx) -> Part {
    let mut part = p.clone();
    // Near cloth, parts stay as the cloth was draped over them.
    let kept = named_in(p, ctx.keep) || ctx.cloth.iter().any(|c| aabb_gap(p.bounds(), *c) <= 0.02 * ctx.size);
    if ctx.dials.softness > 0.0 && !kept && soften(&mut part, ctx) {
        ctx.summary.softened += 1;
    }
    if ctx.dials.faceting > 0.0 && !kept && facet_sides(&mut part, ctx) {
        ctx.summary.faceted += 1;
        match p.name {
            Some(ref n) => ctx.faceted_names.push(n.clone()),
            None => ctx.faceted_unnamed = true,
        }
    }
    if let Some(ref j) = p.joint {
        part.joint = Some(warp_joint(j, ctx));
    }
    if ctx.warp.is_some() || ctx.dials.faceting > 0.0 {
        if ctx.warp.is_some() {
            ctx.summary.warped += 1;
        }
        let mut warp = ctx.warp;
        // Scattered copies keep sharing one mesh: each moves whole, by the warp at its base.
        if let (Some(w), Some(info)) = (ctx.warp, crate::scatter::lookup_copy(p.game.source_id)) {
            let base = part.transform.transform_point(info.local_base);
            part.transform = part.transform.translate(w.displacement(base));
            warp = None;
        }
        // Ropes are rebuilt (and settled) from their points when the scene is built, so the
        // points move, not the mesh.
        if let (Some(w), Primitive::Rope(r)) = (warp, &mut part.primitive) {
            let t = part.transform;
            let inv = t.inverse();
            let mv = |q: Vec3| inv.transform_point(w.apply(t.transform_point(q)));
            r.centerline = r.centerline.iter().map(|&q| mv(q)).collect();
            if let Some(ref mut spec) = r.settle_spec {
                spec.raw_points = spec.raw_points.iter().map(|&q| mv(q)).collect();
            }
            warp = None;
        }
        if warp.is_some() || ctx.dials.faceting > 0.0 {
            part.game.shape_post = Some(Arc::new(ShapePost {
                warp,
                // Covers and snow shells are grown from the part's mesh as built; they read a
                // sliced mesh badly, so a covered part's vertices move without slicing.
                exact: part.cover_shell.is_none() && part.soft_covers.is_empty(),
                flat: ctx.dials.faceting,
            }));
        }
    }
    part
}

/// Rows (detail_scale) and thickening (chunkiness) over the whole tree, then carry every part
/// that rests on a face of a thickened part out with that face, so a rivet on a strap on a
/// board stays on the strap's surface rather than ending up buried in it.
///
/// A part does not grow toward a neighbour it stands beside (boards side by side, pickets in
/// a fence): that would push them into each other with coplanar faces. Parts near cloth do not
/// grow at all (the cloth was draped over them as they were).
fn thicken_and_carry(nodes: &[SceneNode], ctx: &mut Ctx) -> Vec<SceneNode> {
    fn regroup(nodes: &[SceneNode], ctx: &mut Ctx) -> Vec<SceneNode> {
        let nodes = if ctx.dials.detail_scale > 0.0 {
            regroup_rows(nodes, ctx)
        } else {
            nodes.to_vec()
        };
        nodes
            .into_iter()
            .map(|n| match n {
                SceneNode::Group(g) => SceneNode::Group(Group {
                    children: regroup(&g.children, ctx),
                    ..g
                }),
                other => other,
            })
            .collect()
    }
    fn grow_all(nodes: Vec<SceneNode>, ctx: &mut Ctx, rooms: &[[f64; 3]], after: &mut Vec<Footprint>, at: &mut usize) -> Vec<SceneNode> {
        nodes
            .into_iter()
            .map(|n| match n {
                SceneNode::Part(mut p) => {
                    if !named_in(&p, ctx.keep) && thicken(&mut p, ctx, rooms[*at]) {
                        ctx.summary.thickened += 1;
                    }
                    after.push(Footprint::of(&p));
                    *at += 1;
                    SceneNode::Part(p)
                }
                SceneNode::Group(g) => SceneNode::Group(Group {
                    children: grow_all(g.children, ctx, rooms, after, at),
                    ..g
                }),
                other => other,
            })
            .collect()
    }
    fn shift(nodes: Vec<SceneNode>, shifts: &[Vec3], at: &mut usize) -> Vec<SceneNode> {
        nodes
            .into_iter()
            .map(|n| match n {
                SceneNode::Part(mut p) => {
                    let d = shifts[*at];
                    *at += 1;
                    if d.length() > 0.0 {
                        p.transform = p.transform.translate(d);
                        if let Some(ref mut j) = p.joint {
                            j.pivot = j.pivot.add(d);
                        }
                    }
                    SceneNode::Part(p)
                }
                SceneNode::Group(g) => SceneNode::Group(Group {
                    children: shift(g.children, shifts, at),
                    ..g
                }),
                other => other,
            })
            .collect()
    }
    let tree = regroup(nodes, ctx);
    let parts = collect_parts(&tree);
    let before: Vec<Footprint> = parts.iter().map(Footprint::of).collect();
    let rooms = growth_rooms(&parts, &before, ctx.size);
    let mut after = Vec::with_capacity(parts.len());
    let mut at = 0;
    let tree = grow_all(tree, ctx, &rooms, &mut after, &mut at);
    let shifts = carry_shifts(&before, &after);
    let mut at = 0;
    shift(tree, &shifts, &mut at)
}

/// A part's shape for carrying: its own oriented box for boxes and extrusions, its axis for
/// rods and lathes, its centre line for tubes and sweeps, else its bounds.
#[derive(Debug, Clone)]
enum Hull {
    Boxy { rot: Mat3, half: [f64; 3] },
    Round { axis: Vec3, radius: f64, half_len: f64 },
    Path { pts: Vec<Vec3>, radius: f64 },
}

#[derive(Debug, Clone)]
struct Footprint {
    aabb: Aabb,
    centre: Vec3,
    hull: Hull,
}

impl Footprint {
    fn of(p: &Part) -> Self {
        let aabb = p.bounds();
        let centre = aabb.center();
        let t = p.transform;
        let y_axis = t.rot.mul_vec(Vec3::new(0.0, 1.0, 0.0));
        let hull = match &p.primitive {
            Primitive::Box { width, height, depth, .. } => Hull::Boxy {
                rot: t.rot,
                half: [0.5 * width, 0.5 * height, 0.5 * depth],
            },
            Primitive::Extrude { points, depth, .. } => {
                let (mut x0, mut x1, mut y0, mut y1) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
                for q in points {
                    x0 = x0.min(q.0);
                    x1 = x1.max(q.0);
                    y0 = y0.min(q.1);
                    y1 = y1.max(q.1);
                }
                Hull::Boxy {
                    rot: t.rot,
                    half: [0.5 * (x1 - x0).max(0.0), 0.5 * (y1 - y0).max(0.0), 0.5 * depth],
                }
            }
            Primitive::Rod { length, radius, .. } => Hull::Round {
                axis: y_axis,
                radius: *radius,
                half_len: 0.5 * length,
            },
            Primitive::Lathe { profile, path_profile: None, .. } => {
                let rmax = profile.iter().map(|q| q.0).fold(0.0_f64, f64::max);
                let (h0, h1) = profile
                    .iter()
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), q| (lo.min(q.1), hi.max(q.1)));
                Hull::Round {
                    axis: y_axis,
                    radius: rmax,
                    half_len: 0.5 * (h1 - h0).max(0.0),
                }
            }
            Primitive::Tube { path, radii, .. } => Hull::Path {
                pts: path.sample(DetailLevel::Medium).into_iter().map(|q| t.transform_point(q)).collect(),
                radius: radii.iter().copied().fold(0.0_f64, f64::max),
            },
            Primitive::Sweep { points, path, .. } => Hull::Path {
                pts: path.sample(DetailLevel::Medium).into_iter().map(|q| t.transform_point(q)).collect(),
                radius: points.iter().map(|q| q.0.hypot(q.1)).fold(0.0_f64, f64::max),
            },
            _ => {
                let (x, y, z) = aabb.size();
                Hull::Boxy {
                    rot: Mat3::IDENTITY,
                    half: [0.5 * x, 0.5 * y, 0.5 * z],
                }
            }
        };
        Self { aabb, centre, hull }
    }

    fn volume(&self) -> f64 {
        let (x, y, z) = self.aabb.size();
        x.max(1e-9) * y.max(1e-9) * z.max(1e-9)
    }

    fn thin_axis(&self) -> usize {
        let (x, y, z) = self.aabb.size();
        let e = [x, y, z];
        (0..3).min_by(|&i, &j| e[i].partial_cmp(&e[j]).unwrap_or(std::cmp::Ordering::Equal)).unwrap_or(0)
    }

    /// Where a part centred at `c` with world half extents `ha` rests on this part's surface:
    /// `(how far its near side is from the surface, outward normal, which face)`, or `None`
    /// when it does not rest on it (near side on, or up to `1.2` of its half extent into, the
    /// surface, and its centre over the face).
    fn rest(&self, c: Vec3, ha: [f64; 3]) -> Option<(f64, Vec3, usize)> {
        let ext = |n: Vec3| ha[0] * n.x.abs() + ha[1] * n.y.abs() + ha[2] * n.z.abs();
        let fits = |near: f64, surface: f64, e: f64| near >= surface - (1.2 * e + 1e-3) && near <= surface + 1e-3;
        let rel = c.sub(self.centre);
        match &self.hull {
            Hull::Boxy { rot, half } => {
                let axis = |k: usize| Vec3::new(rot.m[0][k], rot.m[1][k], rot.m[2][k]);
                let mut best: Option<(f64, Vec3, usize)> = None;
                for k in 0..3 {
                    let a = axis(k);
                    let d = rel.dot(a);
                    if d.abs() <= half[k] {
                        continue;
                    }
                    if !(0..3).filter(|&m| m != k).all(|m| rel.dot(axis(m)).abs() <= half[m] + 1e-9) {
                        continue;
                    }
                    let n = a.scale(d.signum());
                    let e = ext(n);
                    let near = d.abs() - e;
                    if fits(near, half[k], e) {
                        let score = (near - half[k]).abs();
                        if best.as_ref().map_or(true, |b| score < b.0) {
                            best = Some((score, n, k));
                        }
                    }
                }
                best
            }
            Hull::Round { axis, radius, half_len } => {
                let t = rel.dot(*axis);
                let radial = rel.sub(axis.scale(t));
                let rho = radial.length();
                if t.abs() <= *half_len && rho > 1e-9 {
                    let n = radial.scale(1.0 / rho);
                    let e = ext(n);
                    let near = rho - e;
                    if fits(near, *radius, e) {
                        return Some(((near - radius).abs(), n, 0));
                    }
                } else if rho <= *radius {
                    let n = axis.scale(t.signum());
                    let e = ext(n);
                    let near = t.abs() - e;
                    if fits(near, *half_len, e) {
                        return Some(((near - half_len).abs(), n, 1));
                    }
                }
                None
            }
            Hull::Path { pts, radius } => {
                let mut best: Option<(f64, Vec3)> = None;
                for w in pts.windows(2) {
                    let (a, b) = (w[0], w[1]);
                    let ab = b.sub(a);
                    let l2 = ab.dot(ab);
                    let s = if l2 > 1e-18 { (c.sub(a).dot(ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
                    let q = a.add(ab.scale(s));
                    let d = c.sub(q);
                    let dl = d.length();
                    if best.map_or(true, |(bd, _)| dl < bd) {
                        best = Some((dl, d));
                    }
                }
                let (dl, d) = best?;
                if dl <= 1e-9 {
                    return None;
                }
                let n = d.scale(1.0 / dl);
                let e = ext(n);
                let near = dl - e;
                fits(near, *radius, e).then(|| ((near - radius).abs(), n, 0))
            }
        }
    }

    /// How far this part's surface moved outward on face `face` from `before` to `self`.
    fn grew(&self, before: &Footprint, face: usize) -> f64 {
        match (&self.hull, &before.hull) {
            (Hull::Boxy { half: h1, .. }, Hull::Boxy { half: h0, .. }) => h1[face] - h0[face],
            (Hull::Round { radius: r1, half_len: l1, .. }, Hull::Round { radius: r0, half_len: l0, .. }) => {
                if face == 0 {
                    r1 - r0
                } else {
                    l1 - l0
                }
            }
            (Hull::Path { radius: r1, .. }, Hull::Path { radius: r0, .. }) => r1 - r0,
            _ => 0.0,
        }
    }
}

/// For each part and world axis, how much it may grow along that axis (total, metres)
/// before it runs into a part it stands beside, which may grow too (so each gets the gap
/// once, half on either side). A part it rests on (across its own thinnest direction, onto
/// something bigger) or that rests on it does not count: growing into what is under you
/// buries a little more of your base, and what sits on you is carried out.
fn growth_rooms(parts: &[Part], fp: &[Footprint], size: f64) -> Vec<[f64; 3]> {
    let n = parts.len();
    let mut rooms = vec![[f64::INFINITY; 3]; n];
    let near_cloth = |i: usize| {
        parts.iter().enumerate().any(|(j, q)| {
            j != i
                && matches!(q.primitive, Primitive::Cloth(_))
                && aabb_gap(fp[i].aabb, fp[j].aabb) <= 0.02 * size
        })
    };
    let touch = 1e-3;
    for i in 0..n {
        if matches!(parts[i].primitive, Primitive::Cloth(_) | Primitive::Stuffed { .. }) {
            continue;
        }
        if near_cloth(i) {
            rooms[i] = [0.0; 3];
            continue;
        }
        let a = fp[i].aabb;
        for j in 0..n {
            if j == i {
                continue;
            }
            let b = fp[j].aabb;
            for k in 0..3 {
                let (o1, o2) = ((k + 1) % 3, (k + 2) % 3);
                let ov = |m: usize| axis_of(a.max, m).min(axis_of(b.max, m)) - axis_of(a.min, m).max(axis_of(b.min, m));
                if ov(o1) <= touch || ov(o2) <= touch {
                    continue;
                }
                if (k == fp[i].thin_axis() && fp[j].volume() > fp[i].volume())
                    || (k == fp[j].thin_axis() && fp[i].volume() > fp[j].volume())
                {
                    continue;
                }
                let up = axis_of(b.min, k) - axis_of(a.max, k);
                let down = axis_of(a.min, k) - axis_of(b.max, k);
                // Beside it on one side (touching or apart); parts that pass into each other
                // were made to.
                let gap = if up >= -touch && axis_of(b.min, k) >= axis_of(a.min, k) {
                    up
                } else if down >= -touch && axis_of(b.max, k) <= axis_of(a.max, k) {
                    down
                } else {
                    continue;
                };
                let room = gap.max(0.0);
                if room < rooms[i][k] {
                    rooms[i][k] = room;
                }
            }
        }
    }
    rooms
}

fn aabb_gap(a: Aabb, b: Aabb) -> f64 {
    let d = |lo1: f64, hi1: f64, lo2: f64, hi2: f64| (lo2 - hi1).max(lo1 - hi2).max(0.0);
    let dx = d(a.min.x, a.max.x, b.min.x, b.max.x);
    let dy = d(a.min.y, a.max.y, b.min.y, b.max.y);
    let dz = d(a.min.z, a.max.z, b.min.z, b.max.z);
    (dx * dx + dy * dy + dz * dz).sqrt()
}

/// How far each part is carried by the thickening of the part it rests on, from every part's
/// footprint before and after thickening ([`Footprint::rest`]): by that surface's move plus
/// whatever carried the part below. Bigger parts are settled first, so carrying stacks
/// (board, strap, rivet).
fn carry_shifts(before: &[Footprint], after: &[Footprint]) -> Vec<Vec3> {
    let n = before.len();
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| {
        before[b].volume().partial_cmp(&before[a].volume()).unwrap_or(std::cmp::Ordering::Equal).then(a.cmp(&b))
    });
    let mut shifts = vec![Vec3::ZERO; n];
    let mut done = vec![false; n];
    for &a in &order {
        let fa = &before[a];
        let (ax, ay, az) = fa.aabb.size();
        let ha = [0.5 * ax, 0.5 * ay, 0.5 * az];
        let mut best: Option<(f64, Vec3)> = None;
        for &b in &order {
            if b == a || !done[b] {
                continue;
            }
            let Some((score, normal, face)) = before[b].rest(fa.centre, ha) else {
                continue;
            };
            let moved = after[b].centre.sub(before[b].centre).add(normal.scale(after[b].grew(&before[b], face)));
            if best.map_or(true, |(sc, _)| score < sc - 1e-12) {
                best = Some((score, shifts[b].add(moved)));
            }
        }
        if let Some((_, m)) = best {
            shifts[a] = m;
        }
        done[a] = true;
    }
    shifts
}

/// Keep a part that stood on the ground standing on it after it grew about its centre.
/// A part that stood above the ground and grew down past it is lifted back onto it.
fn keep_grounded(before: Aabb, part: &mut Part) {
    let after = part.bounds();
    let dy = if before.min.y.abs() <= 1e-3 {
        before.min.y - after.min.y
    } else if before.min.y > 0.0 && after.min.y < 0.0 {
        -after.min.y
    } else {
        0.0
    };
    if dy.abs() > 1e-12 {
        part.transform = part.transform.translate(Vec3::new(0.0, dy, 0.0));
    }
}

fn thicken(part: &mut Part, ctx: &Ctx, room: [f64; 3]) -> bool {
    let c = ctx.dials.chunkiness;
    let target = CHUNK_MIN_THICKNESS * ctx.mid_size;
    let before = part.bounds();
    let rot = part.transform.rot;
    let r = |k: usize| room[world_axis(&rot, k)];
    let all = room[0].min(room[1]).min(room[2]);
    let changed = match &mut part.primitive {
        Primitive::Box {
            width,
            height,
            depth,
            bevel,
            wall,
            ..
        } => {
            let (w0, h0, d0) = (*width, *height, *depth);
            *width = grow_in(w0, c, target, r(0));
            *height = grow_in(h0, c, target, r(1));
            *depth = grow_in(d0, c, target, r(2));
            if let Some(wt) = wall {
                let limit = 0.4 * width.min(*depth).min(*height);
                *wt = grow(*wt, c, target).min(limit.max(*wt));
            }
            if let Some(b) = bevel {
                let min_dim = width.min(*height).min(*depth);
                *b = b.min(0.45 * min_dim);
            }
            (*width, *height, *depth) != (w0, h0, d0)
        }
        Primitive::Rod { radius, .. } => {
            let r0 = *radius;
            *radius = grow_in(2.0 * r0, c, target, r(0).min(r(2))) * 0.5;
            *radius != r0
        }
        Primitive::Tube { radii, .. } => {
            let mut any = false;
            for r in radii.iter_mut() {
                let r0 = *r;
                *r = grow_in(2.0 * r0, c, target, all) * 0.5;
                any |= *r != r0;
            }
            any
        }
        Primitive::Lathe {
            profile,
            path_profile: None,
            wall,
            center_offset,
            ..
        } => {
            let rmax = profile.iter().map(|p| p.0).fold(0.0_f64, f64::max);
            let (hmin, hmax) = profile
                .iter()
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(p.1), hi.max(p.1)));
            let h = (hmax - hmin).max(0.0);
            let fr = if rmax > 0.0 { grow_in(2.0 * rmax, c, target, r(0).min(r(2))) / (2.0 * rmax) } else { 1.0 };
            let fh = if h > 0.0 { grow_in(h, c, target, r(1)) / h } else { 1.0 };
            if fr == 1.0 && fh == 1.0 && wall.is_none() {
                false
            } else {
                for pt in profile.iter_mut() {
                    pt.0 *= fr;
                    pt.1 *= fh;
                }
                center_offset.x *= fr;
                center_offset.z *= fr;
                center_offset.y *= fh;
                if let Some(wt) = wall {
                    let w0 = *wt;
                    let grown = grow(w0, c, target).min((0.45 * rmax * fr).max(w0));
                    *wt = grown;
                    if crate::curves::hollow_lathe_profile(profile, grown).is_err() {
                        *wt = w0;
                    }
                }
                true
            }
        }
        Primitive::Extrude {
            points,
            depth,
            bevel,
            round,
            wall: None,
            ..
        } => {
            // Only the extrusion's depth: an outline's thin direction is seldom along its own
            // axes (a board of a curved lid), and growing it about its centre would move it.
            let d0 = *depth;
            *depth = grow_in(d0, c, target, r(2));
            if let Some(b) = bevel {
                *b = valid_extrude_bevel(points, *depth, *b, *round);
            }
            *depth != d0
        }
        Primitive::Sweep { points, .. } => {
            let (fx, fy) = outline_growth(points, c, target, all);
            for pt in points.iter_mut() {
                pt.0 *= fx;
                pt.1 *= fy;
            }
            fx != 1.0 || fy != 1.0
        }
        _ => false,
    };
    if changed {
        keep_grounded(before, part);
    }
    changed
}

/// Growth factors for a centred 2D outline's thin extents.
fn outline_growth(points: &[(f64, f64)], c: f64, target: f64, room: f64) -> (f64, f64) {
    let (mut x0, mut x1, mut y0, mut y1) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
    for p in points {
        x0 = x0.min(p.0);
        x1 = x1.max(p.0);
        y0 = y0.min(p.1);
        y1 = y1.max(p.1);
    }
    let w = (x1 - x0).max(0.0);
    let h = (y1 - y0).max(0.0);
    let fx = if w > 0.0 { grow_in(w, c, target, room) / w } else { 1.0 };
    let fy = if h > 0.0 { grow_in(h, c, target, room) / h } else { 1.0 };
    (fx, fy)
}

/// Largest bevel at or below `want` that the extrusion accepts (deterministic bisection).
fn valid_extrude_bevel(points: &[(f64, f64)], depth: f64, want: f64, round: bool) -> f64 {
    let ok = |b: f64| {
        b <= 0.0 || crate::curves::build_beveled_extrude_local(points, depth, b, round, DetailLevel::Low).is_ok()
    };
    if ok(want) {
        return want;
    }
    let (mut lo, mut hi) = (0.0, want);
    for _ in 0..24 {
        let m = 0.5 * (lo + hi);
        if ok(m) {
            lo = m;
        } else {
            hi = m;
        }
    }
    lo
}

fn soften(part: &mut Part, ctx: &Ctx) -> bool {
    let s = ctx.dials.softness;
    let cap = SOFT_MAX_BEVEL * ctx.size;
    let changed = match &mut part.primitive {
        Primitive::Box {
            width,
            height,
            depth,
            bevel,
            wall: None,
            ..
        } => {
            if bevel.is_none() && !ctx.levels.new_bevels {
                false
            } else {
                let min_dim = width.min(*height).min(*depth);
                let target = (SOFT_BEVEL_OF_MIN_DIM * min_dim).min(cap);
                let b0 = bevel.unwrap_or(0.0);
                if target <= b0 {
                    false
                } else {
                    let b = b0 + s * (target - b0);
                    *bevel = Some(b.min(0.45 * min_dim));
                    true
                }
            }
        }
        Primitive::Extrude {
            points,
            depth,
            bevel,
            round,
            wall: None,
            ..
        } => {
            if bevel.is_none() && !ctx.levels.new_bevels {
                false
            } else {
                let b0 = bevel.unwrap_or(0.0);
                // The largest bevel this outline and depth accept, then the dial's share of it.
                let max_ok = valid_extrude_bevel(points, *depth, cap, *round);
                let target = (0.9 * max_ok).min(cap);
                if target <= b0 {
                    false
                } else {
                    let b = b0 + s * (target - b0);
                    *bevel = Some(valid_extrude_bevel(points, *depth, b, *round));
                    true
                }
            }
        }
        _ => false,
    };
    if changed && part.game.shade.is_none() && part.smooth_crease.is_none() {
        part.game.shade = Some(crate::shade::ShadeMode::Weighted {
            crease: crate::shade::WEIGHTED_DEFAULT_CREASE_DEG,
            auto: true,
        });
    }
    changed
}

fn faceted_sides(s0: usize, f: f64) -> usize {
    let s0f = s0 as f64;
    if s0f <= FACET_MIN_SIDES {
        return s0;
    }
    let s = s0f * (FACET_MIN_SIDES / s0f).powf(f);
    (s.round() as usize).clamp(FACET_MIN_SIDES as usize, s0)
}

fn facet_sides(part: &mut Part, ctx: &Ctx) -> bool {
    let f = ctx.dials.faceting;
    let legacy = ctx.detail.map(DetailLevel::circle_sides).unwrap_or(8);
    let curve = ctx.detail.unwrap_or(DetailLevel::Medium).circle_sides();
    let slot = match &mut part.primitive {
        // Slice 39c: a round part with no detail takes its size's sides (`default_round_sides`).
        Primitive::Lathe { sides, profile, path_profile, .. } => {
            let r = crate::scene::lathe_round_radius(profile, path_profile.as_ref());
            Some((sides, ctx.detail.map(DetailLevel::circle_sides).unwrap_or_else(|| crate::scene::default_round_sides(r))))
        }
        Primitive::Rod { sides, radius, .. } => {
            let r = *radius;
            Some((sides, ctx.detail.map(DetailLevel::circle_sides).unwrap_or_else(|| crate::scene::default_round_sides(r))))
        }
        Primitive::Loft { sides, .. } => Some((sides, legacy)),
        Primitive::Tube { sides, .. } => Some((sides, curve)),
        _ => None,
    };
    let Some((sides, default)) = slot else {
        return false;
    };
    let s0 = sides.unwrap_or(default);
    let s = faceted_sides(s0, f);
    if s == s0 {
        return false;
    }
    *sides = Some(s);
    // A round part keeps its own shading choice; flat shading comes from the post's blend.
    true
}

// ---------------------------------------------------------------------------------------------
// detail_scale: rows of repeated pieces
// ---------------------------------------------------------------------------------------------

/// Pieces at or above this count are made fewer; a row of two only stays two.
const ROW_MIN_PIECES: usize = 3;

struct Row {
    /// Indices into the sibling list, in order along the row.
    members: Vec<usize>,
    axis: usize,
    spacing: f64,
    extent: f64,
}

fn axis_of(v: Vec3, a: usize) -> f64 {
    match a {
        0 => v.x,
        1 => v.y,
        _ => v.z,
    }
}

fn unit(a: usize) -> Vec3 {
    match a {
        0 => Vec3::new(1.0, 0.0, 0.0),
        1 => Vec3::new(0.0, 1.0, 0.0),
        _ => Vec3::new(0.0, 0.0, 1.0),
    }
}

fn rot_close(a: &Mat3, b: &Mat3) -> bool {
    (0..3).all(|i| (0..3).all(|j| (a.m[i][j] - b.m[i][j]).abs() < 1e-6))
}

/// Same primitive shape, ignoring colours (a lathe's side colours may differ between copies).
fn same_shape(a: &Primitive, b: &Primitive) -> bool {
    match (a, b) {
        (
            Primitive::Lathe { profile: pa, sides: sa, smooth_profile: ma, wall: wa, path_profile: None, .. },
            Primitive::Lathe { profile: pb, sides: sb, smooth_profile: mb, wall: wb, path_profile: None, .. },
        ) => pa == pb && sa == sb && ma == mb && wa == wb,
        _ => a == b,
    }
}

/// Whether the part's name is in `names`.
fn named_in(p: &Part, names: &[String]) -> bool {
    p.name.as_ref().is_some_and(|n| names.iter().any(|q| q == n))
}

fn row_candidate(p: &Part, protected: &[String]) -> bool {
    p.joint.is_none()
        && p.skin_binding.is_none()
        && p.game.morphs.is_empty()
        && p.deforms.is_empty()
        && p.bake_source.is_none()
        && p.decals.is_empty()
        && !matches!(
            p.primitive,
            Primitive::Baked { .. }
                | Primitive::Cage(_)
                | Primitive::Cloth(_)
                | Primitive::Stuffed { .. }
                | Primitive::Rope(_)
                | Primitive::Wall { .. }
        )
        && !p.name.as_ref().is_some_and(|n| protected.iter().any(|q| q == n))
}

fn find_rows(parts: &[(usize, &Part)], tol: f64) -> Vec<Row> {
    // Bucket by shape: same primitive (kind and dimensions; materials and colours may differ,
    // as boards of a wall cycle their woods), same turn, same smoothing.
    let mut buckets: Vec<Vec<(usize, &Part)>> = Vec::new();
    for &(i, p) in parts {
        if let Some(b) = buckets.iter_mut().find(|b| {
            let q = b[0].1;
            q.kind == p.kind
                && same_shape(&q.primitive, &p.primitive)
                && rot_close(&q.transform.rot, &p.transform.rot)
                && q.smooth_crease == p.smooth_crease
                && q.is_mirrored_copy == p.is_mirrored_copy
                && q.detail_tag == p.detail_tag
        }) {
            b.push((i, p));
        } else {
            buckets.push(vec![(i, p)]);
        }
    }
    let mut rows = Vec::new();
    for bucket in buckets {
        if bucket.len() < ROW_MIN_PIECES {
            continue;
        }
        let mut used = vec![false; bucket.len()];
        // Try the axis that gives the longest rows first, deterministically.
        let mut lines: Vec<(usize, Vec<usize>)> = Vec::new();
        for axis in 0..3 {
            let others: Vec<usize> = (0..3).filter(|&a| a != axis).collect();
            let mut groups: Vec<Vec<usize>> = Vec::new();
            for (k, (_, p)) in bucket.iter().enumerate() {
                let c = p.bounds().center();
                if let Some(g) = groups.iter_mut().find(|g| {
                    let q = bucket[g[0]].1.bounds().center();
                    others.iter().all(|&a| (axis_of(c, a) - axis_of(q, a)).abs() <= tol)
                }) {
                    g.push(k);
                } else {
                    groups.push(vec![k]);
                }
            }
            for g in groups {
                if g.len() >= ROW_MIN_PIECES {
                    lines.push((axis, g));
                }
            }
        }
        lines.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(&b.0)));
        for (axis, mut g) in lines {
            if g.iter().any(|&k| used[k]) {
                continue;
            }
            g.sort_by(|&a, &b| {
                let ca = axis_of(bucket[a].1.bounds().center(), axis);
                let cb = axis_of(bucket[b].1.bounds().center(), axis);
                ca.partial_cmp(&cb).unwrap_or(std::cmp::Ordering::Equal)
            });
            let cs: Vec<f64> = g.iter().map(|&k| axis_of(bucket[k].1.bounds().center(), axis)).collect();
            let spacing = (cs[cs.len() - 1] - cs[0]) / (cs.len() - 1) as f64;
            if spacing <= tol {
                continue;
            }
            let even = cs
                .windows(2)
                .all(|w| ((w[1] - w[0]) - spacing).abs() <= 0.05 * spacing + tol * 0.1);
            if !even {
                continue;
            }
            let b = bucket[g[0]].1.bounds();
            let extent = axis_of(b.max, axis) - axis_of(b.min, axis);
            if spacing < extent - tol {
                continue; // overlapping copies are not a row of pieces
            }
            for &k in &g {
                used[k] = true;
            }
            rows.push(Row {
                members: g.iter().map(|&k| bucket[k].0).collect(),
                axis,
                spacing,
                extent,
            });
        }
    }
    rows.sort_by_key(|r| r.members[0]);
    rows
}

/// The continuous count: `n` pieces at 0, half as many (at least two) at 1. The piece in the
/// middle carries the fractional part and shrinks to nothing before it goes.
fn row_weights(n: usize, d: f64) -> Vec<f64> {
    let n_min = ((n as f64) / 2.0).ceil().max(2.0);
    let c = n as f64 + d * (n_min - n as f64);
    let whole = c.floor();
    let frac = c - whole;
    if frac < 1e-9 {
        return vec![1.0; whole as usize];
    }
    let m = whole as usize + 1;
    let mut w = vec![1.0; m];
    w[m / 2] = frac;
    w
}

/// Whether removing part `p` from the touching graph of `all` (bounds within 1 mm) leaves more
/// pieces than before: some part touches the rest only through `p`.
fn holds_alone(all: &[(Option<String>, Aabb)], adj: &[Vec<usize>], p: &Part) -> bool {
    let Some(me) = all.iter().position(|(n, b)| n.is_some() && *n == p.name && *b == p.bounds()) else {
        return false;
    };
    let n = all.len();
    let components = |skip: Option<usize>| {
        let mut seen = vec![false; n];
        let mut count = 0;
        for s in 0..n {
            if seen[s] || Some(s) == skip {
                continue;
            }
            count += 1;
            seen[s] = true;
            let mut stack = vec![s];
            while let Some(u) = stack.pop() {
                for &v in &adj[u] {
                    if !seen[v] && Some(v) != skip {
                        seen[v] = true;
                        stack.push(v);
                    }
                }
            }
        }
        count
    };
    components(Some(me)) > components(None)
}

/// Which parts touch which (bounds within 1 mm).
fn touching(all: &[(Option<String>, Aabb)]) -> Vec<Vec<usize>> {
    let n = all.len();
    (0..n)
        .map(|i| (0..n).filter(|&j| j != i && aabb_gap(all[i].1, all[j].1) <= 1e-3).collect())
        .collect()
}

fn regroup_rows(nodes: &[SceneNode], ctx: &mut Ctx) -> Vec<SceneNode> {
    let parts: Vec<(usize, &Part)> = nodes
        .iter()
        .enumerate()
        .filter_map(|(i, n)| match n {
            SceneNode::Part(p)
                if row_candidate(p, ctx.protected)
                    && crate::scatter::lookup_copy(p.game.source_id).is_none()
                    && !ctx.cloth.iter().any(|c| aabb_gap(p.bounds(), *c) <= 0.02 * ctx.size) =>
            {
                Some((i, p))
            }
            _ => None,
        })
        .collect();
    if parts.len() < ROW_MIN_PIECES {
        return nodes.to_vec();
    }
    let tol = 1e-3 * ctx.size.max(1.0);
    let mut rows = find_rows(&parts, tol);
    // A row with a piece that alone holds something else (books on one shelf of three) stays:
    // the piece moves or goes, and what it held would float.
    rows.retain(|row| {
        !row.members.iter().any(|&i| match &nodes[i] {
            SceneNode::Part(p) => holds_alone(&ctx.all_bounds, &ctx.touching, p),
            _ => false,
        })
    });
    if rows.is_empty() {
        return nodes.to_vec();
    }
    // Replacement pieces keyed by the sibling index of the piece they replace; `None` drops it.
    let mut replace: BTreeMap<usize, Option<Part>> = BTreeMap::new();
    for row in &rows {
        let n = row.members.len();
        let weights = row_weights(n, ctx.dials.detail_scale);
        let m = weights.len();
        let src_part = |k: usize| -> &Part {
            match &nodes[row.members[k]] {
                SceneNode::Part(p) => p,
                _ => unreachable!(),
            }
        };
        let first = src_part(0);
        let c_first = axis_of(first.bounds().center(), row.axis);
        let c_last = axis_of(src_part(n - 1).bounds().center(), row.axis);
        let abutting = (row.spacing - row.extent).abs() <= 0.02 * row.extent + tol;
        let total: f64 = weights.iter().sum();
        let mut made: Vec<(usize, Part)> = Vec::with_capacity(m);
        let mut cum = 0.0;
        for (k, &w) in weights.iter().enumerate() {
            let src_k = if m > 1 {
                ((k as f64) * (n - 1) as f64 / (m - 1) as f64).round() as usize
            } else {
                0
            };
            let src = src_part(src_k);
            let piece = if abutting {
                let a0 = c_first - row.extent * 0.5;
                let span = (c_last - c_first) + row.extent;
                let len = span * w / total;
                let centre = a0 + span * (cum + w * 0.5) / total;
                resize_along(src, row.axis, len, centre)
            } else {
                let u = if m > 1 {
                    let lo = weights[0] * 0.5;
                    let hi = total - weights[m - 1] * 0.5;
                    ((cum + w * 0.5) - lo) / (hi - lo).max(1e-12)
                } else {
                    0.5
                };
                let centre = c_first + (c_last - c_first) * u;
                let g = (n as f64 / total).sqrt();
                scale_piece(src, g * w, row.axis, centre)
            };
            cum += w;
            if let Some(p) = piece {
                made.push((src_k, p));
            }
        }
        ctx.summary.rows.push((
            first.name.clone().unwrap_or_default(),
            n,
            made.len(),
        ));
        let mut kept: BTreeMap<usize, Part> = made.into_iter().collect();
        for k in 0..n {
            replace.insert(row.members[k], kept.remove(&k));
        }
    }
    nodes
        .iter()
        .enumerate()
        .filter_map(|(i, n)| match replace.get(&i) {
            Some(Some(p)) => Some(SceneNode::Part(p.clone())),
            Some(None) => None,
            None => Some(n.clone()),
        })
        .collect()
}

/// A box piece resized along a world axis to `len`, centred at `centre` on that axis.
fn resize_along(src: &Part, axis: usize, len: f64, centre: f64) -> Option<Part> {
    if len < 1e-4 {
        return None;
    }
    let mut p = src.clone();
    let e = unit(axis);
    let rot = p.transform.rot;
    let local = (0..3).find(|&i| {
        let col = Vec3::new(rot.m[0][i], rot.m[1][i], rot.m[2][i]);
        col.dot(e).abs() > 0.999
    });
    let ok = match (&mut p.primitive, local) {
        (Primitive::Box { width, height, depth, bevel, .. }, Some(i)) => {
            match i {
                0 => *width = len,
                1 => *height = len,
                _ => *depth = len,
            }
            if let Some(b) = bevel {
                let min_dim = width.min(*height).min(*depth);
                *b = b.min(0.45 * min_dim);
            }
            true
        }
        _ => false,
    };
    if !ok {
        // Not a box along a local axis: scale it as a whole instead.
        let old_len = axis_of(src.bounds().max, axis) - axis_of(src.bounds().min, axis);
        let f = len / old_len.max(1e-9);
        let mut fv = Vec3::new(1.0, 1.0, 1.0);
        match axis {
            0 => fv.x = f,
            1 => fv.y = f,
            _ => fv.z = f,
        }
        let mut out = crate::part_scale::scale_part(src, fv, None).ok()?;
        let c = axis_of(out.bounds().center(), axis);
        out.transform = out.transform.translate(e.scale(centre - c));
        return Some(out);
    }
    let c = axis_of(p.bounds().center(), axis);
    p.transform = p.transform.translate(e.scale(centre - c));
    Some(p)
}

/// A piece scaled as a whole by `g` about its centre and moved to `centre` along `axis`.
fn scale_piece(src: &Part, g: f64, axis: usize, centre: f64) -> Option<Part> {
    if g < 1e-3 {
        return None;
    }
    let e = unit(axis);
    let mut p = match &src.primitive {
        Primitive::Box { .. } => {
            let mut p = src.clone();
            if let Primitive::Box { width, height, depth, bevel, wall, .. } = &mut p.primitive {
                *width *= g;
                *height *= g;
                *depth *= g;
                if let Some(b) = bevel {
                    *b *= g;
                }
                if let Some(w) = wall {
                    *w *= g;
                }
            }
            let c0 = src.bounds().center();
            let c1 = p.bounds().center();
            p.transform = p.transform.translate(c0.sub(c1));
            p
        }
        Primitive::Rod { .. } => {
            let mut p = src.clone();
            if let Primitive::Rod { length, radius, .. } = &mut p.primitive {
                *length *= g;
                *radius *= g;
            }
            let c0 = src.bounds().center();
            let c1 = p.bounds().center();
            p.transform = p.transform.translate(c0.sub(c1));
            p
        }
        _ => crate::part_scale::scale_part(src, Vec3::new(g, g, g), None).ok()?,
    };
    let c = axis_of(p.bounds().center(), axis);
    p.transform = p.transform.translate(e.scale(centre - c));
    Some(p)
}
