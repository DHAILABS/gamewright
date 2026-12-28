//! Slice 26: terrain tiles (`mw.terrain`), splat layers (`mw.splat`), carved paths and stream
//! beds (`mw.carve`), flattening under placed parts, and cliffs (`mw.cliff`, see `cliff.rs`).
//!
//! A terrain is a heightfield on a regular grid, built in this order, all deterministic:
//! 1. a noise kind (`flat`, `hills`, `dunes`, `rocky`, `terraces`) plus an optional `rise`
//!    toward the back; noise is periodic over the tile so a tiled terrain repeats;
//! 2. with `tile`, a band along each tiled edge blends into a field that depends on the kind and
//!    size but not the seed, so a tile meets itself and every other seed of the same kind;
//! 3. thermal and hydraulic (droplet) erosion, frozen inside that edge band;
//! 4. cliffs: ground in front of each cliff is pulled to its foot, ground behind to its top;
//! 5. flattening under footprints; 6. carving paths and stream beds;
//! 7. splat layers chosen per vertex by rules (slope, height, curvature, foot of steep ground,
//!    paths, streams), with layer boundaries cut exactly through the triangles (no stair steps).

use std::collections::HashMap;

use crate::material::{BaseMaterial, MaterialSpec};
use crate::math::{Color, DetRng, RigidTransform, Vec3};
use crate::outline::OutlineOverride;
use crate::scene::{ChipRole, Part, PartKind, Primitive, SceneNode, Triangle};
use crate::toon::DetailTag;
use crate::uv::box_project_tri;

/// Noise kind for `mw.terrain(kind=...)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerrainKind {
    Flat,
    Hills,
    Dunes,
    Rocky,
    Terraces,
}

impl TerrainKind {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "flat" => Ok(Self::Flat),
            "hills" => Ok(Self::Hills),
            "dunes" => Ok(Self::Dunes),
            "rocky" => Ok(Self::Rocky),
            "terraces" => Ok(Self::Terraces),
            _ => Err(format!(
                "kind: unknown terrain kind {raw:?}; valid kinds are 'flat', 'hills', 'dunes', 'rocky', 'terraces'"
            )),
        }
    }

    fn salt(self) -> u64 {
        match self {
            Self::Flat => 0x11,
            Self::Hills => 0x23,
            Self::Dunes => 0x35,
            Self::Rocky => 0x47,
            Self::Terraces => 0x59,
        }
    }
}

/// Which edges of a terrain tile repeat: `tile=True` (both), `"left"` (left-right), `"front"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TileAxes {
    pub x: bool,
    pub z: bool,
}

impl TileAxes {
    pub fn any(self) -> bool {
        self.x || self.z
    }

    pub fn code(self) -> u8 {
        (self.x as u8) | ((self.z as u8) << 1)
    }

    pub fn from_code(c: u8) -> Self {
        Self { x: c & 1 != 0, z: c & 2 != 0 }
    }
}

/// `mw.carve(..., kind=...)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CarveKind {
    Path,
    Stream,
    /// Slice 23c: a path that crosses a stream through its bed (the bed keeps the stream's
    /// height and is painted as path where they cross).
    Ford,
}

impl CarveKind {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "path" | "road" | "track" => Ok(Self::Path),
            "stream" | "river" | "ditch" => Ok(Self::Stream),
            "ford" => Ok(Self::Ford),
            _ => Err(format!("kind: unknown carve kind {raw:?}; valid kinds are 'path', 'stream', 'ford'")),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Path => "path",
            Self::Stream => "stream",
            Self::Ford => "ford",
        }
    }
}

/// A polyline on the ground. `has_height`: the points' `y` set the height; otherwise the line
/// follows the ground (2D `(x, z)` input).
#[derive(Debug, Clone, PartialEq)]
pub struct GroundLine {
    pub points: Vec<Vec3>,
    pub has_height: bool,
}

/// `mw.carve(path, width=, depth=, kind=)`: a path or stream bed cut into the ground.
#[derive(Debug, Clone, PartialEq)]
pub struct CarveSpec {
    pub line: GroundLine,
    pub width: f64,
    pub depth: f64,
    pub kind: CarveKind,
}

/// A footprint the ground is levelled under: a rectangle (from a part's bounds) or a circle.
#[derive(Debug, Clone, PartialEq)]
pub enum FlatSpec {
    Rect { min_x: f64, max_x: f64, min_z: f64, max_z: f64, y: f64 },
    Circle { x: f64, z: f64, radius: f64, y: Option<f64> },
}

/// Splat rule: where a layer goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplatRule {
    Base,
    Up,
    Steep,
    Path,
    Stream,
    Low,
    High,
    Hollow,
    Ridge,
    Foot,
}

impl SplatRule {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "base" | "all" | "everywhere" => Ok(Self::Base),
            "up" | "flat" | "flats" => Ok(Self::Up),
            "steep" | "slope" => Ok(Self::Steep),
            "path" | "paths" => Ok(Self::Path),
            "stream" | "streams" | "bed" => Ok(Self::Stream),
            "low" => Ok(Self::Low),
            "high" => Ok(Self::High),
            "hollow" | "hollows" => Ok(Self::Hollow),
            "ridge" | "ridges" => Ok(Self::Ridge),
            "foot" => Ok(Self::Foot),
            _ => Err(format!(
                "splat rule {raw:?} is unknown; valid rules are 'up', 'steep', 'path', 'stream', 'low', 'high', 'hollow', 'ridge', 'foot', 'base'"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Base => "base",
            Self::Up => "up",
            Self::Steep => "steep",
            Self::Path => "path",
            Self::Stream => "stream",
            Self::Low => "low",
            Self::High => "high",
            Self::Hollow => "hollow",
            Self::Ridge => "ridge",
            Self::Foot => "foot",
        }
    }
}

/// One splat layer: a name, a rule, and what it is made of.
#[derive(Debug, Clone, PartialEq)]
pub struct SplatLayer {
    pub name: String,
    pub rule: SplatRule,
    pub material: Option<MaterialSpec>,
    pub color: Option<Color>,
}

/// `mw.splat(grass="up", rock="steep", dirt="path", ...)`.
#[derive(Debug, Clone, PartialEq)]
pub struct SplatSpec {
    pub layers: Vec<SplatLayer>,
    /// Slope in degrees where `steep` takes over from `up`.
    pub angle: f64,
    /// How much noise breaks up layer edges, `0..1`.
    pub noise: f64,
}

/// The built-in layer names and the material each gets when no material is given.
pub fn default_layer_material(name: &str, seed: i64) -> Option<MaterialSpec> {
    let (base, tint, scale): (BaseMaterial, Option<&str>, f64) = match name {
        "grass" => (BaseMaterial::Soil, Some("#2f4019"), 0.6),
        "meadow" => (BaseMaterial::Soil, Some("#4b5524"), 0.6),
        "moss" => (BaseMaterial::Soil, Some("#2b3b22"), 0.5),
        "dirt" | "earth" | "soil" => (BaseMaterial::Soil, None, 1.0),
        "mud" => (BaseMaterial::Soil, Some("#4a3a2c"), 1.0),
        "rock" | "stone" | "cliff" => (BaseMaterial::Granite, Some("#58544d"), 1.0),
        "scree" | "gravel" => (BaseMaterial::Slate, Some("#5c5852"), 0.35),
        "sand" => (BaseMaterial::Sandstone, Some("#c9b48a"), 0.5),
        "snow" => (BaseMaterial::Plaster, Some("#eef1f4"), 1.0),
        _ => return None,
    };
    let tint_c = tint.map(|t| Color::parse(t).expect("valid built-in tint"));
    MaterialSpec::new(base, tint_c, None, None, 0.0, 0.0, scale, seed).ok()
}

/// `mw.cliff(path, height, ...)`: a cliff face built as part of a terrain.
#[derive(Debug, Clone, PartialEq)]
pub struct CliffSpec {
    pub line: GroundLine,
    pub height: f64,
    pub depth: f64,
    pub seed: Option<i64>,
    pub strata: f64,
    pub ledges: usize,
    pub rocks: usize,
    pub overhang: f64,
    pub facing: Vec3,
    pub taper: bool,
    pub sink: f64,
    pub budget: usize,
    pub material: Option<MaterialSpec>,
    pub name: Option<String>,
    /// Slice 23c: how far behind its body the ground stays at the cliff's top, in metres
    /// (`None`: to the tile's edge).
    pub fill: Option<f64>,
}

/// Parameters of `mw.terrain(...)`.
#[derive(Debug, Clone)]
pub struct TerrainParams {
    pub width: f64,
    pub depth: f64,
    pub kind: TerrainKind,
    pub height: f64,
    pub seed: Option<i64>,
    pub erosion: f64,
    pub tile: TileAxes,
    pub cell: Option<f64>,
    pub rise: f64,
    pub carves: Vec<CarveSpec>,
    pub flats: Vec<FlatSpec>,
    pub cliffs: Vec<CliffSpec>,
    pub splat: Option<SplatSpec>,
    pub color: Option<Color>,
    pub material: Option<MaterialSpec>,
    pub name: Option<String>,
    /// Close the ground into a slab (sides and a bottom at `y = 0`).
    pub base: bool,
    /// Slice 23b: `base=<metres>`: keep at least this much slab under the lowest point (the
    /// deepest carve) and raise the whole tile so its bottom stands on `y = 0`.
    pub base_m: Option<f64>,
    /// Slice 23c: `heights=`: the author's own heights in place of the noise kinds (see
    /// terrain_shape.rs); `height` and `kind` are then unused.
    pub heights: Option<crate::terrain_shape::HeightGrid>,
    /// Slice 23c: `blend=`: how far (metres) each `flatten` footprint blends into the ground.
    pub blend: Option<f64>,
}

/// What `build_terrain` returns: the ground part and, per cliff, its face and fallen rocks.
#[derive(Debug, Clone)]
pub struct TerrainBuild {
    pub ground: Part,
    pub cliffs: Vec<(Part, Option<Part>)>,
}

// ---------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------

#[inline]
pub(crate) fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Smooth maximum (polynomial), `k` metres of blending.
#[inline]
fn soft_max(a: f64, b: f64, k: f64) -> f64 {
    let h = (0.5 + 0.5 * (a - b) / k).clamp(0.0, 1.0);
    b + (a - b) * h + k * h * (1.0 - h)
}

#[inline]
fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

#[inline]
pub(crate) fn mix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

#[inline]
fn wrap_i(i: i64, period: i64) -> i64 {
    if period <= 0 {
        i
    } else {
        i.rem_euclid(period)
    }
}

/// Periodic 2D gradient noise in about `[-1, 1]`; lattice coordinates wrap at `(px, pz)`.
fn grad_noise(x: f64, z: f64, px: i64, pz: i64, seed: u64) -> f64 {
    let ix = x.floor() as i64;
    let iz = z.floor() as i64;
    let fx = x - ix as f64;
    let fz = z - iz as f64;
    let g = |cx: i64, cz: i64, ox: f64, oz: f64| -> f64 {
        let hx = wrap_i(cx, px) as u64;
        let hz = wrap_i(cz, pz) as u64;
        let h = mix64(seed ^ mix64(hx.wrapping_mul(0x9e37_79b1_85eb_ca87) ^ hz.wrapping_mul(0xc2b2_ae3d_27d4_eb4f)));
        let a = ((h >> 11) as f64) * (1.0 / ((1_u64 << 53) as f64)) * std::f64::consts::TAU;
        a.cos() * ox + a.sin() * oz
    };
    let q = |t: f64| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let ux = q(fx);
    let uz = q(fz);
    let n00 = g(ix, iz, fx, fz);
    let n10 = g(ix + 1, iz, fx - 1.0, fz);
    let n01 = g(ix, iz + 1, fx, fz - 1.0);
    let n11 = g(ix + 1, iz + 1, fx - 1.0, fz - 1.0);
    let a = lerp(n00, n10, ux);
    let b = lerp(n01, n11, ux);
    (lerp(a, b, uz) * 1.45).clamp(-1.0, 1.0)
}

/// Periodic fractal noise over a tile: `(u, v)` in `[0, 1)` of the tile, `(cx, cz)` lattice cells
/// across the tile at the first octave.
fn fbm(u: f64, v: f64, cx: i64, cz: i64, octaves: u32, gain: f64, seed: u64) -> f64 {
    let mut sum = 0.0;
    let mut amp = 1.0;
    let mut norm = 0.0;
    let mut f = 1_i64;
    for o in 0..octaves {
        let s = mix64(seed ^ (o as u64).wrapping_mul(0x51a7));
        sum += amp * grad_noise(u * (cx * f) as f64, v * (cz * f) as f64, cx * f, cz * f, s);
        norm += amp;
        amp *= gain;
        f *= 2;
    }
    sum / norm.max(1e-9)
}

fn ridged(u: f64, v: f64, cx: i64, cz: i64, octaves: u32, seed: u64) -> f64 {
    let mut sum = 0.0;
    let mut amp = 1.0;
    let mut norm = 0.0;
    let mut f = 1_i64;
    let mut weight = 1.0;
    for o in 0..octaves {
        let s = mix64(seed ^ (o as u64).wrapping_mul(0x7a3d));
        let n = grad_noise(u * (cx * f) as f64, v * (cz * f) as f64, cx * f, cz * f, s);
        let mut r = 1.0 - n.abs();
        r *= r;
        r *= weight;
        weight = (r * 1.8).clamp(0.2, 1.0);
        sum += amp * r;
        norm += amp;
        amp *= 0.52;
        f *= 2;
    }
    sum / norm.max(1e-9)
}

/// Cells across a span for a feature size, at least one.
fn cells_for(span: f64, feature: f64) -> i64 {
    ((span / feature).round() as i64).max(1)
}

/// The kind's height fraction (about `0..1`) at tile coordinates `(u, v)`.
fn kind_field(kind: TerrainKind, u: f64, v: f64, w: f64, d: f64, seed: u64) -> f64 {
    match kind {
        TerrainKind::Flat => 0.5 + 0.5 * fbm(u, v, cells_for(w, 5.0), cells_for(d, 5.0), 3, 0.5, seed) * 0.35,
        TerrainKind::Hills => {
            let n = fbm(u, v, cells_for(w, 4.0), cells_for(d, 4.0), 5, 0.48, seed);
            (0.5 + 0.62 * n).clamp(-0.1, 1.1)
        }
        TerrainKind::Rocky => {
            let r = ridged(u, v, cells_for(w, 3.2), cells_for(d, 3.2), 5, seed);
            let n = fbm(u, v, cells_for(w, 5.0), cells_for(d, 5.0), 3, 0.5, seed ^ 0x99);
            (0.78 * r + 0.22 * (0.5 + 0.5 * n)).clamp(0.0, 1.1)
        }
        TerrainKind::Dunes => {
            let n_dunes = cells_for(w, 2.6) as f64;
            let warp = fbm(u, v, cells_for(w, 5.0), cells_for(d, 3.0), 3, 0.5, seed ^ 0x31);
            let phase = u * n_dunes + 0.55 * warp;
            let s = phase - phase.floor();
            // A long gentle windward rise and a short steep lee face.
            let g = if s < 0.72 {
                smoothstep(0.0, 0.72, s)
            } else {
                1.0 - smoothstep(0.72, 1.0, s)
            };
            let crest = 0.75 + 0.25 * fbm(u, v, cells_for(w, 4.0), cells_for(d, 4.0), 2, 0.5, seed ^ 0x77);
            let low = 0.5 + 0.5 * fbm(u, v, cells_for(w, 6.0), cells_for(d, 6.0), 3, 0.5, seed ^ 0x55);
            (0.78 * g * crest + 0.22 * low).clamp(0.0, 1.1)
        }
        TerrainKind::Terraces => {
            let n = fbm(u, v, cells_for(w, 4.5), cells_for(d, 4.5), 4, 0.45, seed);
            let f = (0.5 + 0.6 * n).clamp(0.0, 0.999);
            let levels = 4.0;
            let t = f * levels;
            let k = t.floor();
            let fr = t - k;
            let step = smoothstep(0.68, 0.96, fr);
            let detail = fbm(u, v, cells_for(w, 1.2), cells_for(d, 1.2), 2, 0.5, seed ^ 0x13);
            (k + step) / levels + 0.025 * detail
        }
    }
}

// ---------------------------------------------------------------------------
// Heightfield
// ---------------------------------------------------------------------------

/// A regular grid of heights: `(nx + 1) * (nz + 1)` vertices from `(x0, z0)`.
#[derive(Debug, Clone)]
pub struct Heightfield {
    pub nx: usize,
    pub nz: usize,
    pub x0: f64,
    pub z0: f64,
    pub dx: f64,
    pub dz: f64,
    pub h: Vec<f64>,
    pub tile: TileAxes,
}

impl Heightfield {
    #[inline]
    pub fn idx(&self, i: usize, j: usize) -> usize {
        j * (self.nx + 1) + i
    }

    #[inline]
    pub fn pos(&self, i: usize, j: usize) -> (f64, f64) {
        (self.x0 + i as f64 * self.dx, self.z0 + j as f64 * self.dz)
    }

    /// Neighbour index with wrap on tiled axes (the last column equals the first) or clamp.
    fn nb(&self, i: usize, j: usize, di: i64, dj: i64) -> usize {
        let ni = self.nx as i64;
        let nj = self.nz as i64;
        let mut a = i as i64 + di;
        let mut b = j as i64 + dj;
        if self.tile.x {
            a = a.rem_euclid(ni);
        } else {
            a = a.clamp(0, ni);
        }
        if self.tile.z {
            b = b.rem_euclid(nj);
        } else {
            b = b.clamp(0, nj);
        }
        self.idx(a as usize, b as usize)
    }

    /// Bilinear height at `(x, z)` (clamped to the grid).
    pub fn sample(&self, x: f64, z: f64) -> f64 {
        let fx = ((x - self.x0) / self.dx).clamp(0.0, self.nx as f64);
        let fz = ((z - self.z0) / self.dz).clamp(0.0, self.nz as f64);
        let i = (fx.floor() as usize).min(self.nx.saturating_sub(1));
        let j = (fz.floor() as usize).min(self.nz.saturating_sub(1));
        let tx = fx - i as f64;
        let tz = fz - j as f64;
        let a = lerp(self.h[self.idx(i, j)], self.h[self.idx(i + 1, j)], tx);
        let b = lerp(self.h[self.idx(i, j + 1)], self.h[self.idx(i + 1, j + 1)], tx);
        lerp(a, b, tz)
    }

    /// Vertex normal from central differences (wrapping on tiled axes).
    pub fn normal(&self, i: usize, j: usize) -> Vec3 {
        let (l, r, span_x) = self.diff_pair(i, j, true);
        let (b, f, span_z) = self.diff_pair(i, j, false);
        let gx = (r - l) / span_x;
        let gz = (f - b) / span_z;
        Vec3::new(-gx, 1.0, -gz).normalize()
    }

    fn diff_pair(&self, i: usize, j: usize, along_x: bool) -> (f64, f64, f64) {
        let (n, step, tiled, k) = if along_x {
            (self.nx, self.dx, self.tile.x, i)
        } else {
            (self.nz, self.dz, self.tile.z, j)
        };
        let at = |kk: usize| -> f64 {
            if along_x {
                self.h[self.idx(kk, j)]
            } else {
                self.h[self.idx(i, kk)]
            }
        };
        if tiled {
            let lo = if k == 0 { n - 1 } else { k - 1 };
            let hi = if k == n { 1 } else { k + 1 };
            (at(lo), at(hi), 2.0 * step)
        } else if k == 0 {
            (at(0), at(1), step)
        } else if k == n {
            (at(n - 1), at(n), step)
        } else {
            (at(k - 1), at(k + 1), 2.0 * step)
        }
    }

    /// Slope in degrees at a vertex: the steeper of the one-sided slopes on each axis, so a
    /// steep face next to a vertex counts even where central differences would smooth it away.
    pub fn slope_deg(&self, i: usize, j: usize) -> f64 {
        let c = self.h[self.idx(i, j)];
        let at = |di: i64, dj: i64| -> Option<f64> {
            let a = i as i64 + di;
            let b = j as i64 + dj;
            let inside_x = self.tile.x || (0..=self.nx as i64).contains(&a);
            let inside_z = self.tile.z || (0..=self.nz as i64).contains(&b);
            (inside_x && inside_z).then(|| self.h[self.nb(i, j, di, dj)])
        };
        let gx = [at(-1, 0), at(1, 0)].iter().flatten().map(|h| (h - c).abs()).fold(0.0, f64::max) / self.dx;
        let gz = [at(0, -1), at(0, 1)].iter().flatten().map(|h| (h - c).abs()).fold(0.0, f64::max) / self.dz;
        let steepest = (gx * gx + gz * gz).sqrt().atan().to_degrees();
        let central = self.normal(i, j).y.clamp(-1.0, 1.0).acos().to_degrees();
        0.5 * (steepest + central)
    }

    /// Discrete Laplacian (1/m): positive in hollows, negative on ridges.
    pub fn laplacian(&self, i: usize, j: usize) -> f64 {
        let c = self.h[self.idx(i, j)];
        let l = self.h[self.nb(i, j, -1, 0)];
        let r = self.h[self.nb(i, j, 1, 0)];
        let b = self.h[self.nb(i, j, 0, -1)];
        let f = self.h[self.nb(i, j, 0, 1)];
        (l + r - 2.0 * c) / (self.dx * self.dx) + (b + f - 2.0 * c) / (self.dz * self.dz)
    }

    /// Copy the first column/row onto the last on tiled axes, so the two edges are identical.
    fn sync_tiled_edges(&mut self) {
        if self.tile.x {
            for j in 0..=self.nz {
                let a = self.h[self.idx(0, j)];
                let k = self.idx(self.nx, j);
                self.h[k] = a;
            }
        }
        if self.tile.z {
            for i in 0..=self.nx {
                let a = self.h[self.idx(i, 0)];
                let k = self.idx(i, self.nz);
                self.h[k] = a;
            }
        }
    }
}

/// The edge-band weight: 0 on tiled edges and the two cells next to them (so normals and
/// curvature there depend on the shared field only), rising smoothly to 1 inside.
fn edge_weight(tile: TileAxes, cell: f64, x: f64, z: f64, w: f64, d: f64) -> f64 {
    let mut m = 1.0;
    let start = 2.0 * cell + 1e-9;
    if tile.x {
        let band = (0.22 * w).min(1.6).max(start + cell);
        let dist = (x + w * 0.5).min(w * 0.5 - x);
        m *= smoothstep(start, band, dist);
    }
    if tile.z {
        let band = (0.22 * d).min(1.6).max(start + cell);
        let dist = (z + d * 0.5).min(d * 0.5 - z);
        m *= smoothstep(start, band, dist);
    }
    m
}

impl Heightfield {
    /// Cell size used for the edge band.
    fn cell(&self) -> f64 {
        self.dx.max(self.dz)
    }
}

/// Seed shared by every tile of one kind and size, for the field the tiled edges blend into.
fn shared_seed(kind: TerrainKind) -> u64 {
    mix64(0x5eed_7e44_a1ed_0000 ^ kind.salt())
}

/// The effective seed of a terrain: its own or one derived from the build seed and name.
pub fn effective_seed(seed: Option<i64>, build_seed: i64, label: &str) -> i64 {
    match seed {
        Some(s) => s,
        None => DetRng::derive_seed(build_seed, label),
    }
}

/// Build the raw noise heightfield (steps 1 and 2).
pub fn base_heightfield(p: &TerrainParams, seed: i64) -> Heightfield {
    let cell = p
        .cell
        .unwrap_or_else(|| (p.width.max(p.depth) / 64.0).clamp(0.04, 0.5));
    let nx = ((p.width / cell).round() as usize).clamp(2, 512);
    let nz = ((p.depth / cell).round() as usize).clamp(2, 512);
    let dx = p.width / nx as f64;
    let dz = p.depth / nz as f64;
    let x0 = -p.width * 0.5;
    let z0 = -p.depth * 0.5;
    let own = mix64(seed as u64 ^ p.kind.salt());
    let shared = shared_seed(p.kind);
    let mut h = vec![0.0; (nx + 1) * (nz + 1)];
    for j in 0..=nz {
        for i in 0..=nx {
            let u = i as f64 / nx as f64;
            let v = j as f64 / nz as f64;
            let x = x0 + i as f64 * dx;
            let z = z0 + j as f64 * dz;
            if let Some(g) = &p.heights {
                h[j * (nx + 1) + i] = g.sample(x, z, p.width, p.depth) + rise_at(p, z);
                continue;
            }
            let mut f = kind_field(p.kind, u, v, p.width, p.depth, own);
            if p.tile.any() {
                let m = edge_weight(p.tile, dx.max(dz), x, z, p.width, p.depth);
                if m < 1.0 {
                    let s = kind_field(p.kind, u, v, p.width, p.depth, shared);
                    f = s + (f - s) * m;
                }
            }
            h[j * (nx + 1) + i] = p.height * f + rise_at(p, z);
        }
    }
    let mut hf = Heightfield { nx, nz, x0, z0, dx, dz, h, tile: p.tile };
    hf.sync_tiled_edges();
    hf
}

/// The `rise` term: 0 at the front edge, `rise` at the back edge.
fn rise_at(p: &TerrainParams, z: f64) -> f64 {
    if p.rise == 0.0 {
        0.0
    } else {
        p.rise * (0.5 - z / p.depth)
    }
}

// ---------------------------------------------------------------------------
// Erosion
// ---------------------------------------------------------------------------

fn edge_weights(hf: &Heightfield, w: f64, d: f64) -> Vec<f64> {
    let mut m = vec![1.0; hf.h.len()];
    if hf.tile.any() {
        for j in 0..=hf.nz {
            for i in 0..=hf.nx {
                let (x, z) = hf.pos(i, j);
                m[hf.idx(i, j)] = edge_weight(hf.tile, hf.cell(), x, z, w, d);
            }
        }
    }
    m
}

/// Thermal erosion: material above the talus angle slides to lower neighbours (mass conserving).
pub fn thermal_erosion(hf: &mut Heightfield, iterations: usize, talus_deg: f64, freeze: &[f64]) {
    let talus = talus_deg.to_radians().tan();
    let ni = if hf.tile.x { hf.nx } else { hf.nx + 1 };
    let nj = if hf.tile.z { hf.nz } else { hf.nz + 1 };
    let mut delta = vec![0.0; hf.h.len()];
    for _ in 0..iterations {
        delta.iter_mut().for_each(|v| *v = 0.0);
        for j in 0..nj {
            for i in 0..ni {
                let a = hf.idx(i, j);
                for (di, dj, dist) in [(1_i64, 0_i64, hf.dx), (0, 1, hf.dz)] {
                    let edge_i = i as i64 + di;
                    let edge_j = j as i64 + dj;
                    if (!hf.tile.x && edge_i > hf.nx as i64) || (!hf.tile.z && edge_j > hf.nz as i64) {
                        continue;
                    }
                    let b = hf.nb(i, j, di, dj);
                    let diff = hf.h[a] - hf.h[b];
                    let excess = diff.abs() - talus * dist;
                    if excess <= 0.0 {
                        continue;
                    }
                    // At most a tenth per pair: with four neighbours a cell can never overshoot.
                    let t = 0.1 * excess * freeze[a].min(freeze[b]);
                    if diff > 0.0 {
                        delta[a] -= t;
                        delta[b] += t;
                    } else {
                        delta[a] += t;
                        delta[b] -= t;
                    }
                }
            }
        }
        for (h, d) in hf.h.iter_mut().zip(&delta) {
            *h += *d;
        }
        hf.sync_tiled_edges();
    }
}

/// Hydraulic erosion by deterministic seeded droplets (heights in cell units inside).
pub fn hydraulic_erosion(hf: &mut Heightfield, droplets: usize, seed: i64, freeze: &[f64]) {
    if droplets == 0 {
        return;
    }
    let cell = hf.dx.min(hf.dz);
    let nx = hf.nx;
    let nz = hf.nz;
    let mut hc: Vec<f64> = hf.h.iter().map(|v| v / cell).collect();
    let mut rng = DetRng::new(mix64(seed as u64 ^ 0xd409_1e7) as i64);
    let radius: i64 = 2;
    let mut brush: Vec<(i64, i64, f64)> = Vec::new();
    let mut wsum = 0.0;
    for bj in -radius..=radius {
        for bi in -radius..=radius {
            let r = ((bi * bi + bj * bj) as f64).sqrt();
            if r <= radius as f64 {
                let w = 1.0 - r / (radius as f64 + 0.5);
                brush.push((bi, bj, w));
                wsum += w;
            }
        }
    }
    for b in &mut brush {
        b.2 /= wsum;
    }
    let tile = hf.tile;
    let fnx = nx as f64;
    let fnz = nz as f64;
    let wrapc = |i: i64, n: usize, tiled: bool| -> Option<usize> {
        if tiled {
            Some(i.rem_euclid(n as i64) as usize)
        } else if i < 0 || i > n as i64 {
            None
        } else {
            Some(i as usize)
        }
    };
    let id = |i: usize, j: usize| j * (nx + 1) + i;
    let height_grad = |hc: &[f64], px: f64, pz: f64| -> Option<(f64, f64, f64)> {
        let i = px.floor() as i64;
        let j = pz.floor() as i64;
        let i0 = wrapc(i, nx, tile.x)?;
        let i1 = wrapc(i + 1, nx, tile.x)?;
        let j0 = wrapc(j, nz, tile.z)?;
        let j1 = wrapc(j + 1, nz, tile.z)?;
        let u = px - i as f64;
        let v = pz - j as f64;
        let h00 = hc[id(i0, j0)];
        let h10 = hc[id(i1, j0)];
        let h01 = hc[id(i0, j1)];
        let h11 = hc[id(i1, j1)];
        let gx = (h10 - h00) * (1.0 - v) + (h11 - h01) * v;
        let gz = (h01 - h00) * (1.0 - u) + (h11 - h10) * u;
        let h = h00 * (1.0 - u) * (1.0 - v) + h10 * u * (1.0 - v) + h01 * (1.0 - u) * v + h11 * u * v;
        Some((h, gx, gz))
    };
    let inertia = 0.05;
    let capacity_k = 4.0;
    let min_cap = 0.01;
    let deposit_k = 0.3;
    let erode_k = 0.3;
    let evaporate = 0.015;
    let gravity = 4.0;
    for _ in 0..droplets {
        let mut px = rng.uniform(0.0, fnx - 1e-6);
        let mut pz = rng.uniform(0.0, fnz - 1e-6);
        let mut dxv = 0.0;
        let mut dzv = 0.0;
        let mut speed = 1.0;
        let mut water = 1.0;
        let mut sediment = 0.0;
        for _ in 0..48 {
            let Some((h_old, gx, gz)) = height_grad(&hc, px, pz) else { break };
            let ci = px.floor() as i64;
            let cj = pz.floor() as i64;
            let u = px - ci as f64;
            let v = pz - cj as f64;
            dxv = dxv * inertia - gx * (1.0 - inertia);
            dzv = dzv * inertia - gz * (1.0 - inertia);
            let len = (dxv * dxv + dzv * dzv).sqrt();
            if len < 1e-12 {
                break;
            }
            dxv /= len;
            dzv /= len;
            let mut nxp = px + dxv;
            let mut nzp = pz + dzv;
            if tile.x {
                nxp = nxp.rem_euclid(fnx);
            } else if nxp < 0.0 || nxp >= fnx {
                break;
            }
            if tile.z {
                nzp = nzp.rem_euclid(fnz);
            } else if nzp < 0.0 || nzp >= fnz {
                break;
            }
            let Some((h_new, _, _)) = height_grad(&hc, nxp, nzp) else { break };
            let dh = h_new - h_old;
            let cap = (-dh).max(min_cap) * speed * water * capacity_k;
            let corners = [
                (ci, cj, (1.0 - u) * (1.0 - v)),
                (ci + 1, cj, u * (1.0 - v)),
                (ci, cj + 1, (1.0 - u) * v),
                (ci + 1, cj + 1, u * v),
            ];
            if sediment > cap || dh > 0.0 {
                let amount = if dh > 0.0 { dh.min(sediment) } else { (sediment - cap) * deposit_k };
                sediment -= amount;
                for &(a, b, w) in &corners {
                    if let (Some(ai), Some(bj)) = (wrapc(a, nx, tile.x), wrapc(b, nz, tile.z)) {
                        let k = id(ai, bj);
                        hc[k] += amount * w * freeze[k];
                    }
                }
            } else {
                let amount = ((cap - sediment) * erode_k).min(-dh);
                for &(bi, bj, w) in &brush {
                    if let (Some(ai), Some(aj)) = (wrapc(ci + bi, nx, tile.x), wrapc(cj + bj, nz, tile.z)) {
                        let k = id(ai, aj);
                        // Never dig a cell below where the water goes next (no runaway pits).
                        let take = (amount * w * freeze[k]).min((hc[k] - h_new).max(0.0));
                        hc[k] -= take;
                        sediment += take;
                    }
                }
            }
            // Faster downhill, slower uphill; capped so capacity never runs away.
            speed = (speed * speed - dh * gravity).max(0.0).sqrt().min(4.0);
            water *= 1.0 - evaporate;
            px = nxp;
            pz = nzp;
        }
    }
    for (h, c) in hf.h.iter_mut().zip(&hc) {
        *h = c * cell;
    }
    hf.sync_tiled_edges();
}

// ---------------------------------------------------------------------------
// Ground lines (paths, cliffs)
// ---------------------------------------------------------------------------

/// A resampled polyline in XZ with arc lengths.
#[derive(Debug, Clone)]
pub struct Line2 {
    pub pts: Vec<(f64, f64)>,
    pub ys: Vec<f64>,
    pub cum: Vec<f64>,
}

/// Where a point lies relative to a line.
#[derive(Debug, Clone, Copy)]
pub struct LineHit {
    /// Arc length of the nearest point.
    pub u: f64,
    /// Signed lateral distance (positive on the left of travel, i.e. `t x up`... see `side`).
    pub s: f64,
    /// Unsigned distance to the line (round ends).
    pub dist: f64,
    /// Distance past the nearest end along the line (0 inside).
    pub beyond: f64,
    /// Unit tangent at the nearest point.
    pub t: (f64, f64),
}

fn catmull(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, t: f64) -> Vec3 {
    let t2 = t * t;
    let t3 = t2 * t;
    let f = |a: f64, b: f64, c: f64, d: f64| {
        0.5 * ((2.0 * b) + (-a + c) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2 + (-a + 3.0 * b - 3.0 * c + d) * t3)
    };
    Vec3::new(f(p0.x, p1.x, p2.x, p3.x), f(p0.y, p1.y, p2.y, p3.y), f(p0.z, p1.z, p2.z, p3.z))
}

impl Line2 {
    /// Smooth (Catmull-Rom) and resample a line at about `step` metres.
    pub fn new(points: &[Vec3], step: f64, smooth: bool) -> Result<Self, String> {
        if points.len() < 2 {
            return Err("path: needs at least two points".to_string());
        }
        let mut dense: Vec<Vec3> = Vec::new();
        if smooth && points.len() > 2 {
            let n = points.len();
            for i in 0..n - 1 {
                let p0 = if i == 0 { points[0].scale(2.0).sub(points[1]) } else { points[i - 1] };
                let p3 = if i + 2 >= n { points[n - 1].scale(2.0).sub(points[n - 2]) } else { points[i + 2] };
                let seg = points[i + 1].sub(points[i]).length();
                let k = ((seg / step).ceil() as usize).max(1);
                for s in 0..k {
                    dense.push(catmull(p0, points[i], points[i + 1], p3, s as f64 / k as f64));
                }
            }
            dense.push(points[n - 1]);
        } else {
            for i in 0..points.len() - 1 {
                let seg = points[i + 1].sub(points[i]).length();
                let k = ((seg / step).ceil() as usize).max(1);
                for s in 0..k {
                    let t = s as f64 / k as f64;
                    dense.push(points[i].add(points[i + 1].sub(points[i]).scale(t)));
                }
            }
            dense.push(*points.last().unwrap());
        }
        let mut pts: Vec<(f64, f64)> = Vec::with_capacity(dense.len());
        let mut ys: Vec<f64> = Vec::with_capacity(dense.len());
        let mut cum: Vec<f64> = Vec::with_capacity(dense.len());
        let mut total = 0.0;
        for p in &dense {
            if let Some(&(lx, lz)) = pts.last() {
                let l = ((p.x - lx) * (p.x - lx) + (p.z - lz) * (p.z - lz)).sqrt();
                if l < 1e-6 {
                    continue;
                }
                total += l;
            }
            pts.push((p.x, p.z));
            ys.push(p.y);
            cum.push(total);
        }
        if pts.len() < 2 || total < 1e-3 {
            return Err("path: its points must span at least 1 mm across the ground".to_string());
        }
        Ok(Self { pts, ys, cum })
    }

    pub fn length(&self) -> f64 {
        *self.cum.last().unwrap()
    }

    /// Point, tangent and height at arc length `u` (clamped).
    pub fn at(&self, u: f64) -> ((f64, f64), (f64, f64), f64) {
        let u = u.clamp(0.0, self.length());
        let k = match self.cum.binary_search_by(|c| c.partial_cmp(&u).unwrap()) {
            Ok(k) => k.min(self.pts.len() - 2),
            Err(k) => k.saturating_sub(1).min(self.pts.len() - 2),
        };
        let seg = self.cum[k + 1] - self.cum[k];
        let t = if seg > 0.0 { (u - self.cum[k]) / seg } else { 0.0 };
        let (ax, az) = self.pts[k];
        let (bx, bz) = self.pts[k + 1];
        let tx = (bx - ax) / seg.max(1e-12);
        let tz = (bz - az) / seg.max(1e-12);
        ((lerp(ax, bx, t), lerp(az, bz, t)), (tx, tz), lerp(self.ys[k], self.ys[k + 1], t))
    }

    /// Nearest point on the line to `(x, z)`. `s > 0` on the side `(-tz, tx)` (left of travel
    /// seen from above with +Z toward the viewer).
    pub fn project(&self, x: f64, z: f64) -> LineHit {
        let mut best = LineHit { u: 0.0, s: 0.0, dist: f64::INFINITY, beyond: 0.0, t: (1.0, 0.0) };
        let n = self.pts.len();
        for k in 0..n - 1 {
            let (ax, az) = self.pts[k];
            let (bx, bz) = self.pts[k + 1];
            let ex = bx - ax;
            let ez = bz - az;
            let len2 = ex * ex + ez * ez;
            let mut t = ((x - ax) * ex + (z - az) * ez) / len2;
            let raw_t = t;
            t = t.clamp(0.0, 1.0);
            let cx = ax + ex * t;
            let cz = az + ez * t;
            let dist = ((x - cx) * (x - cx) + (z - cz) * (z - cz)).sqrt();
            if dist < best.dist - 1e-12 {
                let len = len2.sqrt();
                let tx = ex / len;
                let tz = ez / len;
                let s = (x - ax) * (-tz) + (z - az) * tx;
                let beyond = if k == 0 && raw_t < 0.0 {
                    -raw_t * len
                } else if k == n - 2 && raw_t > 1.0 {
                    (raw_t - 1.0) * len
                } else {
                    0.0
                };
                best = LineHit { u: self.cum[k] + t * len, s, dist, beyond, t: (tx, tz) };
            }
        }
        best
    }
}

/// Heights of `hf` sampled along a line every `step` m, box-smoothed over `window` m; near
/// tiled edges the smoothing fades to the raw height so carved edges still match.
fn smoothed_profile(hf: &Heightfield, line: &Line2, window: f64, w: f64, d: f64) -> (f64, Vec<f64>) {
    let step = 0.1;
    let n = ((line.length() / step).ceil() as usize).max(1);
    let raw: Vec<f64> = (0..=n)
        .map(|k| {
            let ((x, z), _, _) = line.at(k as f64 * line.length() / n as f64);
            hf.sample(x, z)
        })
        .collect();
    let half = ((window / step) * 0.5).round() as i64;
    let mut out = Vec::with_capacity(raw.len());
    for k in 0..=n as i64 {
        let lo = (k - half).max(0);
        let hi = (k + half).min(n as i64);
        let mut sum = 0.0;
        for q in lo..=hi {
            sum += raw[q as usize];
        }
        let avg = sum / (hi - lo + 1) as f64;
        let ((x, z), _, _) = line.at(k as f64 * line.length() / n as f64);
        let m = edge_weight(hf.tile, hf.cell(), x, z, w, d);
        out.push(lerp(raw[k as usize], avg, m));
    }
    (line.length() / n as f64, out)
}

fn profile_at(profile: &(f64, Vec<f64>), u: f64) -> f64 {
    let (step, vals) = profile;
    let f = (u / step).clamp(0.0, (vals.len() - 1) as f64);
    let k = (f.floor() as usize).min(vals.len().saturating_sub(2));
    if vals.len() == 1 {
        return vals[0];
    }
    lerp(vals[k], vals[k + 1], f - k as f64)
}

// ---------------------------------------------------------------------------
// Cliff shaping data (the mesh itself is in cliff.rs)
// ---------------------------------------------------------------------------

/// A cliff resolved against the ground: its line, facing sign, foot and top along its length.
#[derive(Debug, Clone)]
pub struct ResolvedCliff {
    pub spec: CliffSpec,
    pub line: Line2,
    /// `+1.0` when the face looks toward `s > 0` of `line.project`, else `-1.0`.
    pub side: f64,
    pub foot: (f64, Vec<f64>),
    /// The natural ground (after erosion, smoothed) along the line.
    pub nat: (f64, Vec<f64>),
    pub seed: i64,
}

impl ResolvedCliff {
    /// Seeded variation `-1..1` along the cliff (broken top edge).
    fn top_noise(&self, u: f64) -> f64 {
        let p = Vec3::new(u, 0.0, 0.0);
        0.75 * crate::math::value_noise_3d(p, 1.1, self.seed.wrapping_add(71))
            + 0.25 * crate::math::value_noise_3d(p, 0.35, self.seed.wrapping_add(73))
    }

    /// Taper factor `0..1` along the cliff (1 in the middle).
    pub fn taper(&self, u: f64) -> f64 {
        if !self.spec.taper {
            return 1.0;
        }
        let l = self.line.length();
        let ramp = (l * 0.3).min(2.4).max(1e-3);
        smoothstep(0.0, ramp, u) * smoothstep(0.0, ramp, l - u)
    }

    pub fn foot_at(&self, u: f64) -> f64 {
        profile_at(&self.foot, u)
    }

    /// The top of the face's front rim at `u` (below the foot near tapered ends).
    pub fn top_at(&self, u: f64) -> f64 {
        let t = self.taper(u);
        let foot = self.foot_at(u);
        foot + self.spec.height * t * (1.0 + 0.22 * self.top_noise(u)) - 0.4 * (1.0 - t)
    }

    /// Facing-side lateral distance of `(x, z)` (positive in front of the face).
    pub fn front_s(&self, hit: &LineHit) -> f64 {
        hit.s * self.side
    }
}

pub const CLIFF_GROUND_BELOW_TOP: f64 = 0.15;

fn resolve_cliff(hf: &Heightfield, spec: &CliffSpec, seed: i64, w: f64, d: f64) -> Result<ResolvedCliff, String> {
    let line = Line2::new(&spec.line.points, 0.1, true)?;
    // Which side the face looks toward: the side whose normal agrees with `facing` on average.
    let mut agree = 0.0;
    let n = 16;
    for k in 0..=n {
        let (_, (tx, tz), _) = line.at(line.length() * k as f64 / n as f64);
        agree += (-tz) * spec.facing.x + tx * spec.facing.z;
    }
    let side = if agree >= 0.0 { 1.0 } else { -1.0 };
    // Slice 23b: the face wanders in plan (buttresses and gullies), seeded.
    let line = crate::cliff_plan::irregular_line(&line, side, spec.height, seed)?;
    let nat = smoothed_profile(hf, &line, 1.6, w, d);
    let foot = if spec.line.has_height {
        let step = 0.1;
        let m = ((line.length() / step).ceil() as usize).max(1);
        let vals = (0..=m).map(|k| line.at(k as f64 * line.length() / m as f64).2).collect();
        (line.length() / m as f64, vals)
    } else {
        nat.clone()
    };
    Ok(ResolvedCliff { spec: spec.clone(), line, side, foot, nat, seed })
}

/// Pull the ground to each cliff: its foot in front, its top behind (step 4).
fn shape_for_cliffs(hf: &mut Heightfield, cliffs: &[ResolvedCliff]) {
    let cell = hf.dx.max(hf.dz);
    for c in cliffs {
        let apron_front = 0.9 + 0.35 * c.spec.height;
        // Behind the cliff the ground falls gently back from the top (a dip slope, as behind a
        // real escarpment) until it meets the natural ground, which takes over where higher.
        let dip = 0.22;
        let inner = 2.5 * cell;
        let depth = c.spec.depth;
        for j in 0..=hf.nz {
            for i in 0..=hf.nx {
                let (x, z) = hf.pos(i, j);
                let hit = c.line.project(x, z);
                let s = c.front_s(&hit);
                let foot = c.foot_at(hit.u);
                let k = hf.idx(i, j);
                let mut end_fade = 1.0 - smoothstep(0.0, apron_front, hit.beyond);
                // Slice 23b: the apron, the bench and the dip vary over the ground, and beyond
                // the body the ground is shaped from a warped position, so the breaks of slope do
                // not run in straight lines along or across the cliff.
                let apron = apron_front * crate::cliff_plan::apron_scale(x, z, c.seed);
                let (target, wgt) = if s >= -inner {
                    (foot, 1.0 - smoothstep(0.0, apron, s.max(0.0)))
                } else {
                    let back = -s;
                    // Slice 23b: from the highest top nearby (the line wanders in plan).
                    let top = crate::cliff_plan::top_nearby(c, hit.u, 0.5 * depth);
                    let body_top = (top - CLIFF_GROUND_BELOW_TOP).max(foot);
                    if back <= depth {
                        (body_top, 1.0)
                    } else {
                        let ramp = smoothstep(0.0, 1.0, back - depth);
                        let (wx, wz) = crate::cliff_plan::ground_warp(x, z, c.seed);
                        let hw = c.line.project(x + ramp * wx, z + ramp * wz);
                        let foot_w = c.foot_at(hw.u);
                        let body_top_w = (c.top_at(hw.u).max(foot_w) - CLIFF_GROUND_BELOW_TOP).max(foot_w);
                        let back_w = (-c.front_s(&hw)).max(depth);
                        end_fade = 1.0 - smoothstep(0.0, apron_front, hw.beyond);
                        // Slice 23c: the ground stays at the top as far back as `fill` asks (to
                        // the tile's edge by default), so no dip opens behind the cliff.
                        let fill = c.spec.fill.unwrap_or(f64::INFINITY);
                        let excess = (back_w - depth - fill - crate::cliff_plan::bench_delay(x, z, c.seed)).max(0.0);
                        let falling = body_top_w - dip * crate::cliff_plan::dip_scale(hw.u, c.seed) * excess;
                        // Never lower than a steeper fall straight back from the body's own top,
                        // so the buried back of the cliff stays buried.
                        let guard = body_top - 2.0 * dip * (back - depth);
                        (soft_max(hf.h[k], falling.max(guard), 0.25), 1.0)
                    }
                };
                let wgt = wgt * end_fade;
                if wgt > 0.0 {
                    hf.h[k] = lerp(hf.h[k], target, wgt);
                }
            }
        }
    }
}

fn apply_flats(hf: &mut Heightfield, flats: &[FlatSpec], blend: Option<f64>) {
    let blend = blend.unwrap_or(0.6).max(1e-6);
    for f in flats {
        for j in 0..=hf.nz {
            for i in 0..=hf.nx {
                let (x, z) = hf.pos(i, j);
                let k = hf.idx(i, j);
                let (dist, y) = match *f {
                    FlatSpec::Rect { min_x, max_x, min_z, max_z, y } => {
                        let dx = (min_x - x).max(x - max_x).max(0.0);
                        let dz = (min_z - z).max(z - max_z).max(0.0);
                        ((dx * dx + dz * dz).sqrt(), Some(y))
                    }
                    FlatSpec::Circle { x: cx, z: cz, radius, y } => {
                        (((x - cx).powi(2) + (z - cz).powi(2)).sqrt() - radius, y)
                    }
                };
                let w = 1.0 - smoothstep(0.0, blend, dist.max(0.0));
                if w <= 0.0 {
                    continue;
                }
                let target = match (y, f) {
                    (Some(y), _) => y,
                    (None, FlatSpec::Circle { x: cx, z: cz, .. }) => hf.sample(*cx, *cz),
                    (None, _) => hf.h[k],
                };
                hf.h[k] = lerp(hf.h[k], target, w);
            }
        }
    }
}

/// Carve paths and streams (step 6). Returns per-vertex path and stream weights for splat.
fn apply_carves(hf: &mut Heightfield, carves: &[CarveSpec], w: f64, d: f64) -> Result<(Vec<f64>, Vec<f64>), String> {
    let mut wp: Vec<f64> = vec![0.0; hf.h.len()];
    let mut ws: Vec<f64> = vec![0.0; hf.h.len()];
    let mut touched: Vec<bool> = vec![false; hf.h.len()];
    // Slice 23c: where a stream runs, a path does not fill its bed (the stream wins), and a ford
    // is painted as path across it.
    let in_stream = crate::carve_cross::stream_cover(hf, carves)?;
    let mut wf: Vec<f64> = vec![0.0; hf.h.len()];
    for c in carves {
        let line = Line2::new(&c.line.points, 0.1, true)?;
        let profile = if c.line.has_height {
            let step = 0.1;
            let m = ((line.length() / step).ceil() as usize).max(1);
            let vals = (0..=m).map(|k| line.at(k as f64 * line.length() / m as f64).2).collect();
            (line.length() / m as f64, vals)
        } else {
            let window = (2.5 * c.width).max(1.5);
            let (st, v) = smoothed_profile(hf, &line, window, w, d);
            (st, v.into_iter().map(|h| h - c.depth).collect())
        };
        let half = c.width * 0.5;
        let shoulder = (0.45 * c.width).max(0.3);
        let src = hf.h.clone();
        for j in 0..=hf.nz {
            for i in 0..=hf.nx {
                let (x, z) = hf.pos(i, j);
                let hit = line.project(x, z);
                if hit.dist > half + shoulder {
                    continue;
                }
                let k = hf.idx(i, j);
                let bed = profile_at(&profile, hit.u);
                let (target, wgt) = match c.kind {
                    CarveKind::Path | CarveKind::Ford => (bed, 1.0 - smoothstep(half, half + shoulder, hit.dist)),
                    CarveKind::Stream => {
                        let r = (hit.dist / half).min(1.0);
                        // Slice 23c: with heights given, the middle of the bed lies at them.
                        if c.line.has_height {
                            (bed + c.depth * 0.6 * r * r, 1.0 - smoothstep(half, half + shoulder, hit.dist))
                        } else {
                            (bed - c.depth * 0.6 * (1.0 - r * r), 1.0 - smoothstep(half, half + shoulder, hit.dist))
                        }
                    }
                };
                // Round ends: fade past the line's ends.
                let wgt = wgt * (1.0 - smoothstep(0.0, shoulder, hit.beyond));
                let mut next = lerp(src[k], target, wgt).min(if c.kind == CarveKind::Stream { src[k] } else { f64::INFINITY });
                if c.kind == CarveKind::Path && next > src[k] {
                    next = lerp(next, src[k], in_stream[k]);
                }
                hf.h[k] = next;
                if wgt > 0.0 {
                    touched[k] = true;
                }
                let core = 1.0 - smoothstep(half * 0.8, half + shoulder * 0.35, hit.dist);
                let core = core * (1.0 - smoothstep(0.0, shoulder, hit.beyond));
                match c.kind {
                    CarveKind::Path => wp[k] = wp[k].max(core),
                    CarveKind::Stream => ws[k] = ws[k].max(core),
                    CarveKind::Ford => wf[k] = wf[k].max(core),
                }
            }
        }
    }
    crate::carve_cross::paint_crossings(&mut wp, &mut ws, &wf);
    // No general edge sync here: a carve that crosses one tiled edge but not the other must show
    // as a seam (the `tile_seam` check), not be hidden by copying one edge onto the other. Where a
    // carve reaches both cells of an opposite pair (a path crossing both edges at the same place),
    // the curve's ends are never exactly square, so the pair is set to its mean.
    if hf.tile.x {
        for j in 0..=hf.nz {
            let (a, b) = (hf.idx(0, j), hf.idx(hf.nx, j));
            if touched[a] && touched[b] {
                let m = 0.5 * (hf.h[a] + hf.h[b]);
                hf.h[a] = m;
                hf.h[b] = m;
            }
        }
    }
    if hf.tile.z {
        for i in 0..=hf.nx {
            let (a, b) = (hf.idx(i, 0), hf.idx(i, hf.nz));
            if touched[a] && touched[b] {
                let m = 0.5 * (hf.h[a] + hf.h[b]);
                hf.h[a] = m;
                hf.h[b] = m;
            }
        }
    }
    Ok((wp, ws))
}

// ---------------------------------------------------------------------------
// Splat
// ---------------------------------------------------------------------------

struct VertexData {
    pos: Vec3,
    normal: Vec3,
    scores: Vec<f64>,
}

/// The foot of steep ground: below and near steep vertices (0..1).
fn foot_field(hf: &Heightfield, steep: &[f64], radius: f64) -> Vec<f64> {
    let ri = (radius / hf.dx).ceil() as i64;
    let rj = (radius / hf.dz).ceil() as i64;
    let mut out = vec![0.0; hf.h.len()];
    for j in 0..=hf.nz {
        for i in 0..=hf.nx {
            let k = hf.idx(i, j);
            let hk = hf.h[k];
            let mut best: f64 = 0.0;
            for dj in -rj..=rj {
                for di in -ri..=ri {
                    let a = i as i64 + di;
                    let b = j as i64 + dj;
                    if !hf.tile.x && (a < 0 || a > hf.nx as i64) {
                        continue;
                    }
                    if !hf.tile.z && (b < 0 || b > hf.nz as i64) {
                        continue;
                    }
                    let q = hf.nb(i, j, di, dj);
                    if steep[q] <= 0.0 || hf.h[q] < hk + 0.08 {
                        continue;
                    }
                    let dist = ((di as f64 * hf.dx).powi(2) + (dj as f64 * hf.dz).powi(2)).sqrt();
                    if dist > radius {
                        continue;
                    }
                    best = best.max(steep[q] * (1.0 - dist / radius));
                }
            }
            out[k] = best * (1.0 - steep[k]);
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn splat_scores(
    hf: &Heightfield,
    p: &TerrainParams,
    spec: &SplatSpec,
    wp: &[f64],
    ws: &[f64],
    cliffs: &[ResolvedCliff],
    seed: i64,
) -> Vec<Vec<f64>> {
    let n = hf.h.len();
    let angle = spec.angle;
    let mut slope = vec![0.0; n];
    let mut steep = vec![0.0; n];
    for j in 0..=hf.nz {
        for i in 0..=hf.nx {
            let k = hf.idx(i, j);
            slope[k] = hf.slope_deg(i, j);
            steep[k] = smoothstep(angle - 5.0, angle + 5.0, slope[k]);
        }
    }
    let needs_foot = spec.layers.iter().any(|l| l.rule == SplatRule::Foot);
    let mut foot = if needs_foot {
        foot_field(hf, &steep, 0.8 + 0.25 * p.height.min(4.0))
    } else {
        vec![0.0; n]
    };
    if needs_foot {
        for c in cliffs {
            let reach0 = 0.9 + 0.3 * c.spec.height;
            let len = c.line.length();
            for j in 0..=hf.nz {
                for i in 0..=hf.nx {
                    let (x, z) = hf.pos(i, j);
                    let hit = c.line.project(x, z);
                    let s = c.front_s(&hit);
                    // Slice 23b: talus fans out below gullies and varies over the ground.
                    let reach = reach0 * crate::cliff_plan::talus_reach_scale(hit.u, len, c.seed, x, z);
                    if s < -0.2 || s > reach || hit.beyond > reach {
                        continue;
                    }
                    let f = (1.0 - s.max(0.0) / reach) * c.taper(hit.u) * (1.0 - hit.beyond / reach);
                    let k = hf.idx(i, j);
                    foot[k] = foot[k].max(f);
                }
            }
        }
    }
    let own = mix64(seed as u64 ^ 0x5b1a_7000);
    let shared = mix64(shared_seed(p.kind) ^ 0x5b1a_7000);
    let mut out = vec![vec![0.0; spec.layers.len()]; n];
    for j in 0..=hf.nz {
        for i in 0..=hf.nx {
            let k = hf.idx(i, j);
            let (x, z) = hf.pos(i, j);
            let u = i as f64 / hf.nx as f64;
            let v = j as f64 / hf.nz as f64;
            let m = edge_weight(hf.tile, hf.cell(), x, z, p.width, p.depth);
            let hn = if p.height > 1e-6 { (hf.h[k] - rise_at(p, z)) / p.height } else { 0.5 };
            let lap = hf.laplacian(i, j);
            for (li, layer) in spec.layers.iter().enumerate() {
                let base = match layer.rule {
                    SplatRule::Base => 0.25,
                    SplatRule::Up => 0.9 * (1.0 - smoothstep(angle - 10.0, angle + 2.0, slope[k])) + 0.3,
                    SplatRule::Steep => 1.25 * steep[k],
                    SplatRule::Path => 1.9 * wp[k],
                    SplatRule::Stream => 2.0 * ws[k],
                    SplatRule::Low => 1.1 * (1.0 - smoothstep(0.15, 0.4, hn)),
                    SplatRule::High => 1.1 * smoothstep(0.6, 0.85, hn),
                    SplatRule::Hollow => 1.1 * smoothstep(0.15, 0.9, lap),
                    SplatRule::Ridge => 1.1 * smoothstep(0.15, 0.9, -lap),
                    SplatRule::Foot => 1.35 * foot[k],
                };
                let ls = (li as u64 + 1).wrapping_mul(0x2545_f491);
                let cx = cells_for(p.width, 1.1);
                let cz = cells_for(p.depth, 1.1);
                let n_own = fbm(u, v, cx, cz, 3, 0.55, own ^ ls);
                let n_shared = fbm(u, v, cx, cz, 3, 0.55, shared ^ ls);
                let nz = lerp(n_shared, n_own, m);
                out[k][li] = base + spec.noise * 0.42 * nz;
            }
        }
    }
    out
}

fn argmax(v: &[f64]) -> usize {
    let mut best = 0;
    for (i, &x) in v.iter().enumerate() {
        if x > v[best] {
            best = i;
        }
    }
    best
}

/// A polygon vertex carried through clipping: position, normal and layer scores.
#[derive(Clone)]
struct CVert {
    pos: Vec3,
    normal: Vec3,
    scores: Vec<f64>,
    /// Which of the source triangle's edges hold this vertex (bit `e`: from corner `e` to `e + 1`).
    on: u8,
    /// The layers whose boundaries meet at this vertex (bit per layer); 0 for a grid corner.
    mask: u64,
}

fn lerp_cvert(a: &CVert, b: &CVert, t: f64, l: usize, k: usize) -> CVert {
    // Canonical order so both triangles sharing an edge compute the same point.
    let (a, b, t) = if (a.pos.x, a.pos.z, a.pos.y) <= (b.pos.x, b.pos.z, b.pos.y) { (a, b, t) } else { (b, a, 1.0 - t) };
    CVert {
        pos: a.pos.add(b.pos.sub(a.pos).scale(t)),
        normal: a.normal.add(b.normal.sub(a.normal).scale(t)),
        scores: a.scores.iter().zip(&b.scores).map(|(x, y)| x + (y - x) * t).collect(),
        on: a.on & b.on,
        mask: (a.mask & b.mask) | 1u64.wrapping_shl(l as u32) | 1u64.wrapping_shl(k as u32),
    }
}

/// The point on the grid edge `p`-`q` where layers `l` and `k` score the same, computed from the
/// edge's own corners in a fixed order, so both triangles sharing the edge get the same bits
/// (slice 39c: cuts computed on already-clipped pieces drifted apart and opened the ground).
fn edge_cut(p: &VertexData, q: &VertexData, l: usize, k: usize, on: u8) -> Option<CVert> {
    let (a, b) = if (p.pos.x, p.pos.z, p.pos.y) <= (q.pos.x, q.pos.z, q.pos.y) { (p, q) } else { (q, p) };
    let fa = a.scores[l] - a.scores[k];
    let fb = b.scores[l] - b.scores[k];
    if fa == fb {
        return None;
    }
    let t = (fa / (fa - fb)).clamp(0.0, 1.0);
    Some(CVert {
        pos: a.pos.add(b.pos.sub(a.pos).scale(t)),
        normal: a.normal.add(b.normal.sub(a.normal).scale(t)),
        scores: a.scores.iter().zip(&b.scores).map(|(x, y)| x + (y - x) * t).collect(),
        on,
        mask: 1u64.wrapping_shl(l as u32) | 1u64.wrapping_shl(k as u32),
    })
}

/// The point inside triangle `t` where layers `l`, `k` and `m` score the same, from the corners in
/// a fixed order, so every piece meeting there gets the same bits (slice 39c).
fn triple_cut(t: &[&VertexData; 3], l: usize, k: usize, m: usize) -> Option<CVert> {
    let mut c = [t[0], t[1], t[2]];
    c.sort_by(|p, q| (p.pos.x, p.pos.z, p.pos.y).partial_cmp(&(q.pos.x, q.pos.z, q.pos.y)).unwrap_or(std::cmp::Ordering::Equal));
    let d1: Vec<f64> = c.iter().map(|v| v.scores[l] - v.scores[k]).collect();
    let d2: Vec<f64> = c.iter().map(|v| v.scores[l] - v.scores[m]).collect();
    // u * (d0 - d2) + v * (d1 - d2) = -d2 for both differences.
    let (a11, a12, b1) = (d1[0] - d1[2], d1[1] - d1[2], -d1[2]);
    let (a21, a22, b2) = (d2[0] - d2[2], d2[1] - d2[2], -d2[2]);
    let det = a11 * a22 - a12 * a21;
    if det.abs() < 1e-14 {
        return None;
    }
    let u = (b1 * a22 - a12 * b2) / det;
    let v = (a11 * b2 - b1 * a21) / det;
    let w = 1.0 - u - v;
    if u < -1e-9 || v < -1e-9 || w < -1e-9 {
        return None;
    }
    let mix3 = |a: Vec3, b: Vec3, d: Vec3| a.scale(u).add(b.scale(v)).add(d.scale(w));
    Some(CVert {
        pos: mix3(c[0].pos, c[1].pos, c[2].pos),
        normal: mix3(c[0].normal, c[1].normal, c[2].normal),
        scores: (0..c[0].scores.len()).map(|i| c[0].scores[i] * u + c[1].scores[i] * v + c[2].scores[i] * w).collect(),
        on: 0,
        mask: 1u64.wrapping_shl(l as u32) | 1u64.wrapping_shl(k as u32) | 1u64.wrapping_shl(m as u32),
    })
}

/// Keep the part of a convex polygon where `scores[l] >= scores[k]`.
fn clip_poly(poly: &[CVert], l: usize, k: usize) -> Vec<CVert> {
    let mut out = Vec::new();
    let n = poly.len();
    for i in 0..n {
        let a = &poly[i];
        let b = &poly[(i + 1) % n];
        let fa = a.scores[l] - a.scores[k];
        let fb = b.scores[l] - b.scores[k];
        if fa >= 0.0 {
            out.push(a.clone());
        }
        if (fa >= 0.0) != (fb >= 0.0) {
            let t = fa / (fa - fb);
            out.push(lerp_cvert(a, b, t, l, k));
        }
    }
    out
}

fn make_tri(v: [Vec3; 3], ns: [Vec3; 3], layer: usize) -> Option<Triangle> {
    let raw = v[1].sub(v[0]).cross(v[2].sub(v[0]));
    let len = raw.length();
    // Only truly flat triangles go: a splat cut close to a grid corner leaves slivers of
    // 1e-13, and dropping them opened the ground (slice 39c).
    if len < 1e-20 {
        return None;
    }
    let n = raw.scale(1.0 / len);
    Some(Triangle {
        v,
        normal: n,
        v_normals: [ns[0].normalize(), ns[1].normalize(), ns[2].normalize()],
        color_idx: layer,
        vertex_colors: None,
        uv: box_project_tri(v, n),
        texture_idx: None,
        chip_role: ChipRole::None,
    })
}

/// Triangulate the heightfield, cutting layer boundaries exactly (step 7).
fn mesh_heightfield(hf: &Heightfield, scores: Option<&[Vec<f64>]>) -> (Vec<Triangle>, Vec<usize>) {
    let mut tris = Vec::new();
    let mut layers = Vec::new();
    let vd = |i: usize, j: usize| -> VertexData {
        let (x, z) = hf.pos(i, j);
        let k = hf.idx(i, j);
        VertexData {
            pos: Vec3::new(x, hf.h[k], z),
            normal: hf.normal(i, j),
            scores: scores.map(|s| s[k].clone()).unwrap_or_default(),
        }
    };
    for j in 0..hf.nz {
        for i in 0..hf.nx {
            let a = vd(i, j);
            let b = vd(i + 1, j);
            let c = vd(i + 1, j + 1);
            let d = vd(i, j + 1);
            let quads: [[&VertexData; 3]; 2] = if (a.pos.y - c.pos.y).abs() <= (b.pos.y - d.pos.y).abs() {
                [[&a, &d, &c], [&a, &c, &b]]
            } else {
                [[&a, &d, &b], [&b, &d, &c]]
            };
            for t in quads {
                if scores.is_none() {
                    if let Some(tri) = make_tri([t[0].pos, t[1].pos, t[2].pos], [t[0].normal, t[1].normal, t[2].normal], 0) {
                        tris.push(tri);
                        layers.push(0);
                    }
                    continue;
                }
                let dom: Vec<usize> = t.iter().map(|v| argmax(&v.scores)).collect();
                if dom[0] == dom[1] && dom[1] == dom[2] {
                    if let Some(tri) = make_tri([t[0].pos, t[1].pos, t[2].pos], [t[0].normal, t[1].normal, t[2].normal], dom[0]) {
                        tris.push(tri);
                        layers.push(dom[0]);
                    }
                    continue;
                }
                // Every layer takes part, not only the corners' winners: a layer can win in the
                // middle of an edge without winning at either end, and the triangle on the other
                // side of that edge must cut it at the same points (slice 39c).
                let cands: Vec<usize> = (0..t[0].scores.len()).collect();
                let poly: Vec<CVert> = t
                    .iter()
                    .enumerate()
                    .map(|(e, v)| CVert {
                        pos: v.pos,
                        normal: v.normal,
                        scores: v.scores.clone(),
                        // Corner `e` lies on edge `e` (to e + 1) and edge `e - 1` (from e - 1).
                        on: (1u8 << e) | (1u8 << ((e + 2) % 3)),
                        mask: 0,
                    })
                    .collect();
                for &l in &cands {
                    let mut piece = poly.clone();
                    for &k in &cands {
                        if k == l || piece.len() < 3 {
                            continue;
                        }
                        // Ties go to the lower index so pieces never overlap.
                        piece = if k < l { clip_poly_strict(&piece, l, k) } else { clip_poly(&piece, l, k) };
                    }
                    if piece.len() < 3 {
                        continue;
                    }
                    // Snap the cuts on the triangle's edges to the edge's own canonical point.
                    // Snap the meeting points of three layers inside the triangle the same way.
                    for v in piece.iter_mut().filter(|_| t[0].scores.len() <= 64) {
                        let ls: Vec<usize> = (0..64).filter(|b| v.mask & (1u64 << b) != 0).collect();
                        let snapped = match (ls.len(), v.on != 0) {
                            (2, true) => {
                                let e = v.on.trailing_zeros() as usize;
                                edge_cut(t[e], t[(e + 1) % 3], ls[0], ls[1], v.on)
                            }
                            (3, false) => triple_cut(&t, ls[0], ls[1], ls[2]),
                            _ => None,
                        };
                        if let Some(c) = snapped {
                            *v = c;
                        }
                    }
                    // Drop repeated points, then fan from a corner whose fan has no flat
                    // triangle: a flat one would be dropped and take a boundary edge with it.
                    piece.dedup_by(|a, b| a.pos == b.pos);
                    while piece.len() > 1 && piece[0].pos == piece[piece.len() - 1].pos {
                        piece.pop();
                    }
                    let n = piece.len();
                    if n < 3 {
                        continue;
                    }
                    let flat = |a: Vec3, b: Vec3, c: Vec3| b.sub(a).cross(c.sub(a)).length() < 1e-20;
                    let start = (0..n)
                        .find(|&s| (1..n - 1).all(|q| !flat(piece[s].pos, piece[(s + q) % n].pos, piece[(s + q + 1) % n].pos)))
                        .unwrap_or(0);
                    piece.rotate_left(start);
                    for q in 1..piece.len() - 1 {
                        if let Some(tri) = make_tri(
                            [piece[0].pos, piece[q].pos, piece[q + 1].pos],
                            [piece[0].normal, piece[q].normal, piece[q + 1].normal],
                            l,
                        ) {
                            tris.push(tri);
                            layers.push(l);
                        }
                    }
                }
            }
        }
    }
    (tris, layers)
}

/// As `clip_poly` but keeps `scores[l] > scores[k]` (strict), cutting at the same points.
fn clip_poly_strict(poly: &[CVert], l: usize, k: usize) -> Vec<CVert> {
    let mut out = Vec::new();
    let n = poly.len();
    for i in 0..n {
        let a = &poly[i];
        let b = &poly[(i + 1) % n];
        let fa = a.scores[l] - a.scores[k];
        let fb = b.scores[l] - b.scores[k];
        if fa > 0.0 {
            out.push(a.clone());
        }
        if (fa > 0.0) != (fb > 0.0) && (fa - fb).abs() > 0.0 {
            let t = fa / (fa - fb);
            if t > 0.0 && t < 1.0 {
                out.push(lerp_cvert(a, b, t, l, k));
            }
        }
    }
    out
}

/// Close the ground into a slab: a side wall under every boundary edge down to a flat bottom at
/// `y = 0` (or 5 cm under the lowest point when the ground dips below 0), and the bottom itself.
fn add_base(tris: &mut Vec<Triangle>, layers: &mut Vec<usize>, layer: usize, w: f64, d: f64, thickness: Option<f64>) -> f64 {
    let hw = w * 0.5;
    let hd = d * 0.5;
    let eps = 1e-7;
    let mut min_y = f64::INFINITY;
    for t in tris.iter() {
        for v in &t.v {
            min_y = min_y.min(v.y);
        }
    }
    let base_y = match thickness {
        // Slice 23b: at least `t` of slab under the lowest point; the caller raises the tile.
        Some(t) => (min_y - t).min(0.0),
        None if min_y >= 0.0 => 0.0,
        None => min_y - 0.05,
    };
    let on_side = |a: Vec3, b: Vec3| -> Option<Vec3> {
        if (a.x - hw).abs() < eps && (b.x - hw).abs() < eps {
            Some(Vec3::new(1.0, 0.0, 0.0))
        } else if (a.x + hw).abs() < eps && (b.x + hw).abs() < eps {
            Some(Vec3::new(-1.0, 0.0, 0.0))
        } else if (a.z - hd).abs() < eps && (b.z - hd).abs() < eps {
            Some(Vec3::new(0.0, 0.0, 1.0))
        } else if (a.z + hd).abs() < eps && (b.z + hd).abs() < eps {
            Some(Vec3::new(0.0, 0.0, -1.0))
        } else {
            None
        }
    };
    let mut edges: Vec<(Vec3, Vec3, Vec3)> = Vec::new();
    for t in tris.iter() {
        for e in 0..3 {
            let a = t.v[e];
            let b = t.v[(e + 1) % 3];
            if let Some(out) = on_side(a, b) {
                edges.push((a, b, out));
            }
        }
    }
    let mut push = |v: [Vec3; 3], want: Vec3, tris: &mut Vec<Triangle>, layers: &mut Vec<usize>| {
        let raw = v[1].sub(v[0]).cross(v[2].sub(v[0]));
        let v = if raw.dot(want) < 0.0 { [v[0], v[2], v[1]] } else { v };
        if let Some(mut t) = make_tri(v, [want, want, want], layer) {
            t.v_normals = [want, want, want];
            tris.push(t);
            layers.push(layer);
        }
    };
    let down = Vec3::new(0.0, -1.0, 0.0);
    let centre = Vec3::new(0.0, base_y, 0.0);
    for (a, b, out) in edges {
        let a2 = Vec3::new(a.x, base_y, a.z);
        let b2 = Vec3::new(b.x, base_y, b.z);
        push([a, b, b2], out, tris, layers);
        push([a, b2, a2], out, tris, layers);
        push([centre, a2, b2], down, tris, layers);
    }
    base_y
}

// ---------------------------------------------------------------------------
// Building the ground part
// ---------------------------------------------------------------------------

/// Everything `build_terrain` computes before meshing (exposed for tests and the cliff builder).
pub struct TerrainField {
    pub hf: Heightfield,
    pub natural: Heightfield,
    pub path_weight: Vec<f64>,
    pub stream_weight: Vec<f64>,
    pub cliffs: Vec<ResolvedCliff>,
    pub seed: i64,
}

pub fn validate_params(p: &TerrainParams) -> Result<(), String> {
    for (n, v) in [("width", p.width), ("depth", p.depth)] {
        if !v.is_finite() || v <= 0.0 {
            return Err(format!("{n}: invalid value {v}; must be a positive finite number of metres"));
        }
        if v > 256.0 {
            return Err(format!("{n}: {v} m is larger than the 256 m a terrain tile allows; build several tiles"));
        }
    }
    if !p.height.is_finite() || p.height < 0.0 {
        return Err(format!("height: invalid value {}; must be >= 0 metres", p.height));
    }
    if !(0.0..=1.0).contains(&p.erosion) {
        return Err(format!("erosion: invalid value {}; must be between 0 and 1", p.erosion));
    }
    if !p.rise.is_finite() {
        return Err("rise: must be a finite number of metres".to_string());
    }
    if let Some(c) = p.cell {
        if !c.is_finite() || c <= 0.0 {
            return Err(format!("cell: invalid value {c}; must be a positive number of metres"));
        }
        if p.width / c > 512.0 || p.depth / c > 512.0 {
            return Err(format!("cell: {c} m gives more than 512 cells across; use a larger cell"));
        }
    }
    for c in &p.carves {
        if !(c.width > 0.0) || !c.width.is_finite() {
            return Err(format!("carve width: invalid value {}; must be > 0", c.width));
        }
        if !c.depth.is_finite() || c.depth < 0.0 {
            return Err(format!("carve depth: invalid value {}; must be >= 0", c.depth));
        }
    }
    for c in &p.cliffs {
        if !(c.height > 0.0) || !c.height.is_finite() {
            return Err(format!("cliff height: invalid value {}; must be > 0", c.height));
        }
        if !(c.depth >= 0.3) || !c.depth.is_finite() {
            return Err(format!("cliff depth: invalid value {}; must be at least 0.3 m", c.depth));
        }
    }
    if let Some(s) = &p.splat {
        if s.layers.is_empty() {
            return Err("paint: mw.splat(...) needs at least one layer".to_string());
        }
        let with_mat = s.layers.iter().filter(|l| l.material.is_some()).count();
        if with_mat != 0 && with_mat != s.layers.len() {
            let bad: Vec<&str> = s.layers.iter().filter(|l| l.material.is_none()).map(|l| l.name.as_str()).collect();
            return Err(format!(
                "paint: give every splat layer a material, or every layer a colour; layers {bad:?} have only a colour"
            ));
        }
    }
    Ok(())
}

/// Run steps 1 to 6 and return the field.
pub fn terrain_field(p: &TerrainParams, build_seed: i64) -> Result<TerrainField, String> {
    validate_params(p)?;
    let label = p.name.clone().unwrap_or_else(|| "ground".to_string());
    let seed = effective_seed(p.seed, build_seed, &label);
    let mut hf = base_heightfield(p, seed);
    if p.erosion > 0.0 {
        let freeze = edge_weights(&hf, p.width, p.depth);
        let droplets = (p.erosion * 2.2 * (hf.nx * hf.nz) as f64).round() as usize;
        hydraulic_erosion(&mut hf, droplets, seed, &freeze);
        let iters = (p.erosion * 24.0).round() as usize;
        thermal_erosion(&mut hf, iters, 36.0, &freeze);
    }
    let natural = hf.clone();
    let mut cliffs = Vec::new();
    for (ci, c) in p.cliffs.iter().enumerate() {
        let cname = c.name.clone().unwrap_or_else(|| if ci == 0 { "cliff".to_string() } else { format!("cliff_{}", ci + 1) });
        let cseed = effective_seed(c.seed, seed, &cname);
        cliffs.push(resolve_cliff(&hf, c, cseed, p.width, p.depth)?);
    }
    shape_for_cliffs(&mut hf, &cliffs);
    apply_flats(&mut hf, &p.flats, p.blend);
    let (path_weight, stream_weight) = apply_carves(&mut hf, &p.carves, p.width, p.depth)?;
    Ok(TerrainField { hf, natural, path_weight, stream_weight, cliffs, seed })
}

/// Build the ground part (and each cliff with its rocks).
pub fn build_terrain(p: &TerrainParams, build_seed: i64) -> Result<TerrainBuild, String> {
    let field = terrain_field(p, build_seed)?;
    let hf = &field.hf;
    let scores = p
        .splat
        .as_ref()
        .map(|s| splat_scores(hf, p, s, &field.path_weight, &field.stream_weight, &field.cliffs, field.seed));
    let (mut tris, mut layers) = mesh_heightfield(hf, scores.as_deref());
    let mut splat = p.splat.clone();
    // Slice 23b: layers the script coloured itself (the rest are the engine's palette).
    let user_layers: Vec<bool> = p
        .splat
        .as_ref()
        .map(|s| s.layers.iter().map(|l| !crate::splat_palette::layer_is_builtin(l)).collect())
        .unwrap_or_default();
    let mut rise = 0.0;
    if p.base {
        // Sides and bottom in the splat's earth layer (or an added soil layer).
        let side_layer = match splat.as_mut() {
            None => 0,
            Some(s) => match s.layers.iter().position(|l| matches!(l.name.as_str(), "dirt" | "soil" | "earth" | "mud")) {
                Some(i) => i,
                None => {
                    let all_mat = s.layers.iter().all(|l| l.material.is_some());
                    s.layers.push(SplatLayer {
                        name: "soil".to_string(),
                        rule: SplatRule::Base,
                        material: if all_mat { default_layer_material("dirt", field.seed) } else { None },
                        color: Some(Color::parse("#6b4f36").unwrap()),
                    });
                    s.layers.len() - 1
                }
            },
        };
        let base_y = add_base(&mut tris, &mut layers, side_layer, p.width, p.depth, p.base_m);
        if p.base_m.is_some() {
            rise = -base_y;
        }
    }

    let name = p.name.clone().unwrap_or_else(|| "ground".to_string());
    let kind = PartKind::Terrain { tile: p.tile.code() };
    let (colors, material, baked_materials, baked_tri_materials, primary) = match &splat {
        Some(s) => {
            let cols: Vec<Color> = s
                .layers
                .iter()
                .map(|l| match (&l.material, &l.color) {
                    (Some(m), _) => m.preview_color(),
                    (None, Some(c)) => c.clone(),
                    (None, None) => Color::parse("#7a7a6a").unwrap(),
                })
                .collect();
            let all_mat = s.layers.iter().all(|l| l.material.is_some());
            if all_mat {
                let mats: Vec<MaterialSpec> = s.layers.iter().map(|l| l.material.clone().unwrap()).collect();
                let tri_m: Vec<Option<usize>> = layers.iter().map(|&l| Some(l)).collect();
                let primary = cols[0].clone();
                (cols, None, mats, tri_m, primary)
            } else {
                let primary = cols[0].clone();
                (cols, None, Vec::new(), Vec::new(), primary)
            }
        }
        None => match (&p.material, &p.color) {
            (Some(m), _) => (vec![m.preview_color()], Some(m.clone()), Vec::new(), Vec::new(), m.preview_color()),
            (None, Some(c)) => (vec![c.clone()], None, Vec::new(), Vec::new(), c.clone()),
            (None, None) => {
                let m = default_layer_material("grass", field.seed).expect("grass");
                (vec![m.preview_color()], Some(m.clone()), Vec::new(), Vec::new(), m.preview_color())
            }
        },
    };
    // A single used layer collapses to a plain material so nothing downstream sees a mixed part.
    let (material, baked_materials, baked_tri_materials) = if !baked_materials.is_empty() {
        let first = layers.first().copied().unwrap_or(0);
        if layers.iter().all(|&l| l == first) {
            (Some(baked_materials[first].clone()), Vec::new(), Vec::new())
        } else {
            (material, baked_materials, baked_tri_materials)
        }
    } else {
        (material, baked_materials, baked_tri_materials)
    };

    let palette_colors: Vec<Color> = match &splat {
        Some(_) => colors
            .iter()
            .enumerate()
            .filter(|(i, _)| user_layers.get(*i).copied().unwrap_or(false))
            .map(|(_, c)| c.clone())
            .collect(),
        None if p.material.is_none() && p.color.is_none() => Vec::new(),
        None => colors.clone(),
    };
    let ground = Part {
        name: Some(name),
        kind,
        primitive: Primitive::Baked {
            triangles: tris,
            colors: colors.clone(),
            palette_colors,
            textures: Vec::new(),
            has_baked_smooth: true,
            pinch_points: Vec::new(),
            curved_info: Vec::new(),
        },
        color: primary,
        transform: RigidTransform::IDENTITY,
        joint: None,
        texture: None,
        material,
        baked_materials,
        baked_tri_materials,
        from_copy_op: false,
        is_mirrored_copy: false,
        deforms: Vec::new(),
        smooth_crease: None,
        skin_binding: None,
        detail_tag: DetailTag::Main,
        outline: OutlineOverride::Inherit,
        glow: None,
        needs_general_unwrap: false,
        is_displaced: true,
        split_volume_ratio: None,
        bake_source: None,
        soft_covers: Vec::new(),
        cover_shell: None,
        baked_meta: None,
        decals: Vec::new(),
        stains: Vec::new(),
        auto_far_budget: None,
        game: crate::scene::PartGameMeta::fresh(),
    };

    // Slice 23b: scatter masks by splat layer (layer_masks.rs).
    if let Some(s) = &splat {
        crate::layer_masks::register_layers(
            ground.game.source_id,
            s.layers.iter().map(|l| (l.name.clone(), l.rule.as_str().to_string())).collect(),
        );
    }
    let rock_layer = p.splat.as_ref().and_then(|s| s.layers.iter().find(|l| l.rule == SplatRule::Steep));
    let rock_mat = rock_layer.and_then(|l| l.material.clone());
    let rock_builtin = rock_layer.map_or(true, crate::splat_palette::layer_is_builtin);
    let mut cliffs = Vec::new();
    for (ci, c) in field.cliffs.iter().enumerate() {
        let cname = c.spec.name.clone().unwrap_or_else(|| if ci == 0 { "cliff".to_string() } else { format!("cliff_{}", ci + 1) });
        let (mut face, mut rocks) = crate::cliff::build_cliff_parts(c, &field, &cname, rock_mat.clone())?;
        if c.spec.material.is_none() && rock_builtin {
            crate::splat_palette::clear_palette(&mut face);
            if let Some(r) = rocks.as_mut() {
                crate::splat_palette::clear_palette(r);
            }
        }
        cliffs.push((face, rocks));
    }
    // Slice 23c: a scatter over the ground keeps out from under the cliffs and their rocks.
    {
        let over: Vec<&Part> = cliffs.iter().flat_map(|(f, r)| std::iter::once(f).chain(r.iter())).collect();
        crate::scatter_place::register_cover(&ground, &over);
    }
    if rise > 0.0 {
        // `base=<metres>`: the whole tile stands on y = 0.
        let up = Vec3::new(0.0, rise, 0.0);
        let ground = ground.translate(up);
        let cliffs = cliffs.into_iter().map(|(c, r)| (c.translate(up), r.map(|r| r.translate(up)))).collect();
        return Ok(TerrainBuild { ground, cliffs });
    }
    Ok(TerrainBuild { ground, cliffs })
}

// ---------------------------------------------------------------------------
// Queries and checks
// ---------------------------------------------------------------------------

pub(crate) fn collect_parts<'a>(nodes: &'a [SceneNode], out: &mut Vec<&'a Part>) {
    for n in nodes {
        match n {
            SceneNode::Part(p) => out.push(p),
            SceneNode::Group(g) => collect_parts(&g.children, out),
            _ => {}
        }
    }
}

/// Highest surface of `nodes` straight above or below `(x, z)`, if any triangle covers it.
pub fn nodes_height_at(nodes: &[SceneNode], x: f64, z: f64) -> Option<f64> {
    // Slice 23c: through grids of each part's triangles (see terrain_shape.rs).
    crate::terrain_shape::grids_height_at(&crate::terrain_shape::column_grids(nodes), x, z)
}

/// Height of a triangle's plane at `(x, z)` when the point lies inside its XZ projection.
pub fn tri_height_at(v: &[Vec3; 3], x: f64, z: f64) -> Option<f64> {
    let (ax, az) = (v[0].x, v[0].z);
    let (bx, bz) = (v[1].x, v[1].z);
    let (cx, cz) = (v[2].x, v[2].z);
    let det = (bz - cz) * (ax - cx) + (cx - bx) * (az - cz);
    if det.abs() < 1e-14 {
        return None;
    }
    let l1 = ((bz - cz) * (x - cx) + (cx - bx) * (z - cz)) / det;
    let l2 = ((cz - az) * (x - cx) + (ax - cx) * (z - cz)) / det;
    let l3 = 1.0 - l1 - l2;
    let eps = -1e-9;
    if l1 < eps || l2 < eps || l3 < eps {
        return None;
    }
    Some(l1 * v[0].y + l2 * v[1].y + l3 * v[2].y)
}

/// Heights along one edge of a terrain mesh: boundary vertices at `coord == at` on `axis`,
/// keyed by the other coordinate (quantised to 0.1 mm).
fn edge_heights(tris: &[Triangle], along_x: bool, at: f64) -> HashMap<i64, f64> {
    let mut out = HashMap::new();
    for t in tris {
        // The top surface only (not the base's sides and bottom).
        if t.normal.y < 0.02 {
            continue;
        }
        for v in &t.v {
            let c = if along_x { v.x } else { v.z };
            if (c - at).abs() < 1e-6 {
                let key = ((if along_x { v.z } else { v.x }) * 10_000.0).round() as i64;
                out.insert(key, v.y);
            }
        }
    }
    out
}

/// Largest height difference between a terrain mesh's opposite edges on its tiled axes, in
/// metres, with the axis (`"left"` or `"front"`) where it occurs.
pub fn terrain_seam_error(tris: &[Triangle], tile: TileAxes) -> Option<(f64, &'static str)> {
    if tris.is_empty() || !tile.any() {
        return None;
    }
    let mut min = Vec3::new(f64::INFINITY, 0.0, f64::INFINITY);
    let mut max = Vec3::new(f64::NEG_INFINITY, 0.0, f64::NEG_INFINITY);
    for t in tris {
        if t.normal.y < 0.02 {
            continue;
        }
        for v in &t.v {
            min.x = min.x.min(v.x);
            min.z = min.z.min(v.z);
            max.x = max.x.max(v.x);
            max.z = max.z.max(v.z);
        }
    }
    let mut worst: Option<(f64, &'static str)> = None;
    for (on, along_x, lo, hi, label) in [(tile.x, true, min.x, max.x, "left"), (tile.z, false, min.z, max.z, "front")] {
        if !on {
            continue;
        }
        let a = edge_heights(tris, along_x, lo);
        let b = edge_heights(tris, along_x, hi);
        let mut err: f64 = 0.0;
        for (k, ya) in &a {
            match b.get(k) {
                Some(yb) => err = err.max((ya - yb).abs()),
                None => {
                    // A boundary vertex with no partner: compare against the other edge's
                    // polyline by linear interpolation between its neighbours.
                    let mut keys: Vec<&i64> = b.keys().collect();
                    keys.sort();
                    let pos = keys.partition_point(|q| **q < *k);
                    if pos == 0 || pos >= keys.len() {
                        continue;
                    }
                    let (k0, k1) = (*keys[pos - 1], *keys[pos]);
                    let t = (*k - k0) as f64 / (k1 - k0) as f64;
                    let yb = lerp(b[&k0], b[&k1], t);
                    err = err.max((ya - yb).abs());
                }
            }
        }
        if worst.map_or(true, |w| err > w.0) {
            worst = Some((err, label));
        }
    }
    worst
}

/// The `tile_seam` check for terrain tiles: opposite tiled edges must meet within 1 mm.
pub fn check_terrain_tiles(scene: &crate::scene::SceneMesh) -> Vec<crate::checks::ReportIssue> {
    let mut out = Vec::new();
    for m in &scene.meshes {
        let PartKind::Terrain { tile } = m.part_kind else { continue };
        let axes = TileAxes::from_code(tile);
        if let Some((err, axis)) = terrain_seam_error(&m.triangles, axes) {
            if err > 0.001 {
                let mut issue = crate::checks::ReportIssue::new(
                    "tile_seam",
                    format!(
                        "Terrain tile {:?}: its {axis} and opposite edges differ by up to {:.4} m (more than 0.001 m), so copies set side by side leave a step. Keep carved paths, cliffs and flattened footprints away from tiled edges, or cross an edge square to it at the same place on both sides.",
                        m.name, err
                    ),
                );
                issue.part = Some(m.name.clone());
                issue.distance_m = Some(crate::math::round4(err));
                out.push(issue);
            }
        }
    }
    out
}
