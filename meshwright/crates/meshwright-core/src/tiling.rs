use std::collections::HashSet;

use crate::checks::ReportIssue;
use crate::math::{round4, Aabb, Vec3};
use crate::scene::{PartMesh, SceneMesh, Triangle};

pub const TILE_OVERHANG_TOLERANCE_M: f64 = 0.001;
pub const TILE_SEAM_IOU_MIN: f64 = 0.97;
const END_SLAB_DEPTH_M: f64 = 0.02;
const END_SILHOUETTE_RES: usize = 64;

fn is_overhang_part(mesh: &PartMesh, overhang: &HashSet<&str>) -> bool {
    if overhang.is_empty() {
        return false;
    }
    if overhang.contains(mesh.name.as_str()) {
        return true;
    }
    mesh.path.split('/').any(|seg| overhang.contains(seg))
}

/// Run the three `tile_seam` checks when an asset declares `tile`:
/// (a) no non-overhang geometry extends past `+/- tile/2` by > 1 mm;
/// (b) left and right end cross-sections match (overlap >= 0.97 at low res);
/// (c) every texture's horizontal repeat divides `tile`.
pub fn check_tile_seam(scene: &SceneMesh, tile_len: f64, overhang: &[String]) -> Vec<ReportIssue> {
    let mut warnings = Vec::new();
    let half_tile = tile_len * 0.5;
    let overhang_set: HashSet<&str> = overhang.iter().map(String::as_str).collect();

    // (a) Bounds containment within [-tile/2, +tile/2] +/- 1 mm.
    let mut protruding: Vec<String> = Vec::new();
    let mut max_excess = 0.0_f64;
    for mesh in &scene.meshes {
        if is_overhang_part(mesh, &overhang_set) {
            continue;
        }
        let ex_right = (-half_tile - mesh.bounds.min.x).max(0.0);
        let ex_left = (mesh.bounds.max.x - half_tile).max(0.0);
        let ex = ex_right.max(ex_left);
        if ex > TILE_OVERHANG_TOLERANCE_M + 1e-9 {
            if ex > max_excess {
                max_excess = ex;
            }
            protruding.push(format!("{} (+{:.4} m)", mesh.name, ex));
        }
    }
    if !protruding.is_empty() {
        let mut issue = ReportIssue::new(
            "tile_seam",
            format!(
                "Geometry extends past +/-{:.4} m (tile={:.4} m) by more than 0.001 m: {}. Trim the geometry or list intentional overlaps in overhang=[...].",
                half_tile,
                tile_len,
                protruding.join(", ")
            ),
        );
        issue.distance_m = Some(round4(max_excess));
        warnings.push(issue);
    }

    // (b) Compare end cross-section silhouettes along the X axis at x = -tile/2 and x = +tile/2.
    let iou = compute_end_cross_section_iou(scene, tile_len, &overhang_set);
    if iou < TILE_SEAM_IOU_MIN {
        let mut issue = ReportIssue::new(
            "tile_seam",
            format!(
                "Tile end cross-sections do not match along left-right axis (overlap = {:.3}, minimum {:.2} for tile={:.4} m). Make both ends at x = +/-{:.4} m share the same profile.",
                iou, TILE_SEAM_IOU_MIN, tile_len, half_tile
            ),
        );
        issue.tile_seam_overlap = Some(round4(iou));
        warnings.push(issue);
    }

    // (c) Every texture's horizontal repeat must divide `tile_len` (skipped in neutral mode
    // where procedural textures are not exported).
    if scene.style != crate::style::StyleKind::Neutral {
        let mut bad_textures: Vec<String> = Vec::new();
        let mut seen_tex_labels: HashSet<(String, i32)> = HashSet::new();
        for mesh in &scene.meshes {
            for spec in &mesh.textures {
                let repeat_m = spec.repeat_m();
                let ratio = tile_len / repeat_m;
                let divides = ratio >= 1.0 - 1e-4 && (ratio - ratio.round()).abs() <= 1e-3;
                if !divides {
                    let label = spec.label();
                    let key = (label.clone(), (repeat_m * 10_000.0).round() as i32);
                    if seen_tex_labels.insert(key) {
                        bad_textures.push(format!(
                            "{label} (part {}, repeat {:.4} m does not divide tile {:.4} m)",
                            mesh.name, repeat_m, tile_len
                        ));
                    }
                }
            }
        }
        if !bad_textures.is_empty() {
            let issue = ReportIssue::new(
                "tile_seam",
                format!(
                    "Texture repeat does not divide tile length {:.4} m: {}. Omit scale (so the engine chooses a repeat dividing tile) or set scale so 2*scale divides tile.",
                    tile_len,
                    bad_textures.join("; ")
                ),
            );
            warnings.push(issue);
        }
    }

    warnings
}

/// Compute low-res `(Z, Y)` silhouette IoU between thin end slabs at `x = -tile/2` and `x = +tile/2`.
pub fn compute_end_cross_section_iou(
    scene: &SceneMesh,
    tile_len: f64,
    overhang_set: &HashSet<&str>,
) -> f64 {
    let half_tile = tile_len * 0.5;
    let slab = END_SLAB_DEPTH_M.min(tile_len * 0.15).max(0.004);
    let r_min = -half_tile - 0.002;
    let r_max = -half_tile + slab;
    let l_min = half_tile - slab;
    let l_max = half_tile + 0.002;

    // Collect combined (Z, Y) bounds of all non-overhang parts.
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut min_z = f64::INFINITY;
    let mut max_z = f64::NEG_INFINITY;
    for mesh in &scene.meshes {
        if is_overhang_part(mesh, overhang_set) {
            continue;
        }
        min_y = min_y.min(mesh.bounds.min.y);
        max_y = max_y.max(mesh.bounds.max.y);
        min_z = min_z.min(mesh.bounds.min.z);
        max_z = max_z.max(mesh.bounds.max.z);
    }
    if !min_y.is_finite() || !min_z.is_finite() {
        return 0.0;
    }

    let span_y = (max_y - min_y).max(0.05);
    let span_z = (max_z - min_z).max(0.05);
    let pad_y = span_y * 0.04;
    let pad_z = span_z * 0.04;
    let y0 = min_y - pad_y;
    let y1 = max_y + pad_y;
    let z0 = min_z - pad_z;
    let z1 = max_z + pad_z;

    let mut mask_right = vec![false; END_SILHOUETTE_RES * END_SILHOUETTE_RES];
    let mut mask_left = vec![false; END_SILHOUETTE_RES * END_SILHOUETTE_RES];

    for mesh in &scene.meshes {
        if is_overhang_part(mesh, overhang_set) {
            continue;
        }
        let touches_right = mesh.bounds.min.x <= r_max && mesh.bounds.max.x >= r_min;
        let touches_left = mesh.bounds.min.x <= l_max && mesh.bounds.max.x >= l_min;
        if !touches_right && !touches_left {
            continue;
        }
        for tri in &mesh.triangles {
            if touches_right {
                let clipped = clip_tri_x_slab(tri.v, r_min, r_max);
                for ctri in clipped {
                    rasterize_zy_tri(ctri, z0, z1, y0, y1, &mut mask_right);
                }
            }
            if touches_left {
                let clipped = clip_tri_x_slab(tri.v, l_min, l_max);
                for ctri in clipped {
                    rasterize_zy_tri(ctri, z0, z1, y0, y1, &mut mask_left);
                }
            }
        }
    }

    let mut inter = 0_usize;
    let mut uni = 0_usize;
    for (&a, &b) in mask_right.iter().zip(mask_left.iter()) {
        if a && b {
            inter += 1;
        }
        if a || b {
            uni += 1;
        }
    }
    if uni == 0 {
        0.0
    } else {
        inter as f64 / uni as f64
    }
}

/// Clip a 3D triangle against `x >= x_min` and `x <= x_max`, returning 0..=3 triangles.
fn clip_tri_x_slab(v: [Vec3; 3], x_min: f64, x_max: f64) -> Vec<[Vec3; 3]> {
    let mut poly: Vec<Vec3> = v.to_vec();
    poly = clip_poly_x(&poly, x_min, true);
    if poly.len() < 3 {
        return Vec::new();
    }
    poly = clip_poly_x(&poly, x_max, false);
    if poly.len() < 3 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(poly.len() - 2);
    for i in 1..(poly.len() - 1) {
        out.push([poly[0], poly[i], poly[i + 1]]);
    }
    out
}

fn clip_poly_x(poly: &[Vec3], plane_x: f64, keep_ge: bool) -> Vec<Vec3> {
    let mut out = Vec::with_capacity(poly.len() + 1);
    let n = poly.len();
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let a_in = if keep_ge { a.x >= plane_x } else { a.x <= plane_x };
        let b_in = if keep_ge { b.x >= plane_x } else { b.x <= plane_x };
        if a_in {
            out.push(a);
        }
        if a_in != b_in {
            let dx = b.x - a.x;
            let t = if dx.abs() > 1e-12 {
                ((plane_x - a.x) / dx).clamp(0.0, 1.0)
            } else {
                0.0
            };
            out.push(Vec3::new(
                plane_x,
                a.y + (b.y - a.y) * t,
                a.z + (b.z - a.z) * t,
            ));
        }
    }
    out
}

/// Rasterize a 3D triangle projected onto `(Z, Y)` into a `RES x RES` boolean mask.
fn rasterize_zy_tri(
    v: [Vec3; 3],
    z0: f64,
    z1: f64,
    y0: f64,
    y1: f64,
    mask: &mut [bool],
) {
    let res = END_SILHOUETTE_RES as f64;
    let inv_z = res / (z1 - z0).max(1e-9);
    let inv_y = res / (y1 - y0).max(1e-9);

    let p0 = ((v[0].z - z0) * inv_z, (v[0].y - y0) * inv_y);
    let p1 = ((v[1].z - z0) * inv_z, (v[1].y - y0) * inv_y);
    let p2 = ((v[2].z - z0) * inv_z, (v[2].y - y0) * inv_y);

    let area = (p2.0 - p0.0) * (p1.1 - p0.1) - (p2.1 - p0.1) * (p1.0 - p0.0);
    if area.abs() < 1e-9 {
        return;
    }
    let (a, b, c) = if area > 0.0 {
        (p0, p1, p2)
    } else {
        (p0, p2, p1)
    };

    let min_x = a.0.min(b.0).min(c.0).floor().max(0.0) as i32;
    let max_x = a.0.max(b.0).max(c.0).ceil().min(res - 1.0) as i32;
    let min_y = a.1.min(b.1).min(c.1).floor().max(0.0) as i32;
    let max_y = a.1.max(b.1).max(c.1).ceil().min(res - 1.0) as i32;

    for py in min_y..=max_y {
        let cy = py as f64 + 0.5;
        let row = (py as usize) * END_SILHOUETTE_RES;
        for px in min_x..=max_x {
            let cx = px as f64 + 0.5;
            let e0 = (cx - b.0) * (c.1 - b.1) - (cy - b.1) * (c.0 - b.0);
            let e1 = (cx - c.0) * (a.1 - c.1) - (cy - c.1) * (a.0 - c.0);
            let e2 = (cx - a.0) * (b.1 - a.1) - (cy - a.1) * (b.0 - a.0);
            if e0 >= -1e-6 && e1 >= -1e-6 && e2 >= -1e-6 {
                mask[row + (px as usize)] = true;
            }
        }
    }
}

/// Build a 3-copy tiled `SceneMesh` placing `flank` at `-tile_len`, `center` at `0`, and `flank` at `+tile_len`.
/// Each copy preserves its own rest-position UVs, exactly as a game engine instances the exported GLB.
pub fn build_tiled_scene(center: &SceneMesh, flank: &SceneMesh, tile_len: f64) -> SceneMesh {
    let mut meshes = Vec::with_capacity(flank.meshes.len() * 2 + center.meshes.len());
    let mut bounds: Option<Aabb> = None;

    let mut push_shifted = |src: &SceneMesh, dx: f64, suffix: &str| {
        let delta = Vec3::new(dx, 0.0, 0.0);
        for m in &src.meshes {
            let shifted_tris: Vec<Triangle> = if dx == 0.0 {
                m.triangles.clone()
            } else {
                m.triangles
                    .iter()
                    .map(|t| Triangle {
                        v: t.v.map(|p| p.add(delta)),
                        normal: t.normal,
                        v_normals: t.v_normals,
                        color_idx: t.color_idx,
                        vertex_colors: t.vertex_colors,
                        uv: t.uv,
                        texture_idx: t.texture_idx,
                        chip_role: t.chip_role,
                    })
                    .collect()
            };
            let shifted_bounds = Aabb {
                min: m.bounds.min.add(delta),
                max: m.bounds.max.add(delta),
            };
            bounds = Some(match bounds {
                Some(prev) => prev.union(shifted_bounds),
                None => shifted_bounds,
            });
            meshes.push(PartMesh {
                name: format!("{}{}", m.name, suffix),
                path: format!("{}{}", m.path, suffix),
                colors: m.colors.clone(),
                palette_colors: m.palette_colors.clone(),
                textures: m.textures.clone(),
                materials: m.materials.clone(),
                tri_material: m.tri_material.clone(),
                copy_signature: m.copy_signature,
                from_copy_op: m.from_copy_op,
            texels: m.texels,
                is_mirrored_copy: m.is_mirrored_copy,
                bounds: shifted_bounds,
                triangles: shifted_tris,
                is_smooth: m.is_smooth,
                crease_deg: m.crease_deg,
                pinch_points: m.pinch_points.iter().map(|p| p.add(delta)).collect(),
                curved_info: m.curved_info.clone(),
                skin_data: m.skin_data.clone(),
                detail_tag: m.detail_tag,
                outline: m.outline,
                glow: m.glow.clone(),
                needs_general_unwrap: m.needs_general_unwrap,
                is_displaced: m.is_displaced,
                split_volume_ratio: m.split_volume_ratio,
                bake_source: m.bake_source.clone(),
                tri_cover_blend: m.tri_cover_blend.clone(),
                cover_shell_meta: m.cover_shell_meta.clone(),
                decals: m.decals.clone(),
                soft_covers: m.soft_covers.clone(),
                stains: m.stains.clone(),
                soft_meta: m.soft_meta.clone(),
                gradient_spec: m.gradient_spec,
                part_kind: m.part_kind,
                part_transform: m.part_transform,
                source_id: m.source_id,
                library_tag: m.library_tag,
                collision_override: m.collision_override,
                morph_targets: m.morph_targets.clone(),
                merged_covers: m.merged_covers.clone(),
                tri_point_ids: m.tri_point_ids.clone(),
                tri_body_point_ids: m.tri_body_point_ids.clone(),
                head_tri_mask: m.head_tri_mask.clone(),
                person_nipple_spec: None,
                person_face_spec: None,
                joint_offsets: std::collections::BTreeMap::new(),
            });
        }
    };

    push_shifted(flank, -tile_len, "_tile_r");
    push_shifted(center, 0.0, "");
    push_shifted(flank, tile_len, "_tile_l");

    SceneMesh {
        asset_name: center.asset_name.clone(),
        bounds: bounds.unwrap_or(center.bounds),
        cutaway: center.cutaway,
        tile: center.tile,
        overhang: center.overhang.clone(),
        style: center.style,
        painted: center.painted.clone(),
        toon: center.toon.clone(),
        look: center.look.clone(),
        unique_uv: center.unique_uv,
        texture_budget: center.texture_budget,
        large: center.large.clone(),
        materials: center.materials,
        masks: center.masks.clone(),
        collision_mode: center.collision_mode,
        manual_colliders: center.manual_colliders.clone(),
        lod: center.lod.clone(),
        lightmap_uv: center.lightmap_uv,
        instancing: center.instancing,
        dense_morphs: center.dense_morphs,
        meshes,
        sockets: Vec::new(),
        joints: Vec::new(),
        skeletons: Vec::new(),
        clips: Vec::new(),
        root_children: Vec::new(),
        bake_onto_static: center.bake_onto_static,
        wearable_meshes: std::collections::BTreeMap::new(),
        hide_masks: std::collections::BTreeMap::new(),
    }
}
