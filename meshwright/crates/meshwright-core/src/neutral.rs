//! Slice 18: `style="neutral"` — geometry and plain material slots only (no textures, no baked lighting),
//! optional vertex-colour mask packing (`masks=["wear", "cover", "grime", "gradient"]`),
//! plain neutral studio preview rendering, and the `materials` diagnostic tile.

use std::collections::{BTreeSet, HashMap};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::checks::FarMetrics;
use crate::decal::{DecalPlacement, DecalSpec};
use crate::deposits::SceneDepositIndex;
use crate::glow::GlowSpec;
use crate::material::{world_fbm_3d, BaseMaterial, CoatingKind, MaterialSpec};
use crate::math::{clean_zero_f32, round4, Color, Vec3};
use crate::render::{
    blit_tile, compose_lineup_strip, compose_side_by_side, draw_rect_border, draw_rect_fill,
    draw_text, draw_tile_label_scaled, render_scene_for_lineup, BesideConfig, RenderConfig,
    RenderMode, RenderedImage, SceneFrame, SheetRenderOutput, SoftwareRenderer, TileKind,
};
use crate::scene::{quantize_pos, ChipRole, PartMesh, SceneMesh};

/// Supported vertex-colour mask channels for `mw.asset(..., style="neutral", masks=[...])`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaskChannel {
    Wear,
    Cover,
    Grime,
    Gradient,
    Stain,
}

impl MaskChannel {
    pub const ALL: [Self; 5] = [
        Self::Wear,
        Self::Cover,
        Self::Grime,
        Self::Gradient,
        Self::Stain,
    ];

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "wear" => Ok(Self::Wear),
            "cover" => Ok(Self::Cover),
            "grime" => Ok(Self::Grime),
            "gradient" => Ok(Self::Gradient),
            "stain" => Ok(Self::Stain),
            _ => Err(format!(
                "masks: unknown mask channel {raw:?}; valid channels are 'wear', 'cover', 'grime', 'gradient', 'stain'"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Wear => "wear",
            Self::Cover => "cover",
            Self::Grime => "grime",
            Self::Gradient => "gradient",
            Self::Stain => "stain",
        }
    }
}

/// Validate up to four unique mask channels in user-specified order.
pub fn validate_masks(channels: &[MaskChannel]) -> Result<(), String> {
    if channels.len() > 4 {
        return Err(format!(
            "masks: got {} channels; at most 4 channels can be packed into COLOR_0 (R, G, B, A)",
            channels.len()
        ));
    }
    let mut seen = BTreeSet::new();
    for ch in channels {
        if !seen.insert(ch.as_str()) {
            return Err(format!(
                "masks: duplicate mask channel {:?}; each channel may appear at most once",
                ch.as_str()
            ));
        }
    }
    Ok(())
}

/// Resolved plain material slot for `style="neutral"` glTF export, `report.json`, and the `materials` tile.
#[derive(Debug, Clone, PartialEq)]
pub struct NeutralMaterialInfo {
    pub name: String,
    pub base: Option<String>,
    pub coating: Option<String>,
    pub image: Option<String>,
    pub tint: Color,
    pub roughness: f32,
    pub metalness: f32,
    pub glow: Option<GlowSpec>,
    /// Slice 32: a parametric base's Khronos extensions (sheen, anisotropy, ...) and coat.
    pub ext: Option<Box<(crate::principled::ExtKey, u16, u16)>>,
}

impl NeutralMaterialInfo {
    /// Deduplication key so every part using the same material or palette slot shares one glTF material.
    pub fn slot_key(&self) -> String {
        let glow_tag = match &self.glow {
            None => String::new(),
            Some(g) => format!("|glow:{}:{}", g.color.hex, g.strength.to_bits()),
        };
        let ext_tag = match &self.ext {
            None => String::new(),
            Some(e) => format!("|ext:{:?}", e),
        };
        format!(
            "{}|{}|{}|{}|{}|{}|{}{}{ext_tag}",
            self.name,
            self.base.as_deref().unwrap_or(""),
            self.coating.as_deref().unwrap_or(""),
            self.image.as_deref().unwrap_or(""),
            self.tint.hex,
            (self.roughness * 1000.0).round() as i32,
            (self.metalness * 1000.0).round() as i32,
            glow_tag,
        )
    }

    pub fn to_report(&self) -> NeutralMaterialReport {
        NeutralMaterialReport {
            name: self.name.clone(),
            base: self.base.clone(),
            coating: self.coating.clone(),
            image: self.image.clone(),
            tint: self.tint.hex.clone(),
            roughness: round4(self.roughness as f64),
            metalness: round4(self.metalness as f64),
        }
    }

    pub fn to_gltf_json(&self, extensions_used: &mut BTreeSet<&'static str>) -> Value {
        let lin = self.tint.to_linear_rgb();
        let mut mw_extras = serde_json::Map::new();
        mw_extras.insert("name".to_string(), json!(self.name));
        mw_extras.insert("base".to_string(), json!(self.base));
        mw_extras.insert("coating".to_string(), json!(self.coating));
        mw_extras.insert("tint".to_string(), json!(self.tint.hex));
        if let Some(ref img_name) = self.image {
            mw_extras.insert("image".to_string(), json!(img_name));
        }
        let mut mat = json!({
            "name": self.name,
            "pbrMetallicRoughness": {
                "baseColorFactor": [
                    clean_zero_f32(lin[0]),
                    clean_zero_f32(lin[1]),
                    clean_zero_f32(lin[2]),
                    1.0_f32
                ],
                "metallicFactor": clean_zero_f32(self.metalness),
                "roughnessFactor": clean_zero_f32(self.roughness)
            },
            "extras": {
                "meshwright": Value::Object(mw_extras)
            }
        });
        if let Some(ref g) = self.glow {
            let glin = g.emissive_linear();
            if let Some(obj) = mat.as_object_mut() {
                obj.insert(
                    "emissiveFactor".to_string(),
                    json!([
                        clean_zero_f32(glin[0]),
                        clean_zero_f32(glin[1]),
                        clean_zero_f32(glin[2])
                    ]),
                );
                let exts = obj
                    .entry("extensions".to_string())
                    .or_insert_with(|| json!({}));
                if let Some(ext_obj) = exts.as_object_mut() {
                    ext_obj.insert(
                        "KHR_materials_emissive_strength".to_string(),
                        json!({ "emissiveStrength": clean_zero_f32(g.strength as f32) }),
                    );
                }
            }
            extensions_used.insert("KHR_materials_emissive_strength");
        }
        if let Some(ref e) = self.ext {
            let (ref key, coat_q, coat_rough_q) = **e;
            let name_before = mat.get("name").cloned();
            key.attach(&mut mat, extensions_used);
            if let (Some(obj), Some(n)) = (mat.as_object_mut(), name_before) {
                // Neutral slot names are the script's own: keep them.
                obj.insert("name".to_string(), n);
            }
            if coat_q > 0 {
                if let Some(obj) = mat.as_object_mut() {
                    let exts = obj.entry("extensions".to_string()).or_insert_with(|| json!({}));
                    if let Some(eo) = exts.as_object_mut() {
                        eo.insert(
                            "KHR_materials_clearcoat".to_string(),
                            json!({
                                "clearcoatFactor": (coat_q as f32) / 1000.0,
                                "clearcoatRoughnessFactor": (coat_rough_q as f32) / 1000.0
                            }),
                        );
                    }
                }
                extensions_used.insert("KHR_materials_clearcoat");
            }
        }
        mat
    }
}

/// Serializable summary of a neutral material slot for `report.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NeutralMaterialReport {
    pub name: String,
    pub base: Option<String>,
    pub coating: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    pub tint: String,
    pub roughness: f64,
    pub metalness: f64,
}

/// Representative plain `(roughness, metalness)` factors for each built-in `BaseMaterial`.
pub fn base_neutral_factors(base: BaseMaterial) -> (f32, f32) {
    match base {
        BaseMaterial::Oak => (0.66, 0.0),
        BaseMaterial::Pine => (0.68, 0.0),
        BaseMaterial::WeatheredWood => (0.85, 0.0),
        BaseMaterial::Bark => (0.90, 0.0),
        BaseMaterial::Granite => (0.80, 0.0),
        BaseMaterial::Sandstone => (0.86, 0.0),
        BaseMaterial::Limestone => (0.85, 0.0),
        BaseMaterial::Slate => (0.68, 0.0),
        BaseMaterial::Soil => (0.92, 0.0),
        BaseMaterial::Brick => (0.84, 0.0),
        BaseMaterial::Plaster => (0.85, 0.0),
        BaseMaterial::Terracotta => (0.80, 0.0),
        BaseMaterial::GlazedCeramic => (0.18, 0.0),
        BaseMaterial::CastIron => (0.62, 0.88),
        BaseMaterial::Steel => (0.26, 0.97),
        BaseMaterial::Brass => (0.25, 0.96),
        BaseMaterial::Copper => (0.26, 0.96),
        BaseMaterial::Leather => (0.54, 0.0),
        BaseMaterial::Linen => (0.90, 0.0),
        BaseMaterial::Glass => (0.05, 0.0),
        BaseMaterial::FrostedGlass => (0.48, 0.0),
        BaseMaterial::Liquid => (0.06, 0.0),
        BaseMaterial::Cloth => (0.88, 0.0),
        BaseMaterial::Silk => (0.44, 0.0),
        BaseMaterial::Wool => (0.94, 0.0),
        BaseMaterial::Canvas => (0.88, 0.0),
        BaseMaterial::Burlap => (0.94, 0.0),
        BaseMaterial::Skin => (0.56, 0.0),
    }
}

/// Plain `(roughness, metalness)` when a coating covers the base.
/// Crevice deposits (`rust`, `soot`, `verdigris`) do not cover the entire surface so the base factors remain.
pub fn apply_coating_neutral_factors(
    coating: CoatingKind,
    base: BaseMaterial,
    base_roughness: f32,
    base_metalness: f32,
) -> (f32, f32) {
    match coating {
        CoatingKind::Paint => (0.48, 0.0),
        CoatingKind::Enamel => (0.19, 0.0),
        CoatingKind::Varnish => (0.21, 0.0),
        CoatingKind::Blacking => {
            let m = if base.is_metallic() { 0.25 } else { 0.10 };
            (0.50, m)
        }
        CoatingKind::Lacquer => (0.15, base_metalness),
        CoatingKind::Rust | CoatingKind::Soot | CoatingKind::Verdigris => {
            (base_roughness, base_metalness)
        }
    }
}

/// Resolve the neutral tint colour from a `MaterialSpec` (preserving exact palette/hex tint).
fn neutral_tint_for_material(mat: &MaterialSpec, effective_coating: Option<CoatingKind>) -> Color {
    if let Some(c) = effective_coating {
        if !c.is_crevice_deposit() {
            if let Some(ref ct) = mat.coating_tint {
                return ct.clone();
            }
            if c == CoatingKind::Blacking {
                if let Some(ref t) = mat.tint {
                    return t.clone();
                }
            }
            if matches!(c, CoatingKind::Paint | CoatingKind::Enamel | CoatingKind::Blacking) {
                if let Some(hex) = c.default_tint_hex() {
                    return Color::parse_named(c.as_str().to_string(), hex)
                        .expect("valid default coating hex");
                }
            }
        }
    }
    if let Some(ref t) = mat.tint {
        return t.clone();
    }
    if let Some(ref img) = mat.image_base {
        return img.average_color();
    }
    if let Some(ref p) = mat.principled {
        return p.color.clone();
    }
    mat.base.default_color()
}

/// Resolve the glTF material slot name for a `MaterialSpec`.
fn neutral_name_for_material(
    mat: &MaterialSpec,
    effective_coating: Option<CoatingKind>,
    tint: &Color,
) -> String {
    if let Some(ref explicit) = mat.name {
        return explicit.clone();
    }
    if let Some(ref palette_name) = tint.name {
        return palette_name.clone();
    }
    if mat.is_plain_color_fallback {
        return tint.material_name();
    }
    if mat.tint.is_none() && mat.coating_tint.is_none() {
        if let Some(c) = effective_coating {
            if !c.is_crevice_deposit() {
                return format!("{}_{}", mat.base.as_str(), c.as_str());
            }
        }
        return mat.base.as_str().to_string();
    }
    format!(
        "{}_{}",
        mat.base.as_str(),
        tint.hex.trim_start_matches('#')
    )
}

/// Resolve the neutral material slot for triangle `tri_idx` of `pm`.
pub fn resolve_neutral_material(pm: &PartMesh, tri_idx: usize) -> NeutralMaterialInfo {
    let glow = pm.effective_glow(tri_idx).cloned();
    if let Some(mat) = pm.triangle_material(tri_idx) {
        let effective_coating = mat
            .coating
            .or_else(|| mat.auto_blacking_color().map(|_| CoatingKind::Blacking));
        let tint = neutral_tint_for_material(mat, effective_coating);
        let name = neutral_name_for_material(mat, effective_coating, &tint);
        let (base_r, base_m) = if mat.is_plain_color_fallback {
            (0.85, 0.0)
        } else if let Some(ref img) = mat.image_base {
            let r = img
                .roughness
                .map(|v| v as f32)
                .unwrap_or_else(|| base_neutral_factors(img.fallback_base_material()).0);
            (r, img.effective_metalness())
        } else {
            base_neutral_factors(mat.base)
        };
        let (roughness, metalness) = match effective_coating {
            Some(CoatingKind::Blacking) => {
                let m = if mat.is_metallic_effective() { 0.25 } else { 0.10 };
                (0.50, m)
            }
            Some(c) => apply_coating_neutral_factors(c, mat.base, base_r, base_m),
            None => (base_r, base_m),
        };
        let base_str = if mat.is_plain_color_fallback {
            None
        } else {
            Some(mat.base.as_str().to_string())
        };
        let coating_str = effective_coating.map(|c| c.as_str().to_string());
        let image_str = mat.image_base.as_ref().map(|img| img.name.clone());
        if let Some(ref p) = mat.principled {
            // Slice 32: a parametric base exports its own factors and extensions.
            let (pr, pm_) = crate::principled::neutral_factors(p);
            let (roughness, metalness) = match effective_coating {
                Some(c) if !c.is_crevice_deposit() => (roughness, metalness),
                _ => (pr, pm_),
            };
            let name = if mat.name.is_none() && tint.name.is_none() && mat.tint.is_none() && mat.coating_tint.is_none()
            {
                match effective_coating {
                    Some(c) if !c.is_crevice_deposit() => format!("{}_{}", p.name, c.as_str()),
                    _ => p.name.clone(),
                }
            } else if mat.name.is_none() && tint.name.is_none() {
                format!("{}_{}", p.name, tint.hex.trim_start_matches('#'))
            } else {
                name
            };
            let coat_f = mat.clearcoat_factor();
            let ext = if p.has_extensions() || coat_f > 0.0 {
                Some(Box::new((
                    crate::principled::ExtKey::from_params(p, false),
                    (coat_f * 1000.0).round() as u16,
                    (mat.clearcoat_roughness() * 1000.0).round() as u16,
                )))
            } else {
                None
            };
            return NeutralMaterialInfo {
                name,
                base: Some(p.name.clone()),
                coating: coating_str,
                image: image_str,
                tint,
                roughness,
                metalness,
                glow,
                ext,
            };
        }
        return NeutralMaterialInfo {
            name,
            base: base_str,
            coating: coating_str,
            image: image_str,
            tint,
            roughness,
            metalness,
            glow,
            ext: None,
        };
    }

    let tri = &pm.triangles[tri_idx];
    let col = pm
        .colors
        .get(tri.color_idx)
        .cloned()
        .unwrap_or_else(|| Color::parse("#cccccc").expect("valid hex"));
    if let Some(ti) = tri.texture_idx {
        if let Some(spec) = pm.textures.get(ti) {
            let base = BaseMaterial::from_texture_kind(spec.kind);
            let (roughness, metalness) = base_neutral_factors(base);
            let tint = spec.color.clone();
            let name = tint.material_name();
            return NeutralMaterialInfo {
                name,
                base: Some(base.as_str().to_string()),
                coating: None,
                image: None,
                tint,
                roughness,
                metalness,
                glow,
                ext: None,
            };
        }
    }
    NeutralMaterialInfo {
        name: col.material_name(),
        base: None,
        coating: None,
        image: None,
        tint: col,
        roughness: 0.85,
        metalness: 0.0,
        glow,
        ext: None,
    }
}

/// Build the `extras.meshwright.decals` JSON array for a part's decals in `style="neutral"`.
/// Records each decal's image name, projection, world-space position, and size so a game shader
/// can project or bind its own decal texture while keeping the glTF free of baked images.
pub fn neutral_decals_json(decals: &[DecalSpec], part_name: Option<&str>) -> Value {
    let entries: Vec<Value> = decals
        .iter()
        .map(|d| {
            let pos = match d.placement {
                DecalPlacement::Direction(_) => d
                    .origin
                    .add(d.u_axis.scale(d.at[0]))
                    .add(d.v_axis.scale(d.at[1])),
                DecalPlacement::Around => d.origin.add(d.v_axis.scale(d.at[1])),
            };
            let mut obj = serde_json::Map::new();
            obj.insert("image".to_string(), json!(d.image.name));
            obj.insert("projection".to_string(), json!(d.placement.as_str()));
            obj.insert(
                "position".to_string(),
                json!([round4(pos.x), round4(pos.y), round4(pos.z)]),
            );
            obj.insert(
                "size".to_string(),
                json!([round4(d.size[0]), round4(d.size[1])]),
            );
            obj.insert(
                "at".to_string(),
                json!([round4(d.at[0]), round4(d.at[1])]),
            );
            obj.insert("rotate".to_string(), json!(round4(d.rotate_deg)));
            obj.insert("layer".to_string(), json!(d.layer.as_str()));
            if let Some(pn) = part_name {
                obj.insert("part".to_string(), json!(pn));
            }
            Value::Object(obj)
        })
        .collect();
    Value::Array(entries)
}

/// Collect all unique neutral material slots across `scene` in deterministic encounter order.
pub fn collect_neutral_materials(scene: &SceneMesh) -> Vec<NeutralMaterialInfo> {
    let mut out: Vec<NeutralMaterialInfo> = Vec::new();
    let mut seen: HashMap<String, usize> = HashMap::new();
    for pm in &scene.meshes {
        for ti in 0..pm.triangles.len() {
            let info = resolve_neutral_material(pm, ti);
            let key = info.slot_key();
            if !seen.contains_key(&key) {
                seen.insert(key, out.len());
                out.push(info);
            }
        }
    }
    out
}

/// Build the glTF `extras` object describing neutral export and `COLOR_0` mask channel mapping.
pub fn neutral_asset_extras_json(masks: &[MaskChannel]) -> Value {
    const CHAN_NAMES: [&str; 4] = ["r", "g", "b", "a"];
    let mut mask_map = serde_json::Map::new();
    for (i, ch) in masks.iter().enumerate().take(4) {
        mask_map.insert(CHAN_NAMES[i].to_string(), json!(ch.as_str()));
    }
    json!({
        "meshwright": {
            "style": "neutral",
            "masks": Value::Object(mask_map)
        }
    })
}

// ---------------------------------------------------------------------------
// Per-vertex mask evaluation (`wear`, `cover`, `grime`, `gradient`)
// ---------------------------------------------------------------------------

#[inline]
fn smoothstep(edge0: f64, edge1: f64, x: f64) -> f64 {
    let span = edge1 - edge0;
    if span <= 1e-12 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / span).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

struct PartCurvature {
    /// Quantized vertex position -> convex edge exposure in `[0, 1]`.
    convex: HashMap<(i64, i64, i64), f32>,
    /// Quantized vertex position -> concave crease strength in `[0, 1]`.
    concave: HashMap<(i64, i64, i64), f32>,
}

fn compute_part_curvature(pm: &PartMesh) -> PartCurvature {
    // Map undirected quantized edges -> list of (face_normal, face_centroid)
    let mut edge_faces: HashMap<((i64, i64, i64), (i64, i64, i64)), Vec<(Vec3, Vec3)>> =
        HashMap::with_capacity(pm.triangles.len() * 2);

    for tri in &pm.triangles {
        let q = [
            quantize_pos(tri.v[0]),
            quantize_pos(tri.v[1]),
            quantize_pos(tri.v[2]),
        ];
        let centroid = tri.v[0].add(tri.v[1]).add(tri.v[2]).scale(1.0 / 3.0);
        let pairs = [(q[0], q[1]), (q[1], q[2]), (q[2], q[0])];
        for (a, b) in pairs {
            if a == b {
                continue;
            }
            let key = if a < b { (a, b) } else { (b, a) };
            edge_faces.entry(key).or_default().push((tri.normal, centroid));
        }
    }

    let mut convex: HashMap<(i64, i64, i64), f32> = HashMap::new();
    let mut concave: HashMap<(i64, i64, i64), f32> = HashMap::new();

    for ((qa, qb), faces) in edge_faces {
        if faces.len() < 2 {
            continue;
        }
        for i in 0..faces.len() {
            for j in (i + 1)..faces.len() {
                let (n0, c0) = faces[i];
                let (n1, c1) = faces[j];
                let dot = n0.dot(n1).clamp(-1.0, 1.0);
                let angle = dot.acos();
                if angle < 0.08 {
                    continue;
                }
                let strength = (angle / (std::f64::consts::FRAC_PI_2)).clamp(0.0, 1.0) as f32;
                // (c1 - c0) . n0 < 0 => convex outer ridge; > 0 => concave inner crease
                let sign = c1.sub(c0).dot(n0);
                if sign < -1e-6 {
                    for qv in [qa, qb] {
                        let e = convex.entry(qv).or_insert(0.0);
                        if strength > *e {
                            *e = strength;
                        }
                    }
                } else if sign > 1e-6 {
                    for qv in [qa, qb] {
                        let e = concave.entry(qv).or_insert(0.0);
                        if strength > *e {
                            *e = strength;
                        }
                    }
                }
            }
        }
    }

    PartCurvature { convex, concave }
}

/// Compute per-mesh, per-triangle, per-vertex `COLOR_0` RGBA mask values for `masks`.
/// Channels are packed in the exact order given in `masks`; unused RGB default to `0.0`
/// and unused A defaults to `1.0` when fewer than 4 channels are requested.
pub fn compute_neutral_mask_colors(
    scene: &SceneMesh,
    masks: &[MaskChannel],
) -> Vec<Vec<[[f32; 4]; 3]>> {
    if masks.is_empty() {
        return Vec::new();
    }
    let needs_curv = masks.iter().any(|m| {
        matches!(
            m,
            MaskChannel::Wear | MaskChannel::Grime | MaskChannel::Cover | MaskChannel::Stain
        )
    });
    let needs_deposits = masks.contains(&MaskChannel::Grime)
        && scene
            .meshes
            .iter()
            .any(|pm| pm.materials.iter().any(|m| !m.deposits.is_empty()));
    let deposit_index = if needs_deposits {
        Some(SceneDepositIndex::build(scene))
    } else {
        None
    };
    let shelter_bvh = if masks.contains(&MaskChannel::Cover) {
        crate::cover::build_scene_shelter_bvh(scene)
    } else {
        None
    };

    let asset_h = (scene.bounds.max.y - scene.bounds.min.y).max(0.10);
    let low_h = (asset_h * 0.28).clamp(0.12, 0.55);

    let mut out = Vec::with_capacity(scene.meshes.len());
    for (mesh_idx, pm) in scene.meshes.iter().enumerate() {
        let curv = if needs_curv {
            Some(compute_part_curvature(pm))
        } else {
            None
        };
        let is_cover_shell = pm.cover_shell_meta.is_some();
        let mut part_cols = Vec::with_capacity(pm.triangles.len());

        for (ti, tri) in pm.triangles.iter().enumerate() {
            let mat = pm.triangle_material(ti);
            let tex = tri.texture_idx.and_then(|idx| pm.textures.get(idx));
            let cover_weights = pm.tri_cover_blend.get(ti).map(|(w, _)| *w);
            let (tri_covers, tri_stains) = pm.covers_at(ti);
            let seed_u64 = mat
                .map(|m| m.seed as u64)
                .or_else(|| tex.map(|t| t.seed as u64))
                .unwrap_or((mesh_idx as u64).wrapping_mul(0x9e37_79b9) ^ 0x51a8_1800);

            let mut tri_rgba = [[0.0_f32, 0.0, 0.0, if masks.len() < 4 { 1.0 } else { 0.0 }]; 3];

            for k in 0..3 {
                let v = tri.v[k];
                let n = if pm.is_smooth {
                    tri.v_normals[k]
                } else {
                    tri.normal
                };
                let qv = quantize_pos(v);
                let wpos = [v.x, v.y, v.z];

                for (slot, &ch) in masks.iter().enumerate().take(4) {
                    let val: f32 = match ch {
                        MaskChannel::Wear => {
                            let mut w = 0.0_f32;
                            if let Some(m) = mat {
                                if m.wear > 0.0 {
                                    let conv = curv
                                        .as_ref()
                                        .and_then(|c| c.convex.get(&qv).copied())
                                        .unwrap_or(0.0);
                                    let wn = world_fbm_3d(
                                        wpos,
                                        9.0 / m.scale.max(0.2),
                                        3,
                                        scene.tile,
                                        seed_u64 ^ 0x2201,
                                    ) as f32;
                                    w = ((m.wear as f32)
                                        * (0.05 + 0.95 * conv)
                                        * (0.70 + 0.60 * wn))
                                        .clamp(0.0, 1.0);
                                }
                            }
                            if tri.chip_role != ChipRole::None {
                                w = 1.0;
                            }
                            w
                        }
                        MaskChannel::Cover => {
                            let mut c_val = if is_cover_shell {
                                1.0_f32
                            } else if let Some(cw) = cover_weights {
                                cw[k].clamp(0.0, 1.0)
                            } else {
                                0.0
                            };
                            let organic_covers: Vec<_> = tri_covers
                                .iter()
                                .filter(|op| op.kind.is_organic() || cover_weights.is_none())
                                .cloned()
                                .collect();
                            if !organic_covers.is_empty() {
                                let conc = curv
                                    .as_ref()
                                    .and_then(|c| c.concave.get(&qv).copied())
                                    .unwrap_or(0.0);
                                let ao_approx = (1.0 - conc * 0.75).clamp(0.15, 1.0);
                                let sc = crate::cover::eval_soft_covers_mask_at(
                                    &organic_covers,
                                    tri_stains,
                                    v,
                                    n,
                                    conc,
                                    ao_approx,
                                    shelter_bvh.as_ref(),
                                    scene.tile,
                                );
                                c_val = c_val.max(sc);
                            }
                            c_val
                        }
                        MaskChannel::Grime => {
                            let mut g = 0.0_f32;
                            if let Some(m) = mat {
                                if m.grime > 0.0 {
                                    let gn = world_fbm_3d(
                                        wpos,
                                        5.5,
                                        3,
                                        scene.tile,
                                        seed_u64 ^ 0x4401,
                                    ) as f32;
                                    let low_f = (1.0
                                        - smoothstep(0.0, low_h, v.y.max(0.0)))
                                        as f32;
                                    let ledge_f = (smoothstep(0.55, 0.95, n.y.max(0.0))
                                        * 0.35)
                                        as f32;
                                    let conc = curv
                                        .as_ref()
                                        .and_then(|c| c.concave.get(&qv).copied())
                                        .unwrap_or(0.0);
                                    let combined = low_f.max(conc).max(ledge_f);
                                    g = (combined * (0.55 + 0.70 * gn) * (m.grime as f32))
                                        .clamp(0.0, 1.0);
                                }
                                if let Some(ref d_idx) = deposit_index {
                                    for resolved in d_idx.deposits_for(mesh_idx, pm, ti) {
                                        let da = resolved.eval_alpha(v, scene.tile, m.seed);
                                        if da > g {
                                            g = da;
                                        }
                                    }
                                }
                            }
                            if let Some(t) = tex {
                                if let Some(ref gr) = t.grime {
                                    let fade_start = (gr.below - gr.fade).max(0.0);
                                    let hf = (1.0
                                        - smoothstep(fade_start, gr.below, v.y.max(0.0)))
                                        as f32;
                                    let gn = world_fbm_3d(
                                        wpos,
                                        5.5,
                                        3,
                                        scene.tile,
                                        seed_u64 ^ 0x4403,
                                    ) as f32;
                                    let tg = (hf * (0.55 + 0.70 * gn) * (gr.amount as f32))
                                        .clamp(0.0, 1.0);
                                    if tg > g {
                                        g = tg;
                                    }
                                }
                            }
                            g
                        }
                        MaskChannel::Gradient => {
                            if let Some(ref gs) = pm.gradient_spec {
                                gs.eval(v)
                            } else {
                                0.0
                            }
                        }
                        MaskChannel::Stain => {
                            if tri_stains.is_empty() {
                                0.0
                            } else {
                                let conc = curv
                                    .as_ref()
                                    .and_then(|c| c.concave.get(&qv).copied())
                                    .unwrap_or(0.0);
                                let mut s_val = 0.0_f32;
                                for st in tri_stains {
                                    let (m, _, _) = crate::stain::eval_stain_field(
                                        st, v, n, conc, scene.tile,
                                    );
                                    s_val = 1.0 - (1.0 - s_val) * (1.0 - m.clamp(0.0, 1.0));
                                }
                                s_val.clamp(0.0, 1.0)
                            }
                        }
                    };
                    tri_rgba[k][slot] = val.clamp(0.0, 1.0);
                }
            }
            part_cols.push(tri_rgba);
        }
        out.push(part_cols);
    }
    out
}

// ---------------------------------------------------------------------------
// Plain neutral studio rendering + `materials` swatch tile + `masks` tile
// ---------------------------------------------------------------------------

/// Build a render-only clone of `scene` where every triangle carries its neutral material's exact
/// tint as a flat colour, with textures, vertex colours, and optical transparency stripped so
/// `SoftwareRenderer` renders the exact neutral tints under plain studio lighting.
pub fn build_neutral_render_scene(scene: &SceneMesh) -> SceneMesh {
    let mut out = scene.clone();
    // Slice 24: the plain preview draws no alpha, so card parts are shown as tufts of their
    // slot colours (the glb keeps the cards with their mask).
    crate::cards::tufts_in_meshes(&mut out.meshes);
    for pm in &mut out.meshes {
        let mut new_colors: Vec<Color> = Vec::new();
        let mut color_map: HashMap<String, usize> = HashMap::new();
        for ti in 0..pm.triangles.len() {
            let info = resolve_neutral_material(pm, ti);
            let idx = match color_map.get(&info.tint.hex) {
                Some(&i) => i,
                None => {
                    let i = new_colors.len();
                    new_colors.push(info.tint.clone());
                    color_map.insert(info.tint.hex.clone(), i);
                    i
                }
            };
            pm.triangles[ti].color_idx = idx;
            pm.triangles[ti].vertex_colors = None;
            pm.triangles[ti].texture_idx = None;
        }
        if new_colors.is_empty() {
            new_colors.push(Color::parse("#cccccc").expect("valid hex"));
        }
        pm.colors = new_colors;
        pm.textures.clear();
        pm.materials.clear();
        pm.tri_material.clear();
        pm.tri_cover_blend.clear();
        pm.soft_covers.clear();
        pm.stains.clear();
        pm.merged_covers = None;
    }
    out
}

/// Build a render-only clone of `scene` displaying the packed `COLOR_0` mask channels (R, G, B)
/// as per-vertex colours on the geometry for the neutral sheet's `masks` preview tile.
fn build_masks_preview_scene(scene: &SceneMesh, masks: &[MaskChannel]) -> SceneMesh {
    let mask_rgba = compute_neutral_mask_colors(scene, masks);
    let mut out = scene.clone();
    let white = Color::parse("#ffffff").expect("valid hex");
    for (mi, pm) in out.meshes.iter_mut().enumerate() {
        pm.colors = vec![white.clone()];
        pm.textures.clear();
        pm.materials.clear();
        pm.tri_material.clear();
        pm.tri_cover_blend.clear();
        pm.soft_covers.clear();
        pm.stains.clear();
        pm.merged_covers = None;
        for (ti, tri) in pm.triangles.iter_mut().enumerate() {
            let rgba = mask_rgba[mi][ti];
            let mut vc = [[0.0_f32; 3]; 3];
            for k in 0..3 {
                // Visualize up to 3 channels in RGB; if only 1 channel, show as red-tinted heat,
                // if 4th channel (A) is present add a faint blue-white lift so it's visible too.
                let r = rgba[k][0];
                let g = rgba[k][1];
                let b = rgba[k][2];
                let a_lift = if masks.len() == 4 { rgba[k][3] * 0.35 } else { 0.0 };
                // Lift base dark slate slightly so unmasked geometry remains readable in 3D
                vc[k] = [
                    (0.06 + 0.90 * r + a_lift).min(1.0),
                    (0.06 + 0.90 * g + a_lift).min(1.0),
                    (0.07 + 0.90 * b + a_lift).min(1.0),
                ];
            }
            tri.color_idx = 0;
            tri.vertex_colors = Some(vc);
            tri.texture_idx = None;
        }
    }
    out
}

/// Render the **materials tile**: one swatch per neutral material name showing its colour swatch,
/// name, tint hex, base/coating, roughness, and metalness.
pub fn render_materials_tile(scene: &SceneMesh, width: u32, height: u32) -> RenderedImage {
    let w = width as usize;
    let h = height as usize;
    let bg = [234_u8, 236, 240];
    let mut rgb = vec![0_u8; w * h * 3];
    for px in rgb.chunks_exact_mut(3) {
        px.copy_from_slice(&bg);
    }

    let mats = collect_neutral_materials(scene);
    let scale = if width >= 900 { 2 } else { 1 };
    let title_scale = if width >= 900 { 3 } else { 2 };
    let label_bottom = draw_tile_label_scaled(&mut rgb, w, h, 0, 0, "materials", title_scale);

    // Count pill in top-right corner
    let count_str = format!("{} slot{}", mats.len(), if mats.len() == 1 { "" } else { "s" });
    let cw = count_str.chars().count() * 8 * scale;
    let cx = w.saturating_sub(cw + 12 * scale);
    draw_text(&mut rgb, w, h, cx, 12 * scale, &count_str, scale, [85, 92, 102]);

    if mats.is_empty() {
        draw_text(
            &mut rgb,
            w,
            h,
            16 * scale,
            label_bottom + 24 * scale,
            "no materials",
            scale,
            [90, 96, 104],
        );
        return RenderedImage { width, height, rgb };
    }

    let pad = 12 * scale;
    let top_y = label_bottom + 10 * scale;
    let avail_h = h.saturating_sub(top_y + pad);
    let avail_w = w.saturating_sub(pad * 2);

    // Choose 1 or 2 columns depending on swatch count and available height
    let cols: usize = if mats.len() > 8 && avail_h < 760 * scale {
        2
    } else {
        1
    };
    let rows = mats.len().div_ceil(cols).max(1);
    let gap_x = 10 * scale;
    let gap_y = 8 * scale;
    let col_w = avail_w.saturating_sub(gap_x * (cols - 1)) / cols;
    let max_row_h = if cols == 1 { 74 * scale } else { 62 * scale };
    let min_row_h = 40 * scale;
    let row_h = (avail_h.saturating_sub(gap_y * rows.saturating_sub(1)) / rows)
        .clamp(min_row_h, max_row_h);

    for (idx, m) in mats.iter().enumerate() {
        let col_i = idx / rows;
        let row_i = idx % rows;
        let x0 = pad + col_i * (col_w + gap_x);
        let y0 = top_y + row_i * (row_h + gap_y);
        if y0 + row_h > h {
            break;
        }

        // White card background + subtle border
        draw_rect_fill(&mut rgb, w, h, x0, y0, col_w, row_h, [248, 249, 251]);
        draw_rect_border(&mut rgb, w, h, x0, y0, col_w, row_h, [186, 192, 202]);

        // Solid tint swatch on the left side of the card
        let sw_pad = 6 * scale;
        let sw_h = row_h.saturating_sub(sw_pad * 2).max(16 * scale);
        let sw_w = (sw_h + 12 * scale).min(col_w / 3);
        let sw_x = x0 + sw_pad;
        let sw_y = y0 + sw_pad;
        draw_rect_fill(&mut rgb, w, h, sw_x, sw_y, sw_w, sw_h, [m.tint.r, m.tint.g, m.tint.b]);
        draw_rect_border(&mut rgb, w, h, sw_x, sw_y, sw_w, sw_h, [60, 64, 70]);

        // Text block to the right of the swatch
        let tx = sw_x + sw_w + 10 * scale;
        let max_chars = (x0 + col_w).saturating_sub(tx + 6 * scale) / (8 * scale).max(1);
        let clip_str = |s: &str| -> String {
            if s.chars().count() <= max_chars {
                s.to_string()
            } else if max_chars > 3 {
                let mut t: String = s.chars().take(max_chars - 2).collect();
                t.push_str("..");
                t
            } else {
                s.chars().take(max_chars).collect()
            }
        };

        // Line 1: material name (bold-ish dark ink) + tint hex
        let header = format!("{}  {}", m.name, m.tint.hex);
        let line1_y = y0 + sw_pad + 2 * scale;
        draw_text(
            &mut rgb,
            w,
            h,
            tx,
            line1_y,
            &clip_str(&header),
            scale,
            [24, 28, 34],
        );

        // Line 2: roughness & metalness factors
        let factors = format!("rough {:.2}  metal {:.2}", m.roughness, m.metalness);
        let line2_y = line1_y + 12 * scale;
        if line2_y + 8 * scale < y0 + row_h {
            draw_text(
                &mut rgb,
                w,
                h,
                tx,
                line2_y,
                &clip_str(&factors),
                scale,
                [64, 72, 84],
            );
        }

        // Line 3: base / image / coating metadata
        let meta = match (&m.image, &m.base, &m.coating) {
            (Some(img), _, Some(c)) => format!("image {img} + {c}"),
            (Some(img), _, None) => format!("image {img}"),
            (None, Some(b), Some(c)) => format!("base {b} + {c}"),
            (None, Some(b), None) => format!("base {b}"),
            (None, None, Some(c)) => format!("coating {c}"),
            (None, None, None) => "plain color".to_string(),
        };
        let line3_y = line2_y + 11 * scale;
        if line3_y + 8 * scale < y0 + row_h {
            draw_text(
                &mut rgb,
                w,
                h,
                tx,
                line3_y,
                &clip_str(&meta),
                scale,
                [96, 104, 116],
            );
        }
    }

    RenderedImage { width, height, rgb }
}

/// Render a 512x512 preview tile of the packed `COLOR_0` mask channels with a channel legend strip.
fn render_masks_preview_tile(scene: &SceneMesh, width: u32, height: u32) -> RenderedImage {
    let preview_scene = build_masks_preview_scene(scene, &scene.masks);
    let cfg = RenderConfig::default();
    let frame = SceneFrame::from_scene(&preview_scene, cfg.fov_y_deg, cfg.margin_factor);
    let mut img = render_scene_for_lineup(&preview_scene, frame, width, height, "front left");
    let w = img.width as usize;
    let h = img.height as usize;
    draw_tile_label_scaled(&mut img.rgb, w, h, 0, 0, "masks", 2);

    // Draw bottom legend strip mapping R/G/B/A -> mask name
    const CHAN_TAGS: [(&str, [u8; 3]); 4] = [
        ("R", [220, 64, 64]),
        ("G", [52, 185, 76]),
        ("B", [64, 128, 232]),
        ("A", [180, 180, 190]),
    ];
    let bar_h = 26_usize;
    let bar_y = h.saturating_sub(bar_h);
    draw_rect_fill(&mut img.rgb, w, h, 0, bar_y, w, bar_h, [246, 248, 250]);
    draw_rect_border(&mut img.rgb, w, h, 0, bar_y, w, 1, [176, 182, 190]);
    let mut cx = 10_usize;
    for (i, ch) in scene.masks.iter().enumerate().take(4) {
        let (tag, col) = CHAN_TAGS[i];
        draw_rect_fill(&mut img.rgb, w, h, cx, bar_y + 7, 12, 12, col);
        draw_rect_border(&mut img.rgb, w, h, cx, bar_y + 7, 12, 12, [50, 54, 60]);
        cx += 16;
        let lbl = format!("{tag}:{}", ch.as_str());
        draw_text(&mut img.rgb, w, h, cx, bar_y + 9, &lbl, 1, [30, 34, 40]);
        cx += lbl.chars().count() * 8 + 14;
    }
    img
}

/// Stack two 512-wide tiles vertically into a 512x1024 sheet column.
fn compose_column(top: &RenderedImage, bottom: &RenderedImage) -> RenderedImage {
    let w = top.width.max(bottom.width) as usize;
    let h = (top.height + bottom.height) as usize;
    let mut rgb = vec![214_u8; w * h * 3];
    blit_tile(&mut rgb, w, top, 0, 0);
    blit_tile(&mut rgb, w, bottom, 0, top.height as usize);
    let dy = top.height as usize;
    draw_rect_fill(&mut rgb, w, h, 0, dy, w, 1, [176, 182, 190]);
    RenderedImage {
        width: w as u32,
        height: h as u32,
        rgb,
    }
}

/// Render `style="neutral"` views and sheets (plain studio light, exact tints, `materials` column,
/// no `maps` or `atlas` tiles).
#[allow(clippy::too_many_arguments)]
pub fn render_neutral_mode(
    scene: &SceneMesh,
    moved_scene: Option<&SceneMesh>,
    far_scene: Option<&SceneMesh>,
    far_metrics: Option<FarMetrics>,
    mode: RenderMode,
    beside: Option<&BesideConfig>,
) -> Result<SheetRenderOutput, String> {
    if mode == RenderMode::None {
        return Ok(SheetRenderOutput {
            view: None,
            sheet: None,
            visible_parts: None,
            tile_timings_ms: Vec::new(),
        });
    }

    let neutral_scene = build_neutral_render_scene(scene);
    let neutral_moved = moved_scene.map(build_neutral_render_scene);
    let neutral_far = far_scene.map(build_neutral_render_scene);

    if mode == RenderMode::Tile(TileKind::Materials) {
        let t0 = Instant::now();
        // Run visibility via Film-like ID pass on neutral_scene using SoftwareRenderer
        let id_out = SoftwareRenderer.render_mode_with_far_atlas_and_beside(
            &neutral_scene,
            neutral_moved.as_ref(),
            neutral_far.as_ref(),
            far_metrics,
            None,
            RenderMode::Film(String::new()),
            None,
        )?;
        let mut mat_img = render_materials_tile(scene, 1024, 1024);
        if let Some(b) = beside {
            mat_img = b.prepend_beside(&mat_img);
        }
        let mat_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let mut timings = id_out.tile_timings_ms;
        timings.push(("materials".to_string(), mat_ms));
        return Ok(SheetRenderOutput {
            view: Some(mat_img),
            sheet: None,
            visible_parts: id_out.visible_parts,
            tile_timings_ms: timings,
        });
    }

    if mode == RenderMode::Sheet {
        // Render standard neutral sheet (without `beside` first so `materials` sits before `beside`)
        let mut out = SoftwareRenderer.render_mode_with_far_atlas_and_beside(
            &neutral_scene,
            neutral_moved.as_ref(),
            neutral_far.as_ref(),
            far_metrics,
            None,
            RenderMode::Sheet,
            None,
        )?;
        if let Some(base_sheet) = out.sheet.take() {
            let t_mat = Instant::now();
            let mat_col = if scene.masks.is_empty() {
                render_materials_tile(scene, 512, 1024)
            } else {
                let top = render_materials_tile(scene, 512, 512);
                let bot = render_masks_preview_tile(scene, 512, 512);
                compose_column(&top, &bot)
            };
            out.tile_timings_ms
                .push(("materials".to_string(), t_mat.elapsed().as_secs_f64() * 1000.0));
            let mut combined = compose_side_by_side(&base_sheet, &mat_col);

            if let Some(b) = beside {
                let cfg = RenderConfig::default();
                let frame = SceneFrame::from_scenes(
                    &neutral_scene,
                    neutral_moved.as_ref(),
                    cfg.fov_y_deg,
                    cfg.margin_factor,
                );
                let mut ref_tile = b.fit_to_tile(512, 512);
                draw_tile_label_scaled(&mut ref_tile.rgb, 512, 512, 0, 0, "reference", 2);
                let match_view = match b.view {
                    TileKind::Materials => render_materials_tile(scene, 512, 512),
                    _ => {
                        let view_str = match b.view {
                            TileKind::Front => "front",
                            TileKind::Top => "top",
                            _ => "front left",
                        };
                        let mut v =
                            render_scene_for_lineup(&neutral_scene, frame, 512, 512, view_str);
                        draw_tile_label_scaled(&mut v.rgb, 512, 512, 0, 0, b.view.label(), 2);
                        v
                    }
                };
                let beside_col = compose_column(&ref_tile, &match_view);
                combined = compose_side_by_side(&combined, &beside_col);
            }

            out.sheet = Some(combined);
        }
        return Ok(out);
    }

    SoftwareRenderer.render_mode_with_far_atlas_and_beside(
        &neutral_scene,
        neutral_moved.as_ref(),
        neutral_far.as_ref(),
        far_metrics,
        None,
        mode,
        beside,
    )
}

/// Render a multi-seed or labeled forms lineup in `style="neutral"`.
pub fn render_neutral_labeled_lineup(
    scenes: &[(String, SceneMesh)],
    view: &str,
    beside: Option<&BesideConfig>,
) -> Result<RenderedImage, String> {
    if scenes.is_empty() {
        return Err("lineup: expected at least one scene".to_string());
    }
    let neutral_scenes: Vec<(String, SceneMesh)> = scenes
        .iter()
        .map(|(lbl, sc)| (lbl.clone(), build_neutral_render_scene(sc)))
        .collect();

    let cfg = RenderConfig::default();
    let mut union_bounds = neutral_scenes[0].1.bounds;
    for (_, sc) in &neutral_scenes[1..] {
        union_bounds = union_bounds.union(sc.bounds);
    }
    let mut shared_radius = 0.05_f64;
    for (_, sc) in &neutral_scenes {
        let c = sc.bounds.center();
        for m in &sc.meshes {
            for t in &m.triangles {
                for v in &t.v {
                    let r = v.sub(c).length();
                    if r > shared_radius {
                        shared_radius = r;
                    }
                }
            }
        }
    }
    let half_fov = (cfg.fov_y_deg * 0.5).to_radians();
    let tan_half_fov = half_fov.tan();
    let distance = (shared_radius / half_fov.sin()) * cfg.margin_factor;
    let ortho_half_extent = distance * tan_half_fov;

    let tiles: Vec<(String, RenderedImage)> = neutral_scenes
        .iter()
        .map(|(lbl, sc)| {
            let frame = SceneFrame {
                target: sc.bounds.center(),
                radius: shared_radius,
                distance,
                tan_half_fov,
                ortho_half_extent,
            };
            let img = render_scene_for_lineup(sc, frame, 512, 512, view);
            (lbl.clone(), img)
        })
        .collect();

    let mut strip = compose_lineup_strip(&tiles, 512, 512);
    if let Some(b) = beside {
        strip = b.prepend_beside(&strip);
    }
    Ok(strip)
}
