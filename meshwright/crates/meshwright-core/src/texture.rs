use std::collections::HashMap;
use std::f64::consts::PI;
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::decal::SimpleColorAtlas;
use crate::math::{linear_to_srgb, srgb_u8_to_linear, Color};
use crate::scene::SceneMesh;

/// Base texture resolution: 256 px/m over a 2.0 m world repeat = 512 x 512 px.
pub const TEXTURE_SIZE: u32 = 512;
/// World repeat distance in metres at `scale = 1.0`.
pub const BASE_REPEAT_M: f64 = 2.0;
/// Target texel density in pixels per metre.
pub const TEXELS_PER_METRE: f64 = 256.0;
/// Default JPEG quality for opaque procedural colour textures.
pub const TEXTURE_JPEG_QUALITY: u8 = 85;

/// Choose a horizontal texture repeat distance `<= 2.0 m` that divides `tile_len` cleanly,
/// keeping the tile pattern seamless when the script did not force an explicit `scale`.
pub fn auto_tile_repeat(tile_len: f64) -> f64 {
    if !tile_len.is_finite() || tile_len <= 1e-6 {
        return BASE_REPEAT_M;
    }
    let r2 = tile_len / BASE_REPEAT_M;
    if r2 >= 1.0 - 1e-4 && (r2 - r2.round()).abs() <= 1e-3 {
        return BASE_REPEAT_M;
    }
    let k = (tile_len / BASE_REPEAT_M).ceil().max(1.0);
    tile_len / k
}

fn round_tex_dim(raw: f64) -> u32 {
    let px = (raw.round() as i32).clamp(64, TEXTURE_SIZE as i32);
    (((px + 4) / 8) * 8).clamp(64, TEXTURE_SIZE as i32) as u32
}

#[inline]
fn scaled_period(base: u32, freq_scale: f64) -> u32 {
    ((base as f64) * freq_scale).round().max(1.0) as u32
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextureKind {
    Stone,
    RoughStone,
    Plaster,
    Wood,
    /// Internal end-grain ring variant automatically used on end faces of `wood` shapes.
    WoodEnd,
    Metal,
    Cloth,
    Leather,
    Dirt,
}

impl TextureKind {
    pub const USER_KINDS: [Self; 8] = [
        Self::Stone,
        Self::RoughStone,
        Self::Plaster,
        Self::Wood,
        Self::Metal,
        Self::Cloth,
        Self::Leather,
        Self::Dirt,
    ];

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "stone" => Ok(Self::Stone),
            "rough_stone" => Ok(Self::RoughStone),
            "plaster" => Ok(Self::Plaster),
            "wood" => Ok(Self::Wood),
            "metal" => Ok(Self::Metal),
            "cloth" => Ok(Self::Cloth),
            "leather" => Ok(Self::Leather),
            "dirt" => Ok(Self::Dirt),
            _ => Err(format!(
                "kind: unknown texture kind {raw:?}; valid kinds are 'stone', 'rough_stone', 'plaster', 'wood', 'metal', 'cloth', 'leather', 'dirt'"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stone => "stone",
            Self::RoughStone => "rough_stone",
            Self::Plaster => "plaster",
            Self::Wood => "wood",
            Self::WoodEnd => "wood_end",
            Self::Metal => "metal",
            Self::Cloth => "cloth",
            Self::Leather => "leather",
            Self::Dirt => "dirt",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Stone => "stone: mottled stone with fine pits (accent: lichen patches)",
            Self::RoughStone => {
                "rough_stone: coarse blotches and cracks (accent: lichen or mineral patches)"
            }
            Self::Plaster => "plaster: soft blotches and fine speckle (accent: damp or age stains)",
            Self::Wood => {
                "wood: directional wood grain along longest axis with end-grain rings (accent: mineral streaks)"
            }
            Self::WoodEnd => "wood_end: concentric end-grain growth rings",
            Self::Metal => "metal: fine brushed streaks and subtle dents (accent: rust patches)",
            Self::Cloth => "cloth: woven warp-and-weft fabric threads (accent: dye patches)",
            Self::Leather => "leather: pebbled organic hide grain (accent: worn patina patches)",
            Self::Dirt => "dirt: granular soil with flecks and pebbles (accent: moss or clay patches)",
        }
    }
}

/// One-line descriptions of every curated procedural texture kind (`mw.textures()`).
pub fn texture_catalog() -> Vec<String> {
    TextureKind::USER_KINDS
        .iter()
        .map(|k| k.description().to_string())
        .collect()
}

/// Ground-hugging grime layer baked into a shape's texture.
#[derive(Debug, Clone, PartialEq)]
pub struct GrimeSpec {
    pub color: Color,
    pub below: f64,
    pub fade: f64,
    pub amount: f64,
    pub seed: i64,
    /// Vertical world height span mapped into `[0, 1]` texture V (multiple of `repeat_m`).
    pub v_repeat_m: f64,
    /// Original max world Y covered by this grime layer (so `v_repeat_m` can be recomputed on tiled assets).
    pub max_y: f64,
}

/// Vertical weathering streaks baked into a shape's texture below horizontal ledges/joints.
#[derive(Debug, Clone, PartialEq)]
pub struct StreaksSpec {
    pub color: Color,
    pub amount: f64,
    pub seed: i64,
    /// Vertical world height span mapped into `[0, 1]` texture V.
    pub v_repeat_m: f64,
    /// Original max world Y covered by this streaks layer.
    pub max_y: f64,
    /// World Y coordinates of horizontal ledges/joints from which streaks run downward.
    pub ledge_ys: Vec<f64>,
}

/// Texture configuration attached to a Part or triangle group.
#[derive(Debug, Clone, PartialEq)]
pub struct TextureSpec {
    pub kind: TextureKind,
    pub color: Color,
    pub scale: f64,
    /// True when the script explicitly supplied `scale=...`; false allows `tile=` to auto-fit `base_repeat_m`.
    pub scale_explicit: bool,
    /// Base world repeat distance in metres at `scale = 1.0` (defaults to `2.0`, auto-adjusted on tiled assets).
    pub base_repeat_m: f64,
    pub strength: f64,
    pub accent: Option<Color>,
    pub seed: i64,
    pub grime: Option<GrimeSpec>,
    pub streaks: Option<StreaksSpec>,
}

impl TextureSpec {
    /// Horizontal world repeat distance in metres (`base_repeat_m * scale`).
    #[inline]
    pub fn repeat_m(&self) -> f64 {
        self.base_repeat_m * self.scale
    }

    /// Baked pixel dimensions preserving `256 px/m` texel density for `base_repeat_m`.
    #[inline]
    pub fn texture_dimensions(&self) -> (u32, u32) {
        let w = round_tex_dim(self.base_repeat_m * TEXELS_PER_METRE);
        let h = if self.has_height_layers() {
            let v_base = self.base_repeat_m * (self.v_repeat_m() / self.repeat_m().max(1e-6));
            round_tex_dim(v_base * TEXELS_PER_METRE)
        } else {
            w
        };
        (w, h)
    }

    /// Vertical world repeat distance in metres (matches horizontal unless grime/streaks expand it).
    #[inline]
    pub fn v_repeat_m(&self) -> f64 {
        let mut vr = self.repeat_m();
        if let Some(ref g) = self.grime {
            vr = vr.max(g.v_repeat_m);
        }
        if let Some(ref s) = self.streaks {
            vr = vr.max(s.v_repeat_m);
        }
        vr
    }

    /// True when grime or streaks use absolute height mapping (adds a small bottom V margin to avoid wrap bleed).
    #[inline]
    pub fn has_height_layers(&self) -> bool {
        self.grime.is_some() || self.streaks.is_some()
    }

    /// Convert world-metre UV `[u_m, v_m]` into texture UV `[u_tex, v_tex]` for glTF and sampling.
    #[inline]
    pub fn map_uv(&self, uv_m: [f64; 2]) -> [f64; 2] {
        let u = uv_m[0] / self.repeat_m();
        let v = if self.has_height_layers() {
            // Shift by -0.02 so y=0 sits at fract(v)=0.98 inside the grimy band, avoiding wrap bleed with v=0.0.
            uv_m[1] / self.v_repeat_m() - 0.02
        } else {
            uv_m[1] / self.repeat_m()
        };
        [u, v]
    }

    /// Choose a vertical repeat span (multiple of `repeat_m`) that cleanly fits `max_y` without wraparound.
    pub fn choose_v_repeat(repeat_m: f64, max_y: f64) -> f64 {
        let needed = (max_y.max(0.0) + 0.15) / 0.94;
        if needed <= repeat_m {
            repeat_m
        } else {
            (needed / repeat_m).ceil() * repeat_m
        }
    }

    /// Stable deduplication key (excludes `scale` for plain textures so parts at different scales share one image).
    pub fn key(&self) -> TextureKey {
        let grime_key = self.grime.as_ref().map(|g| GrimeKey {
            color_hex: g.color.hex.clone(),
            below_q: quantize4(g.below),
            fade_q: quantize4(g.fade),
            amount_q: quantize4(g.amount),
            seed: g.seed,
            v_repeat_q: quantize4(self.v_repeat_m()),
        });
        let streaks_key = self.streaks.as_ref().map(|s| {
            let mut ledges: Vec<i32> = s.ledge_ys.iter().map(|&y| quantize4(y)).collect();
            ledges.sort_unstable();
            ledges.dedup();
            StreaksKey {
                color_hex: s.color.hex.clone(),
                amount_q: quantize4(s.amount),
                seed: s.seed,
                v_repeat_q: quantize4(self.v_repeat_m()),
                ledge_ys_q: ledges,
            }
        });
        TextureKey {
            kind: self.kind,
            color_hex: self.color.hex.clone(),
            accent_hex: self.accent.as_ref().map(|c| c.hex.clone()),
            strength_q: quantize4(self.strength),
            seed: self.seed,
            base_repeat_q: quantize4(self.base_repeat_m),
            grime: grime_key,
            streaks: streaks_key,
        }
    }

    /// Key for grouping shades that may share one baked texture via `baseColorFactor`.
    fn share_group_key(&self) -> TextureShareGroupKey {
        let k = self.key();
        TextureShareGroupKey {
            kind: k.kind,
            accent_hex: k.accent_hex,
            strength_q: k.strength_q,
            seed: k.seed,
            base_repeat_q: k.base_repeat_q,
            grime: k.grime,
            streaks: k.streaks,
        }
    }

    /// Human-readable material/texture name for reports and glTF.
    pub fn label(&self) -> String {
        let base_name = self.color.material_name();
        let mut s = format!("{}_{}", self.kind.as_str(), base_name);
        if let Some(ref acc) = self.accent {
            s.push('_');
            s.push_str(&acc.material_name());
        }
        if self.grime.is_some() {
            s.push_str("_grime");
        }
        if self.streaks.is_some() {
            s.push_str("_streaks");
        }
        s
    }
}

#[inline]
fn quantize4(v: f64) -> i32 {
    (v * 10_000.0).round() as i32
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GrimeKey {
    pub color_hex: String,
    pub below_q: i32,
    pub fade_q: i32,
    pub amount_q: i32,
    pub seed: i64,
    pub v_repeat_q: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StreaksKey {
    pub color_hex: String,
    pub amount_q: i32,
    pub seed: i64,
    pub v_repeat_q: i32,
    pub ledge_ys_q: Vec<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TextureKey {
    pub kind: TextureKind,
    pub color_hex: String,
    pub accent_hex: Option<String>,
    pub strength_q: i32,
    pub seed: i64,
    pub base_repeat_q: i32,
    pub grime: Option<GrimeKey>,
    pub streaks: Option<StreaksKey>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct TextureShareGroupKey {
    kind: TextureKind,
    accent_hex: Option<String>,
    strength_q: i32,
    seed: i64,
    base_repeat_q: i32,
    grime: Option<GrimeKey>,
    streaks: Option<StreaksKey>,
}

/// Binding from a `TextureSpec` to a shared baked texture plus its linear-RGB `baseColorFactor`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextureBinding {
    pub texture_idx: usize,
    pub factor: [f32; 3],
}

/// Summary report entry for one baked texture in `report.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextureReport {
    pub name: String,
    pub kind: String,
    pub width: u32,
    pub height: u32,
    pub bytes: usize,
}

/// A single linear-RGB mipmap level.
#[derive(Debug, Clone)]
pub struct MipLevel {
    pub width: usize,
    pub height: usize,
    pub linear: Vec<[f32; 3]>,
}

/// A baked, tileable procedural texture with its box-filtered mipmap pyramid and encoded image bytes.
#[derive(Debug, Clone)]
pub struct BakedTexture {
    pub name: String,
    pub kind: TextureKind,
    pub width: u32,
    pub height: u32,
    /// Packed sRGB RGB8 base level (row-major top-to-bottom).
    pub srgb: Vec<u8>,
    /// Linear-RGB mipmap pyramid from level 0 (`width x height`) down to `1 x 1`.
    pub mips: Vec<MipLevel>,
    /// Embedded image bytes ready for glTF 2.0 export (JPEG for opaque colour textures, PNG when alpha is needed).
    pub image_bytes: Vec<u8>,
    /// glTF 2.0 image MIME type (`"image/jpeg"` or `"image/png"`).
    pub mime_type: &'static str,
}

impl BakedTexture {
    /// Sample this texture with trilinear filtering (bilinear on adjacent mip levels, blended by `lod`).
    /// Safe against NaN/Inf inputs and wraps seamlessly via `WRAP_REPEAT`.
    #[inline]
    pub fn sample_trilinear(&self, u: f32, v: f32, lod: f32) -> [f32; 3] {
        if self.mips.is_empty() {
            return [1.0, 1.0, 1.0];
        }
        let u_safe = if u.is_finite() { u } else { 0.0 };
        let v_safe = if v.is_finite() { v } else { 0.0 };
        let max_level = self.mips.len() - 1;
        let lod_clamped = if lod.is_finite() {
            lod.clamp(0.0, max_level as f32)
        } else {
            0.0
        };
        let l0 = lod_clamped.floor() as usize;
        let l1 = (l0 + 1).min(max_level);
        let frac = lod_clamped - (l0 as f32);

        let c0 = sample_bilinear_level(&self.mips[l0], u_safe, v_safe);
        if frac < 1e-4 || l0 == l1 {
            return c0;
        }
        let c1 = sample_bilinear_level(&self.mips[l1], u_safe, v_safe);
        [
            c0[0] + (c1[0] - c0[0]) * frac,
            c0[1] + (c1[1] - c0[1]) * frac,
            c0[2] + (c1[2] - c0[2]) * frac,
        ]
    }
}

#[inline]
fn sample_bilinear_level(level: &MipLevel, u: f32, v: f32) -> [f32; 3] {
    let w = level.width;
    let h = level.height;
    if w == 1 && h == 1 {
        return level.linear[0];
    }
    let wf = w as f32;
    let hf = h as f32;
    let fx = u.rem_euclid(1.0) * wf - 0.5;
    let fy = v.rem_euclid(1.0) * hf - 0.5;
    let ix0 = fx.floor() as i32;
    let iy0 = fy.floor() as i32;
    let tx = fx - (ix0 as f32);
    let ty = fy - (iy0 as f32);

    let x0 = ix0.rem_euclid(w as i32) as usize;
    let y0 = iy0.rem_euclid(h as i32) as usize;
    let x1 = (x0 + 1) % w;
    let y1 = (y0 + 1) % h;

    let r0 = y0 * w;
    let r1 = y1 * w;
    let c00 = level.linear[r0 + x0];
    let c10 = level.linear[r0 + x1];
    let c01 = level.linear[r1 + x0];
    let c11 = level.linear[r1 + x1];

    let wx0 = 1.0 - tx;
    let wy0 = 1.0 - ty;
    let w00 = wx0 * wy0;
    let w10 = tx * wy0;
    let w01 = wx0 * ty;
    let w11 = tx * ty;

    [
        c00[0] * w00 + c10[0] * w10 + c01[0] * w01 + c11[0] * w11,
        c00[1] * w00 + c10[1] * w10 + c01[1] * w01 + c11[1] * w11,
        c00[2] * w00 + c10[2] * w10 + c01[2] * w01 + c11[2] * w11,
    ]
}

/// Deduplicated per-build collection of baked textures, sharing shades via `baseColorFactor`.
#[derive(Debug, Clone, Default)]
pub struct TextureAtlas {
    pub textures: Vec<BakedTexture>,
    pub key_to_binding: HashMap<TextureKey, TextureBinding>,
    /// Optional per-asset baked colour atlas for flat-style decals (`None` when no decals exist).
    pub simple_atlas: Option<SimpleColorAtlas>,
}

/// Compute per-channel linear RGB factor `target / host` if every channel is in `[0.0, 1.0]`.
/// Returns `None` if any channel would exceed 1.0 (requires baking a separate texture).
pub fn compute_shade_factor(target: &Color, host: &Color) -> Option<[f32; 3]> {
    if target.hex == host.hex {
        return Some([1.0, 1.0, 1.0]);
    }
    let t = target.to_linear_rgb();
    let h = host.to_linear_rgb();
    let mut f = [0.0_f32; 3];
    for ch in 0..3 {
        if t[ch] <= 1e-6 {
            f[ch] = 0.0;
        } else if h[ch] <= 1e-6 {
            return None;
        } else {
            let ratio = t[ch] / h[ch];
            if ratio > 1.0 + 1e-4 {
                return None;
            }
            f[ch] = ratio.clamp(0.0, 1.0);
        }
    }
    Some(f)
}

#[inline]
fn linear_luminance(c: &Color) -> f32 {
    let lin = c.to_linear_rgb();
    0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2]
}

impl TextureAtlas {
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.textures.is_empty() && self.simple_atlas.is_none()
    }

    /// Look up the baked texture binding (index + linear `baseColorFactor`) for a `TextureSpec`.
    #[inline]
    pub fn binding_of(&self, spec: &TextureSpec) -> Option<TextureBinding> {
        self.key_to_binding.get(&spec.key()).copied()
    }

    /// Look up the baked texture and linear `baseColorFactor` for a `TextureSpec`.
    #[inline]
    pub fn get_with_factor(&self, spec: &TextureSpec) -> Option<(&BakedTexture, [f32; 3])> {
        self.key_to_binding
            .get(&spec.key())
            .and_then(|b| self.textures.get(b.texture_idx).map(|t| (t, b.factor)))
    }

    /// Look up the baked texture for a `TextureSpec`.
    #[inline]
    pub fn get(&self, spec: &TextureSpec) -> Option<&BakedTexture> {
        self.key_to_binding
            .get(&spec.key())
            .and_then(|b| self.textures.get(b.texture_idx))
    }

    /// Look up the baked texture index for a `TextureSpec`.
    #[inline]
    pub fn index_of(&self, spec: &TextureSpec) -> Option<usize> {
        self.key_to_binding.get(&spec.key()).map(|b| b.texture_idx)
    }

    /// Total embedded image bytes across all baked textures in this atlas.
    pub fn total_bytes(&self) -> usize {
        let base: usize = self.textures.iter().map(|t| t.image_bytes.len()).sum();
        base + self
            .simple_atlas
            .as_ref()
            .map_or(0, |sa| sa.base_color_jpeg.len())
    }

    /// Build `report["textures"]` entries.
    pub fn reports(&self) -> Vec<TextureReport> {
        let mut out: Vec<TextureReport> = self
            .textures
            .iter()
            .map(|t| TextureReport {
                name: t.name.clone(),
                kind: t.kind.as_str().to_string(),
                width: t.width,
                height: t.height,
                bytes: t.image_bytes.len(),
            })
            .collect();
        if let Some(ref sa) = self.simple_atlas {
            out.push(TextureReport {
                name: "decal_atlas".to_string(),
                kind: "decal".to_string(),
                width: sa.size,
                height: sa.size,
                bytes: sa.base_color_jpeg.len(),
            });
        }
        out
    }

    /// Collect all unique textures across one or more `SceneMesh`es, share shades of the same
    /// `(kind, accent, strength, seed, ...)` via `baseColorFactor`, and bake hosts in parallel.
    pub fn bake_for_scenes(scenes: &[&SceneMesh]) -> Result<(Self, f64), String> {
        let t0 = Instant::now();
        let mut unique_specs: Vec<(TextureKey, TextureSpec)> = Vec::new();
        let mut seen_keys: HashMap<TextureKey, usize> = HashMap::new();

        for scene in scenes {
            for mesh in &scene.meshes {
                for spec in &mesh.textures {
                    let key = spec.key();
                    if !seen_keys.contains_key(&key) {
                        let idx = unique_specs.len();
                        seen_keys.insert(key.clone(), idx);
                        unique_specs.push((key, spec.clone()));
                    }
                }
            }
        }

        if unique_specs.is_empty() {
            return Ok((Self::empty(), 0.0));
        }

        // Group unique specs by `(kind, accent, strength, seed, base_repeat, grime, streaks)`
        // preserving deterministic encounter order.
        let mut group_order: Vec<TextureShareGroupKey> = Vec::new();
        let mut group_members: HashMap<TextureShareGroupKey, Vec<usize>> = HashMap::new();
        for (idx, (_, spec)) in unique_specs.iter().enumerate() {
            let gk = spec.share_group_key();
            if !group_members.contains_key(&gk) {
                group_order.push(gk.clone());
            }
            group_members.entry(gk).or_default().push(idx);
        }

        // Within each share group, sort members brightest-first so the brightest shade becomes
        // the baked host texture and darker shades bind to it via per-channel linear factors <= 1.
        let mut host_specs: Vec<TextureSpec> = Vec::new();
        let mut key_to_binding: HashMap<TextureKey, TextureBinding> =
            HashMap::with_capacity(unique_specs.len());

        for gk in group_order {
            let mut members = group_members.remove(&gk).unwrap_or_default();
            members.sort_by(|&a, &b| {
                let la = linear_luminance(&unique_specs[a].1.color);
                let lb = linear_luminance(&unique_specs[b].1.color);
                lb.total_cmp(&la).then_with(|| a.cmp(&b))
            });

            let mut group_hosts: Vec<(usize, &Color)> = Vec::new();
            for member_idx in members {
                let (ref key, ref spec) = unique_specs[member_idx];
                // Pick the tightest covering host (highest min channel factor <= 1.0)
                let mut best: Option<(usize, [f32; 3], f32)> = None;
                for &(host_slot, host_col) in &group_hosts {
                    if let Some(factor) = compute_shade_factor(&spec.color, host_col) {
                        let min_ch = factor[0].min(factor[1]).min(factor[2]);
                        if best.is_none_or(|(_, _, prev_min)| min_ch > prev_min) {
                            best = Some((host_slot, factor, min_ch));
                        }
                    }
                }
                if let Some((host_slot, factor, _)) = best {
                    key_to_binding.insert(
                        key.clone(),
                        TextureBinding {
                            texture_idx: host_slot,
                            factor,
                        },
                    );
                } else {
                    let host_slot = host_specs.len();
                    host_specs.push(spec.clone());
                    group_hosts.push((host_slot, &spec.color));
                    key_to_binding.insert(
                        key.clone(),
                        TextureBinding {
                            texture_idx: host_slot,
                            factor: [1.0, 1.0, 1.0],
                        },
                    );
                }
            }
        }

        let baked: Result<Vec<BakedTexture>, String> = if host_specs.len() == 1 {
            bake_texture(&host_specs[0]).map(|t| vec![t])
        } else {
            // Cap concurrency to 4 worker threads to stay well within RLIMIT_AS virtual memory limits
            // even when an asset declares dozens of distinct textures.
            let n_workers = std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(4)
                .clamp(1, 4)
                .min(host_specs.len());
            let chunk_size = host_specs.len().div_ceil(n_workers);
            std::thread::scope(|s| {
                let handles: Vec<_> = host_specs
                    .chunks(chunk_size)
                    .map(|chunk| {
                        s.spawn(move || {
                            chunk
                                .iter()
                                .map(bake_texture)
                                .collect::<Result<Vec<_>, _>>()
                        })
                    })
                    .collect();
                let mut out = Vec::with_capacity(host_specs.len());
                for h in handles {
                    out.extend(h.join().unwrap()?);
                }
                Ok(out)
            })
        };

        let textures = baked?;
        let bake_ms = t0.elapsed().as_secs_f64() * 1000.0;
        Ok((
            Self {
                textures,
                key_to_binding,
                simple_atlas: None,
            },
            bake_ms,
        ))
    }

    /// Convenience wrapper to bake textures for a single `SceneMesh`.
    pub fn bake_for_scene(scene: &SceneMesh) -> Result<(Self, f64), String> {
        Self::bake_for_scenes(&[scene])
    }
}

/// Bake one tileable procedural texture (256 px/m for `base_repeat_m`), its box-filtered mipmap
/// pyramid, and embedded JPEG bytes (quality 85).
pub fn bake_texture(spec: &TextureSpec) -> Result<BakedTexture, String> {
    let (tex_w, tex_h) = spec.texture_dimensions();
    let w = tex_w as usize;
    let h = tex_h as usize;
    let n = w * h;

    // Scale periodic noise frequencies proportionally to base_repeat_m / 2.0 so physical feature sizes
    // stay consistent when a tiled asset uses a shorter repeat (e.g. 1.0 m -> 256x256).
    let fu = spec.base_repeat_m / BASE_REPEAT_M;
    let fv = if spec.has_height_layers() {
        (spec.v_repeat_m() / spec.repeat_m().max(1e-6)) * fu
    } else {
        fu
    };
    let su = |p: u32| scaled_period(p, fu);
    let sv = |p: u32| scaled_period(p, fv);

    let base_srgb = [
        spec.color.r as f32 / 255.0,
        spec.color.g as f32 / 255.0,
        spec.color.b as f32 / 255.0,
    ];
    let accent_srgb = spec
        .accent
        .as_ref()
        .map(|c| [c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0]);

    let seed = mix64((spec.seed as u64) ^ ((spec.kind as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)));
    let strength = (spec.strength as f32).max(0.0);

    let mut delta_lum = vec![0.0_f32; n];
    let mut delta_warm = vec![0.0_f32; n];
    let mut accent_mask = if accent_srgb.is_some() {
        vec![0.0_f32; n]
    } else {
        Vec::new()
    };

    let inv_w = 1.0 / (w as f64);
    let inv_h = 1.0 / (h as f64);

    match spec.kind {
        TextureKind::Stone => {
            for y in 0..h {
                let v = (y as f64) * inv_h;
                let row = y * w;
                for x in 0..w {
                    let u = (x as f64) * inv_w;
                    let n1 = periodic_noise(u, v, su(4), sv(4), seed);
                    let n2 = periodic_noise(u, v, su(8), sv(8), seed.wrapping_add(11));
                    let n3 = periodic_noise(u, v, su(16), sv(16), seed.wrapping_add(23));
                    let n4 = periodic_noise(u, v, su(32), sv(32), seed.wrapping_add(37));
                    let mottle = 0.45 * n1 + 0.30 * n2 + 0.16 * n3 + 0.09 * n4;

                    // Fine stone pits: sharp dark dimples where high-freq noise dips low
                    let p_raw = periodic_noise(u, v, su(64), sv(64), seed.wrapping_add(53));
                    let pit = if p_raw < -0.58 {
                        (p_raw + 0.58) * 0.55
                    } else {
                        0.0
                    };
                    let grain = periodic_noise(u, v, su(48), sv(48), seed.wrapping_add(71)) * 0.04;
                    delta_lum[row + x] = (mottle * 0.16 + pit + grain) as f32;
                    delta_warm[row + x] = (n2 * 0.025 - n3 * 0.015) as f32;

                    if !accent_mask.is_empty() {
                        let a_n = 0.55 * periodic_noise(u, v, su(6), sv(6), seed.wrapping_add(97))
                            + 0.30 * periodic_noise(u, v, su(14), sv(14), seed.wrapping_add(109))
                            + 0.15 * periodic_noise(u, v, su(28), sv(28), seed.wrapping_add(127));
                        accent_mask[row + x] = smoothstep_f32(0.28, 0.58, a_n as f32) * 0.85;
                    }
                }
            }
        }
        TextureKind::RoughStone => {
            for y in 0..h {
                let v = (y as f64) * inv_h;
                let row = y * w;
                for x in 0..w {
                    let u = (x as f64) * inv_w;
                    let n1 = periodic_noise(u, v, su(4), sv(4), seed);
                    let n2 = periodic_noise(u, v, su(8), sv(8), seed.wrapping_add(13));
                    let n3 = periodic_noise(u, v, su(20), sv(20), seed.wrapping_add(29));
                    let n4 = periodic_noise(u, v, su(48), sv(48), seed.wrapping_add(47));
                    let blotch = 0.48 * n1 + 0.30 * n2 + 0.14 * n3 + 0.08 * n4;

                    // Cracks via periodic Voronoi cell edge distance (f2 - f1 near 0)
                    let warp_u = u + (0.018 / fu.max(0.25)) * n2;
                    let warp_v = v + (0.018 / fv.max(0.25)) * periodic_noise(u, v, su(8), sv(8), seed.wrapping_add(61));
                    let (_f1, edge_d, cell_h) = periodic_voronoi(warp_u, warp_v, su(6), sv(6), seed.wrapping_add(83));
                    let crack = if edge_d < 0.055 {
                        -((1.0 - edge_d / 0.055).powi(2)) * 0.28
                    } else {
                        0.0
                    };

                    delta_lum[row + x] = (blotch * 0.22 + (cell_h - 0.5) * 0.07 + crack) as f32;
                    delta_warm[row + x] = (n1 * 0.03 - n3 * 0.02) as f32;

                    if !accent_mask.is_empty() {
                        let a_n = 0.55 * periodic_noise(u, v, su(5), sv(5), seed.wrapping_add(131))
                            + 0.30 * periodic_noise(u, v, su(12), sv(12), seed.wrapping_add(149))
                            + 0.15 * periodic_noise(u, v, su(24), sv(24), seed.wrapping_add(167));
                        accent_mask[row + x] = smoothstep_f32(0.22, 0.56, a_n as f32) * 0.88;
                    }
                }
            }
        }
        TextureKind::Plaster => {
            for y in 0..h {
                let v = (y as f64) * inv_h;
                let row = y * w;
                for x in 0..w {
                    let u = (x as f64) * inv_w;
                    let n1 = periodic_noise(u, v, su(2), sv(2), seed);
                    let n2 = periodic_noise(u, v, su(5), sv(5), seed.wrapping_add(17));
                    let n3 = periodic_noise(u, v, su(12), sv(12), seed.wrapping_add(31));
                    let trowel = periodic_noise(u, v, su(6), sv(14), seed.wrapping_add(43));
                    let speckle = periodic_noise(u, v, su(64), sv(64), seed.wrapping_add(59));
                    let val = 0.42 * n1 + 0.28 * n2 + 0.14 * n3 + 0.10 * trowel;
                    delta_lum[row + x] = (val * 0.11 + speckle * 0.032) as f32;
                    delta_warm[row + x] = (n1 * 0.02 + n2 * 0.012) as f32;

                    if !accent_mask.is_empty() {
                        let a_n = 0.60 * periodic_noise(u, v, su(3), sv(3), seed.wrapping_add(101))
                            + 0.28 * periodic_noise(u, v, su(8), sv(8), seed.wrapping_add(113))
                            + 0.12 * periodic_noise(u, v, su(18), sv(18), seed.wrapping_add(137));
                        accent_mask[row + x] = smoothstep_f32(0.18, 0.58, a_n as f32) * 0.72;
                    }
                }
            }
        }
        TextureKind::Wood => {
            // Directional grain running horizontally along +u, with organic wavy growth lines & fine fibres
            let ring_cycles = (18.0 * fv).round().max(2.0);
            for y in 0..h {
                let v = (y as f64) * inv_h;
                let row = y * w;
                for x in 0..w {
                    let u = (x as f64) * inv_w;
                    let warp = periodic_noise(u, v, su(3), sv(8), seed) * 0.18
                        + periodic_noise(u, v, su(6), sv(16), seed.wrapping_add(19)) * 0.07;
                    let ring_phase = (v * ring_cycles + warp * 4.5) * 2.0 * PI;
                    let rings = ring_phase.sin() * 0.55 + (ring_phase * 2.0).sin() * 0.20;
                    let fibres = periodic_noise(u, v, su(4), sv(64), seed.wrapping_add(37)) * 0.35
                        + periodic_noise(u, v, su(8), sv(48), seed.wrapping_add(53)) * 0.20;
                    let broad = periodic_noise(u, v, su(2), sv(6), seed.wrapping_add(73)) * 0.25;
                    delta_lum[row + x] = ((rings * 0.09 + fibres * 0.08 + broad * 0.06)) as f32;
                    delta_warm[row + x] = (rings * 0.022 + broad * 0.012) as f32;

                    if !accent_mask.is_empty() {
                        let a_n = 0.65 * periodic_noise(u, v, su(3), sv(18), seed.wrapping_add(103))
                            + 0.35 * periodic_noise(u, v, su(6), sv(36), seed.wrapping_add(117));
                        accent_mask[row + x] = smoothstep_f32(0.32, 0.64, a_n as f32) * 0.65;
                    }
                }
            }
        }
        TextureKind::WoodEnd => {
            // Tileable concentric growth rings for wood end faces (periodic log ring centres per tile)
            let cells_u = (2.0 * fu).round().max(1.0);
            let cells_v = (2.0 * fv).round().max(1.0);
            for y in 0..h {
                let v = (y as f64) * inv_h;
                let row = y * w;
                for x in 0..w {
                    let u = (x as f64) * inv_w;
                    let du = (u * cells_u).fract() - 0.5;
                    let dv = (v * cells_v).fract() - 0.5;
                    let r = (du * du + dv * dv).sqrt();
                    let wobble = periodic_noise(u, v, su(6), sv(6), seed.wrapping_add(29)) * 0.04;
                    let ring = ((r + wobble) * 24.0 * 2.0 * PI).sin();
                    let edge_fade = (1.0 - smoothstep_f64(0.36, 0.50, du.abs().max(dv.abs()))).max(0.25);
                    let grain = periodic_noise(u, v, su(24), sv(24), seed.wrapping_add(61)) * 0.05;
                    delta_lum[row + x] = (ring * 0.11 * edge_fade + grain) as f32;
                    delta_warm[row + x] = (ring * 0.02 * edge_fade) as f32;

                    if !accent_mask.is_empty() {
                        let a_n = periodic_noise(u, v, su(6), sv(6), seed.wrapping_add(107));
                        accent_mask[row + x] = smoothstep_f32(0.30, 0.62, a_n as f32) * 0.55;
                    }
                }
            }
        }
        TextureKind::Metal => {
            // Fine brushed streaks along +u plus subtle scattered circular dents
            for y in 0..h {
                let v = (y as f64) * inv_h;
                let row = y * w;
                for x in 0..w {
                    let u = (x as f64) * inv_w;
                    let brush1 = periodic_noise(u, v, su(3), sv(64), seed);
                    let brush2 = periodic_noise(u, v, su(6), sv(48), seed.wrapping_add(17));
                    let sheen = periodic_noise(u, v, su(4), sv(4), seed.wrapping_add(31));

                    // Subtle hammered dents via periodic Voronoi centres
                    let (f1, _edge, cell_h) = periodic_voronoi(u, v, su(10), sv(10), seed.wrapping_add(53));
                    let dent = if cell_h > 0.62 && f1 < 0.24 {
                        let t = 1.0 - f1 / 0.24;
                        -(t * t) * 0.12
                    } else {
                        0.0
                    };
                    delta_lum[row + x] =
                        (brush1 * 0.065 + brush2 * 0.045 + sheen * 0.05 + dent) as f32;
                    delta_warm[row + x] = (-sheen * 0.012) as f32;

                    if !accent_mask.is_empty() {
                        let a_n = 0.50 * periodic_noise(u, v, su(5), sv(5), seed.wrapping_add(109))
                            + 0.30 * periodic_noise(u, v, su(14), sv(14), seed.wrapping_add(127))
                            + 0.20 * periodic_noise(u, v, su(32), sv(32), seed.wrapping_add(149));
                        accent_mask[row + x] = smoothstep_f32(0.24, 0.54, a_n as f32) * 0.90;
                    }
                }
            }
        }
        TextureKind::Cloth => {
            // Smooth periodic woven warp-and-weft pattern (C-infinity seamless across tile edges)
            let threads_u = ((48.0 * fu).round().max(4.0) as i32 / 2 * 2).max(4) as f64;
            let threads_v = ((48.0 * fv).round().max(4.0) as i32 / 2 * 2).max(4) as f64;
            for y in 0..h {
                let v = (y as f64) * inv_h;
                let row = y * w;
                let v_wave = (v * threads_v * 2.0 * PI).cos();
                let v_alt = (v * threads_v * PI).cos();
                for x in 0..w {
                    let u = (x as f64) * inv_w;
                    let u_wave = (u * threads_u * 2.0 * PI).cos();
                    let u_alt = (u * threads_u * PI).cos();
                    let over = (u_alt * v_alt).clamp(-1.0, 1.0);
                    let thread = (u_wave * 0.45 + v_wave * 0.45) * 0.45 + over * 0.55;
                    let mottle = periodic_noise(u, v, su(6), sv(6), seed) * 0.055
                        + periodic_noise(u, v, su(16), sv(16), seed.wrapping_add(23)) * 0.025;
                    delta_lum[row + x] = (thread * 0.085 + mottle) as f32;
                    delta_warm[row + x] = (thread * 0.01) as f32;

                    if !accent_mask.is_empty() {
                        let a_n = 0.60 * periodic_noise(u, v, su(4), sv(4), seed.wrapping_add(97))
                            + 0.40 * periodic_noise(u, v, su(12), sv(12), seed.wrapping_add(113));
                        accent_mask[row + x] = smoothstep_f32(0.26, 0.60, a_n as f32) * 0.70;
                    }
                }
            }
        }
        TextureKind::Leather => {
            // Pebbled organic cellular hide grain with dark creases and gentle patina
            for y in 0..h {
                let v = (y as f64) * inv_h;
                let row = y * w;
                for x in 0..w {
                    let u = (x as f64) * inv_w;
                    let (f1, edge_d, cell_h) = periodic_voronoi(u, v, su(28), sv(28), seed);
                    let pebble = (1.0 - (f1 * 1.6).min(1.0)).powf(0.75) * 0.12;
                    let crease = if edge_d < 0.14 {
                        -((1.0 - edge_d / 0.14).powi(2)) * 0.14
                    } else {
                        0.0
                    };
                    let patina = periodic_noise(u, v, su(4), sv(4), seed.wrapping_add(41)) * 0.07
                        + periodic_noise(u, v, su(10), sv(10), seed.wrapping_add(67)) * 0.04;
                    delta_lum[row + x] =
                        (pebble + crease + (cell_h - 0.5) * 0.05 + patina) as f32;
                    delta_warm[row + x] = (patina * 0.25) as f32;

                    if !accent_mask.is_empty() {
                        let a_n = 0.60 * periodic_noise(u, v, su(4), sv(4), seed.wrapping_add(103))
                            + 0.40 * periodic_noise(u, v, su(10), sv(10), seed.wrapping_add(121));
                        accent_mask[row + x] = smoothstep_f32(0.24, 0.58, a_n as f32) * 0.75;
                    }
                }
            }
        }
        TextureKind::Dirt => {
            // Multi-scale granular soil with dark organic flecks and light mineral specks
            for y in 0..h {
                let v = (y as f64) * inv_h;
                let row = y * w;
                for x in 0..w {
                    let u = (x as f64) * inv_w;
                    let n1 = periodic_noise(u, v, su(5), sv(5), seed);
                    let n2 = periodic_noise(u, v, su(14), sv(14), seed.wrapping_add(19));
                    let n3 = periodic_noise(u, v, su(32), sv(32), seed.wrapping_add(37));
                    let n4 = periodic_noise(u, v, su(64), sv(64), seed.wrapping_add(59));
                    let soil = 0.36 * n1 + 0.28 * n2 + 0.20 * n3 + 0.16 * n4;
                    let fleck = if n4 > 0.64 {
                        (n4 - 0.64) * 0.35
                    } else if n4 < -0.64 {
                        (n4 + 0.64) * 0.35
                    } else {
                        0.0
                    };
                    delta_lum[row + x] = (soil * 0.18 + fleck) as f32;
                    delta_warm[row + x] = (n1 * 0.025 + n3 * 0.015) as f32;

                    if !accent_mask.is_empty() {
                        let a_n = 0.55 * periodic_noise(u, v, su(5), sv(5), seed.wrapping_add(101))
                            + 0.30 * periodic_noise(u, v, su(14), sv(14), seed.wrapping_add(127))
                            + 0.15 * periodic_noise(u, v, su(28), sv(28), seed.wrapping_add(151));
                        accent_mask[row + x] = smoothstep_f32(0.22, 0.56, a_n as f32) * 0.85;
                    }
                }
            }
        }
    }

    // Subtract exact mean from modulation fields so the average colour matches `spec.color`.
    let mean_lum: f32 = (delta_lum.iter().map(|&v| v as f64).sum::<f64>() / (n as f64)) as f32;
    let mean_warm: f32 = (delta_warm.iter().map(|&v| v as f64).sum::<f64>() / (n as f64)) as f32;

    let mut srgb_f = vec![[0.0_f32; 3]; n];
    for i in 0..n {
        let dl = (delta_lum[i] - mean_lum) * strength;
        let dw = (delta_warm[i] - mean_warm) * strength;
        let mut r = (base_srgb[0] + dl + dw).clamp(0.0, 1.0);
        let mut g = (base_srgb[1] + dl).clamp(0.0, 1.0);
        let mut b = (base_srgb[2] + dl - dw).clamp(0.0, 1.0);

        if let Some(acc) = accent_srgb {
            let t = (accent_mask[i] * strength.clamp(0.25, 1.5)).clamp(0.0, 0.92);
            r = r + (acc[0] - r) * t;
            g = g + (acc[1] - g) * t;
            b = b + (acc[2] - b) * t;
        }
        srgb_f[i] = [r, g, b];
    }

    // If no accent/grime/streaks are applied, correct any tiny mean drift caused by clamping near 0 or 1.
    if accent_srgb.is_none() && spec.grime.is_none() && spec.streaks.is_none() {
        let mut sum = [0.0_f64; 3];
        for p in &srgb_f {
            sum[0] += p[0] as f64;
            sum[1] += p[1] as f64;
            sum[2] += p[2] as f64;
        }
        let err = [
            base_srgb[0] - (sum[0] / n as f64) as f32,
            base_srgb[1] - (sum[1] / n as f64) as f32,
            base_srgb[2] - (sum[2] / n as f64) as f32,
        ];
        if err[0].abs() > 1e-4 || err[1].abs() > 1e-4 || err[2].abs() > 1e-4 {
            for p in &mut srgb_f {
                p[0] = (p[0] + err[0]).clamp(0.0, 1.0);
                p[1] = (p[1] + err[1]).clamp(0.0, 1.0);
                p[2] = (p[2] + err[2]).clamp(0.0, 1.0);
            }
        }
    }

    // Apply optional ground grime layer (noisy patches up to `below` m, fading over `fade` m).
    if let Some(ref grime) = spec.grime {
        apply_grime_layer(&mut srgb_f, w, h, grime, spec.v_repeat_m(), fu, fv);
    }

    // Apply optional vertical weathering streaks running down from horizontal ledges/joints.
    if let Some(ref streaks) = spec.streaks {
        apply_streaks_layer(&mut srgb_f, w, h, streaks, spec.v_repeat_m());
    }

    // Convert to packed sRGB8 and level-0 linear RGB.
    let mut srgb = vec![0_u8; n * 3];
    let mut level0 = vec![[0.0_f32; 3]; n];
    for i in 0..n {
        let r8 = (srgb_f[i][0].clamp(0.0, 1.0) * 255.0).round() as u8;
        let g8 = (srgb_f[i][1].clamp(0.0, 1.0) * 255.0).round() as u8;
        let b8 = (srgb_f[i][2].clamp(0.0, 1.0) * 255.0).round() as u8;
        srgb[i * 3] = r8;
        srgb[i * 3 + 1] = g8;
        srgb[i * 3 + 2] = b8;
        level0[i] = [
            srgb_u8_to_linear(r8),
            srgb_u8_to_linear(g8),
            srgb_u8_to_linear(b8),
        ];
    }

    // Build box-filtered mipmap pyramid down to 1x1.
    let mut mips = Vec::with_capacity(10);
    mips.push(MipLevel {
        width: w,
        height: h,
        linear: level0,
    });
    while mips.last().unwrap().width > 1 || mips.last().unwrap().height > 1 {
        let prev = mips.last().unwrap();
        let nw = (prev.width / 2).max(1);
        let nh = (prev.height / 2).max(1);
        let mut next = vec![[0.0_f32; 3]; nw * nh];
        for y in 0..nh {
            let py0 = (y * 2).min(prev.height - 1);
            let py1 = (y * 2 + 1).min(prev.height - 1);
            for x in 0..nw {
                let px0 = (x * 2).min(prev.width - 1);
                let px1 = (x * 2 + 1).min(prev.width - 1);
                let c00 = prev.linear[py0 * prev.width + px0];
                let c10 = prev.linear[py0 * prev.width + px1];
                let c01 = prev.linear[py1 * prev.width + px0];
                let c11 = prev.linear[py1 * prev.width + px1];
                next[y * nw + x] = [
                    0.25 * (c00[0] + c10[0] + c01[0] + c11[0]),
                    0.25 * (c00[1] + c10[1] + c01[1] + c11[1]),
                    0.25 * (c00[2] + c10[2] + c01[2] + c11[2]),
                ];
            }
        }
        mips.push(MipLevel {
            width: nw,
            height: nh,
            linear: next,
        });
    }

    let image_bytes = encode_rgb8_jpeg(tex_w, tex_h, &srgb, TEXTURE_JPEG_QUALITY)?;

    Ok(BakedTexture {
        name: spec.label(),
        kind: spec.kind,
        width: tex_w,
        height: tex_h,
        srgb,
        mips,
        image_bytes,
        mime_type: "image/jpeg",
    })
}

fn apply_grime_layer(
    srgb_f: &mut [[f32; 3]],
    w: usize,
    h: usize,
    grime: &GrimeSpec,
    v_repeat_m: f64,
    fu: f64,
    fv: f64,
) {
    let gc = [
        grime.color.r as f32 / 255.0,
        grime.color.g as f32 / 255.0,
        grime.color.b as f32 / 255.0,
    ];
    let seed = mix64((grime.seed as u64) ^ 0x6A1E_5EED_CAFE_BABEu64);
    let below = grime.below;
    let fade = grime.fade.max(1e-4);
    let amount = grime.amount.clamp(0.0, 1.0) as f32;
    let inv_w = 1.0 / (w as f64);
    let inv_h = 1.0 / (h as f64);
    let pu1 = scaled_period(4, fu);
    let pv1 = scaled_period(4, fv);
    let pu2 = scaled_period(10, fu);
    let pv2 = scaled_period(10, fv);
    let pu3 = scaled_period(24, fu);
    let pv3 = scaled_period(24, fv);

    for py in 0..h {
        let v_tex = (py as f64 + 0.5) * inv_h;
        // y = 0 sits at v_tex = 0.98; rows below 0.98 (>= 0.98) are padded as y = 0 to prevent wrap bleed.
        let world_y = if v_tex >= 0.98 {
            0.0
        } else {
            (0.98 - v_tex) * v_repeat_m
        };
        if world_y > below + fade * 1.15 {
            continue;
        }
        let row = py * w;
        for px in 0..w {
            let u = (px as f64 + 0.5) * inv_w;
            let n1 = periodic_noise(u, v_tex, pu1, pv1, seed);
            let n2 = periodic_noise(u, v_tex, pu2, pv2, seed.wrapping_add(17));
            let n3 = periodic_noise(u, v_tex, pu3, pv3, seed.wrapping_add(37));
            let patch_n = 0.52 * n1 + 0.32 * n2 + 0.16 * n3;

            // Perturb the upper grime boundary with organic noise
            let local_edge = below + patch_n * (fade * 0.45);
            let height_mask = 1.0 - smoothstep_f64(local_edge - fade * 0.25, local_edge + fade, world_y);
            if height_mask <= 1e-4 {
                continue;
            }
            // Stronger damp/dirt density right at the ground, breaking into patches higher up
            let ground_boost = (1.0 - (world_y / below.max(0.05)).clamp(0.0, 1.0)) * 0.45;
            let blotch = smoothstep_f64(-0.35, 0.45, patch_n + ground_boost);
            let t = (height_mask * blotch * (amount as f64)).clamp(0.0, 0.92) as f32;

            let p = &mut srgb_f[row + px];
            // Darken slightly and tint toward grime colour
            let darken = 1.0 - 0.18 * t;
            p[0] = (p[0] * darken * (1.0 - t) + gc[0] * t).clamp(0.0, 1.0);
            p[1] = (p[1] * darken * (1.0 - t) + gc[1] * t).clamp(0.0, 1.0);
            p[2] = (p[2] * darken * (1.0 - t) + gc[2] * t).clamp(0.0, 1.0);
        }
    }
}

fn apply_streaks_layer(
    srgb_f: &mut [[f32; 3]],
    w: usize,
    h: usize,
    streaks: &StreaksSpec,
    v_repeat_m: f64,
) {
    if streaks.ledge_ys.is_empty() || streaks.amount <= 1e-6 {
        return;
    }
    let sc = [
        streaks.color.r as f32 / 255.0,
        streaks.color.g as f32 / 255.0,
        streaks.color.b as f32 / 255.0,
    ];
    let amount = streaks.amount.clamp(0.0, 1.0) as f32;
    let inv_w = 1.0 / (w as f64);
    let inv_h = 1.0 / (h as f64);

    // Pre-generate deterministic vertical streak filaments for each horizontal ledge/joint.
    struct StreakFilament {
        y_top: f64,
        drop_m: f64,
        u_center: f64,
        half_w: f64,
        weight: f64,
        phase: f64,
    }

    let mut filaments = Vec::new();
    for (li, &y_ledge) in streaks.ledge_ys.iter().enumerate() {
        let mut st = mix64(
            (streaks.seed as u64)
                ^ 0x57AE_A450_1234_5678u64
                ^ ((li as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)),
        );
        let count = 16_usize;
        for i in 0..count {
            st = mix64(st.wrapping_add(0x9E37_79B9_7F4A_7C15));
            let r0 = u64_to_unit(st);
            st = mix64(st.wrapping_add(0xBF58_476D_1CE4_E5B9));
            let r1 = u64_to_unit(st);
            st = mix64(st.wrapping_add(0x94D0_49BB_1331_11EB));
            let r2 = u64_to_unit(st);
            st = mix64(st.wrapping_add(0xD1B5_4A32_D192_ED03));
            let r3 = u64_to_unit(st);

            let u_center = ((i as f64 + 0.15 + 0.70 * r0) / (count as f64)).rem_euclid(1.0);
            let drop_m = 0.14 + 0.38 * r1;
            let half_w = 0.005 + 0.011 * r2;
            let weight = 0.45 + 0.55 * r3;
            filaments.push(StreakFilament {
                y_top: y_ledge,
                drop_m,
                u_center,
                half_w,
                weight,
                phase: r0 * 2.0 * PI,
            });
        }
    }

    for py in 0..h {
        let v_tex = (py as f64 + 0.5) * inv_h;
        if v_tex >= 0.98 {
            continue;
        }
        let world_y = (0.98 - v_tex) * v_repeat_m;
        let row = py * w;

        // Filter filaments active at this row
        let active: Vec<&StreakFilament> = filaments
            .iter()
            .filter(|f| world_y <= f.y_top && (f.y_top - world_y) <= f.drop_m)
            .collect();
        if active.is_empty() {
            continue;
        }

        for px in 0..w {
            let u = (px as f64 + 0.5) * inv_w;
            let mut acc = 0.0_f64;
            for f in &active {
                let dy = f.y_top - world_y;
                let wander = (dy * 10.0 + f.phase).sin() * 0.0025;
                let mut du = (u - (f.u_center + wander)).abs();
                if du > 0.5 {
                    du = 1.0 - du;
                }
                if du < f.half_w * 2.5 {
                    let v_fade = (1.0 - dy / f.drop_m).powi(2);
                    let u_gauss = (-(du * du) / (2.0 * f.half_w * f.half_w)).exp();
                    acc += f.weight * v_fade * u_gauss;
                }
            }
            if acc > 1e-4 {
                let t = (acc as f32 * amount).clamp(0.0, 0.80);
                let p = &mut srgb_f[row + px];
                p[0] = (p[0] * (1.0 - t) + sc[0] * t).clamp(0.0, 1.0);
                p[1] = (p[1] * (1.0 - t) + sc[1] * t).clamp(0.0, 1.0);
                p[2] = (p[2] * (1.0 - t) + sc[2] * t).clamp(0.0, 1.0);
            }
        }
    }
}

/// Encode an opaque RGB8 colour texture as baseline JPEG (used for all opaque glTF textures).
pub fn encode_rgb8_jpeg(width: u32, height: u32, rgb: &[u8], quality: u8) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let encoder = jpeg_encoder::Encoder::new(&mut out, quality);
    encoder
        .encode(rgb, width as u16, height as u16, jpeg_encoder::ColorType::Rgb)
        .map_err(|e| format!("Texture JPEG encode error: {e}"))?;
    Ok(out)
}

/// Encode an RGBA8 texture with alpha channel as PNG (kept for textures needing transparency).
pub fn encode_rgba8_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        encoder.set_filter(png::FilterType::Sub);
        let mut writer = encoder
            .write_header()
            .map_err(|e| format!("Texture PNG header error: {e}"))?;
        writer
            .write_image_data(rgba)
            .map_err(|e| format!("Texture PNG write error: {e}"))?;
    }
    Ok(out)
}

/// Deterministic 2D periodic value noise in `[-1, 1]` with integer period `(px, py)` over `[0, 1)^2`.
#[inline]
fn periodic_noise(u: f64, v: f64, px: u32, py: u32, seed: u64) -> f64 {
    let fx = u.rem_euclid(1.0) * (px as f64);
    let fy = v.rem_euclid(1.0) * (py as f64);
    let x0 = (fx.floor() as u32) % px;
    let y0 = (fy.floor() as u32) % py;
    let x1 = (x0 + 1) % px;
    let y1 = (y0 + 1) % py;
    let tx = quintic(fx - fx.floor());
    let ty = quintic(fy - fy.floor());

    let n00 = hash_grid_signed(x0, y0, seed);
    let n10 = hash_grid_signed(x1, y0, seed);
    let n01 = hash_grid_signed(x0, y1, seed);
    let n11 = hash_grid_signed(x1, y1, seed);

    let nx0 = n00 + (n10 - n00) * tx;
    let nx1 = n01 + (n11 - n01) * tx;
    nx0 + (nx1 - nx0) * ty
}

/// Periodic 2D Voronoi returning `(f1_dist, f2_minus_f1_edge_dist, cell_hash_01)` in cell units.
#[inline]
fn periodic_voronoi(u: f64, v: f64, px: u32, py: u32, seed: u64) -> (f64, f64, f64) {
    let fx = u.rem_euclid(1.0) * (px as f64);
    let fy = v.rem_euclid(1.0) * (py as f64);
    let bx = fx.floor() as i32;
    let by = fy.floor() as i32;

    let mut d1 = f64::INFINITY;
    let mut d2 = f64::INFINITY;
    let mut best_hash = 0.5_f64;

    for dy in -1..=1 {
        let cy = (by + dy).rem_euclid(py as i32) as u32;
        for dx in -1..=1 {
            let cx = (bx + dx).rem_euclid(px as i32) as u32;
            let h = hash_grid_u64(cx, cy, seed);
            let ox = ((h & 0xFFFF) as f64 / 65536.0) * 0.78 + 0.11;
            let oy = (((h >> 16) & 0xFFFF) as f64 / 65536.0) * 0.78 + 0.11;
            let px_c = (bx + dx) as f64 + ox;
            let py_c = (by + dy) as f64 + oy;
            let dist = (fx - px_c).hypot(fy - py_c);
            if dist < d1 {
                d2 = d1;
                d1 = dist;
                best_hash = ((h >> 32) & 0xFFFF) as f64 / 65536.0;
            } else if dist < d2 {
                d2 = dist;
            }
        }
    }
    (d1, (d2 - d1).max(0.0), best_hash)
}

#[inline]
fn quintic(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

#[inline]
fn smoothstep_f64(edge0: f64, edge1: f64, x: f64) -> f64 {
    let t = ((x - edge0) / (edge1 - edge0).max(1e-12)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn smoothstep_f32(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn mix64(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[inline]
fn hash_grid_u64(x: u32, y: u32, seed: u64) -> u64 {
    let k = ((x as u64) << 32) | (y as u64);
    mix64(k ^ seed.wrapping_mul(0x9E37_79B9_7F4A_7C15))
}

#[inline]
fn hash_grid_signed(x: u32, y: u32, seed: u64) -> f64 {
    let h = hash_grid_u64(x, y, seed);
    let unit = ((h >> 11) as f64) * (1.0 / ((1_u64 << 53) as f64));
    unit * 2.0 - 1.0
}

#[inline]
fn u64_to_unit(h: u64) -> f64 {
    ((h >> 11) as f64) * (1.0 / ((1_u64 << 53) as f64))
}

/// Helper to darken a colour (used by `blocks` core mortar box) preserving deterministic hex.
pub fn darken_color(c: &Color, factor: f64) -> Color {
    let f = factor.clamp(0.0, 1.0);
    let lin = c.to_linear_rgb();
    let r = (linear_to_srgb((lin[0] * f as f32).clamp(0.0, 1.0)) * 255.0).round() as u8;
    let g = (linear_to_srgb((lin[1] * f as f32).clamp(0.0, 1.0)) * 255.0).round() as u8;
    let b = (linear_to_srgb((lin[2] * f as f32).clamp(0.0, 1.0)) * 255.0).round() as u8;
    Color {
        r,
        g,
        b,
        hex: format!("#{r:02x}{g:02x}{b:02x}"),
        name: c.name.as_ref().map(|n| format!("{n}_dark")),
    }
}

/// Helper to compute a paler worn linear-RGB tone for chipped corners/edges.
pub fn pale_worn_linear(c: &Color) -> [f32; 3] {
    let r = (c.r as f32 / 255.0) * 0.66 + 0.92 * 0.34;
    let g = (c.g as f32 / 255.0) * 0.66 + 0.90 * 0.34;
    let b = (c.b as f32 / 255.0) * 0.66 + 0.86 * 0.34;
    [
        srgb_u8_to_linear((r.clamp(0.0, 1.0) * 255.0).round() as u8),
        srgb_u8_to_linear((g.clamp(0.0, 1.0) * 255.0).round() as u8),
        srgb_u8_to_linear((b.clamp(0.0, 1.0) * 255.0).round() as u8),
    ]
}
