use std::collections::BTreeSet;

use serde_json::{json, Value};

use crate::anim::Quat;
use crate::bake::PbrTextureSet;
use crate::collision::{write_omi_physics_to_gltf, ResolvedCollider};
use crate::decal::SimpleColorAtlas;
use crate::glow::GlowSpec;
use crate::instancing::{build_instancing_plan, InstancingPlan};
use crate::lightmap::LightmapUvLayout;
use crate::lod::{lod_extras_json, GeneratedLodLevel};
use crate::math::{
    clean_zero_f32, quat_from_axis_angle_deg, quat_from_up_to_dir, round4, Color, Mat3, Vec3,
};
use crate::morph::{sample_morph_track, ResolvedMorphTarget};
use crate::neutral::{
    compute_neutral_mask_colors, neutral_asset_extras_json, neutral_decals_json,
    resolve_neutral_material, NeutralMaterialInfo,
};
use crate::outline::{OutlineMesh, OutlineTriangle};
use crate::painted::PaintedTextureSet;
use crate::scene::{Joint, JointKind, MeshNode, PartMesh, SceneMesh, Triangle};
use crate::texture::{TextureAtlas, TextureSpec};
use crate::toon::{
    part_triangle_is_metal, part_triangle_toon_base_linear, part_triangle_toon_vertex_colors,
    part_uv_bounds, toon_transparent_alpha, ToonConfig, TOON_CONTRACT_VERSION,
};
use crate::transparent::{
    encode_rgba8_png, part_is_cutout, scene_has_optical_features, CutoutPattern,
    OpticalMaterialProps, PbrGltfMatKey,
};

const GLTF_MAGIC: u32 = 0x4654_6C67; // "glTF"
const GLTF_VERSION: u32 = 2;
const CHUNK_JSON: u32 = 0x4E4F_534A; // "JSON"
const CHUNK_BIN: u32 = 0x004E_4942; // "BIN\0"

const ARRAY_BUFFER: u32 = 34962;
const ELEMENT_ARRAY_BUFFER: u32 = 34963;
const COMPONENT_UNSIGNED_SHORT: u32 = 5123;
const COMPONENT_UNSIGNED_INT: u32 = 5125;
const COMPONENT_FLOAT: u32 = 5126;
const MODE_TRIANGLES: u32 = 4;

const SAMPLER_LINEAR: u32 = 9729;
const SAMPLER_LINEAR_MIPMAP_LINEAR: u32 = 9987;
const SAMPLER_CLAMP_TO_EDGE: u32 = 33071;
const SAMPLER_REPEAT: u32 = 10497;

struct PendingAnim {
    node_idx: usize,
    node_name: String,
    joint: Joint,
    base_translation: Vec3,
}

/// Serialize a SceneMesh to glTF 2.0 binary (.glb) bytes, baking any procedural textures on demand.
pub fn export_glb(scene: &SceneMesh) -> Vec<u8> {
    let has_any_tex = scene.meshes.iter().any(|m| !m.textures.is_empty());
    if has_any_tex {
        let (atlas, _) = TextureAtlas::bake_for_scene(scene).unwrap_or_else(|_| (TextureAtlas::empty(), 0.0));
        export_glb_with_atlas(scene, &atlas)
    } else {
        export_glb_with_atlas(scene, &TextureAtlas::empty())
    }
}

/// Optional Slice 19 game-engine export extras (colliders, lightmap UV2, LOD metadata, instancing).
#[derive(Default)]
pub struct GltfGameExtras<'a> {
    pub colliders: &'a [ResolvedCollider],
    pub lightmap_uv: Option<&'a LightmapUvLayout>,
    pub instancing: Option<&'a InstancingPlan>,
    pub lod_levels: &'a [GeneratedLodLevel],
    /// Slice 68 item 3: force dense glTF morph targets instead of sparse accessors.
    pub dense_morphs: bool,
}

/// Serialize a SceneMesh to glTF 2.0 binary (.glb) bytes using a pre-baked `TextureAtlas`.
pub fn export_glb_with_atlas(scene: &SceneMesh, atlas: &TextureAtlas) -> Vec<u8> {
    export_glb_internal(scene, atlas, None, None, None, None, false, &GltfGameExtras::default())
}

pub fn export_glb_with_atlas_and_extras(
    scene: &SceneMesh,
    atlas: &TextureAtlas,
    extras: &GltfGameExtras<'_>,
) -> Vec<u8> {
    export_glb_internal(scene, atlas, None, None, None, None, false, extras)
}

/// Serialize a SceneMesh to glTF 2.0 binary (.glb) bytes using a baked realistic `PbrTextureSet`
/// (single atlas UV `TEXCOORD_0`, MikkTSpace `TANGENT`, shared ORM + baseColor + normal textures).
pub fn export_glb_with_pbr(scene: &SceneMesh, pbr: &PbrTextureSet) -> Vec<u8> {
    export_glb_internal(scene, &TextureAtlas::empty(), Some(pbr), None, None, None, false, &GltfGameExtras::default())
}

pub fn export_glb_with_pbr_and_extras(
    scene: &SceneMesh,
    pbr: &PbrTextureSet,
    extras: &GltfGameExtras<'_>,
) -> Vec<u8> {
    export_glb_internal(scene, &TextureAtlas::empty(), Some(pbr), None, None, None, false, extras)
}

/// Serialize a SceneMesh to glTF 2.0 binary (.glb) bytes using a hand-painted `PaintedTextureSet`.
/// Exports a single JPEG base colour texture with `KHR_materials_unlit` (default) or as a matte lit
/// material (`roughnessFactor: 1.0`, `metallicFactor: 0.0`, no normal map) when `painted.config.lit` is true.
pub fn export_glb_with_painted(scene: &SceneMesh, painted: &PaintedTextureSet) -> Vec<u8> {
    export_glb_internal(scene, &TextureAtlas::empty(), None, Some(painted), None, None, false, &GltfGameExtras::default())
}

pub fn export_glb_with_painted_and_extras(
    scene: &SceneMesh,
    painted: &PaintedTextureSet,
    extras: &GltfGameExtras<'_>,
) -> Vec<u8> {
    export_glb_internal(scene, &TextureAtlas::empty(), None, Some(painted), None, None, false, extras)
}

/// Serialize a SceneMesh to glTF 2.0 binary (.glb) bytes using the versioned toon material
/// contract (`extras.meshwright.toon`) and real-geometry inverted-hull outlines (`KHR_materials_unlit`).
pub fn export_glb_with_toon(
    scene: &SceneMesh,
    config: &ToonConfig,
    outlines: &[OutlineMesh],
) -> Vec<u8> {
    export_glb_internal(
        scene,
        &TextureAtlas::empty(),
        None,
        None,
        Some((config, outlines)),
        None,
        false,
        &GltfGameExtras::default(),
    )
}

/// Serialize a toon SceneMesh to `.glb` with an optional baked colour atlas (for decals / image materials).
pub fn export_glb_with_toon_atlas(
    scene: &SceneMesh,
    config: &ToonConfig,
    outlines: &[OutlineMesh],
    toon_atlas: Option<&SimpleColorAtlas>,
) -> Vec<u8> {
    export_glb_internal(
        scene,
        &TextureAtlas::empty(),
        None,
        None,
        Some((config, outlines)),
        toon_atlas,
        false,
        &GltfGameExtras::default(),
    )
}

pub fn export_glb_with_toon_atlas_and_extras(
    scene: &SceneMesh,
    config: &ToonConfig,
    outlines: &[OutlineMesh],
    toon_atlas: Option<&SimpleColorAtlas>,
    extras: &GltfGameExtras<'_>,
) -> Vec<u8> {
    export_glb_internal(
        scene,
        &TextureAtlas::empty(),
        None,
        None,
        Some((config, outlines)),
        toon_atlas,
        false,
        extras,
    )
}

/// Slice 27c: the flat family with outline shells (a flat look with an ink `outline`).
pub fn export_glb_with_atlas_outlines_and_extras(
    scene: &SceneMesh,
    atlas: &TextureAtlas,
    extras: &GltfGameExtras<'_>,
    config: &ToonConfig,
    outlines: &[OutlineMesh],
) -> Vec<u8> {
    export_glb_internal_ex(scene, atlas, None, None, None, None, false, extras, Some((config, outlines)), None, None)
}

/// Serialize a SceneMesh to glTF 2.0 binary (.glb) bytes in `style="neutral"` mode:
/// geometry, world-scale `TEXCOORD_0`, one plain glTF material per material/palette slot with
/// `extras.meshwright`, zero textures/images, no `KHR_materials_unlit`, and optional packed
/// `COLOR_0` (`VEC4`) vertex-colour masks when `scene.masks` is non-empty.
pub fn export_glb_neutral(scene: &SceneMesh) -> Vec<u8> {
    export_glb_internal(scene, &TextureAtlas::empty(), None, None, None, None, true, &GltfGameExtras::default())
}

pub fn export_glb_neutral_and_extras(
    scene: &SceneMesh,
    extras: &GltfGameExtras<'_>,
) -> Vec<u8> {
    export_glb_internal(scene, &TextureAtlas::empty(), None, None, None, None, true, extras)
}

/// Serialize a SceneMesh using a unified `LookTextureSet` (PBR when `light < 0.85`, unlit painted
/// when `light >= 0.85`), optional inverted-hull outlines when `outline > 0`, and `extras.meshwright.look`.
pub fn export_glb_with_look_and_extras(
    scene: &SceneMesh,
    tex_set: &crate::look_bake::LookTextureSet,
    outlines: &[OutlineMesh],
    extras: &GltfGameExtras<'_>,
) -> Vec<u8> {
    let r = crate::look_bake::scene_bounding_radius(scene);
    let tcfg = tex_set.look.to_toon_config(r);
    let extra_out = if outlines.is_empty() {
        None
    } else {
        Some((&tcfg, outlines))
    };
    let (pbr_opt, painted_opt) = if let Some(ref ps) = tex_set.painted {
        (None, Some(ps))
    } else {
        (Some(&tex_set.pbr), None)
    };
    export_glb_internal_ex(
        scene,
        &TextureAtlas::empty(),
        pbr_opt,
        painted_opt,
        None,
        None,
        false,
        extras,
        extra_out,
        Some(&tex_set.look),
        None,
    )
}

/// Slice 73: Serialize a SceneMesh using `materials="tiled"` (`TiledTextureSet`), with one
/// repeating texture set per material (`TEXCOORD_0`, `WRAP_REPEAT`, mipmapped, MikkTSpace `TANGENT`)
/// and optional low-res model-wide overlay (`TEXCOORD_1`, `occlusionTexture`, `extras.meshwright.overlay`).
pub fn export_glb_with_tiled_and_extras(
    scene: &SceneMesh,
    tiled: &crate::tiled::TiledTextureSet,
    outlines: &[OutlineMesh],
    extras: &GltfGameExtras<'_>,
    look_meta: Option<&crate::look::LookConfig>,
) -> Vec<u8> {
    let tcfg_owned = look_meta.map(|lk| lk.to_toon_config(crate::look_bake::scene_bounding_radius(scene)));
    let extra_out = match (&tcfg_owned, outlines.is_empty()) {
        (Some(tc), false) => Some((tc, outlines)),
        _ => None,
    };
    export_glb_internal_ex(
        scene,
        &TextureAtlas::empty(),
        None,
        None,
        None,
        None,
        false,
        extras,
        extra_out,
        look_meta,
        Some(tiled),
    )
}

fn glow_key_tag(glow: Option<&GlowSpec>) -> String {
    match glow {
        None => String::new(),
        Some(g) => format!("__glow_{}_{:016x}__", g.color.hex, g.strength.to_bits()),
    }
}

fn attach_glow_to_material(
    mat: &mut Value,
    glow: &GlowSpec,
    extensions_used: &mut BTreeSet<&'static str>,
) {
    let lin = glow.emissive_linear();
    if let Some(obj) = mat.as_object_mut() {
        obj.insert(
            "emissiveFactor".to_string(),
            json!([
                clean_zero_f32(lin[0]),
                clean_zero_f32(lin[1]),
                clean_zero_f32(lin[2])
            ]),
        );
        let exts = obj
            .entry("extensions".to_string())
            .or_insert_with(|| json!({}));
        if let Some(ext_obj) = exts.as_object_mut() {
            ext_obj.insert(
                "KHR_materials_emissive_strength".to_string(),
                json!({ "emissiveStrength": clean_zero_f32(glow.strength as f32) }),
            );
        }
    }
    extensions_used.insert("KHR_materials_emissive_strength");
}

fn bake_toon_cutout_mask_png(
    pat: &CutoutPattern,
    scale: f64,
    uv_bounds: (f64, f64, f64, f64),
) -> Vec<u8> {
    const SZ: u32 = 256;
    let (u_min, u_max, v_min, v_max) = uv_bounds;
    let u_span = (u_max - u_min).max(1e-6);
    let v_span = (v_max - v_min).max(1e-6);
    let rgb = vec![255_u8; (SZ as usize) * (SZ as usize) * 3];
    let mut alpha = vec![255_u8; (SZ as usize) * (SZ as usize)];
    for py in 0..SZ {
        let nv_up = 1.0 - ((py as f64 + 0.5) / (SZ as f64));
        let v_m = v_min + nv_up * v_span;
        let row = (py as usize) * (SZ as usize);
        for px in 0..SZ {
            let nu = (px as f64 + 0.5) / (SZ as f64);
            let u_m = u_min + nu * u_span;
            if !pat.is_solid(u_m, v_m, nu, nv_up, scale) {
                alpha[row + (px as usize)] = 0;
            }
        }
    }
    encode_rgba8_png(SZ, SZ, &rgb, &alpha).expect("toon cutout mask PNG encode")
}

fn toon_extras_json(config: &ToonConfig, is_metal: bool, is_outline: bool) -> Value {
    json!({
        "meshwright": {
            "toon": {
                "version": TOON_CONTRACT_VERSION,
                "bands": config.bands,
                "shadow_color": config.shadow.hex,
                "shadow_amount": round4(config.shadow_amount),
                "rim": round4(config.rim),
                "metal": is_metal,
                "outline": is_outline
            }
        }
    })
}

fn export_glb_internal(
    scene: &SceneMesh,
    atlas: &TextureAtlas,
    pbr: Option<&PbrTextureSet>,
    painted: Option<&PaintedTextureSet>,
    toon: Option<(&ToonConfig, &[OutlineMesh])>,
    toon_atlas: Option<&SimpleColorAtlas>,
    neutral: bool,
    game_extras: &GltfGameExtras<'_>,
) -> Vec<u8> {
    export_glb_internal_ex(
        scene,
        atlas,
        pbr,
        painted,
        toon,
        toon_atlas,
        neutral,
        game_extras,
        None,
        None,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn export_glb_internal_ex(
    scene: &SceneMesh,
    atlas: &TextureAtlas,
    pbr: Option<&PbrTextureSet>,
    painted: Option<&PaintedTextureSet>,
    toon: Option<(&ToonConfig, &[OutlineMesh])>,
    toon_atlas: Option<&SimpleColorAtlas>,
    neutral: bool,
    game_extras: &GltfGameExtras<'_>,
    extra_outlines: Option<(&ToonConfig, &[OutlineMesh])>,
    look_meta: Option<&crate::look::LookConfig>,
    tiled: Option<&crate::tiled::TiledTextureSet>,
) -> Vec<u8> {
    let mut bin: Vec<u8> = Vec::new();
    let mut buffer_views: Vec<Value> = Vec::new();
    let mut accessors: Vec<Value> = Vec::new();
    let mut materials: Vec<Value> = Vec::new();
    let mut material_keys: Vec<(String, String)> = Vec::new();
    let mut neutral_mat_keys: Vec<String> = Vec::new();
    let neutral_masks = if neutral && !scene.masks.is_empty() {
        Some(compute_neutral_mask_colors(scene, &scene.masks))
    } else {
        None
    };
    let mut meshes: Vec<Value> = Vec::new();
    let mut images: Vec<Value> = Vec::new();
    let mut textures: Vec<Value> = Vec::new();
    let mut samplers: Vec<Value> = Vec::new();
    let mut toon_outline_mat_idx: Option<usize> = None;
    let mut extensions_used: BTreeSet<&'static str> = BTreeSet::new();
    let pbr_has_optical = pbr.is_some()
        && (scene_has_optical_features(scene) || crate::principled::scene_has_extensions(scene));
    let painted_has_optical =
        painted.is_some() && (scene_has_optical_features(scene) || scene.has_glow());
    let mut pbr_mat_keys: Vec<(PbrGltfMatKey, Option<GlowSpec>)> = Vec::new();
    let mut flat_simple_atlas_tex_idx: Option<usize> = None;
    let mut toon_simple_atlas_tex_idx: Option<usize> = None;
    let mut tiled_overlay_meta: Option<Value> = None;

    if let Some(tiled_set) = tiled {
        // Sampler 0: REPEAT + LINEAR_MIPMAP_LINEAR for all repeating tile textures.
        let repeat_sampler = samplers.len();
        samplers.push(json!({
            "magFilter": SAMPLER_LINEAR,
            "minFilter": SAMPLER_LINEAR_MIPMAP_LINEAR,
            "wrapS": SAMPLER_REPEAT,
            "wrapT": SAMPLER_REPEAT
        }));

        // Optional Sampler 1 + overlay & occlusion textures (CLAMP_TO_EDGE, TEXCOORD_1).
        let (ov_tex_idx, occ_tex_idx): (Option<usize>, Option<usize>) =
            if let Some(ref ov) = tiled_set.overlay {
                let clamp_sampler = samplers.len();
                samplers.push(json!({
                    "magFilter": SAMPLER_LINEAR,
                    "minFilter": SAMPLER_LINEAR_MIPMAP_LINEAR,
                    "wrapS": SAMPLER_CLAMP_TO_EDGE,
                    "wrapT": SAMPLER_CLAMP_TO_EDGE
                }));

                // Embed overlay JPEG (multiply_2x light/edges/wear/grime).
                align4(&mut bin);
                let ov_off = bin.len();
                bin.extend_from_slice(&ov.overlay_jpeg);
                let ov_bv = buffer_views.len();
                buffer_views.push(json!({
                    "buffer": 0,
                    "byteOffset": ov_off,
                    "byteLength": ov.overlay_jpeg.len()
                }));
                let ov_img_idx = images.len();
                let ov_name = format!("{}_overlay", scene.asset_name);
                images.push(json!({
                    "name": ov_name,
                    "bufferView": ov_bv,
                    "mimeType": "image/jpeg"
                }));
                let ov_t = textures.len();
                textures.push(json!({
                    "name": ov_name,
                    "sampler": clamp_sampler,
                    "source": ov_img_idx
                }));

                // Embed occlusion JPEG (R = baked AO/crevice shadow, G = wear, B = grime).
                align4(&mut bin);
                let occ_off = bin.len();
                bin.extend_from_slice(&ov.occlusion_jpeg);
                let occ_bv = buffer_views.len();
                buffer_views.push(json!({
                    "buffer": 0,
                    "byteOffset": occ_off,
                    "byteLength": ov.occlusion_jpeg.len()
                }));
                let occ_img_idx = images.len();
                let occ_name = format!("{}_occlusion", scene.asset_name);
                images.push(json!({
                    "name": occ_name,
                    "bufferView": occ_bv,
                    "mimeType": "image/jpeg"
                }));
                let occ_t = textures.len();
                textures.push(json!({
                    "name": occ_name,
                    "sampler": clamp_sampler,
                    "source": occ_img_idx
                }));

                tiled_overlay_meta = Some(json!({
                    "version": 1,
                    "texture": ov_t,
                    "occlusion_texture": occ_t,
                    "texCoord": 1,
                    "blend": "multiply_2x",
                    "lit": ov.lit,
                    "includes_occlusion": ov.includes_occlusion,
                    "size": ov.size,
                    "px_per_m": (ov.px_per_m * 10.0).round() / 10.0
                }));
                (Some(ov_t), Some(occ_t))
            } else {
                (None, None)
            };

        let embed_tex = |name: String,
                         bytes: &[u8],
                         mime: &str,
                         sampler: usize,
                         bin: &mut Vec<u8>,
                         buffer_views: &mut Vec<Value>,
                         images: &mut Vec<Value>,
                         textures: &mut Vec<Value>|
         -> usize {
            align4(bin);
            let off = bin.len();
            bin.extend_from_slice(bytes);
            let bv = buffer_views.len();
            buffer_views.push(json!({
                "buffer": 0,
                "byteOffset": off,
                "byteLength": bytes.len()
            }));
            let img_idx = images.len();
            images.push(json!({
                "name": name,
                "bufferView": bv,
                "mimeType": mime
            }));
            let t_idx = textures.len();
            textures.push(json!({
                "name": name,
                "sampler": sampler,
                "source": img_idx
            }));
            t_idx
        };

        // Embed one repeating texture set & one glTF material per TiledMaterial.
        for tile in &tiled_set.tiles {
            let (bc_bytes, bc_mime): (&[u8], &str) = match &tile.base_color_rgba_png {
                Some(png) => (png.as_slice(), "image/png"),
                None => (tile.base_color_jpeg.as_slice(), "image/jpeg"),
            };
            let bc_tex = embed_tex(
                format!("{}_base_color", tile.name),
                bc_bytes,
                bc_mime,
                repeat_sampler,
                &mut bin,
                &mut buffer_views,
                &mut images,
                &mut textures,
            );
            let nrm_tex = embed_tex(
                format!("{}_normal", tile.name),
                &tile.normal_png,
                "image/png",
                repeat_sampler,
                &mut bin,
                &mut buffer_views,
                &mut images,
                &mut textures,
            );
            let orm_tex = tile.orm_jpeg.as_ref().map(|bytes| {
                embed_tex(
                    format!("{}_orm", tile.name),
                    bytes,
                    "image/jpeg",
                    repeat_sampler,
                    &mut bin,
                    &mut buffer_views,
                    &mut images,
                    &mut textures,
                )
            });

            let mut pbr_mr = if tiled_set.is_painted {
                json!({
                    "baseColorFactor": [1.0_f32, 1.0_f32, 1.0_f32, 1.0_f32],
                    "baseColorTexture": { "index": bc_tex, "texCoord": 0 },
                    "metallicFactor": 0.0_f32,
                    "roughnessFactor": 1.0_f32
                })
            } else {
                let mut o = json!({
                    "baseColorFactor": [1.0_f32, 1.0_f32, 1.0_f32, 1.0_f32],
                    "baseColorTexture": { "index": bc_tex, "texCoord": 0 },
                    "metallicFactor": 1.0_f32,
                    "roughnessFactor": 1.0_f32
                });
                if let Some(ot) = orm_tex {
                    o["metallicRoughnessTexture"] = json!({ "index": ot, "texCoord": 0 });
                }
                o
            };
            let _ = &mut pbr_mr;

            let mut mat_json = json!({
                "name": tile.name,
                "pbrMetallicRoughness": pbr_mr,
                "normalTexture": { "index": nrm_tex, "texCoord": 0, "scale": 1.0_f32 }
            });

            if let Some(occ_t) = occ_tex_idx {
                mat_json["occlusionTexture"] = json!({
                    "index": occ_t,
                    "texCoord": 1,
                    "strength": 1.0_f32
                });
            } else if let Some(ot) = orm_tex {
                mat_json["occlusionTexture"] = json!({
                    "index": ot,
                    "texCoord": 0,
                    "strength": 1.0_f32
                });
            }

            if tile.is_cutout {
                mat_json["alphaMode"] = json!("MASK");
                mat_json["alphaCutoff"] = json!(0.5_f32);
                mat_json["doubleSided"] = json!(true);
            } else if tile.is_transparent {
                mat_json["alphaMode"] = json!("BLEND");
                extensions_used.insert("KHR_materials_transmission");
                extensions_used.insert("KHR_materials_ior");
                let exts = mat_json
                    .as_object_mut()
                    .unwrap()
                    .entry("extensions".to_string())
                    .or_insert_with(|| json!({}));
                if let Some(eobj) = exts.as_object_mut() {
                    eobj.insert(
                        "KHR_materials_transmission".to_string(),
                        json!({ "transmissionFactor": round4(tile.clarity) }),
                    );
                    eobj.insert(
                        "KHR_materials_ior".to_string(),
                        json!({ "ior": round4(tile.ior as f64) }),
                    );
                }
            }

            if tiled_set.is_painted && !tiled_set.lit {
                extensions_used.insert("KHR_materials_unlit");
                let exts = mat_json
                    .as_object_mut()
                    .unwrap()
                    .entry("extensions".to_string())
                    .or_insert_with(|| json!({}));
                if let Some(eobj) = exts.as_object_mut() {
                    eobj.insert("KHR_materials_unlit".to_string(), json!({}));
                }
            }

            if tile.has_clearcoat && !tiled_set.is_painted {
                extensions_used.insert("KHR_materials_clearcoat");
                let exts = mat_json
                    .as_object_mut()
                    .unwrap()
                    .entry("extensions".to_string())
                    .or_insert_with(|| json!({}));
                if let Some(eobj) = exts.as_object_mut() {
                    eobj.insert(
                        "KHR_materials_clearcoat".to_string(),
                        json!({
                            "clearcoatFactor": clean_zero_f32(tile.clearcoat_factor),
                            "clearcoatRoughnessFactor": clean_zero_f32(tile.clearcoat_roughness)
                        }),
                    );
                }
            }

            if let Some(ref g) = tile.glow {
                attach_glow_to_material(&mut mat_json, g, &mut extensions_used);
            }

            if let (Some(_ov_t), Some(ref ov_meta)) = (ov_tex_idx, &tiled_overlay_meta) {
                mat_json["extras"] = json!({
                    "meshwright": {
                        "overlay": ov_meta
                    }
                });
            }

            materials.push(mat_json);
        }
    } else if let Some(painted_set) = painted {
        // Embed the single hand-painted base colour (JPEG, or lossless RGBA PNG when cutouts exist)
        // with CLAMP_TO_EDGE mipmapped sampler.
        samplers.push(json!({
            "magFilter": SAMPLER_LINEAR,
            "minFilter": SAMPLER_LINEAR_MIPMAP_LINEAR,
            "wrapS": SAMPLER_CLAMP_TO_EDGE,
            "wrapT": SAMPLER_CLAMP_TO_EDGE
        }));
        let (bc_bytes, bc_mime): (&[u8], &str) = match &painted_set.base_color_rgba_png {
            Some(png_bytes) => (png_bytes.as_slice(), "image/png"),
            None => (painted_set.base_color_jpeg.as_slice(), "image/jpeg"),
        };
        align4(&mut bin);
        let img_offset = bin.len();
        bin.extend_from_slice(bc_bytes);
        let img_bv = buffer_views.len();
        buffer_views.push(json!({
            "buffer": 0,
            "byteOffset": img_offset,
            "byteLength": bc_bytes.len()
        }));
        let tex_name = format!("{}_painted", scene.asset_name);
        images.push(json!({
            "name": tex_name,
            "bufferView": img_bv,
            "mimeType": bc_mime
        }));
        textures.push(json!({
            "name": tex_name,
            "sampler": 0,
            "source": 0
        }));
        if !painted_has_optical {
            if !painted_set.config.lit {
                extensions_used.insert("KHR_materials_unlit");
            }
            if painted_set.config.lit {
                materials.push(json!({
                    "name": format!("{}_painted", scene.asset_name),
                    "pbrMetallicRoughness": {
                        "baseColorFactor": [1.0_f32, 1.0_f32, 1.0_f32, 1.0_f32],
                        "baseColorTexture": { "index": 0 },
                        "metallicFactor": 0.0_f32,
                        "roughnessFactor": 1.0_f32
                    }
                }));
            } else {
                materials.push(json!({
                    "name": format!("{}_painted", scene.asset_name),
                    "pbrMetallicRoughness": {
                        "baseColorFactor": [1.0_f32, 1.0_f32, 1.0_f32, 1.0_f32],
                        "baseColorTexture": { "index": 0 },
                        "metallicFactor": 0.0_f32,
                        "roughnessFactor": 1.0_f32
                    },
                    "extensions": {
                        "KHR_materials_unlit": {}
                    }
                }));
            }
        }
    } else if let Some(pbr_set) = pbr {
        // Embed the single PBR texture set: 0 = baseColor (JPEG, or RGBA PNG when cutouts exist),
        // 1 = ORM (JPEG, shared by occlusion & metallicRoughness), 2 = normal (PNG),
        // using one CLAMP_TO_EDGE mipmapped sampler.
        samplers.push(json!({
            "magFilter": SAMPLER_LINEAR,
            "minFilter": SAMPLER_LINEAR_MIPMAP_LINEAR,
            "wrapS": SAMPLER_CLAMP_TO_EDGE,
            "wrapT": SAMPLER_CLAMP_TO_EDGE
        }));
        let (bc_bytes, bc_mime): (&[u8], &str) = match &pbr_set.base_color_rgba_png {
            Some(png_bytes) => (png_bytes.as_slice(), "image/png"),
            None => (pbr_set.base_color_jpeg.as_slice(), "image/jpeg"),
        };
        let maps: [(&str, &[u8], &str); 3] = [
            ("base_color", bc_bytes, bc_mime),
            ("orm", &pbr_set.orm_jpeg, "image/jpeg"),
            ("normal", &pbr_set.normal_png, "image/png"),
        ];
        for (suffix, bytes, mime) in maps {
            align4(&mut bin);
            let img_offset = bin.len();
            bin.extend_from_slice(bytes);
            let img_bv = buffer_views.len();
            buffer_views.push(json!({
                "buffer": 0,
                "byteOffset": img_offset,
                "byteLength": bytes.len()
            }));
            let img_idx = images.len();
            let tex_name = format!("{}_{}", scene.asset_name, suffix);
            images.push(json!({
                "name": tex_name,
                "bufferView": img_bv,
                "mimeType": mime
            }));
            textures.push(json!({
                "name": tex_name,
                "sampler": 0,
                "source": img_idx
            }));
        }
        if !pbr_has_optical {
            materials.push(json!({
                "name": format!("{}_pbr", scene.asset_name),
                "pbrMetallicRoughness": {
                    "baseColorFactor": [1.0_f32, 1.0_f32, 1.0_f32, 1.0_f32],
                    "baseColorTexture": { "index": 0 },
                    "metallicFactor": 1.0_f32,
                    "roughnessFactor": 1.0_f32,
                    "metallicRoughnessTexture": { "index": 1 }
                },
                "occlusionTexture": { "index": 1, "strength": 1.0_f32 },
                "normalTexture": { "index": 2, "scale": 1.0_f32 }
            }));
        }
    } else if !atlas.is_empty() {
        // Embed each unique baked texture PNG/JPEG once (shared sampler with REPEAT + LINEAR_MIPMAP_LINEAR).
        if !atlas.textures.is_empty() {
            samplers.push(json!({
                "magFilter": SAMPLER_LINEAR,
                "minFilter": SAMPLER_LINEAR_MIPMAP_LINEAR,
                "wrapS": SAMPLER_REPEAT,
                "wrapT": SAMPLER_REPEAT
            }));
            for baked in &atlas.textures {
                align4(&mut bin);
                let img_offset = bin.len();
                bin.extend_from_slice(&baked.image_bytes);
                let img_len = baked.image_bytes.len();
                let img_bv = buffer_views.len();
                buffer_views.push(json!({
                    "buffer": 0,
                    "byteOffset": img_offset,
                    "byteLength": img_len
                }));
                let img_idx = images.len();
                images.push(json!({
                    "name": baked.name,
                    "bufferView": img_bv,
                    "mimeType": baked.mime_type
                }));
                textures.push(json!({
                    "name": baked.name,
                    "sampler": 0,
                    "source": img_idx
                }));
            }
        }
        if let Some(ref sa) = atlas.simple_atlas {
            let samp_idx = samplers.len();
            samplers.push(json!({
                "magFilter": SAMPLER_LINEAR,
                "minFilter": SAMPLER_LINEAR_MIPMAP_LINEAR,
                "wrapS": SAMPLER_CLAMP_TO_EDGE,
                "wrapT": SAMPLER_CLAMP_TO_EDGE
            }));
            align4(&mut bin);
            let img_offset = bin.len();
            bin.extend_from_slice(&sa.base_color_jpeg);
            let img_bv = buffer_views.len();
            buffer_views.push(json!({
                "buffer": 0,
                "byteOffset": img_offset,
                "byteLength": sa.base_color_jpeg.len()
            }));
            let img_idx = images.len();
            let tex_name = format!("{}_decal_atlas", scene.asset_name);
            images.push(json!({
                "name": tex_name,
                "bufferView": img_bv,
                "mimeType": "image/jpeg"
            }));
            let tex_idx = textures.len();
            textures.push(json!({
                "name": tex_name,
                "sampler": samp_idx,
                "source": img_idx
            }));
            flat_simple_atlas_tex_idx = Some(tex_idx);
        }
    }
    if toon.is_some() {
        if let Some(sa) = toon_atlas {
            let samp_idx = samplers.len();
            samplers.push(json!({
                "magFilter": SAMPLER_LINEAR,
                "minFilter": SAMPLER_LINEAR_MIPMAP_LINEAR,
                "wrapS": SAMPLER_CLAMP_TO_EDGE,
                "wrapT": SAMPLER_CLAMP_TO_EDGE
            }));
            align4(&mut bin);
            let img_offset = bin.len();
            bin.extend_from_slice(&sa.base_color_jpeg);
            let img_bv = buffer_views.len();
            buffer_views.push(json!({
                "buffer": 0,
                "byteOffset": img_offset,
                "byteLength": sa.base_color_jpeg.len()
            }));
            let img_idx = images.len();
            let tex_name = format!("{}_toon_atlas", scene.asset_name);
            images.push(json!({
                "name": tex_name,
                "bufferView": img_bv,
                "mimeType": "image/jpeg"
            }));
            let tex_idx = textures.len();
            textures.push(json!({
                "name": tex_name,
                "sampler": samp_idx,
                "source": img_idx
            }));
            toon_simple_atlas_tex_idx = Some(tex_idx);
        }
    }

    // Compute mesh-instancing plan (reusing precomputed plan from lib.rs if provided).
    // In tiled mode, each mesh carries its own seeded piece UV offset and/or unique overlay UV2,
    // so keep a 1-to-1 mesh plan so boards, roof courses and walls never share one overlay patch.
    let is_flat_textured =
        !neutral && tiled.is_none() && pbr.is_none() && painted.is_none() && toon.is_none();
    let owned_inst_plan;
    let inst_plan: &InstancingPlan = if tiled.is_some() {
        let n = scene.meshes.len();
        owned_inst_plan = InstancingPlan {
            groups: (0..n)
                .map(|i| crate::instancing::InstanceGroup {
                    rep_mesh_idx: i,
                    members: vec![i],
                    is_instanced: false,
                })
                .collect(),
            mesh_to_group: (0..n).collect(),
            total_mesh_nodes: n,
            unique_meshes: n,
            meshes_saved: 0,
        };
        &owned_inst_plan
    } else {
        match game_extras.instancing {
            Some(p) => p,
            None => {
                owned_inst_plan = build_instancing_plan(scene, is_flat_textured);
                &owned_inst_plan
            }
        }
    };

    // Map unskinned PartMesh indices to glTF mesh indices (skinned parts merge under their skeleton;
    // instanced duplicates share their representative's glTF mesh index).
    let mut unskinned_gltf_mesh_idx: Vec<Option<usize>> = vec![None; scene.meshes.len()];
    let mut next_gltf_mesh = 0_usize;
    for g in &inst_plan.groups {
        let rep = g.rep_mesh_idx;
        if scene.meshes[rep].skin_data.is_none() {
            let gid = next_gltf_mesh;
            next_gltf_mesh += 1;
            for &mi in &g.members {
                unskinned_gltf_mesh_idx[mi] = Some(gid);
            }
        }
    }

    // First walk the hierarchy to build unskinned glTF nodes, record each mesh's local origin offset,
    // track node indices per PartMesh (for morph animations), and collect joint animations.
    let mut nodes: Vec<Value> = vec![Value::Null]; // node 0 = asset root
    let mut mesh_origins: Vec<Vec3> = vec![Vec3::ZERO; scene.meshes.len()];
    let mut mesh_node_indices: Vec<Vec<usize>> = vec![Vec::new(); scene.meshes.len()];
    let mut pending_anims: Vec<PendingAnim> = Vec::new();

    let mut root_child_indices = Vec::with_capacity(scene.root_children.len() + scene.skeletons.len());
    for child in &scene.root_children {
        if let Some(idx) = push_mesh_node(
            child,
            Vec3::ZERO,
            scene,
            inst_plan,
            &unskinned_gltf_mesh_idx,
            &mut nodes,
            &mut mesh_origins,
            &mut mesh_node_indices,
            &mut pending_anims,
        ) {
            root_child_indices.push(idx);
        }
    }

    // Serialize each unique unskinned part mesh (instanced groups write once in canonical local space;
    // non-instanced parts write identically to prior slices).
    for (mesh_idx, raw_part_mesh) in scene.meshes.iter().enumerate() {
        if unskinned_gltf_mesh_idx[mesh_idx].is_none() {
            continue;
        }
        let g_idx = inst_plan.mesh_to_group[mesh_idx];
        if inst_plan.groups[g_idx].rep_mesh_idx != mesh_idx {
            continue;
        }
        let is_instanced = inst_plan.groups[g_idx].is_instanced;
        let local_pm_owned: Option<PartMesh> = if is_instanced {
            Some(transform_part_mesh_to_local(raw_part_mesh))
        } else {
            None
        };
        let part_mesh: &PartMesh = local_pm_owned.as_ref().unwrap_or(raw_part_mesh);
        let origin = if is_instanced {
            Vec3::ZERO
        } else {
            mesh_origins[mesh_idx]
        };
        let part_uv1 = tiled
            .and_then(|ts| ts.overlay.as_ref().map(|ov| ov.layout.atlas_uvs[mesh_idx].as_slice()))
            .or_else(|| game_extras.lightmap_uv.map(|lm| lm.uv1[mesh_idx].as_slice()));
        let mut primitives: Vec<Value> = Vec::new();
        let mut prim_tris: Vec<Option<Vec<usize>>> = Vec::new();

        if let Some(tiled_set) = tiled {
            if !part_mesh.triangles.is_empty() {
                let mut grouped: Vec<(usize, Vec<usize>)> = Vec::new();
                for ti in 0..part_mesh.triangles.len() {
                    let tid = tiled_set.tri_tile_idx[mesh_idx][ti];
                    if let Some(entry) = grouped.iter_mut().find(|(k, _)| *k == tid) {
                        entry.1.push(ti);
                    } else {
                        grouped.push((tid, vec![ti]));
                    }
                }
                for (tid, tri_indices) in grouped {
                    primitives.push(write_pbr_primitive_indexed_colored(
                        &part_mesh.triangles,
                        &tiled_set.tile_uvs[mesh_idx],
                        &tiled_set.tangents[mesh_idx],
                        &tiled_set.vertex_colors[mesh_idx],
                        &tri_indices,
                        origin,
                        tid,
                        part_mesh.is_smooth,
                        &mut bin,
                        &mut buffer_views,
                        &mut accessors,
                    ));
                    prim_tris.push(Some(tri_indices));
                }
            }
            if let Some((out_cfg, out_meshes)) = extra_outlines {
                if let Some(om) = out_meshes.iter().find(|o| o.part_idx == mesh_idx) {
                    if !om.triangles.is_empty() {
                        let out_mat_idx = match toon_outline_mat_idx {
                            Some(idx) => idx,
                            None => {
                                let idx = materials.len();
                                let olin = out_cfg.outline_color.to_linear_rgb();
                                extensions_used.insert("KHR_materials_unlit");
                                materials.push(json!({
                                    "name": "toon_outline",
                                    "pbrMetallicRoughness": {
                                        "baseColorFactor": [
                                            clean_zero_f32(olin[0]),
                                            clean_zero_f32(olin[1]),
                                            clean_zero_f32(olin[2]),
                                            1.0_f32
                                        ],
                                        "metallicFactor": 0.0_f32,
                                        "roughnessFactor": 1.0_f32
                                    },
                                    "extensions": { "KHR_materials_unlit": {} },
                                    "extras": toon_extras_json(out_cfg, false, true)
                                }));
                                toon_outline_mat_idx = Some(idx);
                                idx
                            }
                        };
                        primitives.push(write_outline_primitive(
                            &om.triangles,
                            origin,
                            out_mat_idx,
                            None,
                            &mut bin,
                            &mut buffer_views,
                            &mut accessors,
                        ));
                        prim_tris.push(None);
                    }
                }
            }
            attach_uv1_and_morphs_to_primitives(
                &mut primitives,
                &prim_tris,
                part_uv1,
                &part_mesh.morph_targets,
                scene.dense_morphs,
                &mut bin,
                &mut buffer_views,
                &mut accessors,
            );
            let mut mesh_obj = serde_json::Map::new();
            mesh_obj.insert("name".to_string(), json!(part_mesh.name));
            mesh_obj.insert("primitives".to_string(), json!(primitives));
            attach_mesh_morph_metadata(&mut mesh_obj, &part_mesh.morph_targets);
            meshes.push(Value::Object(mesh_obj));
            continue;
        }

        if neutral {
            if !part_mesh.triangles.is_empty() {
                let mut grouped: Vec<(NeutralMaterialInfo, Vec<usize>)> = Vec::new();
                for ti in 0..part_mesh.triangles.len() {
                    let info = resolve_neutral_material(part_mesh, ti);
                    let key = info.slot_key();
                    if let Some(entry) = grouped.iter_mut().find(|(k, _)| k.slot_key() == key) {
                        entry.1.push(ti);
                    } else {
                        grouped.push((info, vec![ti]));
                    }
                }
                let part_mask_cols = neutral_masks.as_ref().map(|m| m[mesh_idx].as_slice());
                for (info, tri_indices) in grouped {
                    let key = info.slot_key();
                    let mat_idx = match neutral_mat_keys.iter().position(|k| k == &key) {
                        Some(idx) => idx,
                        None => {
                            let idx = materials.len();
                            neutral_mat_keys.push(key);
                            materials.push(info.to_gltf_json(&mut extensions_used));
                            idx
                        }
                    };
                    primitives.push(write_neutral_primitive_indexed(
                        &part_mesh.triangles,
                        &tri_indices,
                        part_mask_cols,
                        origin,
                        mat_idx,
                        part_mesh.is_smooth,
                        &mut bin,
                        &mut buffer_views,
                        &mut accessors,
                    ));
                    prim_tris.push(Some(tri_indices));
                }
            }
            attach_uv1_and_morphs_to_primitives(
                &mut primitives,
                &prim_tris,
                part_uv1,
                &part_mesh.morph_targets,
                scene.dense_morphs || game_extras.dense_morphs,
                &mut bin,
                &mut buffer_views,
                &mut accessors,
            );
            let mut mesh_obj = serde_json::Map::new();
            mesh_obj.insert("name".to_string(), json!(part_mesh.name));
            mesh_obj.insert("primitives".to_string(), json!(primitives));
            if !part_mesh.decals.is_empty() {
                mesh_obj.insert(
                    "extras".to_string(),
                    json!({
                        "meshwright": {
                            "decals": neutral_decals_json(&part_mesh.decals, None)
                        }
                    }),
                );
            }
            attach_mesh_morph_metadata(&mut mesh_obj, &part_mesh.morph_targets);
            meshes.push(Value::Object(mesh_obj));
            continue;
        }

        if let Some(painted_set) = painted {
            if !part_mesh.triangles.is_empty() {
                if !painted_has_optical {
                    primitives.push(write_painted_primitive(
                        &part_mesh.triangles,
                        &painted_set.layout.atlas_uvs[mesh_idx],
                        origin,
                        0,
                        part_mesh.is_smooth,
                        &mut bin,
                        &mut buffer_views,
                        &mut accessors,
                    ));
                    prim_tris.push(Some((0..part_mesh.triangles.len()).collect()));
                } else {
                    let thick = painted_set
                        .part_thickness_m
                        .get(mesh_idx)
                        .copied()
                        .unwrap_or(0.01);
                    let mut grouped: Vec<((PbrGltfMatKey, Option<GlowSpec>), Vec<usize>)> =
                        Vec::new();
                    for ti in 0..part_mesh.triangles.len() {
                        let key = (
                            PbrGltfMatKey::from_material_opt(
                                part_mesh.triangle_material(ti),
                                thick,
                            ),
                            part_mesh.effective_glow(ti).cloned(),
                        );
                        if let Some(entry) = grouped.iter_mut().find(|(k, _)| k == &key) {
                            entry.1.push(ti);
                        } else {
                            grouped.push((key, vec![ti]));
                        }
                    }
                    for (key, tri_indices) in grouped {
                        let mat_idx = match pbr_mat_keys.iter().position(|k| k == &key) {
                            Some(idx) => idx,
                            None => {
                                let idx = materials.len();
                                pbr_mat_keys.push(key.clone());
                                let mut mat_json = key.0.to_painted_gltf_material(
                                    &scene.asset_name,
                                    idx,
                                    painted_set.config.lit,
                                    &mut extensions_used,
                                );
                                if let Some(ref g) = key.1 {
                                    attach_glow_to_material(&mut mat_json, g, &mut extensions_used);
                                }
                                materials.push(mat_json);
                                idx
                            }
                        };
                        primitives.push(write_painted_primitive_indexed(
                            &part_mesh.triangles,
                            &painted_set.layout.atlas_uvs[mesh_idx],
                            &tri_indices,
                            origin,
                            mat_idx,
                            part_mesh.is_smooth,
                            &mut bin,
                            &mut buffer_views,
                            &mut accessors,
                        ));
                        prim_tris.push(Some(tri_indices));
                    }
                }
            }
            if let Some((out_cfg, out_meshes)) = extra_outlines {
                if let Some(om) = out_meshes.iter().find(|o| o.part_idx == mesh_idx) {
                    if !om.triangles.is_empty() {
                        let out_mat_idx = match toon_outline_mat_idx {
                            Some(idx) => idx,
                            None => {
                                let idx = materials.len();
                                let olin = out_cfg.outline_color.to_linear_rgb();
                                extensions_used.insert("KHR_materials_unlit");
                                materials.push(json!({
                                    "name": "toon_outline",
                                    "pbrMetallicRoughness": {
                                        "baseColorFactor": [
                                            clean_zero_f32(olin[0]),
                                            clean_zero_f32(olin[1]),
                                            clean_zero_f32(olin[2]),
                                            1.0_f32
                                        ],
                                        "metallicFactor": 0.0_f32,
                                        "roughnessFactor": 1.0_f32
                                    },
                                    "extensions": { "KHR_materials_unlit": {} },
                                    "extras": toon_extras_json(out_cfg, false, true)
                                }));
                                toon_outline_mat_idx = Some(idx);
                                idx
                            }
                        };
                        primitives.push(write_outline_primitive(
                            &om.triangles,
                            origin,
                            out_mat_idx,
                            None,
                            &mut bin,
                            &mut buffer_views,
                            &mut accessors,
                        ));
                        prim_tris.push(None);
                    }
                }
            }
            attach_uv1_and_morphs_to_primitives(
                &mut primitives,
                &prim_tris,
                part_uv1,
                &part_mesh.morph_targets,
                scene.dense_morphs || game_extras.dense_morphs,
                &mut bin,
                &mut buffer_views,
                &mut accessors,
            );
            let mut mesh_obj = serde_json::Map::new();
            mesh_obj.insert("name".to_string(), json!(part_mesh.name));
            mesh_obj.insert("primitives".to_string(), json!(primitives));
            if !part_mesh.decals.is_empty() {
                mesh_obj.insert(
                    "extras".to_string(),
                    json!({
                        "meshwright": {
                            "decals": neutral_decals_json(&part_mesh.decals, None)
                        }
                    }),
                );
            }
            attach_mesh_morph_metadata(&mut mesh_obj, &part_mesh.morph_targets);
            meshes.push(Value::Object(mesh_obj));
            continue;
        }

        if let Some(pbr_set) = pbr {
            let local_tangents_owned: Option<Vec<[[f32; 4]; 3]>> = if is_instanced {
                let inv_rot = raw_part_mesh.part_transform.inverse().rot;
                Some(
                    pbr_set.layout.tangents[mesh_idx]
                        .iter()
                        .map(|ts| {
                            ts.map(|t| {
                                let d = inv_rot.mul_vec(Vec3::new(t[0] as f64, t[1] as f64, t[2] as f64));
                                [
                                    clean_zero_f32(d.x as f32),
                                    clean_zero_f32(d.y as f32),
                                    clean_zero_f32(d.z as f32),
                                    t[3],
                                ]
                            })
                        })
                        .collect(),
                )
            } else {
                None
            };
            let pbr_tangents = local_tangents_owned
                .as_deref()
                .unwrap_or(&pbr_set.layout.tangents[mesh_idx]);
            if !part_mesh.triangles.is_empty() {
                if !pbr_has_optical {
                    let pbr_mat_idx = if let Some(glow) = part_mesh.effective_glow(0) {
                        let gkey = (
                            format!("{}_pbr_glow", scene.asset_name),
                            glow_key_tag(Some(glow)),
                        );
                        match material_keys.iter().position(|k| k == &gkey) {
                            Some(idx) => idx + 1,
                            None => {
                                let idx = materials.len();
                                material_keys.push(gkey);
                                let mut mat_json = json!({
                                    "name": format!("{}_pbr_glow_{}", scene.asset_name, idx),
                                    "pbrMetallicRoughness": {
                                        "baseColorFactor": [1.0_f32, 1.0_f32, 1.0_f32, 1.0_f32],
                                        "baseColorTexture": { "index": 0 },
                                        "metallicFactor": 1.0_f32,
                                        "roughnessFactor": 1.0_f32,
                                        "metallicRoughnessTexture": { "index": 1 }
                                    },
                                    "occlusionTexture": { "index": 1, "strength": 1.0_f32 },
                                    "normalTexture": { "index": 2, "scale": 1.0_f32 }
                                });
                                attach_glow_to_material(&mut mat_json, glow, &mut extensions_used);
                                materials.push(mat_json);
                                idx
                            }
                        }
                    } else {
                        0
                    };
                    primitives.push(write_pbr_primitive(
                        &part_mesh.triangles,
                        &pbr_set.layout.atlas_uvs[mesh_idx],
                        pbr_tangents,
                        origin,
                        pbr_mat_idx,
                        part_mesh.is_smooth,
                        &mut bin,
                        &mut buffer_views,
                        &mut accessors,
                    ));
                    prim_tris.push(Some((0..part_mesh.triangles.len()).collect()));
                } else {
                    let thick = pbr_set
                        .part_thickness_m
                        .get(mesh_idx)
                        .copied()
                        .unwrap_or(0.01);
                    let mut grouped: Vec<((PbrGltfMatKey, Option<GlowSpec>), Vec<usize>)> = Vec::new();
                    for ti in 0..part_mesh.triangles.len() {
                        let chart_rotated = pbr_set
                            .layout
                            .tri_chart_id
                            .get(mesh_idx)
                            .and_then(|c| c.get(ti))
                            .and_then(|&cid| pbr_set.layout.charts.get(cid))
                            .is_some_and(|c| c.rotated);
                        let key = (
                            PbrGltfMatKey::from_material_tri(
                                part_mesh.triangle_material(ti),
                                thick,
                                chart_rotated,
                            ),
                            part_mesh.effective_glow(ti).cloned(),
                        );
                        if let Some(entry) = grouped.iter_mut().find(|(k, _)| k == &key) {
                            entry.1.push(ti);
                        } else {
                            grouped.push((key, vec![ti]));
                        }
                    }
                    for (key, tri_indices) in grouped {
                        let mat_idx = match pbr_mat_keys.iter().position(|k| k == &key) {
                            Some(idx) => idx,
                            None => {
                                let idx = materials.len();
                                pbr_mat_keys.push(key.clone());
                                let mut mat_json = key.0.to_gltf_material(
                                    &scene.asset_name,
                                    idx,
                                    &mut extensions_used,
                                );
                                if let Some(ref g) = key.1 {
                                    attach_glow_to_material(&mut mat_json, g, &mut extensions_used);
                                }
                                materials.push(mat_json);
                                idx
                            }
                        };
                        primitives.push(write_pbr_primitive_indexed(
                            &part_mesh.triangles,
                            &pbr_set.layout.atlas_uvs[mesh_idx],
                            pbr_tangents,
                            &tri_indices,
                            origin,
                            mat_idx,
                            part_mesh.is_smooth,
                            &mut bin,
                            &mut buffer_views,
                            &mut accessors,
                        ));
                        prim_tris.push(Some(tri_indices));
                    }
                }
            }
            if let Some((out_cfg, out_meshes)) = extra_outlines {
                if let Some(om) = out_meshes.iter().find(|o| o.part_idx == mesh_idx) {
                    if !om.triangles.is_empty() {
                        let out_mat_idx = match toon_outline_mat_idx {
                            Some(idx) => idx,
                            None => {
                                let idx = materials.len();
                                let olin = out_cfg.outline_color.to_linear_rgb();
                                extensions_used.insert("KHR_materials_unlit");
                                materials.push(json!({
                                    "name": "toon_outline",
                                    "pbrMetallicRoughness": {
                                        "baseColorFactor": [
                                            clean_zero_f32(olin[0]),
                                            clean_zero_f32(olin[1]),
                                            clean_zero_f32(olin[2]),
                                            1.0_f32
                                        ],
                                        "metallicFactor": 0.0_f32,
                                        "roughnessFactor": 1.0_f32
                                    },
                                    "extensions": { "KHR_materials_unlit": {} },
                                    "extras": toon_extras_json(out_cfg, false, true)
                                }));
                                toon_outline_mat_idx = Some(idx);
                                idx
                            }
                        };
                        primitives.push(write_outline_primitive(
                            &om.triangles,
                            origin,
                            out_mat_idx,
                            None,
                            &mut bin,
                            &mut buffer_views,
                            &mut accessors,
                        ));
                        prim_tris.push(None);
                    }
                }
            }
            attach_uv1_and_morphs_to_primitives(
                &mut primitives,
                &prim_tris,
                part_uv1,
                &part_mesh.morph_targets,
                scene.dense_morphs || game_extras.dense_morphs,
                &mut bin,
                &mut buffer_views,
                &mut accessors,
            );
            let mut mesh_obj = serde_json::Map::new();
            mesh_obj.insert("name".to_string(), json!(part_mesh.name));
            mesh_obj.insert("primitives".to_string(), json!(primitives));
            if !part_mesh.decals.is_empty() {
                mesh_obj.insert(
                    "extras".to_string(),
                    json!({
                        "meshwright": {
                            "decals": neutral_decals_json(&part_mesh.decals, None)
                        }
                    }),
                );
            }
            attach_mesh_morph_metadata(&mut mesh_obj, &part_mesh.morph_targets);
            meshes.push(Value::Object(mesh_obj));
            continue;
        }

        if let Some((toon_cfg, outline_meshes)) = toon {
            let is_part_cutout = part_is_cutout(part_mesh);
            let cutout_uv_bounds = if is_part_cutout {
                Some(part_uv_bounds(part_mesh))
            } else {
                None
            };
            // Bake and embed one shared white-RGB alpha-mask PNG for this cutout part (used by
            // both the surface and its outline hull so holes stay 100% open in glTF/Godot!).
            let cutout_mask_tex_idx: Option<usize> = if let Some(ub) = cutout_uv_bounds {
                part_mesh
                    .materials
                    .iter()
                    .find(|m| m.cutout.is_some())
                    .and_then(|m| m.cutout.as_ref().map(|pat| (pat, m.scale)))
                    .map(|(pat, scale)| {
                        if samplers.is_empty() {
                            samplers.push(json!({
                                "magFilter": SAMPLER_LINEAR,
                                "minFilter": SAMPLER_LINEAR_MIPMAP_LINEAR,
                                "wrapS": SAMPLER_CLAMP_TO_EDGE,
                                "wrapT": SAMPLER_CLAMP_TO_EDGE
                            }));
                        }
                        let png_bytes = bake_toon_cutout_mask_png(pat, scale, ub);
                        align4(&mut bin);
                        let img_offset = bin.len();
                        bin.extend_from_slice(&png_bytes);
                        let img_bv = buffer_views.len();
                        buffer_views.push(json!({
                            "buffer": 0,
                            "byteOffset": img_offset,
                            "byteLength": png_bytes.len()
                        }));
                        let img_idx = images.len();
                        let mask_name = format!("{}_cutout_mask", part_mesh.name);
                        images.push(json!({
                            "name": mask_name,
                            "bufferView": img_bv,
                            "mimeType": "image/png"
                        }));
                        let tex_idx = textures.len();
                        textures.push(json!({
                            "name": mask_name,
                            "sampler": 0,
                            "source": img_idx
                        }));
                        tex_idx
                    })
            } else {
                None
            };

            let part_uses_toon_atlas = toon_atlas.is_some_and(|sa| {
                !is_part_cutout
                    && sa.mesh_uses_atlas.get(mesh_idx).copied().unwrap_or(false)
            });

            if part_uses_toon_atlas {
                if let (Some(sa), Some(atlas_tex_idx)) = (toon_atlas, toon_simple_atlas_tex_idx) {
                    let is_metal = part_triangle_is_metal(part_mesh, 0);
                    let glow = part_mesh.effective_glow(0).cloned();
                    let mat_key = (
                        format!("{}_toon_atlas", scene.asset_name),
                        format!("__toon_atlas_{}_m{}{}", atlas_tex_idx, u8::from(is_metal), glow_key_tag(glow.as_ref())),
                    );
                    let mat_idx = match material_keys.iter().position(|k| k == &mat_key) {
                        Some(idx) => idx,
                        None => {
                            let idx = materials.len();
                            material_keys.push(mat_key);
                            let (metal_f, rough_f) = if is_metal { (0.85_f32, 0.25_f32) } else { (0.0_f32, 1.0_f32) };
                            let mut mat_json = json!({
                                "name": format!("{}_toon_atlas_{}", scene.asset_name, idx),
                                "pbrMetallicRoughness": {
                                    "baseColorFactor": [1.0_f32, 1.0_f32, 1.0_f32, 1.0_f32],
                                    "baseColorTexture": { "index": atlas_tex_idx },
                                    "metallicFactor": metal_f,
                                    "roughnessFactor": rough_f
                                },
                                "extras": toon_extras_json(toon_cfg, is_metal, false)
                            });
                            if let Some(ref g) = glow {
                                attach_glow_to_material(&mut mat_json, g, &mut extensions_used);
                            }
                            materials.push(mat_json);
                            idx
                        }
                    };
                    let mut atlas_tris: Vec<Triangle> = Vec::with_capacity(part_mesh.triangles.len());
                    for (ti, tri) in part_mesh.triangles.iter().enumerate() {
                        let mut tc = *tri;
                        tc.uv = sa.layout.atlas_uvs[mesh_idx][ti];
                        atlas_tris.push(tc);
                    }
                    let refs: Vec<&Triangle> = atlas_tris.iter().collect();
                    primitives.push(write_primitive(
                        &refs,
                        origin,
                        mat_idx,
                        part_mesh.is_smooth,
                        false,
                        None,
                        &mut bin,
                        &mut buffer_views,
                        &mut accessors,
                    ));
                    prim_tris.push(Some((0..part_mesh.triangles.len()).collect()));
                }
            } else {
            // Group toon surface triangles by (mat_name, linear_color, alpha, trans_ior, is_metal, glow, has_vc, is_cutout)
            let mut toon_groups: Vec<(
                String,
                [f32; 3],
                f32,
                Option<(f32, f32)>, // (transmission_factor, ior)
                bool,
                Option<GlowSpec>,
                bool,
                bool,
                Vec<(usize, Triangle)>,
            )> = Vec::new();
            for (ti, tri) in part_mesh.triangles.iter().enumerate() {
                let eff_vc = part_triangle_toon_vertex_colors(part_mesh, ti);
                let has_vc = eff_vc.is_some();
                let is_metal = part_triangle_is_metal(part_mesh, ti);
                let glow = part_mesh.effective_glow(ti).cloned();
                let tri_mat = part_mesh.triangle_material(ti);
                let tri_is_cut = cutout_mask_tex_idx.is_some()
                    && tri_mat.is_some_and(|m| m.is_cutout());
                let (alpha_f, trans_pair) = match tri_mat {
                    Some(m) if m.is_transparent() => {
                        let a = toon_transparent_alpha(m, 0.70);
                        let tr = (m.effective_clarity() as f32).clamp(0.15, 0.96);
                        let ior = OpticalMaterialProps::from_material(m, 0.01).ior;
                        (a, Some((tr, ior)))
                    }
                    _ => (1.0_f32, None),
                };
                let (mat_name, base_lin) = if has_vc {
                    ("toon_vertex_color".to_string(), [1.0_f32, 1.0, 1.0])
                } else {
                    let preview_col = tri_mat
                        .map(|m| m.preview_color())
                        .unwrap_or_else(|| part_mesh.colors[tri.color_idx].clone());
                    (
                        preview_col.material_name(),
                        part_triangle_toon_base_linear(part_mesh, ti),
                    )
                };
                let gi = toon_groups
                    .iter()
                    .position(|(n, lin, al, tp, m, g, vc, cut, _)| {
                        *n == mat_name
                            && lin[0].to_bits() == base_lin[0].to_bits()
                            && lin[1].to_bits() == base_lin[1].to_bits()
                            && lin[2].to_bits() == base_lin[2].to_bits()
                            && al.to_bits() == alpha_f.to_bits()
                            && *tp == trans_pair
                            && *m == is_metal
                            && *g == glow
                            && *vc == has_vc
                            && *cut == tri_is_cut
                    })
                    .unwrap_or_else(|| {
                        let idx = toon_groups.len();
                        toon_groups.push((
                            mat_name,
                            base_lin,
                            alpha_f,
                            trans_pair,
                            is_metal,
                            glow,
                            has_vc,
                            tri_is_cut,
                            Vec::new(),
                        ));
                        idx
                    });
                let mut t_copy = *tri;
                t_copy.vertex_colors = eff_vc;
                if tri_is_cut {
                    if let Some((u_min, u_max, v_min, v_max)) = cutout_uv_bounds {
                        let u_span = (u_max - u_min).max(1e-6);
                        let v_span = (v_max - v_min).max(1e-6);
                        for k in 0..3 {
                            let nu = ((t_copy.uv[k][0] - u_min) / u_span).clamp(0.0, 1.0);
                            let nv_up = ((t_copy.uv[k][1] - v_min) / v_span).clamp(0.0, 1.0);
                            t_copy.uv[k] = [nu, 1.0 - nv_up];
                        }
                    }
                }
                toon_groups[gi].8.push((ti, t_copy));
            }

            for (mat_name, lin, alpha_f, trans_pair, is_metal, glow, has_vc, tri_is_cut, group_pairs) in
                toon_groups
            {
                let cut_tex = if tri_is_cut { cutout_mask_tex_idx } else { None };
                let mat_key = (
                    mat_name.clone(),
                    format!(
                        "__toon_{:08x}_{:08x}_{:08x}_a{:08x}_m{}_vc{}_cut{:?}{}",
                        lin[0].to_bits(),
                        lin[1].to_bits(),
                        lin[2].to_bits(),
                        alpha_f.to_bits(),
                        u8::from(is_metal),
                        u8::from(has_vc),
                        cut_tex,
                        glow_key_tag(glow.as_ref())
                    ),
                );
                let mat_idx = match material_keys.iter().position(|k| k == &mat_key) {
                    Some(idx) => idx,
                    None => {
                        let idx = materials.len();
                        material_keys.push(mat_key);
                        let (metal_f, rough_f) = if is_metal {
                            (0.85_f32, 0.25_f32)
                        } else if trans_pair.is_some() {
                            (0.0_f32, 0.15_f32)
                        } else {
                            (0.0_f32, 1.0_f32)
                        };
                        let mut pbr_mr = json!({
                            "baseColorFactor": [
                                clean_zero_f32(lin[0]),
                                clean_zero_f32(lin[1]),
                                clean_zero_f32(lin[2]),
                                clean_zero_f32(alpha_f)
                            ],
                            "metallicFactor": metal_f,
                            "roughnessFactor": rough_f
                        });
                        if let Some(tidx) = cut_tex {
                            pbr_mr["baseColorTexture"] = json!({ "index": tidx });
                        }
                        let mut mat_json = json!({
                            "name": mat_name,
                            "pbrMetallicRoughness": pbr_mr,
                            "extras": toon_extras_json(toon_cfg, is_metal, false)
                        });
                        if let Some((tr_f, ior_f)) = trans_pair {
                            mat_json["alphaMode"] = json!("BLEND");
                            extensions_used.insert("KHR_materials_transmission");
                            extensions_used.insert("KHR_materials_ior");
                            mat_json["extensions"] = json!({
                                "KHR_materials_transmission": { "transmissionFactor": round4(tr_f as f64) },
                                "KHR_materials_ior": { "ior": round4(ior_f as f64) }
                            });
                        } else if cut_tex.is_some() {
                            mat_json["alphaMode"] = json!("MASK");
                            mat_json["alphaCutoff"] = json!(0.5_f32);
                            mat_json["doubleSided"] = json!(true);
                        }
                        if let Some(ref g) = glow {
                            attach_glow_to_material(&mut mat_json, g, &mut extensions_used);
                        }
                        materials.push(mat_json);
                        idx
                    }
                };
                let group_refs: Vec<&Triangle> = group_pairs.iter().map(|(_, t)| t).collect();
                let group_indices: Vec<usize> = group_pairs.iter().map(|(i, _)| *i).collect();
                primitives.push(write_primitive(
                    &group_refs,
                    origin,
                    mat_idx,
                    part_mesh.is_smooth,
                    has_vc,
                    None,
                    &mut bin,
                    &mut buffer_views,
                    &mut accessors,
                ));
                prim_tris.push(Some(group_indices));
            }
            }

            // Append inverted-hull outline primitive if present for this part
            if let Some(om) = outline_meshes.iter().find(|o| o.part_idx == mesh_idx) {
                if !om.triangles.is_empty() {
                    let out_mat_idx = if let Some(tidx) = cutout_mask_tex_idx {
                        let olin = toon_cfg.outline_color.to_linear_rgb();
                        extensions_used.insert("KHR_materials_unlit");
                        let idx = materials.len();
                        materials.push(json!({
                            "name": format!("toon_outline_cutout_{}", idx),
                            "pbrMetallicRoughness": {
                                "baseColorFactor": [
                                    clean_zero_f32(olin[0]),
                                    clean_zero_f32(olin[1]),
                                    clean_zero_f32(olin[2]),
                                    1.0_f32
                                ],
                                "baseColorTexture": { "index": tidx },
                                "metallicFactor": 0.0_f32,
                                "roughnessFactor": 1.0_f32
                            },
                            "alphaMode": "MASK",
                            "alphaCutoff": 0.5_f32,
                            "extensions": {
                                "KHR_materials_unlit": {}
                            },
                            "extras": toon_extras_json(toon_cfg, false, true)
                        }));
                        material_keys.push((
                            format!("toon_outline_cutout_{}", idx),
                            format!("__toon_outline_cut_{}", tidx),
                        ));
                        idx
                    } else {
                        match toon_outline_mat_idx {
                            Some(idx) => idx,
                            None => {
                                let idx = materials.len();
                                let olin = toon_cfg.outline_color.to_linear_rgb();
                                extensions_used.insert("KHR_materials_unlit");
                                materials.push(json!({
                                    "name": "toon_outline",
                                    "pbrMetallicRoughness": {
                                        "baseColorFactor": [
                                            clean_zero_f32(olin[0]),
                                            clean_zero_f32(olin[1]),
                                            clean_zero_f32(olin[2]),
                                            1.0_f32
                                        ],
                                        "metallicFactor": 0.0_f32,
                                        "roughnessFactor": 1.0_f32
                                    },
                                    "extensions": {
                                        "KHR_materials_unlit": {}
                                    },
                                    "extras": toon_extras_json(toon_cfg, false, true)
                                }));
                                material_keys.push((
                                    "toon_outline".to_string(),
                                    "__toon_outline__".to_string(),
                                ));
                                toon_outline_mat_idx = Some(idx);
                                idx
                            }
                        }
                    };
                    let local_outline_tris: Option<Vec<OutlineTriangle>> = if is_instanced {
                        let inv = raw_part_mesh.part_transform.inverse();
                        Some(
                            om.triangles
                                .iter()
                                .map(|ot| OutlineTriangle {
                                    v: ot.v.map(|p| inv.transform_point(p)),
                                    normal: inv.rot.mul_vec(ot.normal),
                                    v_normals: ot.v_normals.map(|n| inv.rot.mul_vec(n)),
                                    uv: ot.uv,
                                    joints: ot.joints,
                                    weights: ot.weights,
                                })
                                .collect(),
                        )
                    } else {
                        None
                    };
                    let out_slice = local_outline_tris.as_deref().unwrap_or(&om.triangles);
                    primitives.push(write_outline_primitive(
                        out_slice,
                        origin,
                        out_mat_idx,
                        cutout_uv_bounds,
                        &mut bin,
                        &mut buffer_views,
                        &mut accessors,
                    ));
                    prim_tris.push(None);
                }
            }

            attach_uv1_and_morphs_to_primitives(
                &mut primitives,
                &prim_tris,
                part_uv1,
                &part_mesh.morph_targets,
                scene.dense_morphs || game_extras.dense_morphs,
                &mut bin,
                &mut buffer_views,
                &mut accessors,
            );
            let mut mesh_obj = serde_json::Map::new();
            mesh_obj.insert("name".to_string(), json!(part_mesh.name));
            mesh_obj.insert("primitives".to_string(), json!(primitives));
            if !part_mesh.decals.is_empty() {
                mesh_obj.insert(
                    "extras".to_string(),
                    json!({
                        "meshwright": {
                            "decals": neutral_decals_json(&part_mesh.decals, None)
                        }
                    }),
                );
            }
            attach_mesh_morph_metadata(&mut mesh_obj, &part_mesh.morph_targets);
            meshes.push(Value::Object(mesh_obj));
            continue;
        }

        // 0. Flat-style decal atlas primitive (when this part carries surface decals)
        if let (Some(ref sa), Some(atlas_tex_idx)) = (&atlas.simple_atlas, flat_simple_atlas_tex_idx) {
            if sa.mesh_uses_atlas.get(mesh_idx).copied().unwrap_or(false) && !part_mesh.triangles.is_empty() {
                let part_glow_opt = part_mesh.effective_glow(0);
                let mat_key = (
                    format!("{}_decal_atlas", scene.asset_name),
                    format!("__flat_decal_atlas_{}{}", atlas_tex_idx, glow_key_tag(part_glow_opt)),
                );
                let mat_idx = match material_keys.iter().position(|k| k == &mat_key) {
                    Some(idx) => idx,
                    None => {
                        let idx = materials.len();
                        material_keys.push(mat_key);
                        let mut mat_json = json!({
                            "name": format!("{}_decal_atlas", scene.asset_name),
                            "pbrMetallicRoughness": {
                                "baseColorFactor": [1.0_f32, 1.0_f32, 1.0_f32, 1.0_f32],
                                "baseColorTexture": { "index": atlas_tex_idx },
                                "metallicFactor": 0.0_f32,
                                "roughnessFactor": 0.9_f32
                            }
                        });
                        if let Some(g) = part_glow_opt {
                            attach_glow_to_material(&mut mat_json, g, &mut extensions_used);
                        }
                        materials.push(mat_json);
                        idx
                    }
                };
                let mut atlas_tris: Vec<Triangle> = Vec::with_capacity(part_mesh.triangles.len());
                for (ti, tri) in part_mesh.triangles.iter().enumerate() {
                    let mut tc = *tri;
                    tc.uv = sa.layout.atlas_uvs[mesh_idx][ti];
                    atlas_tris.push(tc);
                }
                let refs: Vec<&Triangle> = atlas_tris.iter().collect();
                primitives.push(write_primitive(
                    &refs,
                    origin,
                    mat_idx,
                    part_mesh.is_smooth,
                    false,
                    None,
                    &mut bin,
                    &mut buffer_views,
                    &mut accessors,
                ));
                prim_tris.push(Some((0..part_mesh.triangles.len()).collect()));
                if let Some((out_cfg, out_meshes)) = extra_outlines {
                    if let Some(om) = out_meshes.iter().find(|o| o.part_idx == mesh_idx) {
                        if !om.triangles.is_empty() {
                            let out_mat_idx = match toon_outline_mat_idx {
                                Some(idx) => idx,
                                None => {
                                    let idx = materials.len();
                                    let olin = out_cfg.outline_color.to_linear_rgb();
                                    extensions_used.insert("KHR_materials_unlit");
                                    materials.push(json!({
                                        "name": "toon_outline",
                                        "pbrMetallicRoughness": {
                                            "baseColorFactor": [
                                                clean_zero_f32(olin[0]),
                                                clean_zero_f32(olin[1]),
                                                clean_zero_f32(olin[2]),
                                                1.0_f32
                                            ],
                                            "metallicFactor": 0.0_f32,
                                            "roughnessFactor": 1.0_f32
                                        },
                                        "extensions": { "KHR_materials_unlit": {} },
                                        "extras": toon_extras_json(out_cfg, false, true)
                                    }));
                                    toon_outline_mat_idx = Some(idx);
                                    idx
                                }
                            };
                            primitives.push(write_outline_primitive(
                                &om.triangles,
                                origin,
                                out_mat_idx,
                                None,
                                &mut bin,
                                &mut buffer_views,
                                &mut accessors,
                            ));
                            prim_tris.push(None);
                        }
                    }
                }
                attach_uv1_and_morphs_to_primitives(
                    &mut primitives,
                    &prim_tris,
                    part_uv1,
                    &part_mesh.morph_targets,
                    scene.dense_morphs || game_extras.dense_morphs,
                    &mut bin,
                    &mut buffer_views,
                    &mut accessors,
                );
                let mut mesh_obj = serde_json::Map::new();
                mesh_obj.insert("name".to_string(), json!(part_mesh.name));
                mesh_obj.insert("primitives".to_string(), json!(primitives));
                attach_mesh_morph_metadata(&mut mesh_obj, &part_mesh.morph_targets);
                meshes.push(Value::Object(mesh_obj));
                continue;
            }
        }

        // 1. Untextured flat-coloured primitives (one per distinct colour)
        let part_glow_opt = part_mesh.effective_glow(0);
        for (color_idx, color) in part_mesh.colors.iter().enumerate() {
            let group_pairs: Vec<(usize, &Triangle)> = part_mesh
                .triangles
                .iter()
                .enumerate()
                .filter(|(_, t)| {
                    t.texture_idx.is_none()
                        && t.vertex_colors.is_none()
                        && t.color_idx == color_idx
                })
                .collect();
            if group_pairs.is_empty() {
                continue;
            }
            let group_tris: Vec<&Triangle> = group_pairs.iter().map(|(_, t)| *t).collect();
            let group_indices: Vec<usize> = group_pairs.iter().map(|(i, _)| *i).collect();

            let mat_name = color.material_name();
            let mat_key = if part_glow_opt.is_some() {
                (
                    mat_name.clone(),
                    format!("{}{}", color.hex, glow_key_tag(part_glow_opt)),
                )
            } else {
                (mat_name.clone(), color.hex.clone())
            };
            let mat_idx = match material_keys.iter().position(|k| k == &mat_key) {
                Some(idx) => idx,
                None => {
                    let idx = materials.len();
                    let lin = color.to_linear_rgb();
                    material_keys.push(mat_key);
                    let mut mat_json = json!({
                        "name": mat_name,
                        "pbrMetallicRoughness": {
                            "baseColorFactor": [lin[0], lin[1], lin[2], 1.0_f32],
                            "metallicFactor": 0.0_f32,
                            "roughnessFactor": 0.9_f32
                        }
                    });
                    if let Some(g) = part_glow_opt {
                        attach_glow_to_material(&mut mat_json, g, &mut extensions_used);
                    }
                    materials.push(mat_json);
                    idx
                }
            };

            primitives.push(write_primitive(
                &group_tris,
                origin,
                mat_idx,
                part_mesh.is_smooth,
                false,
                None,
                &mut bin,
                &mut buffer_views,
                &mut accessors,
            ));
            prim_tris.push(Some(group_indices));
        }

        // 2. Untextured per-vertex-coloured triangles (from gradient() or chip() bevels)
        let vc_pairs: Vec<(usize, &Triangle)> = part_mesh
            .triangles
            .iter()
            .enumerate()
            .filter(|(_, t)| t.texture_idx.is_none() && t.vertex_colors.is_some())
            .collect();
        if !vc_pairs.is_empty() {
            let vc_tris: Vec<&Triangle> = vc_pairs.iter().map(|(_, t)| *t).collect();
            let vc_indices: Vec<usize> = vc_pairs.iter().map(|(i, _)| *i).collect();
            let mat_key = if part_glow_opt.is_some() {
                (
                    "vertex_color".to_string(),
                    format!("__vertex_color__{}", glow_key_tag(part_glow_opt)),
                )
            } else {
                ("vertex_color".to_string(), "__vertex_color__".to_string())
            };
            let mat_idx = match material_keys.iter().position(|k| k == &mat_key) {
                Some(idx) => idx,
                None => {
                    let idx = materials.len();
                    material_keys.push(mat_key);
                    let mut mat_json = json!({
                        "name": "vertex_color",
                        "pbrMetallicRoughness": {
                            "baseColorFactor": [1.0_f32, 1.0_f32, 1.0_f32, 1.0_f32],
                            "metallicFactor": 0.0_f32,
                            "roughnessFactor": 0.9_f32
                        }
                    });
                    if let Some(g) = part_glow_opt {
                        attach_glow_to_material(&mut mat_json, g, &mut extensions_used);
                    }
                    materials.push(mat_json);
                    idx
                }
            };

            primitives.push(write_primitive(
                &vc_tris,
                origin,
                mat_idx,
                part_mesh.is_smooth,
                true,
                None,
                &mut bin,
                &mut buffer_views,
                &mut accessors,
            ));
            prim_tris.push(Some(vc_indices));
        }

        // 3. Textured primitives (grouped by local texture spec & whether COLOR_0 is also present)
        for (local_ti, tex_spec) in part_mesh.textures.iter().enumerate() {
            let Some(binding) = atlas.binding_of(tex_spec) else {
                continue;
            };
            let atlas_idx = binding.texture_idx;
            let f = binding.factor;
            let mat_name = tex_spec.label();
            let mat_key = (
                mat_name.clone(),
                format!(
                    "__tex_{atlas_idx}_{:08x}_{:08x}_{:08x}__",
                    f[0].to_bits(),
                    f[1].to_bits(),
                    f[2].to_bits()
                ),
            );
            let mat_idx = match material_keys.iter().position(|k| k == &mat_key) {
                Some(idx) => idx,
                None => {
                    let idx = materials.len();
                    material_keys.push(mat_key);
                    materials.push(json!({
                        "name": mat_name,
                        "pbrMetallicRoughness": {
                            "baseColorFactor": [
                                clean_zero_f32(f[0]),
                                clean_zero_f32(f[1]),
                                clean_zero_f32(f[2]),
                                1.0_f32
                            ],
                            "baseColorTexture": { "index": atlas_idx },
                            "metallicFactor": 0.0_f32,
                            "roughnessFactor": 0.9_f32
                        }
                    }));
                    idx
                }
            };

            for with_vc in [false, true] {
                let group_pairs: Vec<(usize, &Triangle)> = part_mesh
                    .triangles
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| {
                        t.texture_idx == Some(local_ti) && (t.vertex_colors.is_some() == with_vc)
                    })
                    .collect();
                if group_pairs.is_empty() {
                    continue;
                }
                let group_tris: Vec<&Triangle> = group_pairs.iter().map(|(_, t)| *t).collect();
                let group_indices: Vec<usize> = group_pairs.iter().map(|(i, _)| *i).collect();
                primitives.push(write_primitive(
                    &group_tris,
                    origin,
                    mat_idx,
                    part_mesh.is_smooth,
                    with_vc,
                    Some(tex_spec),
                    &mut bin,
                    &mut buffer_views,
                    &mut accessors,
                ));
                prim_tris.push(Some(group_indices));
            }
        }
        // Slice 27c: the dial pipeline's flat family carries a look's outline shells.
        if let Some((out_cfg, out_meshes)) = extra_outlines {
            if let Some(om) = out_meshes.iter().find(|o| o.part_idx == mesh_idx) {
                if !om.triangles.is_empty() {
                    let out_mat_idx = match toon_outline_mat_idx {
                        Some(idx) => idx,
                        None => {
                            let idx = materials.len();
                            let olin = out_cfg.outline_color.to_linear_rgb();
                            extensions_used.insert("KHR_materials_unlit");
                            materials.push(json!({
                                "name": "toon_outline",
                                "pbrMetallicRoughness": {
                                    "baseColorFactor": [
                                        clean_zero_f32(olin[0]),
                                        clean_zero_f32(olin[1]),
                                        clean_zero_f32(olin[2]),
                                        1.0_f32
                                    ],
                                    "metallicFactor": 0.0_f32,
                                    "roughnessFactor": 1.0_f32
                                },
                                "extensions": { "KHR_materials_unlit": {} },
                                "extras": toon_extras_json(out_cfg, false, true)
                            }));
                            toon_outline_mat_idx = Some(idx);
                            idx
                        }
                    };
                    primitives.push(write_outline_primitive(
                        &om.triangles,
                        origin,
                        out_mat_idx,
                        None,
                        &mut bin,
                        &mut buffer_views,
                        &mut accessors,
                    ));
                    prim_tris.push(None);
                }
            }
        }

        attach_uv1_and_morphs_to_primitives(
            &mut primitives,
            &prim_tris,
            part_uv1,
            &part_mesh.morph_targets,
            scene.dense_morphs || game_extras.dense_morphs,
            &mut bin,
            &mut buffer_views,
            &mut accessors,
        );
        let mut mesh_obj = serde_json::Map::new();
        mesh_obj.insert("name".to_string(), json!(part_mesh.name));
        mesh_obj.insert("primitives".to_string(), json!(primitives));
        attach_mesh_morph_metadata(&mut mesh_obj, &part_mesh.morph_targets);
        meshes.push(Value::Object(mesh_obj));
    }

    // Slice 68 round 2: guarantee unique non-empty glTF mesh names across the entire GLB.
    fn claim_unique_mesh_name(
        desired: &str,
        used: &mut BTreeSet<String>,
        fallback_idx: usize,
    ) -> String {
        let base = if desired.trim().is_empty() {
            format!("mesh_{fallback_idx}")
        } else {
            desired.to_string()
        };
        if used.insert(base.clone()) {
            return base;
        }
        let mut n = 2usize;
        loop {
            let cand = format!("{base}_{n}");
            if used.insert(cand.clone()) {
                return cand;
            }
            n += 1;
        }
    }
    let mut used_mesh_names: BTreeSet<String> = BTreeSet::new();
    for (mi, mval) in meshes.iter_mut().enumerate() {
        let desired = mval
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let unique = claim_unique_mesh_name(&desired, &mut used_mesh_names, mi);
        if let Some(mobj) = mval.as_object_mut() {
            mobj.insert("name".to_string(), json!(unique));
        }
    }

    struct EmittedSkinnedBucket {
        gltf_mesh_idx: usize,
        gltf_mesh_name: String,
        total_tris: usize,
        bucket_indices: Vec<usize>,
        src_to_glb_tris: std::collections::HashMap<(usize, usize), Vec<usize>>,
    }
    let mut emitted_skinned_buckets: Vec<EmittedSkinnedBucket> = Vec::new();

    // Export skeletons: bone node hierarchies, inverseBindMatrices, skins, and one merged skinned mesh each.
    let mut skins: Vec<Value> = Vec::with_capacity(scene.skeletons.len());
    let mut skel_bone_nodes: Vec<Vec<usize>> = Vec::with_capacity(scene.skeletons.len());
    // (mesh_node_idx, morph_names, scoped_aliases_per_target) for skeletons carrying morph targets.
    let mut skel_morph_nodes: Vec<(usize, Vec<String>, Vec<Vec<String>>)> = Vec::new();

    for (skel_idx, skel) in scene.skeletons.iter().enumerate() {
        let skel_container_idx = nodes.len();
        nodes.push(Value::Null);
        root_child_indices.push(skel_container_idx);

        // Pre-allocate glTF node indices for all bones.
        let mut bone_nodes = Vec::with_capacity(skel.bones.len());
        for _ in 0..skel.bones.len() {
            bone_nodes.push(nodes.len());
            nodes.push(Value::Null);
        }

        // Attach bone-bound sockets as children of their bone nodes.
        let mut bone_socket_children: Vec<Vec<usize>> = vec![Vec::new(); skel.bones.len()];
        for sock in &scene.sockets {
            if let Some((si, bi)) = sock.bone_binding {
                if si == skel_idx {
                    let s_idx = nodes.len();
                    let local_t = sock.position.sub(skel.bones[bi].head).to_f32_array();
                    let rot_q = quat_from_up_to_dir(sock.facing);
                    nodes.push(json!({
                        "name": sock.name,
                        "translation": [local_t[0], local_t[1], local_t[2]],
                        "rotation": [rot_q[0], rot_q[1], rot_q[2], rot_q[3]],
                        "extras": {
                            "meshwright": {
                                "socket": true
                            }
                        }
                    }));
                    bone_socket_children[bi].push(s_idx);
                }
            }
        }

        // Populate child lists and translations for every bone node.
        let mut bone_children: Vec<Vec<usize>> = vec![Vec::new(); skel.bones.len()];
        let mut top_level_bones: Vec<usize> = Vec::new();
        for (bi, parent_opt) in skel.parent_indices.iter().enumerate() {
            match parent_opt {
                Some(p) => bone_children[*p].push(bone_nodes[bi]),
                None => top_level_bones.push(bone_nodes[bi]),
            }
        }

        for (bi, bone) in skel.bones.iter().enumerate() {
            let parent_head = skel.parent_indices[bi]
                .map(|p| skel.bones[p].head)
                .unwrap_or(Vec3::ZERO);
            let local_t = bone.head.sub(parent_head).to_f32_array();
            let mut obj = serde_json::Map::new();
            obj.insert("name".to_string(), json!(bone.name));
            obj.insert(
                "translation".to_string(),
                json!([local_t[0], local_t[1], local_t[2]]),
            );
            let mut ch = bone_children[bi].clone();
            ch.extend_from_slice(&bone_socket_children[bi]);
            if !ch.is_empty() {
                obj.insert("children".to_string(), json!(ch));
            }
            nodes[bone_nodes[bi]] = Value::Object(obj);
        }

        // Serialize inverseBindMatrices (MAT4 FLOAT, column-major, no target).
        align4(&mut bin);
        let ibm_offset = bin.len();
        for mat in skel.inverse_bind_matrices() {
            for val in mat {
                bin.extend_from_slice(&val.to_le_bytes());
            }
        }
        let ibm_len = bin.len() - ibm_offset;
        let ibm_bv = buffer_views.len();
        buffer_views.push(json!({
            "buffer": 0,
            "byteOffset": ibm_offset,
            "byteLength": ibm_len
        }));
        let ibm_acc = accessors.len();
        accessors.push(json!({
            "bufferView": ibm_bv,
            "componentType": COMPONENT_FLOAT,
            "count": skel.bones.len(),
            "type": "MAT4"
        }));

        let skin_idx = skins.len();
        skins.push(json!({
            "name": skel.name,
            "joints": bone_nodes,
            "inverseBindMatrices": ibm_acc,
            "skeleton": bone_nodes[skel.root_index]
        }));

        // Slice 63 round 2: on person skeletons (or any skeleton with tagged wearables), export
        // the body as its own skinned mesh ("body") and each wearable passed to `p.bind(...)` as
        // its own named skinned mesh on the same `skin_idx`, keeping internal material regions
        // intact. Non-person rigs without wearables keep one `{skel.name}_mesh` unchanged.
        let mut body_indices: Vec<usize> = Vec::new();
        let mut body_names: Vec<String> = Vec::new();
        for (mesh_idx, pm) in scene.meshes.iter().enumerate() {
            let Some(ref sd) = pm.skin_data else {
                continue;
            };
            if sd.skeleton_index != skel_idx {
                continue;
            }
            if !pm.tri_body_point_ids.is_empty() {
                body_indices.push(mesh_idx);
                body_names.push(pm.name.clone());
            }
        }
        if !body_names.is_empty() {
            for (mesh_idx, pm) in scene.meshes.iter().enumerate() {
                if body_indices.contains(&mesh_idx) {
                    continue;
                }
                let Some(ref sd) = pm.skin_data else {
                    continue;
                };
                if sd.skeleton_index != skel_idx {
                    continue;
                }
                if body_names.iter().any(|bn| pm.name == format!("{bn}_nipples")) {
                    body_indices.push(mesh_idx);
                }
            }
        }
        let mut wearable_order: Vec<String> = Vec::new();
        let mut wearable_map: std::collections::HashMap<String, Vec<usize>> =
            std::collections::HashMap::new();
        let mut other_indices: Vec<usize> = Vec::new();
        for (mesh_idx, pm) in scene.meshes.iter().enumerate() {
            let Some(ref sd) = pm.skin_data else {
                continue;
            };
            if sd.skeleton_index != skel_idx {
                continue;
            }
            if body_indices.contains(&mesh_idx) {
                continue;
            }
            if let Some(wname) = scene.wearable_meshes.get(&mesh_idx) {
                if !wearable_map.contains_key(wname) {
                    wearable_order.push(wname.clone());
                }
                wearable_map.entry(wname.clone()).or_default().push(mesh_idx);
            } else {
                other_indices.push(mesh_idx);
            }
        }
        let mut skinned_buckets: Vec<(String, Vec<usize>)> = Vec::new();
        if body_indices.is_empty() && wearable_order.is_empty() {
            if !other_indices.is_empty() {
                skinned_buckets.push((format!("{}_mesh", skel.name), other_indices));
            }
        } else {
            if !body_indices.is_empty() {
                let bname = if scene.skeletons.len() == 1 || skel.name == "rig" {
                    "body".to_string()
                } else {
                    format!("{}_body", skel.name)
                };
                skinned_buckets.push((bname, body_indices));
            }
            for wname in wearable_order {
                if let Some(w_idxs) = wearable_map.remove(&wname) {
                    skinned_buckets.push((wname, w_idxs));
                }
            }
            if !other_indices.is_empty() {
                skinned_buckets.push((format!("{}_mesh", skel.name), other_indices));
            }
        }

        let mut container_children = top_level_bones;
        for (raw_bucket_name, bucket_indices) in skinned_buckets {
        let bucket_name =
            claim_unique_mesh_name(&raw_bucket_name, &mut used_mesh_names, meshes.len());
        // Collect ordered unique morph target names across all parts in this skinned mesh bucket.
        let mut skel_morph_names: Vec<String> = Vec::new();
        let mut skel_morph_scoped: Vec<Vec<String>> = Vec::new();
        for &mesh_idx in &bucket_indices {
            let pm = &scene.meshes[mesh_idx];
            for mt in &pm.morph_targets {
                let scoped = format!("{}.{}", pm.name, mt.name);
                if let Some(idx) = skel_morph_names.iter().position(|n| n == &mt.name) {
                    if !skel_morph_scoped[idx].contains(&scoped) {
                        skel_morph_scoped[idx].push(scoped);
                    }
                } else {
                    skel_morph_names.push(mt.name.clone());
                    skel_morph_scoped.push(vec![scoped]);
                }
            }
        }

        // Gather all triangles of parts in this bucket:
        // flat-coloured, vertex-coloured (`COLOR_0`), textured, and textured+`COLOR_0`, all with `TEXCOORD_0`.
        struct SkinnedTri {
            v: [Vec3; 3],
            v_normals: [Vec3; 3],
            uv: [[f64; 2]; 3],
            uv1: Option<[[f64; 2]; 3]>,
            tangents: Option<[[f32; 4]; 3]>,
            vertex_colors: Option<[[f32; 3]; 3]>,
            mask_colors: Option<[[f32; 4]; 3]>,
            joints: [[u16; 4]; 3],
            weights: [[f32; 4]; 3],
            point_ids: Option<[u32; 3]>,
            body_point_ids: Option<[u32; 3]>,
            /// Optional reference `(mesh_idx, tri_idx, is_flipped_outline)` into `scene.meshes`
            /// so morph deltas stream directly without duplicating 32+ keys per triangle (~450 MB win).
            morph_ref: Option<(usize, usize, bool)>,
            /// Source `(scene_mesh_idx, scene_tri_idx)` for exact 0-based GLB hide-mask mapping.
            src_ref: Option<(usize, usize)>,
        }
        let mesh_morph_map: Vec<Vec<Option<usize>>> = if skel_morph_names.is_empty() {
            Vec::new()
        } else {
            scene
                .meshes
                .iter()
                .map(|pm| {
                    skel_morph_names
                        .iter()
                        .map(|tname| pm.morph_targets.iter().position(|m| &m.name == tname))
                        .collect()
                })
                .collect()
        };
        let mut mat_groups: Vec<(Color, Vec<SkinnedTri>)> = Vec::new();
        let mut neutral_skinned_groups: Vec<(NeutralMaterialInfo, Vec<SkinnedTri>)> = Vec::new();
        let mut neutral_skinned_decals: Vec<Value> = Vec::new();
        let mut vc_skinned_tris: Vec<SkinnedTri> = Vec::new();
        let mut pbr_skinned_groups: Vec<(PbrGltfMatKey, Vec<SkinnedTri>)> = Vec::new();
        // (mat_name, atlas_idx, factor, with_vc, tris)
        let mut tex_groups: Vec<(String, usize, [f32; 3], bool, Vec<SkinnedTri>)> = Vec::new();

        for &mesh_idx in &bucket_indices {
            let pm = &scene.meshes[mesh_idx];
            let Some(ref sd) = pm.skin_data else {
                continue;
            };
            if neutral && !pm.decals.is_empty() {
                if let Value::Array(arr) = neutral_decals_json(&pm.decals, Some(&pm.name)) {
                    neutral_skinned_decals.extend(arr);
                }
            }
            for (ti, tri) in pm.triangles.iter().enumerate() {
                let tri_uv1 = game_extras.lightmap_uv.map(|lm| lm.uv1[mesh_idx][ti]);
                let tri_point_ids = pm.tri_point_ids.get(ti).copied();
                let tri_body_point_ids = pm.tri_body_point_ids.get(ti).copied();
                let morph_ref = if skel_morph_names.is_empty() {
                    None
                } else {
                    Some((mesh_idx, ti, false))
                };
                let v_normals = if pm.is_smooth {
                    tri.v_normals
                } else {
                    [tri.normal, tri.normal, tri.normal]
                };
                if neutral {
                    let info = resolve_neutral_material(pm, ti);
                    let key = info.slot_key();
                    let mc = neutral_masks.as_ref().map(|m| m[mesh_idx][ti]);
                    let st = SkinnedTri {
                        v: tri.v,
                        v_normals,
                        uv: tri.uv,
                        uv1: tri_uv1,
                        tangents: None,
                        // Preserve skin details in the existing material slot.
                        // Explicit neutral masks have first claim on COLOR_0.
                        vertex_colors: if tri_point_ids.is_some() && mc.is_none() {
                            tri.vertex_colors
                        } else {
                            None
                        },
                        mask_colors: mc,
                        joints: sd.tri_joints[ti],
                        weights: sd.tri_weights[ti],
                        point_ids: tri_point_ids,
                        body_point_ids: tri_body_point_ids,
                        morph_ref,
                        src_ref: Some((mesh_idx, ti)),
                    };
                    if let Some(entry) = neutral_skinned_groups
                        .iter_mut()
                        .find(|(k, _)| k.slot_key() == key)
                    {
                        entry.1.push(st);
                    } else {
                        neutral_skinned_groups.push((info, vec![st]));
                    }
                    continue;
                }
                if let Some(painted_set) = painted {
                    let key = if painted_has_optical {
                        let thick = painted_set
                            .part_thickness_m
                            .get(mesh_idx)
                            .copied()
                            .unwrap_or(0.01);
                        PbrGltfMatKey::from_material_opt(pm.triangle_material(ti), thick)
                    } else {
                        PbrGltfMatKey::Opaque
                    };
                    let st = SkinnedTri {
                        v: tri.v,
                        v_normals,
                        uv: painted_set.layout.atlas_uvs[mesh_idx][ti],
                        uv1: tri_uv1,
                        tangents: None,
                        vertex_colors: None,
                        mask_colors: None,
                        joints: sd.tri_joints[ti],
                        weights: sd.tri_weights[ti],
                        point_ids: tri_point_ids,
                        body_point_ids: tri_body_point_ids,
                        morph_ref,
                        src_ref: Some((mesh_idx, ti)),
                    };
                    if let Some(entry) = pbr_skinned_groups.iter_mut().find(|(k, _)| k == &key) {
                        entry.1.push(st);
                    } else {
                        pbr_skinned_groups.push((key, vec![st]));
                    }
                    continue;
                }
                if let Some(pbr_set) = pbr {
                    let key = if pbr_has_optical {
                        let thick = pbr_set
                            .part_thickness_m
                            .get(mesh_idx)
                            .copied()
                            .unwrap_or(0.01);
                        PbrGltfMatKey::from_material_opt(pm.triangle_material(ti), thick)
                    } else {
                        PbrGltfMatKey::Opaque
                    };
                    let st = SkinnedTri {
                        v: tri.v,
                        v_normals,
                        uv: pbr_set.layout.atlas_uvs[mesh_idx][ti],
                        uv1: tri_uv1,
                        tangents: Some(pbr_set.layout.tangents[mesh_idx][ti]),
                        vertex_colors: None,
                        mask_colors: None,
                        joints: sd.tri_joints[ti],
                        weights: sd.tri_weights[ti],
                        point_ids: tri_point_ids,
                        body_point_ids: tri_body_point_ids,
                        morph_ref,
                        src_ref: Some((mesh_idx, ti)),
                    };
                    if let Some(entry) = pbr_skinned_groups.iter_mut().find(|(k, _)| k == &key) {
                        entry.1.push(st);
                    } else {
                        pbr_skinned_groups.push((key, vec![st]));
                    }
                    continue;
                }
                if let Some(local_ti) = tri.texture_idx {
                    if let Some(tex_spec) = pm.textures.get(local_ti) {
                        if let Some(binding) = atlas.binding_of(tex_spec) {
                            let with_vc = tri.vertex_colors.is_some();
                            let mapped_uv = [
                                tex_spec.map_uv(tri.uv[0]),
                                tex_spec.map_uv(tri.uv[1]),
                                tex_spec.map_uv(tri.uv[2]),
                            ];
                            let f = binding.factor;
                            let mat_name = tex_spec.label();
                            let g_idx = tex_groups
                                .iter()
                                .position(|(n, ai, gf, vc, _)| {
                                    *ai == binding.texture_idx
                                        && *vc == with_vc
                                        && gf[0].to_bits() == f[0].to_bits()
                                        && gf[1].to_bits() == f[1].to_bits()
                                        && gf[2].to_bits() == f[2].to_bits()
                                        && *n == mat_name
                                })
                                .unwrap_or_else(|| {
                                    let idx = tex_groups.len();
                                    tex_groups.push((
                                        mat_name,
                                        binding.texture_idx,
                                        f,
                                        with_vc,
                                        Vec::new(),
                                    ));
                                    idx
                                });
                            tex_groups[g_idx].4.push(SkinnedTri {
                                v: tri.v,
                                v_normals,
                                uv: mapped_uv,
                                uv1: tri_uv1,
                                tangents: None,
                                vertex_colors: tri.vertex_colors,
                                mask_colors: None,
                                joints: sd.tri_joints[ti],
                                weights: sd.tri_weights[ti],
                                point_ids: tri_point_ids,
                        body_point_ids: tri_body_point_ids,
                                morph_ref,
                                src_ref: Some((mesh_idx, ti)),
                            });
                            continue;
                        }
                    }
                }
                if tri.vertex_colors.is_some() {
                    vc_skinned_tris.push(SkinnedTri {
                        v: tri.v,
                        v_normals,
                        uv: tri.uv,
                        uv1: tri_uv1,
                        tangents: None,
                        vertex_colors: tri.vertex_colors,
                        mask_colors: None,
                        joints: sd.tri_joints[ti],
                        weights: sd.tri_weights[ti],
                        point_ids: tri_point_ids,
                        body_point_ids: tri_body_point_ids,
                        morph_ref,
                        src_ref: Some((mesh_idx, ti)),
                    });
                    continue;
                }
                let color = &pm.colors[tri.color_idx];
                let mat_name = color.material_name();
                let g_idx = mat_groups
                    .iter()
                    .position(|(c, _)| c.material_name() == mat_name && c.hex == color.hex)
                    .unwrap_or_else(|| {
                        let idx = mat_groups.len();
                        mat_groups.push((color.clone(), Vec::new()));
                        idx
                    });
                mat_groups[g_idx].1.push(SkinnedTri {
                    v: tri.v,
                    v_normals,
                    uv: tri.uv,
                    uv1: tri_uv1,
                    tangents: None,
                    vertex_colors: None,
                    mask_colors: None,
                    joints: sd.tri_joints[ti],
                    weights: sd.tri_weights[ti],
                    point_ids: tri_point_ids,
                        body_point_ids: tri_body_point_ids,
                    morph_ref,
                    src_ref: Some((mesh_idx, ti)),
                });
            }
        }

        let mut bucket_tri_cursor: usize = 0;
        let mut src_to_glb_tris: std::collections::HashMap<(usize, usize), Vec<usize>> =
            std::collections::HashMap::new();

        let mut write_skinned_prim = |tris: &[SkinnedTri],
                                      mat_idx: usize,
                                      include_color0: bool,
                                      bin: &mut Vec<u8>,
                                      buffer_views: &mut Vec<Value>,
                                      accessors: &mut Vec<Value>|
         -> Value {
            for tri in tris {
                if let Some(sr) = tri.src_ref {
                    src_to_glb_tris.entry(sr).or_default().push(bucket_tri_cursor);
                }
                bucket_tri_cursor += 1;
            }
            // Pre-weld shared corners on point-indexed morphed skinned meshes (e.g. mw.person with
            // 12..32 stepped keys) so `bin` and `weld_glb` stay ~6x smaller (< 1.2 GB peak RSS).
            let mut unique_corners: Vec<(usize, usize)> = Vec::new();
            let mut tri_corner_idx: Vec<u32> = Vec::with_capacity(tris.len() * 3);
            let preweld = !skel_morph_names.is_empty()
                && tris.iter().all(|t| {
                    t.point_ids.is_some()
                        && t.morph_ref.is_some()
                        && t.tangents.is_none()
                        && t.mask_colors.is_none()
                        && (neutral || t.vertex_colors.is_none())
                });
            if preweld {
                let mut seen: std::collections::HashMap<(usize, u32, [u32; 3], [u32; 2], Option<[u32; 2]>), u32> =
                    std::collections::HashMap::with_capacity(tris.len() / 2);
                for (ti, tri) in tris.iter().enumerate() {
                    let m_idx = tri.morph_ref.unwrap().0;
                    let pids = tri.point_ids.unwrap();
                    for c in 0..3 {
                        let na = tri.v_normals[c].to_f32_array();
                        let nb = [na[0].to_bits(), na[1].to_bits(), na[2].to_bits()];
                        let ub = [
                            clean_zero_f32(tri.uv[c][0] as f32).to_bits(),
                            clean_zero_f32(tri.uv[c][1] as f32).to_bits(),
                        ];
                        let u1b = tri.uv1.map(|u| {
                            [
                                clean_zero_f32(u[c][0] as f32).to_bits(),
                                clean_zero_f32(u[c][1] as f32).to_bits(),
                            ]
                        });
                        let key = (m_idx, pids[c], nb, ub, u1b);
                        let id = *seen.entry(key).or_insert_with(|| {
                            let ni = unique_corners.len() as u32;
                            unique_corners.push((ti, c));
                            ni
                        });
                        tri_corner_idx.push(id);
                    }
                }
            } else {
                unique_corners.reserve(tris.len() * 3);
                for ti in 0..tris.len() {
                    for c in 0..3 {
                        tri_corner_idx.push(unique_corners.len() as u32);
                        unique_corners.push((ti, c));
                    }
                }
            }
            let vert_count = unique_corners.len();
            let mut pos_min = [f32::INFINITY; 3];
            let mut pos_max = [f32::NEG_INFINITY; 3];

            // 1. POSITION
            align4(bin);
            let pos_offset = bin.len();
            for &(ti, c) in &unique_corners {
                let p = tris[ti].v[c].to_f32_array();
                for k in 0..3 {
                    if p[k] < pos_min[k] {
                        pos_min[k] = p[k];
                    }
                    if p[k] > pos_max[k] {
                        pos_max[k] = p[k];
                    }
                    bin.extend_from_slice(&p[k].to_le_bytes());
                }
            }
            let pos_len = bin.len() - pos_offset;
            let pos_bv = buffer_views.len();
            buffer_views.push(json!({
                "buffer": 0,
                "byteOffset": pos_offset,
                "byteLength": pos_len,
                "target": ARRAY_BUFFER
            }));
            let pos_acc = accessors.len();
            accessors.push(json!({
                "bufferView": pos_bv,
                "componentType": COMPONENT_FLOAT,
                "count": vert_count,
                "type": "VEC3",
                "min": [pos_min[0], pos_min[1], pos_min[2]],
                "max": [pos_max[0], pos_max[1], pos_max[2]]
            }));

            // 2. NORMAL
            align4(bin);
            let norm_offset = bin.len();
            for &(ti, c) in &unique_corners {
                for comp in tris[ti].v_normals[c].to_f32_array() {
                    bin.extend_from_slice(&comp.to_le_bytes());
                }
            }
            let norm_len = bin.len() - norm_offset;
            let norm_bv = buffer_views.len();
            buffer_views.push(json!({
                "buffer": 0,
                "byteOffset": norm_offset,
                "byteLength": norm_len,
                "target": ARRAY_BUFFER
            }));
            let norm_acc = accessors.len();
            accessors.push(json!({
                "bufferView": norm_bv,
                "componentType": COMPONENT_FLOAT,
                "count": vert_count,
                "type": "VEC3"
            }));

            // 3. TEXCOORD_0
            align4(bin);
            let uv_offset = bin.len();
            for &(ti, c) in &unique_corners {
                let uv = tris[ti].uv[c];
                let u = clean_zero_f32(uv[0] as f32);
                let v = clean_zero_f32(uv[1] as f32);
                bin.extend_from_slice(&u.to_le_bytes());
                bin.extend_from_slice(&v.to_le_bytes());
            }
            let uv_len = bin.len() - uv_offset;
            let uv_bv = buffer_views.len();
            buffer_views.push(json!({
                "buffer": 0,
                "byteOffset": uv_offset,
                "byteLength": uv_len,
                "target": ARRAY_BUFFER
            }));
            let uv_acc = accessors.len();
            accessors.push(json!({
                "bufferView": uv_bv,
                "componentType": COMPONENT_FLOAT,
                "count": vert_count,
                "type": "VEC2"
            }));

            let mut attrs = serde_json::Map::new();
            attrs.insert("POSITION".to_string(), json!(pos_acc));
            attrs.insert("NORMAL".to_string(), json!(norm_acc));
            attrs.insert("TEXCOORD_0".to_string(), json!(uv_acc));

            // 3b. Optional TEXCOORD_1 (lightmap UVs)
            if tris.first().is_some_and(|t| t.uv1.is_some()) {
                align4(bin);
                let uv1_offset = bin.len();
                for &(ti, c) in &unique_corners {
                    let uv = tris[ti].uv1.unwrap_or([[0.0, 0.0]; 3])[c];
                    let u = clean_zero_f32(uv[0] as f32);
                    let v = clean_zero_f32(uv[1] as f32);
                    bin.extend_from_slice(&u.to_le_bytes());
                    bin.extend_from_slice(&v.to_le_bytes());
                }
                let uv1_len = bin.len() - uv1_offset;
                let uv1_bv = buffer_views.len();
                buffer_views.push(json!({
                    "buffer": 0,
                    "byteOffset": uv1_offset,
                    "byteLength": uv1_len,
                    "target": ARRAY_BUFFER
                }));
                let uv1_acc = accessors.len();
                accessors.push(json!({
                    "bufferView": uv1_bv,
                    "componentType": COMPONENT_FLOAT,
                    "count": vert_count,
                    "type": "VEC2"
                }));
                attrs.insert("TEXCOORD_1".to_string(), json!(uv1_acc));
            }

            // 4. Optional COLOR_0
            if include_color0 {
                align4(bin);
                let col_offset = bin.len();
                for &(ti, c) in &unique_corners {
                    let corner = tris[ti].vertex_colors.unwrap()[c];
                    for &ch in &corner {
                        bin.extend_from_slice(&clean_zero_f32(ch.clamp(0.0, 1.0)).to_le_bytes());
                    }
                }
                let col_len = bin.len() - col_offset;
                let col_bv = buffer_views.len();
                buffer_views.push(json!({
                    "buffer": 0,
                    "byteOffset": col_offset,
                    "byteLength": col_len,
                    "target": ARRAY_BUFFER
                }));
                let col_acc = accessors.len();
                accessors.push(json!({
                    "bufferView": col_bv,
                    "componentType": COMPONENT_FLOAT,
                    "count": vert_count,
                    "type": "VEC3"
                }));
                attrs.insert("COLOR_0".to_string(), json!(col_acc));
            }

            // 5. JOINTS_0 (VEC4 UNSIGNED_SHORT)
            align4(bin);
            let j_offset = bin.len();
            for &(ti, c) in &unique_corners {
                for &idx16 in &tris[ti].joints[c] {
                    bin.extend_from_slice(&idx16.to_le_bytes());
                }
            }
            let j_len = bin.len() - j_offset;
            let j_bv = buffer_views.len();
            buffer_views.push(json!({
                "buffer": 0,
                "byteOffset": j_offset,
                "byteLength": j_len,
                "target": ARRAY_BUFFER
            }));
            let j_acc = accessors.len();
            accessors.push(json!({
                "bufferView": j_bv,
                "componentType": COMPONENT_UNSIGNED_SHORT,
                "count": vert_count,
                "type": "VEC4"
            }));
            attrs.insert("JOINTS_0".to_string(), json!(j_acc));

            // 6. WEIGHTS_0 (VEC4 FLOAT)
            align4(bin);
            let w_offset = bin.len();
            for &(ti, c) in &unique_corners {
                for &wf in &tris[ti].weights[c] {
                    bin.extend_from_slice(&wf.to_le_bytes());
                }
            }
            let w_len = bin.len() - w_offset;
            let w_bv = buffer_views.len();
            buffer_views.push(json!({
                "buffer": 0,
                "byteOffset": w_offset,
                "byteLength": w_len,
                "target": ARRAY_BUFFER
            }));
            let w_acc = accessors.len();
            accessors.push(json!({
                "bufferView": w_bv,
                "componentType": COMPONENT_FLOAT,
                "count": vert_count,
                "type": "VEC4"
            }));
            attrs.insert("WEIGHTS_0".to_string(), json!(w_acc));

            // 6b. Optional _POINT (surface point index in reference subdiv.py order: old, edge, face)
            if tris.iter().any(|t| t.point_ids.is_some()) {
                let max_id = tris
                    .iter()
                    .filter_map(|t| t.point_ids)
                    .flat_map(|ids| ids.into_iter())
                    .max()
                    .unwrap_or(0);
                let use_u16 = max_id < u16::MAX as u32;
                align4(bin);
                let pt_offset = bin.len();
                if use_u16 {
                    for &(ti, c) in &unique_corners {
                        let pid = tris[ti].point_ids.unwrap_or([u16::MAX as u32; 3])[c];
                        let v16 = pid.min(u16::MAX as u32) as u16;
                        bin.extend_from_slice(&v16.to_le_bytes());
                        bin.extend_from_slice(&0u16.to_le_bytes()); // 4-byte aligned stride
                    }
                } else {
                    for &(ti, c) in &unique_corners {
                        let pid = tris[ti].point_ids.unwrap_or([u32::MAX; 3])[c];
                        let f = if pid == u32::MAX { -1.0_f32 } else { pid as f32 };
                        bin.extend_from_slice(&f.to_le_bytes());
                    }
                }
                let pt_len = bin.len() - pt_offset;
                let pt_bv = buffer_views.len();
                if use_u16 {
                    buffer_views.push(json!({
                        "buffer": 0,
                        "byteOffset": pt_offset,
                        "byteLength": pt_len,
                        "byteStride": 4,
                        "target": ARRAY_BUFFER
                    }));
                } else {
                    buffer_views.push(json!({
                        "buffer": 0,
                        "byteOffset": pt_offset,
                        "byteLength": pt_len,
                        "target": ARRAY_BUFFER
                    }));
                }
                let pt_acc = accessors.len();
                accessors.push(json!({
                    "bufferView": pt_bv,
                    "componentType": if use_u16 { COMPONENT_UNSIGNED_SHORT } else { COMPONENT_FLOAT },
                    "count": vert_count,
                    "type": "SCALAR"
                }));
                attrs.insert("_POINT".to_string(), json!(pt_acc));
            }

            // 6c. Optional _BODY_POINT (shared body point index identical across anatomy=False/True)
            if tris.iter().any(|t| t.body_point_ids.is_some()) {
                let max_id = tris
                    .iter()
                    .filter_map(|t| t.body_point_ids)
                    .flat_map(|ids| ids.into_iter())
                    .max()
                    .unwrap_or(0);
                let use_u16 = max_id < u16::MAX as u32;
                align4(bin);
                let pt_offset = bin.len();
                if use_u16 {
                    for &(ti, c) in &unique_corners {
                        let pid = tris[ti].body_point_ids.unwrap_or([u16::MAX as u32; 3])[c];
                        let v16 = pid.min(u16::MAX as u32) as u16;
                        bin.extend_from_slice(&v16.to_le_bytes());
                        bin.extend_from_slice(&0u16.to_le_bytes());
                    }
                } else {
                    for &(ti, c) in &unique_corners {
                        let pid = tris[ti].body_point_ids.unwrap_or([u32::MAX; 3])[c];
                        let f = if pid == u32::MAX { -1.0_f32 } else { pid as f32 };
                        bin.extend_from_slice(&f.to_le_bytes());
                    }
                }
                let pt_len = bin.len() - pt_offset;
                let pt_bv = buffer_views.len();
                if use_u16 {
                    buffer_views.push(json!({
                        "buffer": 0,
                        "byteOffset": pt_offset,
                        "byteLength": pt_len,
                        "byteStride": 4,
                        "target": ARRAY_BUFFER
                    }));
                } else {
                    buffer_views.push(json!({
                        "buffer": 0,
                        "byteOffset": pt_offset,
                        "byteLength": pt_len,
                        "target": ARRAY_BUFFER
                    }));
                }
                let pt_acc = accessors.len();
                accessors.push(json!({
                    "bufferView": pt_bv,
                    "componentType": if use_u16 { COMPONENT_UNSIGNED_SHORT } else { COMPONENT_FLOAT },
                    "count": vert_count,
                    "type": "SCALAR"
                }));
                attrs.insert("_BODY_POINT".to_string(), json!(pt_acc));
            }

            // 7. indices
            align4(bin);
            let idx_offset = bin.len();
            for &idx in &tri_corner_idx {
                bin.extend_from_slice(&idx.to_le_bytes());
            }
            let idx_len = bin.len() - idx_offset;
            let idx_bv = buffer_views.len();
            buffer_views.push(json!({
                "buffer": 0,
                "byteOffset": idx_offset,
                "byteLength": idx_len,
                "target": ELEMENT_ARRAY_BUFFER
            }));
            let idx_acc = accessors.len();
            accessors.push(json!({
                "bufferView": idx_bv,
                "componentType": COMPONENT_UNSIGNED_INT,
                "count": tri_corner_idx.len(),
                "type": "SCALAR"
            }));

            let mut prim_obj = serde_json::Map::new();
            prim_obj.insert("attributes".to_string(), Value::Object(attrs));
            prim_obj.insert("indices".to_string(), json!(idx_acc));
            prim_obj.insert("material".to_string(), json!(mat_idx));
            prim_obj.insert("mode".to_string(), json!(MODE_TRIANGLES));

            // 8. Optional morph targets on skinned primitives (sparse by default unless `dense_morphs`).
            if !skel_morph_names.is_empty() {
                let dense_m = scene.dense_morphs || game_extras.dense_morphs;
                let n_targets = skel_morph_names.len();
                let mut targets_json: Vec<Value> = Vec::with_capacity(n_targets);
                let mut pos_deltas: Vec<Vec3> = Vec::with_capacity(vert_count);
                let mut nrm_deltas: Vec<Vec3> = Vec::with_capacity(vert_count);
                for mi in 0..n_targets {
                    pos_deltas.clear();
                    nrm_deltas.clear();
                    for &(ti, c) in &unique_corners {
                        let dp = tris[ti]
                            .morph_ref
                            .and_then(|(m_idx, t_idx, flip)| {
                                let mt_i = mesh_morph_map[m_idx][mi]?;
                                let raw = scene.meshes[m_idx].morph_targets[mt_i].tri_pos_deltas[t_idx];
                                Some(if flip { [raw[0], raw[2], raw[1]][c] } else { raw[c] })
                            })
                            .unwrap_or(Vec3::ZERO);
                        let dn = tris[ti]
                            .morph_ref
                            .and_then(|(m_idx, t_idx, flip)| {
                                if flip {
                                    return None;
                                }
                                let mt_i = mesh_morph_map[m_idx][mi]?;
                                Some(scene.meshes[m_idx].morph_targets[mt_i].tri_norm_deltas[t_idx][c])
                            })
                            .unwrap_or(Vec3::ZERO);
                        pos_deltas.push(dp);
                        nrm_deltas.push(dn);
                    }
                    targets_json.push(crate::morph_sparse::write_morph_target_accessors(
                        &pos_deltas,
                        &nrm_deltas,
                        dense_m,
                        bin,
                        buffer_views,
                        accessors,
                    ));
                }
                prim_obj.insert("targets".to_string(), Value::Array(targets_json));
            }

            Value::Object(prim_obj)
        };

        if !pbr_skinned_groups.is_empty()
            || !neutral_skinned_groups.is_empty()
            || !mat_groups.is_empty()
            || !vc_skinned_tris.is_empty()
            || !tex_groups.is_empty()
        {
            let mut primitives = Vec::with_capacity(
                pbr_skinned_groups.len()
                    + neutral_skinned_groups.len()
                    + mat_groups.len()
                    + usize::from(!vc_skinned_tris.is_empty())
                    + tex_groups.len(),
            );
            for (key, pbr_skinned_tris) in &pbr_skinned_groups {
                let mat_idx = if !pbr_has_optical && !painted_has_optical {
                    0
                } else {
                    let sk_key = (key.clone(), None);
                    match pbr_mat_keys.iter().position(|k| k == &sk_key) {
                        Some(idx) => idx,
                        None => {
                            let idx = materials.len();
                            pbr_mat_keys.push(sk_key);
                            if let Some(painted_set) = painted {
                                materials.push(key.to_painted_gltf_material(
                                    &scene.asset_name,
                                    idx,
                                    painted_set.config.lit,
                                    &mut extensions_used,
                                ));
                            } else {
                                materials.push(key.to_gltf_material(
                                    &scene.asset_name,
                                    idx,
                                    &mut extensions_used,
                                ));
                            }
                            idx
                        }
                    }
                };
                let mut prim = write_skinned_prim(
                    pbr_skinned_tris,
                    mat_idx,
                    false,
                    &mut bin,
                    &mut buffer_views,
                    &mut accessors,
                );
                if pbr_skinned_tris[0].tangents.is_some() {
                    align4(&mut bin);
                    let tan_offset = bin.len();
                    for tri in pbr_skinned_tris {
                        let ts = tri.tangents.unwrap();
                        for t in ts {
                            for comp in crate::gltf_normals::gltf_tangent(t) {
                                bin.extend_from_slice(&clean_zero_f32(comp).to_le_bytes());
                            }
                        }
                    }
                    let tan_len = bin.len() - tan_offset;
                    let tan_bv = buffer_views.len();
                    buffer_views.push(json!({
                        "buffer": 0,
                        "byteOffset": tan_offset,
                        "byteLength": tan_len,
                        "target": ARRAY_BUFFER
                    }));
                    let tan_acc = accessors.len();
                    accessors.push(json!({
                        "bufferView": tan_bv,
                        "componentType": COMPONENT_FLOAT,
                        "count": pbr_skinned_tris.len() * 3,
                        "type": "VEC4"
                    }));
                    if let Some(attrs) = prim.get_mut("attributes").and_then(|v| v.as_object_mut())
                    {
                        attrs.insert("TANGENT".to_string(), json!(tan_acc));
                    }
                }
                primitives.push(prim);
            }
            for (info, tris) in &mut neutral_skinned_groups {
                if tris.is_empty() {
                    continue;
                }
                // Vertex colours are absolute linear RGB. A white carrier
                // avoids multiplying the skin tint twice. Keep the original
                // tint in extras for tools consuming neutral material slots.
                let painted_skin = tris.iter().any(|t| t.vertex_colors.is_some());
                let mut key = info.slot_key();
                if painted_skin {
                    key.push_str("|vertex_colour");
                    let tint = info.tint.to_linear_rgb();
                    for tri in tris.iter_mut() {
                        tri.vertex_colors.get_or_insert([tint; 3]);
                    }
                }
                let mat_idx = match neutral_mat_keys.iter().position(|k| k == &key) {
                    Some(idx) => idx,
                    None => {
                        let idx = materials.len();
                        neutral_mat_keys.push(key);
                        let mut mat = info.to_gltf_json(&mut extensions_used);
                        if painted_skin {
                            mat["pbrMetallicRoughness"]["baseColorFactor"] = json!([1.0, 1.0, 1.0, 1.0]);
                        }
                        materials.push(mat);
                        idx
                    }
                };
                let mut prim = write_skinned_prim(
                    tris,
                    mat_idx,
                    painted_skin,
                    &mut bin,
                    &mut buffer_views,
                    &mut accessors,
                );
                if tris.first().is_some_and(|t| t.mask_colors.is_some()) {
                    align4(&mut bin);
                    let mc_offset = bin.len();
                    for tri in tris.iter() {
                        let mc = tri.mask_colors.unwrap();
                        for corner in &mc {
                            for &c in corner {
                                bin.extend_from_slice(
                                    &clean_zero_f32(c.clamp(0.0, 1.0)).to_le_bytes(),
                                );
                            }
                        }
                    }
                    let mc_len = bin.len() - mc_offset;
                    let mc_bv = buffer_views.len();
                    buffer_views.push(json!({
                        "buffer": 0,
                        "byteOffset": mc_offset,
                        "byteLength": mc_len,
                        "target": ARRAY_BUFFER
                    }));
                    let mc_acc = accessors.len();
                    accessors.push(json!({
                        "bufferView": mc_bv,
                        "componentType": COMPONENT_FLOAT,
                        "count": tris.len() * 3,
                        "type": "VEC4"
                    }));
                    if let Some(attrs) = prim.get_mut("attributes").and_then(|v| v.as_object_mut())
                    {
                        attrs.insert("COLOR_0".to_string(), json!(mc_acc));
                    }
                }
                primitives.push(prim);
            }
            for (color, tris) in &mat_groups {
                if tris.is_empty() {
                    continue;
                }
                let mat_name = color.material_name();
                let mat_key = if let Some((toon_cfg, _)) = toon {
                    let _ = toon_cfg;
                    (mat_name.clone(), format!("__toon_sk_{}", color.hex))
                } else {
                    (mat_name.clone(), color.hex.clone())
                };
                let mat_idx = match material_keys.iter().position(|k| k == &mat_key) {
                    Some(idx) => idx,
                    None => {
                        let idx = materials.len();
                        let lin = color.to_linear_rgb();
                        material_keys.push(mat_key);
                        if let Some((toon_cfg, _)) = toon {
                            materials.push(json!({
                                "name": mat_name,
                                "pbrMetallicRoughness": {
                                    "baseColorFactor": [lin[0], lin[1], lin[2], 1.0_f32],
                                    "metallicFactor": 0.0_f32,
                                    "roughnessFactor": 1.0_f32
                                },
                                "extras": toon_extras_json(toon_cfg, false, false)
                            }));
                        } else {
                            materials.push(json!({
                                "name": mat_name,
                                "pbrMetallicRoughness": {
                                    "baseColorFactor": [lin[0], lin[1], lin[2], 1.0_f32],
                                    "metallicFactor": 0.0_f32,
                                    "roughnessFactor": 0.9_f32
                                }
                            }));
                        }
                        idx
                    }
                };
                primitives.push(write_skinned_prim(
                    tris,
                    mat_idx,
                    false,
                    &mut bin,
                    &mut buffer_views,
                    &mut accessors,
                ));
            }

            if !vc_skinned_tris.is_empty() {
                let mat_key = if toon.is_some() {
                    (
                        "toon_vertex_color".to_string(),
                        "__toon_sk_vertex_color__".to_string(),
                    )
                } else {
                    ("vertex_color".to_string(), "__vertex_color__".to_string())
                };
                let mat_idx = match material_keys.iter().position(|k| k == &mat_key) {
                    Some(idx) => idx,
                    None => {
                        let idx = materials.len();
                        material_keys.push(mat_key);
                        if let Some((toon_cfg, _)) = toon {
                            materials.push(json!({
                                "name": "toon_vertex_color",
                                "pbrMetallicRoughness": {
                                    "baseColorFactor": [1.0_f32, 1.0_f32, 1.0_f32, 1.0_f32],
                                    "metallicFactor": 0.0_f32,
                                    "roughnessFactor": 1.0_f32
                                },
                                "extras": toon_extras_json(toon_cfg, false, false)
                            }));
                        } else {
                            materials.push(json!({
                                "name": "vertex_color",
                                "pbrMetallicRoughness": {
                                    "baseColorFactor": [1.0_f32, 1.0_f32, 1.0_f32, 1.0_f32],
                                    "metallicFactor": 0.0_f32,
                                    "roughnessFactor": 0.9_f32
                                }
                            }));
                        }
                        idx
                    }
                };
                primitives.push(write_skinned_prim(
                    &vc_skinned_tris,
                    mat_idx,
                    true,
                    &mut bin,
                    &mut buffer_views,
                    &mut accessors,
                ));
            }

            for (mat_name, atlas_idx, f, with_vc, tris) in &tex_groups {
                if tris.is_empty() {
                    continue;
                }
                let mat_key = (
                    mat_name.clone(),
                    format!(
                        "__tex_{atlas_idx}_{:08x}_{:08x}_{:08x}__",
                        f[0].to_bits(),
                        f[1].to_bits(),
                        f[2].to_bits()
                    ),
                );
                let mat_idx = match material_keys.iter().position(|k| k == &mat_key) {
                    Some(idx) => idx,
                    None => {
                        let idx = materials.len();
                        material_keys.push(mat_key);
                        materials.push(json!({
                            "name": mat_name,
                            "pbrMetallicRoughness": {
                                "baseColorFactor": [
                                    clean_zero_f32(f[0]),
                                    clean_zero_f32(f[1]),
                                    clean_zero_f32(f[2]),
                                    1.0_f32
                                ],
                                "baseColorTexture": { "index": atlas_idx },
                                "metallicFactor": 0.0_f32,
                                "roughnessFactor": 0.9_f32
                            }
                        }));
                        idx
                    }
                };
                primitives.push(write_skinned_prim(
                    tris,
                    mat_idx,
                    *with_vc,
                    &mut bin,
                    &mut buffer_views,
                    &mut accessors,
                ));
            }

            // Append skinned inverted-hull outline triangles when exporting in toon style.
            if let Some((toon_cfg, outline_meshes)) = toon {
                let mut sk_out_tris: Vec<SkinnedTri> = Vec::new();
                for om in outline_meshes {
                    if !bucket_indices.contains(&om.part_idx) {
                        continue;
                    }
                    let Some(pm) = scene.meshes.get(om.part_idx) else {
                        continue;
                    };
                    if pm.skin_data.as_ref().map(|s| s.skeleton_index) != Some(skel_idx) {
                        continue;
                    }
                    let direct_map = om.triangles.len() == pm.triangles.len();
                    for (oti, ot) in om.triangles.iter().enumerate() {
                        if let (Some(j), Some(w)) = (ot.joints, ot.weights) {
                            let mref = if !skel_morph_names.is_empty() && direct_map {
                                Some((om.part_idx, oti, true))
                            } else {
                                None
                            };
                            sk_out_tris.push(SkinnedTri {
                                v: ot.v,
                                v_normals: ot.v_normals,
                                uv: [[0.0, 0.0]; 3],
                                uv1: None,
                                tangents: None,
                                vertex_colors: None,
                                mask_colors: None,
                                joints: j,
                                weights: w,
                                point_ids: None,
                                body_point_ids: None,
                                morph_ref: mref,
                                src_ref: if direct_map {
                                    Some((om.part_idx, oti))
                                } else {
                                    None
                                },
                            });
                        }
                    }
                }
                if !sk_out_tris.is_empty() {
                    let out_mat_idx = match toon_outline_mat_idx {
                        Some(idx) => idx,
                        None => {
                            let idx = materials.len();
                            let olin = toon_cfg.outline_color.to_linear_rgb();
                            extensions_used.insert("KHR_materials_unlit");
                            materials.push(json!({
                                "name": "toon_outline",
                                "pbrMetallicRoughness": {
                                    "baseColorFactor": [
                                        clean_zero_f32(olin[0]),
                                        clean_zero_f32(olin[1]),
                                        clean_zero_f32(olin[2]),
                                        1.0_f32
                                    ],
                                    "metallicFactor": 0.0_f32,
                                    "roughnessFactor": 1.0_f32
                                },
                                "extensions": {
                                    "KHR_materials_unlit": {}
                                },
                                "extras": toon_extras_json(toon_cfg, false, true)
                            }));
                            material_keys.push((
                                "toon_outline".to_string(),
                                "__toon_outline__".to_string(),
                            ));
                            toon_outline_mat_idx = Some(idx);
                            idx
                        }
                    };
                    primitives.push(write_skinned_prim(
                        &sk_out_tris,
                        out_mat_idx,
                        false,
                        &mut bin,
                        &mut buffer_views,
                        &mut accessors,
                    ));
                }
            }

            let merged_mesh_idx = meshes.len();
            let mut merged_mesh_obj = serde_json::Map::new();
            merged_mesh_obj.insert("name".to_string(), json!(bucket_name));
            merged_mesh_obj.insert("primitives".to_string(), json!(primitives));
            if neutral && !neutral_skinned_decals.is_empty() {
                merged_mesh_obj.insert(
                    "extras".to_string(),
                    json!({
                        "meshwright": {
                            "decals": Value::Array(neutral_skinned_decals)
                        }
                    }),
                );
            }
            if !skel_morph_names.is_empty() {
                let weights: Vec<Value> = skel_morph_names.iter().map(|_| json!(0.0_f32)).collect();
                let names: Vec<Value> = skel_morph_names.iter().map(|n| json!(n)).collect();
                merged_mesh_obj.insert("weights".to_string(), Value::Array(weights));
                let extras_entry = merged_mesh_obj
                    .entry("extras".to_string())
                    .or_insert_with(|| json!({}));
                if let Some(eobj) = extras_entry.as_object_mut() {
                    eobj.insert("targetNames".to_string(), Value::Array(names));
                    // Slice 68 item 4: export per-key parent-space bone head offsets (metres)
                    // on the skinned mesh as `extras.joint_offsets` (omitting bones < 0.05 mm
                    // and keys with no moved bone).
                    let mut joff_map = serde_json::Map::new();
                    for tname in &skel_morph_names {
                        for &mesh_idx in &bucket_indices {
                            if let Some(bones_map) = scene.meshes[mesh_idx].joint_offsets.get(tname) {
                                if !bones_map.is_empty() {
                                    let mut bobj = serde_json::Map::new();
                                    for (bname, &[dx, dy, dz]) in bones_map {
                                        bobj.insert(
                                            bname.clone(),
                                            json!([
                                                clean_zero_f32(dx as f32),
                                                clean_zero_f32(dy as f32),
                                                clean_zero_f32(dz as f32)
                                            ]),
                                        );
                                    }
                                    joff_map.insert(tname.clone(), Value::Object(bobj));
                                    break;
                                }
                            }
                        }
                    }
                    if !joff_map.is_empty() {
                        eobj.insert("joint_offsets".to_string(), Value::Object(joff_map));
                    }
                }
            }
            meshes.push(Value::Object(merged_mesh_obj));
            drop(write_skinned_prim);
            emitted_skinned_buckets.push(EmittedSkinnedBucket {
                gltf_mesh_idx: merged_mesh_idx,
                gltf_mesh_name: bucket_name.clone(),
                total_tris: bucket_tri_cursor,
                bucket_indices,
                src_to_glb_tris,
            });

            let mesh_node_idx = nodes.len();
            nodes.push(json!({
                "name": bucket_name,
                "mesh": merged_mesh_idx,
                "skin": skin_idx
            }));
            if !skel_morph_names.is_empty() {
                skel_morph_nodes.push((mesh_node_idx, skel_morph_names, skel_morph_scoped));
            }
            container_children.push(mesh_node_idx);
        }
        }

        nodes[skel_container_idx] = json!({
            "name": skel.name,
            "children": container_children
        });
        skel_bone_nodes.push(bone_nodes);
    }

    // Slice 68 round 2 (item 1): write `mesh.extras.hides` on covering skinned meshes using
    // exact 0-based GLB triangle indices and unique covered glTF mesh names.
    if !scene.hide_masks.is_empty() && !emitted_skinned_buckets.is_empty() {
        let mut scene_mesh_to_bucket: std::collections::HashMap<usize, usize> =
            std::collections::HashMap::new();
        for (bi, b) in emitted_skinned_buckets.iter().enumerate() {
            for &smi in &b.bucket_indices {
                scene_mesh_to_bucket.insert(smi, bi);
            }
        }
        for (cov_bi, cov_b) in emitted_skinned_buckets.iter().enumerate() {
            let mut by_target: std::collections::BTreeMap<usize, BTreeSet<usize>> =
                std::collections::BTreeMap::new();
            for &cov_smi in &cov_b.bucket_indices {
                let Some(entries) = scene.hide_masks.get(&cov_smi) else {
                    continue;
                };
                for (t_smi, src_tris) in entries {
                    let Some(&t_bi) = scene_mesh_to_bucket.get(t_smi) else {
                        continue;
                    };
                    if t_bi == cov_bi {
                        continue;
                    }
                    let t_b = &emitted_skinned_buckets[t_bi];
                    let set = by_target.entry(t_bi).or_default();
                    for &src_ti in src_tris {
                        if let Some(glb_tris) = t_b.src_to_glb_tris.get(&(*t_smi, src_ti)) {
                            for &gt in glb_tris {
                                if gt < t_b.total_tris {
                                    set.insert(gt);
                                }
                            }
                        }
                    }
                }
            }
            let mut hides_entries: Vec<(String, Vec<usize>)> = by_target
                .into_iter()
                .filter_map(|(t_bi, tris)| {
                    if tris.is_empty() {
                        None
                    } else {
                        Some((
                            emitted_skinned_buckets[t_bi].gltf_mesh_name.clone(),
                            tris.into_iter().collect(),
                        ))
                    }
                })
                .collect();
            if !hides_entries.is_empty() {
                hides_entries.sort_by(|a, b| {
                    let a_body = a.0 == "body";
                    let b_body = b.0 == "body";
                    b_body.cmp(&a_body).then_with(|| a.0.cmp(&b.0))
                });
                let hides_val = if hides_entries.len() == 1 {
                    let (ref mname, ref tris) = hides_entries[0];
                    json!({
                        "mesh": mname,
                        "triangles": tris
                    })
                } else {
                    Value::Array(
                        hides_entries
                            .iter()
                            .map(|(mname, tris)| {
                                json!({
                                    "mesh": mname,
                                    "triangles": tris
                                })
                            })
                            .collect(),
                    )
                };
                if let Some(mobj) = meshes
                    .get_mut(cov_b.gltf_mesh_idx)
                    .and_then(|v| v.as_object_mut())
                {
                    let extras_entry = mobj
                        .entry("extras".to_string())
                        .or_insert_with(|| json!({}));
                    if let Some(eobj) = extras_entry.as_object_mut() {
                        eobj.insert("hides".to_string(), hides_val);
                    }
                }
            }
        }
    }

    if neutral {
        for node in &mut nodes {
            let Some(m_idx) = node
                .get("mesh")
                .and_then(|v| v.as_u64())
                .map(|v| v as usize)
            else {
                continue;
            };
            let Some(decals_val) = meshes
                .get(m_idx)
                .and_then(|m| m.get("extras"))
                .and_then(|e| e.get("meshwright"))
                .and_then(|mw| mw.get("decals"))
                .cloned()
            else {
                continue;
            };
            if let Some(node_obj) = node.as_object_mut() {
                let extras_entry = node_obj
                    .entry("extras".to_string())
                    .or_insert_with(|| json!({}));
                if let Some(extras_obj) = extras_entry.as_object_mut() {
                    let mw_entry = extras_obj
                        .entry("meshwright".to_string())
                        .or_insert_with(|| json!({}));
                    if let Some(mw_obj) = mw_entry.as_object_mut() {
                        mw_obj.insert("decals".to_string(), decals_val);
                    }
                }
            }
        }
    }

    // Slice 11b: transparent parts inside transparent parts carry a sorting hint for engines
    // that sort transparent objects whole (Godot's `GeometryInstance3D.sorting_offset`).
    crate::oit::attach_transparent_sorting_offsets(scene, &mesh_node_indices, &mut nodes);

    // Optional Godot-native `OMI_physics_body` + `OMI_physics_shape` collision shapes.
    let pre_collider_mesh_len = meshes.len();
    let omi_physics_shape_ext = write_omi_physics_to_gltf(
        &scene.asset_name,
        game_extras.colliders,
        &mut bin,
        &mut buffer_views,
        &mut accessors,
        &mut meshes,
        &mut nodes,
        &mut root_child_indices,
        &mut extensions_used,
    );
    for mi in pre_collider_mesh_len..meshes.len() {
        let desired = meshes[mi]
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let unique = claim_unique_mesh_name(&desired, &mut used_mesh_names, mi);
        if let Some(mobj) = meshes[mi].as_object_mut() {
            mobj.insert("name".to_string(), json!(unique));
        }
    }

    nodes[0] = if neutral {
        json!({
            "name": scene.asset_name,
            "children": root_child_indices,
            "extras": neutral_asset_extras_json(&scene.masks)
        })
    } else {
        json!({
            "name": scene.asset_name,
            "children": root_child_indices
        })
    };

    // Build one glTF animation per joint, named `<node name>_open`, 1.0 s linear from min to max.
    let mut animations: Vec<Value> = Vec::with_capacity(pending_anims.len() + scene.clips.len());
    for anim in &pending_anims {
        let j = &anim.joint;
        match j.kind {
            JointKind::Hinge => {
                // Split rotations > 90 degrees so linear quaternion SLERP always turns the right way.
                let span = (j.max - j.min).abs();
                let steps = (span / 90.0).ceil().max(1.0) as usize;
                let count = steps + 1;

                // Input times (0.0 ..= 1.0)
                align4(&mut bin);
                let t_offset = bin.len();
                for k in 0..count {
                    let t = clean_zero_f32((k as f64 / steps as f64) as f32);
                    bin.extend_from_slice(&t.to_le_bytes());
                }
                let t_len = bin.len() - t_offset;
                let t_bv = buffer_views.len();
                buffer_views.push(json!({
                    "buffer": 0,
                    "byteOffset": t_offset,
                    "byteLength": t_len
                }));
                let t_acc = accessors.len();
                accessors.push(json!({
                    "bufferView": t_bv,
                    "componentType": COMPONENT_FLOAT,
                    "count": count,
                    "type": "SCALAR",
                    "min": [0.0_f32],
                    "max": [1.0_f32]
                }));

                // Output quaternions (VEC4) with hemisphere sign continuity
                align4(&mut bin);
                let q_offset = bin.len();
                let mut prev_q: Option<[f32; 4]> = None;
                for k in 0..count {
                    let frac = k as f64 / steps as f64;
                    let deg = j.min + (j.max - j.min) * frac;
                    let mut q = quat_from_axis_angle_deg(j.axis, deg);
                    if let Some(pq) = prev_q {
                        let dot = pq[0] * q[0] + pq[1] * q[1] + pq[2] * q[2] + pq[3] * q[3];
                        if dot < 0.0 {
                            q = [
                                clean_zero_f32(-q[0]),
                                clean_zero_f32(-q[1]),
                                clean_zero_f32(-q[2]),
                                clean_zero_f32(-q[3]),
                            ];
                        }
                    }
                    prev_q = Some(q);
                    for comp in q {
                        bin.extend_from_slice(&comp.to_le_bytes());
                    }
                }
                let q_len = bin.len() - q_offset;
                let q_bv = buffer_views.len();
                buffer_views.push(json!({
                    "buffer": 0,
                    "byteOffset": q_offset,
                    "byteLength": q_len
                }));
                let q_acc = accessors.len();
                accessors.push(json!({
                    "bufferView": q_bv,
                    "componentType": COMPONENT_FLOAT,
                    "count": count,
                    "type": "VEC4"
                }));

                animations.push(json!({
                    "name": format!("{}_open", anim.node_name),
                    "samplers": [{
                        "input": t_acc,
                        "interpolation": "LINEAR",
                        "output": q_acc
                    }],
                    "channels": [{
                        "sampler": 0,
                        "target": {
                            "node": anim.node_idx,
                            "path": "rotation"
                        }
                    }]
                }));
            }
            JointKind::Slider => {
                align4(&mut bin);
                let t_offset = bin.len();
                for t in [0.0_f32, 1.0_f32] {
                    bin.extend_from_slice(&t.to_le_bytes());
                }
                let t_len = bin.len() - t_offset;
                let t_bv = buffer_views.len();
                buffer_views.push(json!({
                    "buffer": 0,
                    "byteOffset": t_offset,
                    "byteLength": t_len
                }));
                let t_acc = accessors.len();
                accessors.push(json!({
                    "bufferView": t_bv,
                    "componentType": COMPONENT_FLOAT,
                    "count": 2,
                    "type": "SCALAR",
                    "min": [0.0_f32],
                    "max": [1.0_f32]
                }));

                align4(&mut bin);
                let p_offset = bin.len();
                let p_min = anim.base_translation.add(j.axis.scale(j.min)).to_f32_array();
                let p_max = anim.base_translation.add(j.axis.scale(j.max)).to_f32_array();
                for p in [p_min, p_max] {
                    for comp in p {
                        bin.extend_from_slice(&comp.to_le_bytes());
                    }
                }
                let p_len = bin.len() - p_offset;
                let p_bv = buffer_views.len();
                buffer_views.push(json!({
                    "buffer": 0,
                    "byteOffset": p_offset,
                    "byteLength": p_len
                }));
                let p_acc = accessors.len();
                accessors.push(json!({
                    "bufferView": p_bv,
                    "componentType": COMPONENT_FLOAT,
                    "count": 2,
                    "type": "VEC3"
                }));

                animations.push(json!({
                    "name": format!("{}_open", anim.node_name),
                    "samplers": [{
                        "input": t_acc,
                        "interpolation": "LINEAR",
                        "output": p_acc
                    }],
                    "channels": [{
                        "sampler": 0,
                        "target": {
                            "node": anim.node_idx,
                            "path": "translation"
                        }
                    }]
                }));
            }
            JointKind::Spin => {
                // Full 360-degree looping rotation in 1.0 s (4 quarter-turn steps with hemisphere continuity)
                let steps = 4_usize;
                let count = steps + 1;

                align4(&mut bin);
                let t_offset = bin.len();
                for k in 0..count {
                    let t = clean_zero_f32((k as f64 / steps as f64) as f32);
                    bin.extend_from_slice(&t.to_le_bytes());
                }
                let t_len = bin.len() - t_offset;
                let t_bv = buffer_views.len();
                buffer_views.push(json!({
                    "buffer": 0,
                    "byteOffset": t_offset,
                    "byteLength": t_len
                }));
                let t_acc = accessors.len();
                accessors.push(json!({
                    "bufferView": t_bv,
                    "componentType": COMPONENT_FLOAT,
                    "count": count,
                    "type": "SCALAR",
                    "min": [0.0_f32],
                    "max": [1.0_f32]
                }));

                align4(&mut bin);
                let q_offset = bin.len();
                let mut prev_q: Option<[f32; 4]> = None;
                for k in 0..count {
                    let deg = 360.0 * (k as f64 / steps as f64);
                    let mut q = quat_from_axis_angle_deg(j.axis, deg);
                    if let Some(pq) = prev_q {
                        let dot = pq[0] * q[0] + pq[1] * q[1] + pq[2] * q[2] + pq[3] * q[3];
                        if dot < 0.0 {
                            q = [
                                clean_zero_f32(-q[0]),
                                clean_zero_f32(-q[1]),
                                clean_zero_f32(-q[2]),
                                clean_zero_f32(-q[3]),
                            ];
                        }
                    }
                    prev_q = Some(q);
                    for comp in q {
                        bin.extend_from_slice(&comp.to_le_bytes());
                    }
                }
                let q_len = bin.len() - q_offset;
                let q_bv = buffer_views.len();
                buffer_views.push(json!({
                    "buffer": 0,
                    "byteOffset": q_offset,
                    "byteLength": q_len
                }));
                let q_acc = accessors.len();
                accessors.push(json!({
                    "bufferView": q_bv,
                    "componentType": COMPONENT_FLOAT,
                    "count": count,
                    "type": "VEC4"
                }));

                animations.push(json!({
                    "name": format!("{}_spin", anim.node_name),
                    "samplers": [{
                        "input": t_acc,
                        "interpolation": "LINEAR",
                        "output": q_acc
                    }],
                    "channels": [{
                        "sampler": 0,
                        "target": {
                            "node": anim.node_idx,
                            "path": "rotation"
                        }
                    }]
                }));
            }
        }
    }

    // Build one glTF animation per clip, targeting skeleton bone nodes and/or morph target weights.
    for clip in &scene.clips {
        let mut samplers: Vec<Value> = Vec::new();
        let mut channels: Vec<Value> = Vec::new();

        if !clip.keys.is_empty() && !scene.skeletons.is_empty() {
            let sampled_keys: Vec<(f64, &crate::anim::Pose)> = if clip.keys.len() >= 2 {
                clip.keys.iter().map(|(t, p)| (*t, p)).collect()
            } else {
                vec![(0.0, &clip.keys[0].1), (clip.seconds, &clip.keys[0].1)]
            };
            let key_count = sampled_keys.len();

            // Shared input times accessor
            align4(&mut bin);
            let t_offset = bin.len();
            let t_min = clean_zero_f32(sampled_keys[0].0 as f32);
            let t_max = clean_zero_f32(sampled_keys[key_count - 1].0 as f32);
            for &(t, _) in &sampled_keys {
                let tf = clean_zero_f32(t as f32);
                bin.extend_from_slice(&tf.to_le_bytes());
            }
            let t_len = bin.len() - t_offset;
            let t_bv = buffer_views.len();
            buffer_views.push(json!({
                "buffer": 0,
                "byteOffset": t_offset,
                "byteLength": t_len
            }));
            let t_acc = accessors.len();
            accessors.push(json!({
                "bufferView": t_bv,
                "componentType": COMPONENT_FLOAT,
                "count": key_count,
                "type": "SCALAR",
                "min": [t_min],
                "max": [t_max]
            }));

            let is_partial_layer = clip.hand_layer.is_some() || clip.face_layer;
            for (skel_idx, skel) in scene.skeletons.iter().enumerate() {
                let bone_nodes = &skel_bone_nodes[skel_idx];
                for bi in 0..skel.bones.len() {
                    let bname = skel.bones[bi].name.as_str();
                    let touched = sampled_keys
                        .iter()
                        .any(|(_, pose)| pose.rotations.contains_key(bname));
                    if is_partial_layer && !touched {
                        continue;
                    }
                    // Slice 74 (F4): body clips never touch LeftEye/RightEye/Jaw unless explicitly
                    // keyed, so body clips and face clips target disjoint bone channels in glTF.
                    if !is_partial_layer
                        && !touched
                        && matches!(bname, "LeftEye" | "RightEye" | "Jaw")
                    {
                        continue;
                    }
                    align4(&mut bin);
                    let q_offset = bin.len();
                    let mut prev_q: Option<Quat> = None;
                    for &(_, pose) in &sampled_keys {
                        let mut q = pose.rotation_for_bone(skel, bi);
                        if let Some(pq) = prev_q {
                            if pq.dot(q) < 0.0 {
                                q = q.negate();
                            }
                        }
                        prev_q = Some(q);
                        for comp in q.to_f32_xyzw() {
                            bin.extend_from_slice(&comp.to_le_bytes());
                        }
                    }
                    let q_len = bin.len() - q_offset;
                    let q_bv = buffer_views.len();
                    buffer_views.push(json!({
                        "buffer": 0,
                        "byteOffset": q_offset,
                        "byteLength": q_len
                    }));
                    let q_acc = accessors.len();
                    accessors.push(json!({
                        "bufferView": q_bv,
                        "componentType": COMPONENT_FLOAT,
                        "count": key_count,
                        "type": "VEC4"
                    }));

                    let sampler_idx = samplers.len();
                    samplers.push(json!({
                        "input": t_acc,
                        "interpolation": "LINEAR",
                        "output": q_acc
                    }));
                    channels.push(json!({
                        "sampler": sampler_idx,
                        "target": {
                            "node": bone_nodes[bi],
                            "path": "rotation"
                        }
                    }));
                }

                if is_partial_layer {
                    continue;
                }
                // Root bone translation channel (rest head + root move offset).
                let r_idx = skel.root_index;
                let root_head = skel.bones[r_idx].head;
                align4(&mut bin);
                let p_offset = bin.len();
                for &(_, pose) in &sampled_keys {
                    let p = root_head.add(pose.root_move(skel)).to_f32_array();
                    for comp in p {
                        bin.extend_from_slice(&comp.to_le_bytes());
                    }
                }
                let p_len = bin.len() - p_offset;
                let p_bv = buffer_views.len();
                buffer_views.push(json!({
                    "buffer": 0,
                    "byteOffset": p_offset,
                    "byteLength": p_len
                }));
                let p_acc = accessors.len();
                accessors.push(json!({
                    "bufferView": p_bv,
                    "componentType": COMPONENT_FLOAT,
                    "count": key_count,
                    "type": "VEC3"
                }));

                let sampler_idx = samplers.len();
                samplers.push(json!({
                    "input": t_acc,
                    "interpolation": "LINEAR",
                    "output": p_acc
                }));
                channels.push(json!({
                    "sampler": sampler_idx,
                    "target": {
                        "node": bone_nodes[r_idx],
                        "path": "translation"
                    }
                }));

                // Slice 28: translation channels for every other bone that any clip moves (so a
                // clip that does not move it resets it to rest when clips are switched).
                for bi in crate::anim_moves::moved_bones(skel, &scene.clips) {
                    if bi == r_idx {
                        continue;
                    }
                    let parent_head = skel.parent_indices[bi]
                        .map(|p| skel.bones[p].head)
                        .unwrap_or(Vec3::ZERO);
                    let rest_t = skel.bones[bi].head.sub(parent_head);
                    align4(&mut bin);
                    let m_offset = bin.len();
                    for &(_, pose) in &sampled_keys {
                        let p = rest_t.add(pose.move_for_bone(skel, bi)).to_f32_array();
                        for comp in p {
                            bin.extend_from_slice(&comp.to_le_bytes());
                        }
                    }
                    let m_len = bin.len() - m_offset;
                    let m_bv = buffer_views.len();
                    buffer_views.push(json!({
                        "buffer": 0,
                        "byteOffset": m_offset,
                        "byteLength": m_len
                    }));
                    let m_acc = accessors.len();
                    accessors.push(json!({
                        "bufferView": m_bv,
                        "componentType": COMPONENT_FLOAT,
                        "count": key_count,
                        "type": "VEC3"
                    }));
                    let sampler_idx = samplers.len();
                    samplers.push(json!({
                        "input": t_acc,
                        "interpolation": "LINEAR",
                        "output": m_acc
                    }));
                    channels.push(json!({
                        "sampler": sampler_idx,
                        "target": {
                            "node": bone_nodes[bi],
                            "path": "translation"
                        }
                    }));
                }
            }
        }

        // Slice 74 Item 2: couple upper-lid follow (`blinkLeft` / `blinkRight`) whenever a clip
        // pitches `LeftEye` or `RightEye` downward so exported glTF gaze clips show no white sclera
        // above the iris on look-down.
        let mut effective_morphs = clip.morphs.clone();
        if !clip.keys.is_empty() && !scene.skeletons.is_empty() {
            let sampled_k: Vec<(f64, &crate::anim::Pose)> = if clip.keys.len() >= 2 {
                clip.keys.iter().map(|(t, p)| (*t, p)).collect()
            } else {
                vec![(0.0, &clip.keys[0].1), (clip.seconds, &clip.keys[0].1)]
            };
            for skel in &scene.skeletons {
                for (bname, mname) in [("LeftEye", "blinkLeft"), ("RightEye", "blinkRight")] {
                    let Some(bi) = skel.bone_index(bname) else {
                        continue;
                    };
                    let mut any_down = false;
                    let mut follow_pts: Vec<(f64, f64)> = Vec::with_capacity(sampled_k.len());
                    for &(t, pose) in &sampled_k {
                        let q = pose.rotation_for_bone(skel, bi);
                        let fw = crate::anim::eye_down_lid_follow_weight(
                            q,
                            skel.bones[bi].gaze_clamp,
                        );
                        if fw > 1e-4 {
                            any_down = true;
                        }
                        follow_pts.push((t, fw));
                    }
                    if any_down {
                        let base_tr = effective_morphs.get(mname).cloned();
                        let blink_tr = effective_morphs.get("blink").cloned();
                        let mut merged_times: Vec<f64> = follow_pts.iter().map(|&(t, _)| t).collect();
                        if let Some(ref btr) = base_tr {
                            for &(t, _) in btr {
                                if !merged_times.iter().any(|&ex| (ex - t).abs() <= 1e-6) {
                                    merged_times.push(t);
                                }
                            }
                        }
                        merged_times.sort_by(|a, b| a.total_cmp(b));
                        let merged: Vec<(f64, f64)> = merged_times
                            .into_iter()
                            .map(|t| {
                                let fw = sample_morph_track(&follow_pts, t);
                                let bw = base_tr.as_ref().map(|tr| sample_morph_track(tr, t)).unwrap_or(0.0);
                                let bl = blink_tr.as_ref().map(|tr| sample_morph_track(tr, t)).unwrap_or(0.0);
                                (t, if fw > bl { bw.max(fw) } else { bw })
                            })
                            .collect();
                        effective_morphs.insert(mname.to_string(), merged);
                    }
                }
            }
        }

        // Morph target `"weights"` channels for every part mesh animated by `effective_morphs`
        if !effective_morphs.is_empty() {
            for (mesh_idx, pm) in scene.meshes.iter().enumerate() {
                if pm.morph_targets.is_empty() || mesh_node_indices[mesh_idx].is_empty() {
                    continue;
                }
                let matched_tracks: Vec<Option<&Vec<(f64, f64)>>> = pm
                    .morph_targets
                    .iter()
                    .map(|mt| {
                        let scoped = format!("{}.{}", pm.name, mt.name);
                        effective_morphs.get(&scoped).or_else(|| effective_morphs.get(&mt.name))
                    })
                    .collect();
                if matched_tracks.iter().all(|t| t.is_none()) {
                    continue;
                }
                let mut times: Vec<f64> = Vec::new();
                for tr in matched_tracks.iter().flatten() {
                    for &(t, _) in *tr {
                        if !times.iter().any(|&ex| (ex - t).abs() <= 1e-6) {
                            times.push(t);
                        }
                    }
                }
                times.sort_by(|a, b| a.total_cmp(b));
                if times.len() < 2 {
                    times = vec![0.0, clip.seconds];
                }
                let n_keys = times.len();
                let n_targets = pm.morph_targets.len();

                align4(&mut bin);
                let mt_offset = bin.len();
                let mt_min = clean_zero_f32(times[0] as f32);
                let mt_max = clean_zero_f32(times[n_keys - 1] as f32);
                for &t in &times {
                    bin.extend_from_slice(&clean_zero_f32(t as f32).to_le_bytes());
                }
                let mt_len = bin.len() - mt_offset;
                let mt_bv = buffer_views.len();
                buffer_views.push(json!({
                    "buffer": 0,
                    "byteOffset": mt_offset,
                    "byteLength": mt_len
                }));
                let mt_acc = accessors.len();
                accessors.push(json!({
                    "bufferView": mt_bv,
                    "componentType": COMPONENT_FLOAT,
                    "count": n_keys,
                    "type": "SCALAR",
                    "min": [mt_min],
                    "max": [mt_max]
                }));

                align4(&mut bin);
                let mw_offset = bin.len();
                for &t in &times {
                    for tr_opt in &matched_tracks {
                        let w = tr_opt
                            .map(|tr| sample_morph_track(tr, t))
                            .unwrap_or(0.0);
                        bin.extend_from_slice(&clean_zero_f32(w as f32).to_le_bytes());
                    }
                }
                let mw_len = bin.len() - mw_offset;
                let mw_bv = buffer_views.len();
                buffer_views.push(json!({
                    "buffer": 0,
                    "byteOffset": mw_offset,
                    "byteLength": mw_len
                }));
                let mw_acc = accessors.len();
                accessors.push(json!({
                    "bufferView": mw_bv,
                    "componentType": COMPONENT_FLOAT,
                    "count": n_keys * n_targets,
                    "type": "SCALAR"
                }));

                let sampler_idx = samplers.len();
                samplers.push(json!({
                    "input": mt_acc,
                    "interpolation": "LINEAR",
                    "output": mw_acc
                }));
                for &node_idx in &mesh_node_indices[mesh_idx] {
                    channels.push(json!({
                        "sampler": sampler_idx,
                        "target": {
                            "node": node_idx,
                            "path": "weights"
                        }
                    }));
                }
            }

            // Morph target `"weights"` channels for merged skinned meshes animated by `effective_morphs`
            for (mesh_node_idx, target_names, scoped_aliases) in &skel_morph_nodes {
                let matched_tracks: Vec<Option<&Vec<(f64, f64)>>> = target_names
                    .iter()
                    .enumerate()
                    .map(|(ti, tname)| {
                        scoped_aliases[ti]
                            .iter()
                            .find_map(|s| effective_morphs.get(s))
                            .or_else(|| effective_morphs.get(tname))
                    })
                    .collect();
                if matched_tracks.iter().all(|t| t.is_none()) {
                    continue;
                }
                let mut times: Vec<f64> = Vec::new();
                for tr in matched_tracks.iter().flatten() {
                    for &(t, _) in *tr {
                        if !times.iter().any(|&ex| (ex - t).abs() <= 1e-6) {
                            times.push(t);
                        }
                    }
                }
                times.sort_by(|a, b| a.total_cmp(b));
                if times.len() < 2 {
                    times = vec![0.0, clip.seconds];
                }
                let n_keys = times.len();
                let n_targets = target_names.len();

                align4(&mut bin);
                let mt_offset = bin.len();
                let mt_min = clean_zero_f32(times[0] as f32);
                let mt_max = clean_zero_f32(times[n_keys - 1] as f32);
                for &t in &times {
                    bin.extend_from_slice(&clean_zero_f32(t as f32).to_le_bytes());
                }
                let mt_len = bin.len() - mt_offset;
                let mt_bv = buffer_views.len();
                buffer_views.push(json!({
                    "buffer": 0,
                    "byteOffset": mt_offset,
                    "byteLength": mt_len
                }));
                let mt_acc = accessors.len();
                accessors.push(json!({
                    "bufferView": mt_bv,
                    "componentType": COMPONENT_FLOAT,
                    "count": n_keys,
                    "type": "SCALAR",
                    "min": [mt_min],
                    "max": [mt_max]
                }));

                align4(&mut bin);
                let mw_offset = bin.len();
                for &t in &times {
                    for tr_opt in &matched_tracks {
                        let w = tr_opt
                            .map(|tr| sample_morph_track(tr, t))
                            .unwrap_or(0.0);
                        bin.extend_from_slice(&clean_zero_f32(w as f32).to_le_bytes());
                    }
                }
                let mw_len = bin.len() - mw_offset;
                let mw_bv = buffer_views.len();
                buffer_views.push(json!({
                    "buffer": 0,
                    "byteOffset": mw_offset,
                    "byteLength": mw_len
                }));
                let mw_acc = accessors.len();
                accessors.push(json!({
                    "bufferView": mw_bv,
                    "componentType": COMPONENT_FLOAT,
                    "count": n_keys * n_targets,
                    "type": "SCALAR"
                }));

                let sampler_idx = samplers.len();
                samplers.push(json!({
                    "input": mt_acc,
                    "interpolation": "LINEAR",
                    "output": mw_acc
                }));
                channels.push(json!({
                    "sampler": sampler_idx,
                    "target": {
                        "node": *mesh_node_idx,
                        "path": "weights"
                    }
                }));
            }
        }

        if !channels.is_empty() {
            let mut anim_obj = serde_json::Map::new();
            anim_obj.insert("name".to_string(), json!(clip.name));
            anim_obj.insert("samplers".to_string(), json!(samplers));
            anim_obj.insert("channels".to_string(), json!(channels));
            let mut ex = serde_json::Map::new();
            for (k, v) in &clip.extras {
                ex.insert(k.clone(), v.clone());
            }
            // Slice 74 (F4): emit `extras.meshwright.active_morphs` (and `face_layer` when set)
            // so engines playing face clips additively know which morph channels are driven.
            if !effective_morphs.is_empty() || clip.face_layer {
                let mut active: Vec<String> = effective_morphs
                    .keys()
                    .map(|k| k.rsplit('.').next().unwrap_or(k).to_string())
                    .collect();
                active.sort();
                active.dedup();
                let mw_entry = ex
                    .entry("meshwright".to_string())
                    .or_insert_with(|| Value::Object(serde_json::Map::new()));
                if let Some(mw_obj) = mw_entry.as_object_mut() {
                    if !active.is_empty() {
                        mw_obj.insert("active_morphs".to_string(), json!(active));
                    }
                    if clip.face_layer {
                        mw_obj.insert("face_layer".to_string(), json!(true));
                    }
                }
            }
            if !ex.is_empty() {
                anim_obj.insert("extras".to_string(), Value::Object(ex));
            }
            animations.push(Value::Object(anim_obj));
        }
    }

    // Slice 24: neutral card parts carry their strand alpha mask.
    if neutral {
        crate::cards::attach_neutral_card_masks(
            &scene.meshes,
            &mut materials,
            &mut textures,
            &mut images,
            &mut samplers,
            &mut buffer_views,
            &mut bin,
        );
    }
    align4(&mut bin);

    let generator = format!("meshwright {}", env!("CARGO_PKG_VERSION"));
    let mut gltf_map = serde_json::Map::new();
    let mut asset_obj = serde_json::Map::new();
    asset_obj.insert("version".to_string(), json!("2.0"));
    asset_obj.insert("generator".to_string(), json!(generator));
    if neutral {
        asset_obj.insert("extras".to_string(), neutral_asset_extras_json(&scene.masks));
    }
    if !game_extras.lod_levels.is_empty() {
        let lod_val = lod_extras_json(&scene.asset_name, game_extras.lod_levels);
        let extras_entry = asset_obj
            .entry("extras".to_string())
            .or_insert_with(|| json!({}));
        if let Some(eobj) = extras_entry.as_object_mut() {
            let mw_entry = eobj
                .entry("meshwright".to_string())
                .or_insert_with(|| json!({}));
            if let Some(mobj) = mw_entry.as_object_mut() {
                mobj.insert("lod".to_string(), lod_val);
            }
        }
    }
    if let Some(ref ov_meta) = tiled_overlay_meta {
        let extras_entry = asset_obj
            .entry("extras".to_string())
            .or_insert_with(|| json!({}));
        if let Some(eobj) = extras_entry.as_object_mut() {
            let mw_entry = eobj
                .entry("meshwright".to_string())
                .or_insert_with(|| json!({}));
            if let Some(mobj) = mw_entry.as_object_mut() {
                mobj.insert("overlay".to_string(), ov_meta.clone());
            }
        }
    }
    if let Some(lk) = look_meta {
        let extras_entry = asset_obj
            .entry("extras".to_string())
            .or_insert_with(|| json!({}));
        if let Some(eobj) = extras_entry.as_object_mut() {
            let mw_entry = eobj
                .entry("meshwright".to_string())
                .or_insert_with(|| json!({}));
            if let Some(mobj) = mw_entry.as_object_mut() {
                mobj.insert("look".to_string(), json!(lk.to_report()));
            }
        }
    }
    gltf_map.insert("asset".to_string(), Value::Object(asset_obj));
    gltf_map.insert("scene".to_string(), json!(0));
    gltf_map.insert(
        "scenes".to_string(),
        json!([{
            "name": scene.asset_name,
            "nodes": [0]
        }]),
    );
    gltf_map.insert("nodes".to_string(), Value::Array(nodes));
    if !skins.is_empty() {
        gltf_map.insert("skins".to_string(), Value::Array(skins));
    }
    gltf_map.insert("meshes".to_string(), Value::Array(meshes));
    gltf_map.insert("materials".to_string(), Value::Array(materials));
    if !textures.is_empty() {
        gltf_map.insert("textures".to_string(), Value::Array(textures));
    }
    if !images.is_empty() {
        gltf_map.insert("images".to_string(), Value::Array(images));
    }
    if !samplers.is_empty() {
        gltf_map.insert("samplers".to_string(), Value::Array(samplers));
    }
    if !animations.is_empty() {
        gltf_map.insert("animations".to_string(), Value::Array(animations));
    }
    gltf_map.insert("accessors".to_string(), Value::Array(accessors));
    gltf_map.insert("bufferViews".to_string(), Value::Array(buffer_views));
    gltf_map.insert("buffers".to_string(), json!([{ "byteLength": bin.len() }]));
    if let Some(omi_shapes) = omi_physics_shape_ext {
        gltf_map.insert(
            "extensions".to_string(),
            json!({
                "OMI_physics_shape": omi_shapes
            }),
        );
    }
    if !extensions_used.is_empty() {
        let exts: Vec<Value> = extensions_used.into_iter().map(|s| json!(s)).collect();
        gltf_map.insert("extensionsUsed".to_string(), Value::Array(exts));
    }

    let gltf_json = Value::Object(gltf_map);
    let mut json_bytes = serde_json::to_vec(&gltf_json).expect("glTF JSON serialization failed");
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }

    let total_length = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total_length);

    glb.extend_from_slice(&GLTF_MAGIC.to_le_bytes());
    glb.extend_from_slice(&GLTF_VERSION.to_le_bytes());
    glb.extend_from_slice(&(total_length as u32).to_le_bytes());

    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(&CHUNK_JSON.to_le_bytes());
    glb.extend_from_slice(&json_bytes);

    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(&CHUNK_BIN.to_le_bytes());
    glb.extend_from_slice(&bin);

    // Slice 28: store each identical corner once, with index buffers.
    crate::glb_pack::weld_glb_or_keep(glb)
}

#[allow(clippy::too_many_arguments)]
fn write_neutral_primitive_indexed(
    tris: &[Triangle],
    tri_indices: &[usize],
    mask_colors: Option<&[[[f32; 4]; 3]]>,
    origin: Vec3,
    mat_idx: usize,
    is_smooth: bool,
    bin: &mut Vec<u8>,
    buffer_views: &mut Vec<Value>,
    accessors: &mut Vec<Value>,
) -> Value {
    let vert_count = tri_indices.len() * 3;
    let mut pos_min = [f32::INFINITY; 3];
    let mut pos_max = [f32::NEG_INFINITY; 3];

    // 1. POSITION
    align4(bin);
    let pos_offset = bin.len();
    for &ti in tri_indices {
        let tri = &tris[ti];
        for v in &tri.v {
            let p = v.sub(origin).to_f32_array();
            for k in 0..3 {
                if p[k] < pos_min[k] {
                    pos_min[k] = p[k];
                }
                if p[k] > pos_max[k] {
                    pos_max[k] = p[k];
                }
                bin.extend_from_slice(&p[k].to_le_bytes());
            }
        }
    }
    let pos_len = bin.len() - pos_offset;
    let pos_bv = buffer_views.len();
    buffer_views.push(json!({
        "buffer": 0,
        "byteOffset": pos_offset,
        "byteLength": pos_len,
        "target": ARRAY_BUFFER
    }));
    let pos_acc = accessors.len();
    accessors.push(json!({
        "bufferView": pos_bv,
        "componentType": COMPONENT_FLOAT,
        "count": vert_count,
        "type": "VEC3",
        "min": [pos_min[0], pos_min[1], pos_min[2]],
        "max": [pos_max[0], pos_max[1], pos_max[2]]
    }));

    // 2. NORMAL
    align4(bin);
    let norm_offset = bin.len();
    for &ti in tri_indices {
        let tri = &tris[ti];
        if is_smooth {
            for vn in &tri.v_normals {
                for comp in vn.to_f32_array() {
                    bin.extend_from_slice(&comp.to_le_bytes());
                }
            }
        } else {
            let n = tri.normal.to_f32_array();
            for _ in 0..3 {
                for comp in n {
                    bin.extend_from_slice(&comp.to_le_bytes());
                }
            }
        }
    }
    let norm_len = bin.len() - norm_offset;
    let norm_bv = buffer_views.len();
    buffer_views.push(json!({
        "buffer": 0,
        "byteOffset": norm_offset,
        "byteLength": norm_len,
        "target": ARRAY_BUFFER
    }));
    let norm_acc = accessors.len();
    accessors.push(json!({
        "bufferView": norm_bv,
        "componentType": COMPONENT_FLOAT,
        "count": vert_count,
        "type": "VEC3"
    }));

    // 3. TEXCOORD_0 (world-scale metres so client shaders can lay procedural patterns)
    align4(bin);
    let uv_offset = bin.len();
    for &ti in tri_indices {
        let tri = &tris[ti];
        for uv_m in &tri.uv {
            let u = clean_zero_f32(uv_m[0] as f32);
            let v = clean_zero_f32(uv_m[1] as f32);
            bin.extend_from_slice(&u.to_le_bytes());
            bin.extend_from_slice(&v.to_le_bytes());
        }
    }
    let uv_len = bin.len() - uv_offset;
    let uv_bv = buffer_views.len();
    buffer_views.push(json!({
        "buffer": 0,
        "byteOffset": uv_offset,
        "byteLength": uv_len,
        "target": ARRAY_BUFFER
    }));
    let uv_acc = accessors.len();
    accessors.push(json!({
        "bufferView": uv_bv,
        "componentType": COMPONENT_FLOAT,
        "count": vert_count,
        "type": "VEC2"
    }));

    let mut attrs = serde_json::Map::new();
    attrs.insert("POSITION".to_string(), json!(pos_acc));
    attrs.insert("NORMAL".to_string(), json!(norm_acc));
    attrs.insert("TEXCOORD_0".to_string(), json!(uv_acc));

    // 4. Optional COLOR_0 (VEC4 FLOAT packed mask channels in requested order)
    if let Some(mcols) = mask_colors {
        align4(bin);
        let col_offset = bin.len();
        for &ti in tri_indices {
            let mc = mcols[ti];
            for corner in &mc {
                for &comp in corner {
                    let c = clean_zero_f32(comp.clamp(0.0, 1.0));
                    bin.extend_from_slice(&c.to_le_bytes());
                }
            }
        }
        let col_len = bin.len() - col_offset;
        let col_bv = buffer_views.len();
        buffer_views.push(json!({
            "buffer": 0,
            "byteOffset": col_offset,
            "byteLength": col_len,
            "target": ARRAY_BUFFER
        }));
        let col_acc = accessors.len();
        accessors.push(json!({
            "bufferView": col_bv,
            "componentType": COMPONENT_FLOAT,
            "count": vert_count,
            "type": "VEC4"
        }));
        attrs.insert("COLOR_0".to_string(), json!(col_acc));
    }

    // 5. indices
    align4(bin);
    let idx_offset = bin.len();
    for idx in 0..(vert_count as u32) {
        bin.extend_from_slice(&idx.to_le_bytes());
    }
    let idx_len = bin.len() - idx_offset;
    let idx_bv = buffer_views.len();
    buffer_views.push(json!({
        "buffer": 0,
        "byteOffset": idx_offset,
        "byteLength": idx_len,
        "target": ELEMENT_ARRAY_BUFFER
    }));
    let idx_acc = accessors.len();
    accessors.push(json!({
        "bufferView": idx_bv,
        "componentType": COMPONENT_UNSIGNED_INT,
        "count": vert_count,
        "type": "SCALAR"
    }));

    json!({
        "attributes": Value::Object(attrs),
        "indices": idx_acc,
        "material": mat_idx,
        "mode": MODE_TRIANGLES
    })
}

#[allow(clippy::too_many_arguments)]
fn write_primitive(
    tris: &[&Triangle],
    origin: Vec3,
    mat_idx: usize,
    is_smooth: bool,
    include_color0: bool,
    tex_spec: Option<&TextureSpec>,
    bin: &mut Vec<u8>,
    buffer_views: &mut Vec<Value>,
    accessors: &mut Vec<Value>,
) -> Value {
    let vert_count = tris.len() * 3;
    let mut pos_min = [f32::INFINITY; 3];
    let mut pos_max = [f32::NEG_INFINITY; 3];

    // 1. POSITION (relative to node origin)
    align4(bin);
    let pos_offset = bin.len();
    for tri in tris {
        for v in &tri.v {
            let p = v.sub(origin).to_f32_array();
            for k in 0..3 {
                if p[k] < pos_min[k] {
                    pos_min[k] = p[k];
                }
                if p[k] > pos_max[k] {
                    pos_max[k] = p[k];
                }
                bin.extend_from_slice(&p[k].to_le_bytes());
            }
        }
    }
    let pos_len = bin.len() - pos_offset;
    let pos_bv = buffer_views.len();
    buffer_views.push(json!({
        "buffer": 0,
        "byteOffset": pos_offset,
        "byteLength": pos_len,
        "target": ARRAY_BUFFER
    }));
    let pos_acc = accessors.len();
    accessors.push(json!({
        "bufferView": pos_bv,
        "componentType": COMPONENT_FLOAT,
        "count": vert_count,
        "type": "VEC3",
        "min": [pos_min[0], pos_min[1], pos_min[2]],
        "max": [pos_max[0], pos_max[1], pos_max[2]]
    }));

    // 2. NORMAL
    align4(bin);
    let norm_offset = bin.len();
    if is_smooth {
        for tri in tris {
            for vn in &tri.v_normals {
                for comp in vn.to_f32_array() {
                    bin.extend_from_slice(&comp.to_le_bytes());
                }
            }
        }
    } else {
        for tri in tris {
            let n = tri.normal.to_f32_array();
            for _ in 0..3 {
                for comp in n {
                    bin.extend_from_slice(&comp.to_le_bytes());
                }
            }
        }
    }
    let norm_len = bin.len() - norm_offset;
    let norm_bv = buffer_views.len();
    buffer_views.push(json!({
        "buffer": 0,
        "byteOffset": norm_offset,
        "byteLength": norm_len,
        "target": ARRAY_BUFFER
    }));
    let norm_acc = accessors.len();
    accessors.push(json!({
        "bufferView": norm_bv,
        "componentType": COMPONENT_FLOAT,
        "count": vert_count,
        "type": "VEC3"
    }));

    // 3. TEXCOORD_0 (world-scale metres for untextured shapes; mapped to texture tile space for textured shapes)
    align4(bin);
    let uv_offset = bin.len();
    for tri in tris {
        for uv_m in &tri.uv {
            let mapped = match tex_spec {
                Some(spec) => spec.map_uv(*uv_m),
                None => *uv_m,
            };
            let u = clean_zero_f32(mapped[0] as f32);
            let v = clean_zero_f32(mapped[1] as f32);
            bin.extend_from_slice(&u.to_le_bytes());
            bin.extend_from_slice(&v.to_le_bytes());
        }
    }
    let uv_len = bin.len() - uv_offset;
    let uv_bv = buffer_views.len();
    buffer_views.push(json!({
        "buffer": 0,
        "byteOffset": uv_offset,
        "byteLength": uv_len,
        "target": ARRAY_BUFFER
    }));
    let uv_acc = accessors.len();
    accessors.push(json!({
        "bufferView": uv_bv,
        "componentType": COMPONENT_FLOAT,
        "count": vert_count,
        "type": "VEC2"
    }));

    let mut attrs = serde_json::Map::new();
    attrs.insert("POSITION".to_string(), json!(pos_acc));
    attrs.insert("NORMAL".to_string(), json!(norm_acc));
    attrs.insert("TEXCOORD_0".to_string(), json!(uv_acc));

    // 4. Optional COLOR_0
    if include_color0 {
        align4(bin);
        let col_offset = bin.len();
        for tri in tris {
            let vc = tri.vertex_colors.unwrap();
            for corner in vc {
                for comp in corner {
                    let c = clean_zero_f32(comp.clamp(0.0, 1.0));
                    bin.extend_from_slice(&c.to_le_bytes());
                }
            }
        }
        let col_len = bin.len() - col_offset;
        let col_bv = buffer_views.len();
        buffer_views.push(json!({
            "buffer": 0,
            "byteOffset": col_offset,
            "byteLength": col_len,
            "target": ARRAY_BUFFER
        }));
        let col_acc = accessors.len();
        accessors.push(json!({
            "bufferView": col_bv,
            "componentType": COMPONENT_FLOAT,
            "count": vert_count,
            "type": "VEC3"
        }));
        attrs.insert("COLOR_0".to_string(), json!(col_acc));
    }

    // 5. indices
    align4(bin);
    let idx_offset = bin.len();
    for idx in 0..(vert_count as u32) {
        bin.extend_from_slice(&idx.to_le_bytes());
    }
    let idx_len = bin.len() - idx_offset;
    let idx_bv = buffer_views.len();
    buffer_views.push(json!({
        "buffer": 0,
        "byteOffset": idx_offset,
        "byteLength": idx_len,
        "target": ELEMENT_ARRAY_BUFFER
    }));
    let idx_acc = accessors.len();
    accessors.push(json!({
        "bufferView": idx_bv,
        "componentType": COMPONENT_UNSIGNED_INT,
        "count": vert_count,
        "type": "SCALAR"
    }));

    json!({
        "attributes": Value::Object(attrs),
        "indices": idx_acc,
        "material": mat_idx,
        "mode": MODE_TRIANGLES
    })
}

fn write_outline_primitive(
    tris: &[OutlineTriangle],
    origin: Vec3,
    mat_idx: usize,
    cutout_uv_bounds: Option<(f64, f64, f64, f64)>,
    bin: &mut Vec<u8>,
    buffer_views: &mut Vec<Value>,
    accessors: &mut Vec<Value>,
) -> Value {
    let vert_count = tris.len() * 3;
    let mut pos_min = [f32::INFINITY; 3];
    let mut pos_max = [f32::NEG_INFINITY; 3];

    align4(bin);
    let pos_offset = bin.len();
    for tri in tris {
        for v in &tri.v {
            let p = v.sub(origin).to_f32_array();
            for k in 0..3 {
                if p[k] < pos_min[k] {
                    pos_min[k] = p[k];
                }
                if p[k] > pos_max[k] {
                    pos_max[k] = p[k];
                }
                bin.extend_from_slice(&p[k].to_le_bytes());
            }
        }
    }
    let pos_len = bin.len() - pos_offset;
    let pos_bv = buffer_views.len();
    buffer_views.push(json!({
        "buffer": 0,
        "byteOffset": pos_offset,
        "byteLength": pos_len,
        "target": ARRAY_BUFFER
    }));
    let pos_acc = accessors.len();
    accessors.push(json!({
        "bufferView": pos_bv,
        "componentType": COMPONENT_FLOAT,
        "count": vert_count,
        "type": "VEC3",
        "min": [pos_min[0], pos_min[1], pos_min[2]],
        "max": [pos_max[0], pos_max[1], pos_max[2]]
    }));

    align4(bin);
    let norm_offset = bin.len();
    for tri in tris {
        for vn in &tri.v_normals {
            for comp in vn.to_f32_array() {
                bin.extend_from_slice(&comp.to_le_bytes());
            }
        }
    }
    let norm_len = bin.len() - norm_offset;
    let norm_bv = buffer_views.len();
    buffer_views.push(json!({
        "buffer": 0,
        "byteOffset": norm_offset,
        "byteLength": norm_len,
        "target": ARRAY_BUFFER
    }));
    let norm_acc = accessors.len();
    accessors.push(json!({
        "bufferView": norm_bv,
        "componentType": COMPONENT_FLOAT,
        "count": vert_count,
        "type": "VEC3"
    }));

    align4(bin);
    let idx_offset = bin.len();
    for idx in 0..(vert_count as u32) {
        bin.extend_from_slice(&idx.to_le_bytes());
    }
    let idx_len = bin.len() - idx_offset;
    let idx_bv = buffer_views.len();
    buffer_views.push(json!({
        "buffer": 0,
        "byteOffset": idx_offset,
        "byteLength": idx_len,
        "target": ELEMENT_ARRAY_BUFFER
    }));
    let idx_acc = accessors.len();
    accessors.push(json!({
        "bufferView": idx_bv,
        "componentType": COMPONENT_UNSIGNED_INT,
        "count": vert_count,
        "type": "SCALAR"
    }));

    let mut attrs = serde_json::Map::new();
    attrs.insert("POSITION".to_string(), json!(pos_acc));
    attrs.insert("NORMAL".to_string(), json!(norm_acc));

    if let Some((u_min, u_max, v_min, v_max)) = cutout_uv_bounds {
        let u_span = (u_max - u_min).max(1e-6);
        let v_span = (v_max - v_min).max(1e-6);
        align4(bin);
        let uv_offset = bin.len();
        for tri in tris {
            for uv in &tri.uv {
                let nu = (((uv[0] - u_min) / u_span).clamp(0.0, 1.0)) as f32;
                let nv_up = (((uv[1] - v_min) / v_span).clamp(0.0, 1.0)) as f32;
                let nv = 1.0 - nv_up;
                bin.extend_from_slice(&clean_zero_f32(nu).to_le_bytes());
                bin.extend_from_slice(&clean_zero_f32(nv).to_le_bytes());
            }
        }
        let uv_len = bin.len() - uv_offset;
        let uv_bv = buffer_views.len();
        buffer_views.push(json!({
            "buffer": 0,
            "byteOffset": uv_offset,
            "byteLength": uv_len,
            "target": ARRAY_BUFFER
        }));
        let uv_acc = accessors.len();
        accessors.push(json!({
            "bufferView": uv_bv,
            "componentType": COMPONENT_FLOAT,
            "count": vert_count,
            "type": "VEC2"
        }));
        attrs.insert("TEXCOORD_0".to_string(), json!(uv_acc));
    }

    json!({
        "attributes": Value::Object(attrs),
        "indices": idx_acc,
        "material": mat_idx,
        "mode": MODE_TRIANGLES
    })
}

#[allow(clippy::too_many_arguments)]
fn write_pbr_primitive_indexed_colored(
    all_tris: &[Triangle],
    all_atlas_uvs: &[[[f64; 2]; 3]],
    all_tangents: &[[[f32; 4]; 3]],
    all_vertex_colors: &[[[f32; 3]; 3]],
    indices: &[usize],
    origin: Vec3,
    mat_idx: usize,
    is_smooth: bool,
    bin: &mut Vec<u8>,
    buffer_views: &mut Vec<Value>,
    accessors: &mut Vec<Value>,
) -> Value {
    let mut prim = write_pbr_primitive_indexed(
        all_tris,
        all_atlas_uvs,
        all_tangents,
        indices,
        origin,
        mat_idx,
        is_smooth,
        bin,
        buffer_views,
        accessors,
    );
    let vert_count = indices.len() * 3;
    align4(bin);
    let col_offset = bin.len();
    for &ti in indices {
        for c in &all_vertex_colors[ti] {
            for &ch in c {
                let v = clean_zero_f32(ch.clamp(0.0, 1.0));
                bin.extend_from_slice(&v.to_le_bytes());
            }
        }
    }
    let col_len = bin.len() - col_offset;
    let col_bv = buffer_views.len();
    buffer_views.push(json!({
        "buffer": 0,
        "byteOffset": col_offset,
        "byteLength": col_len,
        "target": ARRAY_BUFFER
    }));
    let col_acc = accessors.len();
    accessors.push(json!({
        "bufferView": col_bv,
        "componentType": COMPONENT_FLOAT,
        "count": vert_count,
        "type": "VEC3"
    }));
    if let Some(attrs) = prim.get_mut("attributes").and_then(Value::as_object_mut) {
        attrs.insert("COLOR_0".to_string(), json!(col_acc));
    }
    prim
}

#[allow(clippy::too_many_arguments)]
fn write_pbr_primitive_indexed(
    all_tris: &[Triangle],
    all_atlas_uvs: &[[[f64; 2]; 3]],
    all_tangents: &[[[f32; 4]; 3]],
    indices: &[usize],
    origin: Vec3,
    mat_idx: usize,
    is_smooth: bool,
    bin: &mut Vec<u8>,
    buffer_views: &mut Vec<Value>,
    accessors: &mut Vec<Value>,
) -> Value {
    let sub_tris: Vec<Triangle> = indices.iter().map(|&i| all_tris[i].clone()).collect();
    let sub_uvs: Vec<[[f64; 2]; 3]> = indices.iter().map(|&i| all_atlas_uvs[i]).collect();
    let sub_tans: Vec<[[f32; 4]; 3]> = indices.iter().map(|&i| all_tangents[i]).collect();
    write_pbr_primitive(
        &sub_tris,
        &sub_uvs,
        &sub_tans,
        origin,
        mat_idx,
        is_smooth,
        bin,
        buffer_views,
        accessors,
    )
}

#[allow(clippy::too_many_arguments)]
fn write_pbr_primitive(
    tris: &[Triangle],
    atlas_uvs: &[[[f64; 2]; 3]],
    tangents: &[[[f32; 4]; 3]],
    origin: Vec3,
    mat_idx: usize,
    is_smooth: bool,
    bin: &mut Vec<u8>,
    buffer_views: &mut Vec<Value>,
    accessors: &mut Vec<Value>,
) -> Value {
    let vert_count = tris.len() * 3;
    let mut pos_min = [f32::INFINITY; 3];
    let mut pos_max = [f32::NEG_INFINITY; 3];

    // 1. POSITION
    align4(bin);
    let pos_offset = bin.len();
    for tri in tris {
        for v in &tri.v {
            let p = v.sub(origin).to_f32_array();
            for k in 0..3 {
                if p[k] < pos_min[k] {
                    pos_min[k] = p[k];
                }
                if p[k] > pos_max[k] {
                    pos_max[k] = p[k];
                }
                bin.extend_from_slice(&p[k].to_le_bytes());
            }
        }
    }
    let pos_len = bin.len() - pos_offset;
    let pos_bv = buffer_views.len();
    buffer_views.push(json!({
        "buffer": 0,
        "byteOffset": pos_offset,
        "byteLength": pos_len,
        "target": ARRAY_BUFFER
    }));
    let pos_acc = accessors.len();
    accessors.push(json!({
        "bufferView": pos_bv,
        "componentType": COMPONENT_FLOAT,
        "count": vert_count,
        "type": "VEC3",
        "min": [pos_min[0], pos_min[1], pos_min[2]],
        "max": [pos_max[0], pos_max[1], pos_max[2]]
    }));

    // 2. NORMAL
    align4(bin);
    let norm_offset = bin.len();
    for tri in tris {
        if is_smooth {
            for vn in &tri.v_normals {
                for comp in vn.to_f32_array() {
                    bin.extend_from_slice(&comp.to_le_bytes());
                }
            }
        } else {
            let n = tri.normal.to_f32_array();
            for _ in 0..3 {
                for comp in n {
                    bin.extend_from_slice(&comp.to_le_bytes());
                }
            }
        }
    }
    let norm_len = bin.len() - norm_offset;
    let norm_bv = buffer_views.len();
    buffer_views.push(json!({
        "buffer": 0,
        "byteOffset": norm_offset,
        "byteLength": norm_len,
        "target": ARRAY_BUFFER
    }));
    let norm_acc = accessors.len();
    accessors.push(json!({
        "bufferView": norm_bv,
        "componentType": COMPONENT_FLOAT,
        "count": vert_count,
        "type": "VEC3"
    }));

    // 3. TEXCOORD_0 (unique packed atlas UVs in [0, 1]^2)
    align4(bin);
    let uv_offset = bin.len();
    for uv_tri in atlas_uvs {
        for uv in uv_tri {
            let u = clean_zero_f32(uv[0] as f32);
            let v = clean_zero_f32(uv[1] as f32);
            bin.extend_from_slice(&u.to_le_bytes());
            bin.extend_from_slice(&v.to_le_bytes());
        }
    }
    let uv_len = bin.len() - uv_offset;
    let uv_bv = buffer_views.len();
    buffer_views.push(json!({
        "buffer": 0,
        "byteOffset": uv_offset,
        "byteLength": uv_len,
        "target": ARRAY_BUFFER
    }));
    let uv_acc = accessors.len();
    accessors.push(json!({
        "bufferView": uv_bv,
        "componentType": COMPONENT_FLOAT,
        "count": vert_count,
        "type": "VEC2"
    }));

    // 4. TANGENT (MikkTSpace VEC4 FLOAT: unit xyz + +-1.0 w handedness)
    align4(bin);
    let tan_offset = bin.len();
    for tan_tri in tangents {
        for t in tan_tri {
            for comp in &crate::gltf_normals::gltf_tangent(*t) {
                bin.extend_from_slice(&clean_zero_f32(*comp).to_le_bytes());
            }
        }
    }
    let tan_len = bin.len() - tan_offset;
    let tan_bv = buffer_views.len();
    buffer_views.push(json!({
        "buffer": 0,
        "byteOffset": tan_offset,
        "byteLength": tan_len,
        "target": ARRAY_BUFFER
    }));
    let tan_acc = accessors.len();
    accessors.push(json!({
        "bufferView": tan_bv,
        "componentType": COMPONENT_FLOAT,
        "count": vert_count,
        "type": "VEC4"
    }));

    // 5. indices
    align4(bin);
    let idx_offset = bin.len();
    for idx in 0..(vert_count as u32) {
        bin.extend_from_slice(&idx.to_le_bytes());
    }
    let idx_len = bin.len() - idx_offset;
    let idx_bv = buffer_views.len();
    buffer_views.push(json!({
        "buffer": 0,
        "byteOffset": idx_offset,
        "byteLength": idx_len,
        "target": ELEMENT_ARRAY_BUFFER
    }));
    let idx_acc = accessors.len();
    accessors.push(json!({
        "bufferView": idx_bv,
        "componentType": COMPONENT_UNSIGNED_INT,
        "count": vert_count,
        "type": "SCALAR"
    }));

    json!({
        "attributes": {
            "POSITION": pos_acc,
            "NORMAL": norm_acc,
            "TEXCOORD_0": uv_acc,
            "TANGENT": tan_acc
        },
        "indices": idx_acc,
        "material": mat_idx,
        "mode": MODE_TRIANGLES
    })
}

#[allow(clippy::too_many_arguments)]
fn write_painted_primitive(
    tris: &[Triangle],
    atlas_uvs: &[[[f64; 2]; 3]],
    origin: Vec3,
    mat_idx: usize,
    is_smooth: bool,
    bin: &mut Vec<u8>,
    buffer_views: &mut Vec<Value>,
    accessors: &mut Vec<Value>,
) -> Value {
    let all: Vec<usize> = (0..tris.len()).collect();
    write_painted_primitive_indexed(
        tris,
        atlas_uvs,
        &all,
        origin,
        mat_idx,
        is_smooth,
        bin,
        buffer_views,
        accessors,
    )
}

#[allow(clippy::too_many_arguments)]
fn write_painted_primitive_indexed(
    tris: &[Triangle],
    atlas_uvs: &[[[f64; 2]; 3]],
    tri_indices: &[usize],
    origin: Vec3,
    mat_idx: usize,
    is_smooth: bool,
    bin: &mut Vec<u8>,
    buffer_views: &mut Vec<Value>,
    accessors: &mut Vec<Value>,
) -> Value {
    let vert_count = tri_indices.len() * 3;
    let mut pos_min = [f32::INFINITY; 3];
    let mut pos_max = [f32::NEG_INFINITY; 3];

    // 1. POSITION
    align4(bin);
    let pos_offset = bin.len();
    for &ti in tri_indices {
        let tri = &tris[ti];
        for v in &tri.v {
            let p = v.sub(origin).to_f32_array();
            for k in 0..3 {
                if p[k] < pos_min[k] {
                    pos_min[k] = p[k];
                }
                if p[k] > pos_max[k] {
                    pos_max[k] = p[k];
                }
                bin.extend_from_slice(&p[k].to_le_bytes());
            }
        }
    }
    let pos_len = bin.len() - pos_offset;
    let pos_bv = buffer_views.len();
    buffer_views.push(json!({
        "buffer": 0,
        "byteOffset": pos_offset,
        "byteLength": pos_len,
        "target": ARRAY_BUFFER
    }));
    let pos_acc = accessors.len();
    accessors.push(json!({
        "bufferView": pos_bv,
        "componentType": COMPONENT_FLOAT,
        "count": vert_count,
        "type": "VEC3",
        "min": [pos_min[0], pos_min[1], pos_min[2]],
        "max": [pos_max[0], pos_max[1], pos_max[2]]
    }));

    // 2. NORMAL
    align4(bin);
    let norm_offset = bin.len();
    for &ti in tri_indices {
        let tri = &tris[ti];
        if is_smooth {
            for vn in &tri.v_normals {
                for comp in vn.to_f32_array() {
                    bin.extend_from_slice(&comp.to_le_bytes());
                }
            }
        } else {
            let n = tri.normal.to_f32_array();
            for _ in 0..3 {
                for comp in n {
                    bin.extend_from_slice(&comp.to_le_bytes());
                }
            }
        }
    }
    let norm_len = bin.len() - norm_offset;
    let norm_bv = buffer_views.len();
    buffer_views.push(json!({
        "buffer": 0,
        "byteOffset": norm_offset,
        "byteLength": norm_len,
        "target": ARRAY_BUFFER
    }));
    let norm_acc = accessors.len();
    accessors.push(json!({
        "bufferView": norm_bv,
        "componentType": COMPONENT_FLOAT,
        "count": vert_count,
        "type": "VEC3"
    }));

    // 3. TEXCOORD_0 (unique packed atlas UVs in [0, 1]^2)
    align4(bin);
    let uv_offset = bin.len();
    for &ti in tri_indices {
        let uv_tri = &atlas_uvs[ti];
        for uv in uv_tri {
            let u = clean_zero_f32(uv[0] as f32);
            let v = clean_zero_f32(uv[1] as f32);
            bin.extend_from_slice(&u.to_le_bytes());
            bin.extend_from_slice(&v.to_le_bytes());
        }
    }
    let uv_len = bin.len() - uv_offset;
    let uv_bv = buffer_views.len();
    buffer_views.push(json!({
        "buffer": 0,
        "byteOffset": uv_offset,
        "byteLength": uv_len,
        "target": ARRAY_BUFFER
    }));
    let uv_acc = accessors.len();
    accessors.push(json!({
        "bufferView": uv_bv,
        "componentType": COMPONENT_FLOAT,
        "count": vert_count,
        "type": "VEC2"
    }));

    // 4. indices
    align4(bin);
    let idx_offset = bin.len();
    for idx in 0..(vert_count as u32) {
        bin.extend_from_slice(&idx.to_le_bytes());
    }
    let idx_len = bin.len() - idx_offset;
    let idx_bv = buffer_views.len();
    buffer_views.push(json!({
        "buffer": 0,
        "byteOffset": idx_offset,
        "byteLength": idx_len,
        "target": ELEMENT_ARRAY_BUFFER
    }));
    let idx_acc = accessors.len();
    accessors.push(json!({
        "bufferView": idx_bv,
        "componentType": COMPONENT_UNSIGNED_INT,
        "count": vert_count,
        "type": "SCALAR"
    }));

    json!({
        "attributes": {
            "POSITION": pos_acc,
            "NORMAL": norm_acc,
            "TEXCOORD_0": uv_acc
        },
        "indices": idx_acc,
        "material": mat_idx,
        "mode": MODE_TRIANGLES
    })
}

fn joint_extras_json(j: &Joint) -> Value {
    match j.kind {
        JointKind::Spin => json!({
            "meshwright": {
                "joint": {
                    "type": j.kind.as_str(),
                    "axis": j.axis.rounded4(),
                    "loop": true,
                    "unit": j.kind.unit_str()
                }
            }
        }),
        JointKind::Hinge | JointKind::Slider => json!({
            "meshwright": {
                "joint": {
                    "type": j.kind.as_str(),
                    "axis": j.axis.rounded4(),
                    "min": round4(j.min),
                    "max": round4(j.max),
                    "unit": j.kind.unit_str()
                }
            }
        }),
    }
}

#[allow(clippy::too_many_arguments)]
fn push_mesh_node(
    node: &MeshNode,
    parent_origin: Vec3,
    scene: &SceneMesh,
    inst_plan: &InstancingPlan,
    unskinned_gltf_mesh_idx: &[Option<usize>],
    nodes: &mut Vec<Value>,
    mesh_origins: &mut [Vec3],
    mesh_node_indices: &mut [Vec<usize>],
    pending_anims: &mut Vec<PendingAnim>,
) -> Option<usize> {
    match node {
        MeshNode::Part {
            name,
            mesh_index,
            joint,
        } => {
            let gltf_mesh_idx = unskinned_gltf_mesh_idx[*mesh_index]?;
            let idx = nodes.len();
            let mut obj = serde_json::Map::new();
            obj.insert("name".to_string(), json!(name));
            obj.insert("mesh".to_string(), json!(gltf_mesh_idx));
            if let Some(j) = joint {
                let node_origin = j.pivot;
                let local_t = node_origin.sub(parent_origin);
                let tf = local_t.to_f32_array();
                obj.insert("translation".to_string(), json!([tf[0], tf[1], tf[2]]));
                obj.insert("extras".to_string(), joint_extras_json(j));
                mesh_origins[*mesh_index] = node_origin;
                pending_anims.push(PendingAnim {
                    node_idx: idx,
                    node_name: name.clone(),
                    joint: j.clone(),
                    base_translation: local_t,
                });
            } else if let Some(inst_t) = inst_plan.node_transform(scene, *mesh_index, parent_origin) {
                let tf = inst_t.translation.to_f32_array();
                if tf[0] != 0.0 || tf[1] != 0.0 || tf[2] != 0.0 {
                    obj.insert("translation".to_string(), json!([tf[0], tf[1], tf[2]]));
                }
                let qf = inst_t.rotation.to_f32_xyzw();
                if qf[0].abs() > 1e-6
                    || qf[1].abs() > 1e-6
                    || qf[2].abs() > 1e-6
                    || (qf[3] - 1.0).abs() > 1e-6
                {
                    obj.insert("rotation".to_string(), json!([qf[0], qf[1], qf[2], qf[3]]));
                }
                mesh_origins[*mesh_index] = Vec3::ZERO;
            } else {
                mesh_origins[*mesh_index] = parent_origin;
            }
            mesh_node_indices[*mesh_index].push(idx);
            nodes.push(Value::Object(obj));
            Some(idx)
        }
        MeshNode::Group {
            name,
            children,
            joint,
        } => {
            let idx = nodes.len();
            nodes.push(Value::Null);
            let (node_origin, local_t_opt) = if let Some(j) = joint {
                let node_origin = j.pivot;
                let local_t = node_origin.sub(parent_origin);
                pending_anims.push(PendingAnim {
                    node_idx: idx,
                    node_name: name.clone(),
                    joint: j.clone(),
                    base_translation: local_t,
                });
                (node_origin, Some(local_t))
            } else {
                (parent_origin, None)
            };

            let mut child_indices = Vec::with_capacity(children.len());
            for child in children {
                if let Some(ci) = push_mesh_node(
                    child,
                    node_origin,
                    scene,
                    inst_plan,
                    unskinned_gltf_mesh_idx,
                    nodes,
                    mesh_origins,
                    mesh_node_indices,
                    pending_anims,
                ) {
                    child_indices.push(ci);
                }
            }

            if child_indices.is_empty() && joint.is_none() {
                // All children of this group were moved into a skeleton's skinned mesh.
                // If this group was the last pushed node, pop it; otherwise leave minimal empty group.
                if idx + 1 == nodes.len() {
                    nodes.pop();
                    return None;
                }
            }

            let mut obj = serde_json::Map::new();
            obj.insert("name".to_string(), json!(name));
            if let Some(local_t) = local_t_opt {
                let tf = local_t.to_f32_array();
                obj.insert("translation".to_string(), json!([tf[0], tf[1], tf[2]]));
            }
            if let Some(j) = joint {
                obj.insert("extras".to_string(), joint_extras_json(j));
            }
            if !child_indices.is_empty() {
                obj.insert("children".to_string(), json!(child_indices));
            }
            nodes[idx] = Value::Object(obj);
            Some(idx)
        }
        MeshNode::Socket {
            name,
            position,
            facing,
            bone_binding,
        } => {
            if bone_binding.is_some() {
                return None;
            }
            let idx = nodes.len();
            let local_t = position.sub(parent_origin).to_f32_array();
            let rot_q = quat_from_up_to_dir(*facing);
            nodes.push(json!({
                "name": name,
                "translation": [local_t[0], local_t[1], local_t[2]],
                "rotation": [rot_q[0], rot_q[1], rot_q[2], rot_q[3]],
                "extras": {
                    "meshwright": {
                        "socket": true
                    }
                }
            }));
            Some(idx)
        }
    }
}

fn align4(buf: &mut Vec<u8>) {
    while buf.len() % 4 != 0 {
        buf.push(0);
    }
}

/// Transform a `PartMesh` (and its morph deltas) into canonical local space via `part_transform^-1`
/// so multiple instanced nodes can share one glTF mesh cleanly.
fn transform_part_mesh_to_local(pm: &PartMesh) -> PartMesh {
    let inv = pm.part_transform.inverse();
    let mut out = pm.clone();
    for tri in &mut out.triangles {
        tri.v = tri.v.map(|p| inv.transform_point(p));
        tri.normal = inv.rot.mul_vec(tri.normal);
        tri.v_normals = tri.v_normals.map(|n| inv.rot.mul_vec(n));
    }
    for mt in &mut out.morph_targets {
        for dp in std::sync::Arc::make_mut(&mut mt.tri_pos_deltas) {
            *dp = dp.map(|d| inv.rot.mul_vec(d));
        }
        for dn in std::sync::Arc::make_mut(&mut mt.tri_norm_deltas) {
            *dn = dn.map(|d| inv.rot.mul_vec(d));
        }
    }
    out
}

/// Attach optional `TEXCOORD_1` (lightmap UVs) and glTF morph `targets` (`POSITION`, `NORMAL`)
/// onto every primitive of a part mesh in exact triangle/vertex order.
#[allow(clippy::too_many_arguments)]
fn attach_uv1_and_morphs_to_primitives(
    primitives: &mut [Value],
    prim_tris: &[Option<Vec<usize>>],
    part_uv1: Option<&[[[f64; 2]; 3]]>,
    morph_targets: &[ResolvedMorphTarget],
    dense_morphs: bool,
    bin: &mut Vec<u8>,
    buffer_views: &mut Vec<Value>,
    accessors: &mut Vec<Value>,
) {
    if part_uv1.is_none() && morph_targets.is_empty() {
        return;
    }
    let _ = Mat3::IDENTITY;
    for (prim, tri_opt) in primitives.iter_mut().zip(prim_tris.iter()) {
        // 1. Optional TEXCOORD_1
        if let (Some(uv1_all), Some(indices)) = (part_uv1, tri_opt.as_deref()) {
            let vert_count = indices.len() * 3;
            align4(bin);
            let off = bin.len();
            for &ti in indices {
                for uv in &uv1_all[ti] {
                    bin.extend_from_slice(&clean_zero_f32(uv[0] as f32).to_le_bytes());
                    bin.extend_from_slice(&clean_zero_f32(uv[1] as f32).to_le_bytes());
                }
            }
            let len = bin.len() - off;
            let bv = buffer_views.len();
            buffer_views.push(json!({
                "buffer": 0,
                "byteOffset": off,
                "byteLength": len,
                "target": ARRAY_BUFFER
            }));
            let acc = accessors.len();
            accessors.push(json!({
                "bufferView": bv,
                "componentType": COMPONENT_FLOAT,
                "count": vert_count,
                "type": "VEC2"
            }));
            if let Some(attrs) = prim.get_mut("attributes").and_then(|v| v.as_object_mut()) {
                attrs.insert("TEXCOORD_1".to_string(), json!(acc));
            }
        }

        // 2. Optional morph targets
        if !morph_targets.is_empty() {
            let mut targets_json: Vec<Value> = Vec::with_capacity(morph_targets.len());
            if let Some(indices) = tri_opt.as_deref() {
                let vert_count = indices.len() * 3;
                let mut pos_deltas: Vec<Vec3> = Vec::with_capacity(vert_count);
                let mut nrm_deltas: Vec<Vec3> = Vec::with_capacity(vert_count);
                for mt in morph_targets {
                    pos_deltas.clear();
                    nrm_deltas.clear();
                    for &ti in indices {
                        for k in 0..3 {
                            pos_deltas.push(mt.tri_pos_deltas[ti][k]);
                            nrm_deltas.push(mt.tri_norm_deltas[ti][k]);
                        }
                    }
                    targets_json.push(crate::morph_sparse::write_morph_target_accessors(
                        &pos_deltas,
                        &nrm_deltas,
                        dense_morphs,
                        bin,
                        buffer_views,
                        accessors,
                    ));
                }
            } else if let Some(pos_acc_idx) = prim
                .get("attributes")
                .and_then(|a| a.get("POSITION"))
                .and_then(|v| v.as_u64())
                .map(|v| v as usize)
            {
                // Outline primitive on a morphed toon mesh: zero-delta target so every primitive
                // in the mesh obeys the glTF 2.0 equal-target-count invariant.
                let vert_count = accessors[pos_acc_idx]["count"].as_u64().unwrap_or(0) as usize;
                align4(bin);
                let z_off = bin.len();
                for _ in 0..(vert_count * 3) {
                    bin.extend_from_slice(&0.0_f32.to_le_bytes());
                }
                let z_len = bin.len() - z_off;
                let z_bv = buffer_views.len();
                buffer_views.push(json!({
                    "buffer": 0,
                    "byteOffset": z_off,
                    "byteLength": z_len,
                    "target": ARRAY_BUFFER
                }));
                let z_acc = accessors.len();
                accessors.push(json!({
                    "bufferView": z_bv,
                    "componentType": COMPONENT_FLOAT,
                    "count": vert_count,
                    "type": "VEC3",
                    "min": [0.0_f32, 0.0_f32, 0.0_f32],
                    "max": [0.0_f32, 0.0_f32, 0.0_f32]
                }));
                for _ in morph_targets {
                    targets_json.push(json!({ "POSITION": z_acc }));
                }
            }
            if !targets_json.is_empty() {
                if let Some(pobj) = prim.as_object_mut() {
                    pobj.insert("targets".to_string(), Value::Array(targets_json));
                }
            }
        }
    }
}

/// Attach `weights: [0.0, ...]` and `extras.targetNames: [...]` to a glTF mesh with morph targets.
fn attach_mesh_morph_metadata(
    mesh_obj: &mut serde_json::Map<String, Value>,
    morph_targets: &[ResolvedMorphTarget],
) {
    if morph_targets.is_empty() {
        return;
    }
    let weights: Vec<Value> = morph_targets.iter().map(|_| json!(0.0_f32)).collect();
    let names: Vec<Value> = morph_targets.iter().map(|m| json!(m.name)).collect();
    mesh_obj.insert("weights".to_string(), Value::Array(weights));
    let extras_entry = mesh_obj
        .entry("extras".to_string())
        .or_insert_with(|| json!({}));
    if let Some(eobj) = extras_entry.as_object_mut() {
        eobj.insert("targetNames".to_string(), Value::Array(names));
    }
}

/// Parse a GLB byte buffer and return its JSON chunk and BIN chunk (for verification/tests).
pub fn parse_glb(bytes: &[u8]) -> Result<(Value, Vec<u8>), String> {
    if bytes.len() < 12 {
        return Err("GLB too short for header".to_string());
    }
    let magic = u32::from_le_bytes(bytes[0..4].try_into().unwrap());
    let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    let length = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    if magic != GLTF_MAGIC {
        return Err(format!("Bad GLB magic: {magic:#x}"));
    }
    if version != GLTF_VERSION {
        return Err(format!("Unsupported GLB version: {version}"));
    }
    if length != bytes.len() {
        return Err(format!(
            "GLB header length {length} != actual {}",
            bytes.len()
        ));
    }

    let mut offset = 12;
    let mut json_chunk: Option<Value> = None;
    let mut bin_chunk: Vec<u8> = Vec::new();

    while offset < bytes.len() {
        if offset + 8 > bytes.len() {
            return Err("Truncated GLB chunk header".to_string());
        }
        let chunk_len = u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;
        let chunk_type = u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().unwrap());
        offset += 8;
        if offset + chunk_len > bytes.len() {
            return Err("Truncated GLB chunk data".to_string());
        }
        let data = &bytes[offset..offset + chunk_len];
        offset += chunk_len;

        match chunk_type {
            CHUNK_JSON => {
                let parsed: Value =
                    serde_json::from_slice(data).map_err(|e| format!("Invalid JSON chunk: {e}"))?;
                json_chunk = Some(parsed);
            }
            CHUNK_BIN => {
                bin_chunk = data.to_vec();
            }
            _ => {}
        }
    }

    let json = json_chunk.ok_or_else(|| "Missing JSON chunk".to_string())?;
    Ok((json, bin_chunk))
}
