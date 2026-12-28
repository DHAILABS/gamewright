//! Slice 32: materials stacked and blended by masks (`mw.layers(base, [mw.layer(mat, mask=...)])`).
//!
//! A mask is an expression over a fixed set of sources, each of which means something every style
//! can draw: convex edges, curvature, cavities, occlusion, height above the ground, facing a
//! direction, noise, stripes along the surface's UVs, a picture, a selected region of faces. They
//! combine with `*`, `+`, `-` and shape with `.threshold()`, `.blur()`, `.remap()`, `.invert()`.
//!
//! The realistic and looks bakes evaluate a layered material per texel (each layer's own material
//! composed in full, then blended by its mask); painted evaluates per texel too and lets the
//! mask's boundary break into strokes; flat blends per vertex and toon cuts triangles into hard
//! bands at each mask's half-way line. Materials without layers never reach this module.

use std::f64::consts::TAU;

use crate::edit::Selection;
use crate::image::ImageSpec;
use crate::material::{world_fbm_3d, world_noise_3d, MaterialSpec, PbrSample, TexelMasks};

/// Kind of procedural noise for `mw.mask.noise(kind=...)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NoiseKind {
    /// Soft clouds (fBm).
    Cloud,
    /// Separate round blotches.
    Spots,
    /// Vertical runs, as water streaks.
    Streaks,
    /// Fine high-frequency grain.
    Grain,
}

impl NoiseKind {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "cloud" | "clouds" => Ok(Self::Cloud),
            "spots" => Ok(Self::Spots),
            "streaks" => Ok(Self::Streaks),
            "grain" => Ok(Self::Grain),
            _ => Err(format!(
                "kind: unknown noise kind {raw:?}; valid kinds are: cloud, spots, streaks, grain"
            )),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cloud => "cloud",
            Self::Spots => "spots",
            Self::Streaks => "streaks",
            Self::Grain => "grain",
        }
    }
}

/// A mask expression, evaluated to `[0, 1]` at a surface point.
#[derive(Debug, Clone, PartialEq)]
pub enum Mask {
    Const(f64),
    /// Within `width` metres of a convex edge (the bake's edge mask reaches 11 mm at most).
    Edges { width: f64 },
    /// Convex (1) to concave (0), flat at 0.5.
    Curvature,
    /// Concave creases and crevices.
    Cavity,
    /// Ambient occlusion: 1 where little light reaches.
    Occlusion,
    /// 1 above `hi`, 0 below `lo` (metres above the ground), smooth between.
    Height { lo: f64, hi: f64 },
    /// How much the surface faces a direction: 1 facing it, 0 at 90 degrees or more.
    Facing { dir: [f64; 3], name: String },
    Noise { scale: f64, kind: NoiseKind, seed: i64 },
    /// Stripes along the surface's `u` (or `v`): bands `width` metres wide every `width + gap`.
    Stripes { along_u: bool, width: f64, gap: f64, offset: f64 },
    /// Slice 32b: level bands by height above the ground (world `y`): `width` metres tall every
    /// `width + gap`, the first from `offset` metres up. The same on every face of every shape.
    Level { width: f64, gap: f64, offset: f64 },
    /// Slice 32b: streaks (`noise(kind="streaks", angle=...)`) turned `angle` degrees from running
    /// down the surface (90 runs level), so scratches need not look like drips.
    Streaks { scale: f64, seed: i64, angle: f64 },
    /// A picture's brightness, `size` metres per repeat.
    Image { image: Box<ImageSpec>, size: f64 },
    /// Faces of one part (`part.faces(...)`); resolved when the material is applied to that part.
    Region { sel: Box<Selection> },
    Mul(Box<Mask>, Box<Mask>),
    Add(Box<Mask>, Box<Mask>),
    Sub(Box<Mask>, Box<Mask>),
    Threshold { m: Box<Mask>, at: f64, soft: f64 },
    Blur { m: Box<Mask>, radius: f64 },
    Remap { m: Box<Mask>, lo: f64, hi: f64 },
    Invert(Box<Mask>),
}

/// Where a mask is evaluated.
#[derive(Debug, Clone, Copy)]
pub struct MaskCtx {
    pub pos: [f64; 3],
    pub normal: [f64; 3],
    pub u_m: f64,
    pub v_m: f64,
    pub ao: f32,
    pub edge: f32,
    pub cavity: f32,
    pub tile_x: Option<f64>,
    pub seed: u64,
}

impl MaskCtx {
    /// Context for the vertex styles (flat, toon): no baked edge, cavity or occlusion masks.
    pub fn vertex(pos: [f64; 3], normal: [f64; 3], uv: [f64; 2], tile_x: Option<f64>, seed: u64) -> Self {
        Self { pos, normal, u_m: uv[0], v_m: uv[1], ao: 1.0, edge: 0.0, cavity: 0.0, tile_x, seed }
    }
}

#[inline]
fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    if (e1 - e0).abs() < 1e-12 {
        return if x >= e1 { 1.0 } else { 0.0 };
    }
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Distance from a convex edge (metres) recovered from the bake's edge mask
/// `smoothstep(0.011, 0, d)^1.35`; `None` when farther than the mask reaches.
fn edge_distance(e: f64) -> Option<f64> {
    if e <= 1e-4 {
        return None;
    }
    let s = e.clamp(0.0, 1.0).powf(1.0 / 1.35);
    // Solve t^2 (3 - 2t) = s for t in [0, 1] by bisection; d = (1 - t) * 0.011.
    let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
    for _ in 0..20 {
        let mid = 0.5 * (lo + hi);
        if mid * mid * (3.0 - 2.0 * mid) < s {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Some((1.0 - 0.5 * (lo + hi)) * 0.011)
}

/// Unit direction for a named direction (`up`, `down`, `left`, `right`, `front`, `back`).
pub fn direction_vector(name: &str) -> Result<[f64; 3], String> {
    Ok(match name.trim().to_ascii_lowercase().as_str() {
        "up" => [0.0, 1.0, 0.0],
        "down" => [0.0, -1.0, 0.0],
        "left" => [1.0, 0.0, 0.0],
        "right" => [-1.0, 0.0, 0.0],
        "front" => [0.0, 0.0, 1.0],
        "back" => [0.0, 0.0, -1.0],
        other => {
            return Err(format!(
                "direction: unknown direction {other:?}; valid directions are: up, down, left, right, front, back"
            ))
        }
    })
}

impl Mask {
    pub fn eval(&self, c: &MaskCtx) -> f64 {
        let v = match self {
            Mask::Const(k) => *k,
            Mask::Edges { width } => match edge_distance(c.edge as f64) {
                Some(d) => 1.0 - smoothstep(width * 0.55, width.max(1e-4), d),
                None => 0.0,
            },
            Mask::Curvature => (0.5 + 0.5 * c.edge as f64 - 0.5 * c.cavity as f64).clamp(0.0, 1.0),
            Mask::Cavity => c.cavity as f64,
            Mask::Occlusion => (1.0 - c.ao as f64).clamp(0.0, 1.0),
            Mask::Height { lo, hi } => smoothstep(*lo, *hi, c.pos[1]),
            Mask::Facing { dir, .. } => {
                let d = c.normal[0] * dir[0] + c.normal[1] * dir[1] + c.normal[2] * dir[2];
                smoothstep(0.0, 1.0, d)
            }
            Mask::Noise { scale, kind, seed } => {
                let s = (*seed as u64) ^ c.seed ^ 0x4d41_534b;
                let f = 1.0 / scale.max(1e-4);
                match kind {
                    // Slice 32b: octaves turned off the world axes (thresholded contours stepped).
                    NoiseKind::Cloud => {
                        let n = crate::mask_noise::turned_fbm_3d(c.pos, f, 4, c.tile_x, s);
                        ((n - 0.5) * 2.2 + 0.5).clamp(0.0, 1.0)
                    }
                    NoiseKind::Spots => {
                        let n = crate::mask_noise::turned_fbm_3d(c.pos, f, 2, c.tile_x, s);
                        smoothstep(0.56, 0.66, n)
                    }
                    NoiseKind::Streaks => {
                        let p = [c.pos[0], c.pos[1] * 0.15, c.pos[2]];
                        let n = world_fbm_3d(p, f, 3, c.tile_x, s);
                        ((n - 0.5) * 2.4 + 0.5).clamp(0.0, 1.0)
                    }
                    NoiseKind::Grain => world_noise_3d(c.pos, f * 4.0, c.tile_x, s),
                }
            }
            Mask::Stripes { along_u, width, gap, offset } => {
                // Stripes run along u: they are bands across v (and the other way round).
                let coord = if *along_u { c.v_m } else { c.u_m };
                let period = (width + gap).max(1e-4);
                let half = width * 0.5;
                let xc = (coord - offset - half).rem_euclid(period);
                let dist = xc.min(period - xc);
                // A soft 0.4 mm shoulder so the stripe edge is clean at any atlas size.
                let aa = 0.0004_f64.min(width * 0.25);
                1.0 - smoothstep(half - aa, half + aa, dist)
            }
            Mask::Level { width, gap, offset } => {
                let period = (width + gap).max(1e-4);
                let half = width * 0.5;
                let xc = (c.pos[1] - offset - half).rem_euclid(period);
                let dist = xc.min(period - xc);
                let aa = 0.0004_f64.min(width * 0.25);
                1.0 - smoothstep(half - aa, half + aa, dist)
            }
            Mask::Streaks { scale, seed, angle } => {
                let s = (*seed as u64) ^ c.seed ^ 0x4d41_534b;
                let f = 1.0 / scale.max(1e-4);
                // The streak's direction in the surface: down the face turned by `angle` toward
                // its level direction; positions along it are squeezed as `streaks` squeezes y.
                let n = c.normal;
                let level = normalize([-n[2], 0.0, n[0]]);
                let level = if (n[0] * n[0] + n[2] * n[2]) < 1e-6 { [1.0, 0.0, 0.0] } else { level };
                let down = [
                    n[1] * level[2] - n[2] * level[1],
                    n[2] * level[0] - n[0] * level[2],
                    n[0] * level[1] - n[1] * level[0],
                ];
                let (sa, ca) = angle.to_radians().sin_cos();
                let e = normalize([
                    down[0] * ca + level[0] * sa,
                    down[1] * ca + level[1] * sa,
                    down[2] * ca + level[2] * sa,
                ]);
                let along = c.pos[0] * e[0] + c.pos[1] * e[1] + c.pos[2] * e[2];
                let squeeze = along * (0.15 - 1.0);
                let p = [c.pos[0] + e[0] * squeeze, c.pos[1] + e[1] * squeeze, c.pos[2] + e[2] * squeeze];
                let v = world_fbm_3d(p, f, 3, c.tile_x, s);
                ((v - 0.5) * 2.4 + 0.5).clamp(0.0, 1.0)
            }
            Mask::Image { image, size } => {
                let (s, _) = image.sample_pbr(c.u_m / size.max(1e-4) * image.size_m, c.v_m / size.max(1e-4) * image.size_m, 1.0, 0, None, false, None);
                let b = s.base_color;
                (0.2126 * b[0] + 0.7152 * b[1] + 0.0722 * b[2]).clamp(0.0, 1.0) as f64
            }
            Mask::Region { .. } => 0.0,
            Mask::Mul(a, b) => a.eval(c) * b.eval(c),
            Mask::Add(a, b) => a.eval(c) + b.eval(c),
            Mask::Sub(a, b) => a.eval(c) - b.eval(c),
            Mask::Threshold { m, at, soft } => {
                let x = m.eval(c);
                // Slice 32b: in a bake, at least half a texel's change of the input (stair steps).
                let soft = crate::texel_filter::threshold_soft(*soft, threshold_feature_m(m));
                smoothstep(at - soft, at + soft.max(1e-6), x)
            }
            Mask::Blur { m, radius } => {
                // Average the inner mask over a ring in the surface's tangent plane; the baked
                // sources (edges, cavity, occlusion) are per texel and stay as they are.
                let n = c.normal;
                let a = if n[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] };
                let t = normalize([
                    a[1] * n[2] - a[2] * n[1],
                    a[2] * n[0] - a[0] * n[2],
                    a[0] * n[1] - a[1] * n[0],
                ]);
                let b = [n[1] * t[2] - n[2] * t[1], n[2] * t[0] - n[0] * t[2], n[0] * t[1] - n[1] * t[0]];
                let mut sum = m.eval(c);
                let taps = 8;
                for k in 0..taps {
                    let ang = TAU * (k as f64 + 0.5) / taps as f64;
                    let r = radius * if k % 2 == 0 { 1.0 } else { 0.55 };
                    let (s, co) = ang.sin_cos();
                    let mut cc = *c;
                    for i in 0..3 {
                        cc.pos[i] += (t[i] * co + b[i] * s) * r;
                    }
                    cc.u_m += co * r;
                    cc.v_m += s * r;
                    sum += m.eval(&cc);
                }
                sum / (taps + 1) as f64
            }
            Mask::Remap { m, lo, hi } => {
                let x = m.eval(c);
                if (hi - lo).abs() < 1e-9 {
                    if x >= *hi { 1.0 } else { 0.0 }
                } else {
                    (x - lo) / (hi - lo)
                }
            }
            Mask::Invert(m) => 1.0 - m.eval(c),
        };
        v.clamp(0.0, 1.0)
    }

    /// True when any part of the expression is a face region (needs `part.material(...)`).
    pub fn has_region(&self) -> bool {
        match self {
            Mask::Region { .. } => true,
            Mask::Mul(a, b) | Mask::Add(a, b) | Mask::Sub(a, b) => a.has_region() || b.has_region(),
            Mask::Threshold { m, .. } | Mask::Blur { m, .. } | Mask::Remap { m, .. } | Mask::Invert(m) => {
                m.has_region()
            }
            _ => false,
        }
    }

    /// True when the expression reads a baked source (edges, curvature, cavity, occlusion).
    pub fn uses_baked(&self) -> bool {
        match self {
            Mask::Edges { .. } | Mask::Curvature | Mask::Cavity | Mask::Occlusion => true,
            Mask::Mul(a, b) | Mask::Add(a, b) | Mask::Sub(a, b) => a.uses_baked() || b.uses_baked(),
            Mask::Threshold { m, .. } | Mask::Blur { m, .. } | Mask::Remap { m, .. } | Mask::Invert(m) => {
                m.uses_baked()
            }
            _ => false,
        }
    }

    fn collect_regions<'a>(&'a self, out: &mut Vec<&'a Selection>) {
        match self {
            Mask::Region { sel } => {
                if !out.iter().any(|s| *s == sel.as_ref()) {
                    out.push(sel);
                }
            }
            Mask::Mul(a, b) | Mask::Add(a, b) | Mask::Sub(a, b) => {
                a.collect_regions(out);
                b.collect_regions(out);
            }
            Mask::Threshold { m, .. } | Mask::Blur { m, .. } | Mask::Remap { m, .. } | Mask::Invert(m) => {
                m.collect_regions(out)
            }
            _ => {}
        }
    }

    /// Replace each region by 1 (the face is in it) or 0.
    fn resolve_regions(&self, inside: &dyn Fn(&Selection) -> bool) -> Mask {
        let r = |m: &Mask| Box::new(m.resolve_regions(inside));
        match self {
            Mask::Region { sel } => Mask::Const(if inside(sel) { 1.0 } else { 0.0 }),
            Mask::Mul(a, b) => Mask::Mul(r(a), r(b)),
            Mask::Add(a, b) => Mask::Add(r(a), r(b)),
            Mask::Sub(a, b) => Mask::Sub(r(a), r(b)),
            Mask::Threshold { m, at, soft } => Mask::Threshold { m: r(m), at: *at, soft: *soft },
            Mask::Blur { m, radius } => Mask::Blur { m: r(m), radius: *radius },
            Mask::Remap { m, lo, hi } => Mask::Remap { m: r(m), lo: *lo, hi: *hi },
            Mask::Invert(m) => Mask::Invert(r(m)),
            other => other.clone(),
        }
    }

    /// A short readable form (`edges(0.004) * noise(0.1, cloud)`) for reprs and reports.
    pub fn describe(&self) -> String {
        match self {
            Mask::Const(k) => format!("{k}"),
            Mask::Edges { width } => format!("edges({width})"),
            Mask::Curvature => "curvature()".into(),
            Mask::Cavity => "cavity()".into(),
            Mask::Occlusion => "occlusion()".into(),
            Mask::Height { lo, hi } => format!("height({lo}, {hi})"),
            Mask::Facing { name, .. } => format!("facing({name:?})"),
            Mask::Noise { scale, kind, .. } => format!("noise({scale}, kind={:?})", kind.as_str()),
            Mask::Stripes { along_u, width, .. } => {
                format!("stripes(along={:?}, width={width})", if *along_u { "u" } else { "v" })
            }
            Mask::Level { width, .. } => format!("stripes(along=\"level\", width={width})"),
            Mask::Streaks { scale, angle, .. } => format!("noise({scale}, kind=\"streaks\", angle={angle})"),
            Mask::Image { image, .. } => format!("image({:?})", image.name),
            Mask::Region { sel } => format!("region({})", sel.label),
            Mask::Mul(a, b) => format!("({} * {})", a.describe(), b.describe()),
            Mask::Add(a, b) => format!("({} + {})", a.describe(), b.describe()),
            Mask::Sub(a, b) => format!("({} - {})", a.describe(), b.describe()),
            Mask::Threshold { m, at, soft } => format!("{}.threshold({at}, soft={soft})", m.describe()),
            Mask::Blur { m, radius } => format!("{}.blur({radius})", m.describe()),
            Mask::Remap { m, lo, hi } => format!("{}.remap({lo}, {hi})", m.describe()),
            Mask::Invert(m) => format!("{}.invert()", m.describe()),
        }
    }

    pub fn hash_into(&self, h: &mut u64) {
        fn mix(h: &mut u64, v: u64) {
            *h = (*h ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            *h ^= *h >> 30;
        }
        // The description carries every parameter but seeds and pictures; add those.
        for b in self.describe().as_bytes() {
            mix(h, *b as u64);
        }
        self.hash_extra(h);
    }

    fn hash_extra(&self, h: &mut u64) {
        fn mix(h: &mut u64, v: u64) {
            *h = (*h ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            *h ^= *h >> 30;
        }
        match self {
            Mask::Noise { seed, .. } => mix(h, *seed as u64),
            Mask::Stripes { gap, offset, .. } => {
                mix(h, (gap * 1e6).round() as i64 as u64);
                mix(h, (offset * 1e6).round() as i64 as u64);
            }
            Mask::Level { gap, offset, .. } => {
                mix(h, (gap * 1e6).round() as i64 as u64);
                mix(h, (offset * 1e6).round() as i64 as u64);
            }
            Mask::Streaks { seed, .. } => mix(h, *seed as u64),
            Mask::Facing { dir, .. } => {
                for d in dir {
                    mix(h, (d * 1e6).round() as i64 as u64);
                }
            }
            Mask::Image { image, size } => {
                image.hash_into(h);
                mix(h, (size * 1e6).round() as i64 as u64);
            }
            Mask::Mul(a, b) | Mask::Add(a, b) | Mask::Sub(a, b) => {
                a.hash_extra(h);
                b.hash_extra(h);
            }
            Mask::Threshold { m, .. } | Mask::Blur { m, .. } | Mask::Remap { m, .. } | Mask::Invert(m) => {
                m.hash_extra(h)
            }
            _ => {}
        }
    }
}

fn normalize(v: [f64; 3]) -> [f64; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 1e-12 {
        [v[0] / l, v[1] / l, v[2] / l]
    } else {
        [0.0, 0.0, 1.0]
    }
}

/// One layer: a material shown where its mask is high.
#[derive(Debug, Clone, PartialEq)]
pub struct LayerSpec {
    pub material: Box<MaterialSpec>,
    pub mask: Mask,
    pub opacity: f64,
}

impl LayerSpec {
    pub fn new(material: MaterialSpec, mask: Mask, opacity: f64) -> Result<Self, String> {
        if !opacity.is_finite() || !(0.0..=1.0).contains(&opacity) {
            return Err(format!("opacity: invalid value {opacity}; must be in [0.0, 1.0]"));
        }
        if !material.layers.is_empty() {
            return Err(
                "layer: a layer's material cannot itself have layers; list every layer in one mw.layers(...)"
                    .to_string(),
            );
        }
        Ok(Self { material: Box::new(material), mask, opacity })
    }

    pub fn hash_into(&self, h: &mut u64) {
        self.material.hash_into(h);
        self.mask.hash_into(h);
        *h = (*h ^ ((self.opacity * 10000.0).round() as u64)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
}

/// Blend factor of layer `l` at a point.
#[inline]
pub fn layer_alpha(l: &LayerSpec, c: &MaskCtx) -> f32 {
    (l.mask.eval(c) * l.opacity).clamp(0.0, 1.0) as f32
}

/// Blend two PBR samples (`t` toward `top`).
pub fn blend_pbr(under: &mut PbrSample, top: &PbrSample, t: f32) {
    if t <= 1e-5 {
        return;
    }
    let t = t.min(1.0);
    for k in 0..3 {
        under.base_color[k] += (top.base_color[k] - under.base_color[k]) * t;
    }
    under.roughness += (top.roughness - under.roughness) * t;
    under.metalness += (top.metalness - under.metalness) * t;
    let n = [
        under.micro_normal[0] * (1.0 - t) + top.micro_normal[0] * t,
        under.micro_normal[1] * (1.0 - t) + top.micro_normal[1] * t,
        under.micro_normal[2] * (1.0 - t) + top.micro_normal[2] * t,
    ];
    let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-6);
    under.micro_normal = [n[0] / l, n[1] / l, n[2] / l];
}

/// Realistic and looks bakes: compose every layer at a texel and blend it over `sample`.
#[allow(clippy::too_many_arguments)]
pub fn apply_layers_pbr(
    sample: &mut PbrSample,
    mat: &MaterialSpec,
    u_m: f64,
    v_m: f64,
    pos: [f64; 3],
    normal: [f64; 3],
    is_end_face: bool,
    period_m_unscaled: f64,
    tile_x: Option<f64>,
    masks: TexelMasks,
) {
    let ctx = MaskCtx {
        pos,
        normal,
        u_m,
        v_m,
        ao: masks.ao,
        edge: masks.edge_wear,
        cavity: masks.cavity,
        tile_x,
        seed: mat.seed as u64,
    };
    for l in &mat.layers {
        let a = layer_alpha(l, &ctx);
        if a <= 1e-4 {
            continue;
        }
        let (top, _) = crate::material::compose_material_texel_with_maps(
            &l.material,
            u_m,
            v_m,
            pos,
            is_end_face,
            period_m_unscaled * l.material.scale,
            tile_x,
            masks,
            false,
            None,
        );
        blend_pbr(sample, &top, a);
    }
}

/// Painted: the boundary of each layer breaks into stroke-sized dabs instead of a clean line.
#[inline]
pub fn painted_alpha(l: &LayerSpec, c: &MaskCtx, strokes: f32) -> f32 {
    let raw = l.mask.eval(c);
    let dab = world_fbm_3d(c.pos, 14.0, 2, c.tile_x, c.seed ^ 0x5041_494e) - 0.5;
    let m = (raw + dab * 0.45 * strokes as f64).clamp(0.0, 1.0);
    // Painted layers are opaque where painted: a firm but hand-made edge.
    (smoothstep(0.38, 0.62, m) * l.opacity) as f32
}

/// Representative flat colour of a material for the vertex styles (linear RGB).
fn flat_linear(m: &MaterialSpec) -> [f32; 3] {
    m.preview_color().to_linear_rgb()
}

/// The finest positional detail a mask draws (metres), for refining triangles in the vertex styles.
fn mask_feature_m(m: &Mask) -> Option<f64> {
    match m {
        Mask::Stripes { width, gap, .. } => Some(width.min(*gap)),
        Mask::Noise { scale, .. } => Some(*scale),
        Mask::Level { width, gap, .. } => Some(width.min(*gap)),
        Mask::Streaks { scale, .. } => Some(*scale),
        Mask::Image { size, .. } => Some(size / 16.0),
        Mask::Threshold { m, .. } | Mask::Blur { m, .. } | Mask::Remap { m, .. } | Mask::Invert(m) => {
            mask_feature_m(m)
        }
        Mask::Mul(a, b) | Mask::Add(a, b) | Mask::Sub(a, b) => match (mask_feature_m(a), mask_feature_m(b)) {
            (Some(x), Some(y)) => Some(x.min(y)),
            (x, y) => x.or(y),
        },
        _ => None,
    }
}

/// Slice 32b: the finest detail under a threshold, counting baked edge bands by their width.
fn threshold_feature_m(m: &Mask) -> Option<f64> {
    match m {
        Mask::Edges { width } => Some(*width),
        Mask::Threshold { m, .. } | Mask::Blur { m, .. } | Mask::Remap { m, .. } | Mask::Invert(m) => {
            threshold_feature_m(m)
        }
        Mask::Mul(a, b) | Mask::Add(a, b) | Mask::Sub(a, b) => match (threshold_feature_m(a), threshold_feature_m(b)) {
            (Some(x), Some(y)) => Some(x.min(y)),
            (x, y) => x.or(y),
        },
        other => mask_feature_m(other),
    }
}

/// Barycentric sub-triangles of `tri` fine enough that each layer's 0.5 boundary is drawn: a
/// triangle is split in four (up to five times) only where samples spaced at half the mask's
/// finest detail fall on both sides of 0.5, so plain faces keep their triangles.
fn refine_for_layers(tri: &crate::scene::Triangle, mat: &MaterialSpec, ctx_at: &dyn Fn([f64; 3]) -> MaskCtx) -> Vec<[[f64; 3]; 3]> {
    const MAX_LEVEL: u32 = 5;
    let feature = mat.layers.iter().filter_map(|l| mask_feature_m(&l.mask)).fold(f64::INFINITY, f64::min);
    let world = |b: [f64; 3]| {
        let p = |k: usize| [tri.v[0].x, tri.v[0].y, tri.v[0].z][k] * b[0]
            + [tri.v[1].x, tri.v[1].y, tri.v[1].z][k] * b[1]
            + [tri.v[2].x, tri.v[2].y, tri.v[2].z][k] * b[2];
        [p(0), p(1), p(2)]
    };
    let mut out = Vec::new();
    let mut stack: Vec<([[f64; 3]; 3], u32)> = vec![([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], 0)];
    while let Some((b, level)) = stack.pop() {
        if level >= MAX_LEVEL {
            out.push(b);
            continue;
        }
        let w = [world(b[0]), world(b[1]), world(b[2])];
        let d = |i: usize, j: usize| {
            ((w[i][0] - w[j][0]).powi(2) + (w[i][1] - w[j][1]).powi(2) + (w[i][2] - w[j][2]).powi(2)).sqrt()
        };
        let edge = d(0, 1).max(d(1, 2)).max(d(2, 0));
        let n = if feature.is_finite() { ((edge / (feature * 0.5)).ceil() as usize).clamp(2, 32) } else { 2 };
        let mut straddle = false;
        'layers: for l in &mat.layers {
            let (mut lo, mut hi) = (false, false);
            for i in 0..=n {
                for j in 0..=(n - i) {
                    let k = n - i - j;
                    let (fi, fj, fk) = (i as f64 / n as f64, j as f64 / n as f64, k as f64 / n as f64);
                    let bb = [
                        b[0][0] * fi + b[1][0] * fj + b[2][0] * fk,
                        b[0][1] * fi + b[1][1] * fj + b[2][1] * fk,
                        b[0][2] * fi + b[1][2] * fj + b[2][2] * fk,
                    ];
                    if layer_alpha(l, &ctx_at(bb)) >= 0.5 {
                        hi = true;
                    } else {
                        lo = true;
                    }
                    if lo && hi {
                        straddle = true;
                        break 'layers;
                    }
                }
            }
        }
        // A boundary inside a triangle whose corners agree needs a split; one that crosses an
        // edge is cut exactly enough by the band cut once the triangle is small.
        if !straddle || edge <= feature * 0.25 {
            out.push(b);
            continue;
        }
        let m = |p: [f64; 3], q: [f64; 3]| [(p[0] + q[0]) * 0.5, (p[1] + q[1]) * 0.5, (p[2] + q[2]) * 0.5];
        let (m01, m12, m20) = (m(b[0], b[1]), m(b[1], b[2]), m(b[2], b[0]));
        for c in [[b[0], m01, m20], [m01, b[1], m12], [m20, m12, b[2]], [m01, m12, m20]] {
            stack.push((c, level + 1));
        }
    }
    // Keep a stable order (the stack pops in reverse).
    out.reverse();
    out
}

/// Flat and toon: blend (flat) or band (toon) each layer into the triangles' vertex colours.
/// A no-op for scenes without layered materials, so their output keeps its bytes.
pub fn apply_layers_to_scene(scene: &mut crate::scene::SceneMesh, toon: bool) {
    let any = scene.meshes.iter().any(|pm| pm.materials.iter().any(|m| !m.layers.is_empty()));
    if !any {
        return;
    }
    let tile_x = scene.tile;
    for pm in scene.meshes.iter_mut() {
        if !pm.materials.iter().any(|m| !m.layers.is_empty()) {
            continue;
        }
        let has_tri_mat = !pm.tri_material.is_empty();
        let has_cover = !pm.tri_cover_blend.is_empty() && pm.tri_cover_blend.len() == pm.triangles.len();
        let is_skinned = pm.skin_data.is_some();
        let mut new_tris = Vec::with_capacity(pm.triangles.len());
        let mut new_mat: Vec<Option<usize>> = Vec::new();
        let mut new_cover = Vec::new();
        for ti in 0..pm.triangles.len() {
            let tri = pm.triangles[ti];
            let mat_idx = if has_tri_mat { pm.tri_material.get(ti).copied().flatten() } else { None };
            let cover = if has_cover { Some(pm.tri_cover_blend[ti]) } else { None };
            let mat = pm.triangle_material(ti).cloned();
            let push = |t: crate::scene::Triangle,
                        c: Option<([f32; 3], [[f32; 3]; 3])>,
                        new_tris: &mut Vec<crate::scene::Triangle>,
                        new_mat: &mut Vec<Option<usize>>,
                        new_cover: &mut Vec<([f32; 3], [[f32; 3]; 3])>| {
                new_tris.push(t);
                if has_tri_mat {
                    new_mat.push(mat_idx);
                }
                if let Some(cb) = c {
                    new_cover.push(cb);
                }
            };
            let Some(mat) = mat.filter(|m| !m.layers.is_empty()) else {
                push(tri, cover, &mut new_tris, &mut new_mat, &mut new_cover);
                continue;
            };
            let base_lin = if toon {
                crate::toon::part_triangle_toon_base_linear(pm, ti)
            } else {
                flat_linear(&mat)
            };
            let corner_ctx = |k: usize, t: &crate::scene::Triangle| {
                let n = if pm.is_smooth { t.v_normals[k] } else { t.normal };
                MaskCtx::vertex(
                    [t.v[k].x, t.v[k].y, t.v[k].z],
                    [n.x, n.y, n.z],
                    t.uv[k],
                    tile_x,
                    mat.seed as u64,
                )
            };
            let layer_cols: Vec<[f32; 3]> = mat.layers.iter().map(|l| flat_linear(&l.material)).collect();
            let identity = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
            let leaves = if is_skinned {
                vec![identity]
            } else {
                let parent = tri;
                let ctx_at = |b: [f64; 3]| {
                    let (st, _) = crate::toon_bands::sub_triangle(&parent, None, [b, b, b]);
                    let n = if pm.is_smooth { st.v_normals[0] } else { parent.normal };
                    MaskCtx::vertex([st.v[0].x, st.v[0].y, st.v[0].z], [n.x, n.y, n.z], st.uv[0], tile_x, mat.seed as u64)
                };
                refine_for_layers(&parent, &mat, &ctx_at)
            };
            for leaf in leaves {
            let (tri, cover) = if leaf == identity { (tri, cover) } else { crate::toon_bands::sub_triangle(&tri, cover, leaf) };
            if toon && !is_skinned {
                let fields: Vec<[f64; 3]> = mat
                    .layers
                    .iter()
                    .map(|l| {
                        [
                            layer_alpha(l, &corner_ctx(0, &tri)) as f64,
                            layer_alpha(l, &corner_ctx(1, &tri)) as f64,
                            layer_alpha(l, &corner_ctx(2, &tri)) as f64,
                        ]
                    })
                    .collect();
                for (piece, bands) in crate::toon_bands::band_pieces(&fields, &[0.5]) {
                    for corners in crate::toon_bands::fan(&piece) {
                        let (mut pt, pc) = crate::toon_bands::sub_triangle(&tri, cover, corners);
                        if bands.iter().any(|&b| b > 0) {
                            let mut c = base_lin;
                            for (li, &b) in bands.iter().enumerate() {
                                if b > 0 {
                                    c = layer_cols[li];
                                }
                            }
                            let vc = pt.vertex_colors.map_or([c, c, c], |old| {
                                let mut o = old;
                                for corner in &mut o {
                                    *corner = c;
                                }
                                o
                            });
                            pt.vertex_colors = Some(vc);
                        }
                        push(pt, pc, &mut new_tris, &mut new_mat, &mut new_cover);
                    }
                }
                continue;
            }
            let mut t = tri;
            let mut vcs = t.vertex_colors.unwrap_or([base_lin, base_lin, base_lin]);
            let mut touched = t.vertex_colors.is_some();
            for k in 0..3 {
                let ctx = corner_ctx(k, &tri);
                for (li, l) in mat.layers.iter().enumerate() {
                    let a = layer_alpha(l, &ctx);
                    if toon {
                        if a >= 0.5 {
                            vcs[k] = layer_cols[li];
                            touched = true;
                        }
                    } else if a > 1e-4 {
                        for ch in 0..3 {
                            vcs[k][ch] += (layer_cols[li][ch] - vcs[k][ch]) * a;
                        }
                        touched = true;
                    }
                }
            }
            if touched {
                t.vertex_colors = Some(vcs);
            }
            push(t, cover, &mut new_tris, &mut new_mat, &mut new_cover);
            }
        }
        pm.triangles = new_tris;
        if has_tri_mat {
            pm.tri_material = new_mat;
        }
        if has_cover {
            pm.tri_cover_blend = new_cover;
        }
    }
}

/// Apply a layered material to a part, resolving `mw.mask.region(...)` against its faces: each
/// face gets the material with every region replaced by 1 (inside) or 0, through the edit mesh.
pub fn apply_material_with_regions(
    part: &crate::scene::Part,
    mat: MaterialSpec,
) -> Result<crate::scene::Part, String> {
    let mut regions: Vec<&Selection> = Vec::new();
    for l in &mat.layers {
        l.mask.collect_regions(&mut regions);
    }
    if regions.is_empty() {
        return Ok(part.apply_material(mat));
    }
    if regions.len() > 6 {
        return Err(format!(
            "layers: {} different regions in one material; use at most 6 (combine selections with | first)",
            regions.len()
        ));
    }
    let label = part.name.clone().unwrap_or_else(|| "part".to_string());
    let mut em = crate::edit::EditMesh::from_part(part)?;
    let mut sets: Vec<std::collections::BTreeSet<usize>> = Vec::new();
    for sel in &regions {
        let faces = em.resolve_faces(sel, "mask.region", &label)?;
        sets.push(faces.into_iter().collect());
    }
    let mut variant_idx: std::collections::BTreeMap<u32, usize> = std::collections::BTreeMap::new();
    em.materials.clear();
    for fi in 0..em.faces.len() {
        let mut bits = 0u32;
        for (ri, s) in sets.iter().enumerate() {
            if s.contains(&fi) {
                bits |= 1 << ri;
            }
        }
        let idx = match variant_idx.get(&bits) {
            Some(&i) => i,
            None => {
                let mut m = mat.clone();
                for l in m.layers.iter_mut() {
                    let inside = |s: &Selection| {
                        regions.iter().position(|r| *r == s).is_some_and(|ri| bits & (1 << ri) != 0)
                    };
                    l.mask = l.mask.resolve_regions(&inside);
                }
                let i = em.intern_material(&m);
                variant_idx.insert(bits, i);
                i
            }
        };
        em.faces[fi].material_idx = Some(idx);
    }
    let mut out = em.into_part(part, "material")?;
    out.transform = part.transform;
    out.joint = part.joint.clone();
    Ok(out)
}

/// How the old coatings, wear, grime and deposits read as layers (`NOTES.md` has the table).
pub const LEGACY_AS_LAYERS: &str = "paint wear = layers(base, [layer(paint, mask=edges(0.011) * noise(0.05)).invert()]); \
rust = layer(rust, mask=(cavity() + height(0.0, 0.3).invert()) * noise(0.1)); \
grime = layer(dirt, mask=max(cavity(), height(0, 0.25).invert(), facing('up') * cavity()) * noise(0.18))";
