use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use crate::curves::ShadingMode;
use crate::math::{Color, DetRng, RigidTransform, Vec3};
use crate::scene::{
    validate_finite, validate_non_negative_finite, BakedMeta, ChipRole, DetailReplay, Group, Part,
    PartKind, PartMesh, Primitive, SceneNode, Triangle,
};
use crate::texture::{pale_worn_linear, TextureKind, TextureSpec};
use crate::uv::{box_project_tri, longest_aabb_axis, wood_project_tri};

/// Apply seeded corner bevels to a `Part` (works on `Box` and on `Baked` merged box courses).
pub fn chip_part(
    part: &Part,
    amount: f64,
    corners: f64,
    seed: Option<i64>,
    build_seed: i64,
) -> Result<Part, String> {
    validate_non_negative_finite("amount", amount)?;
    validate_finite("corners", corners)?;
    if !(0.0..=1.0).contains(&corners) {
        return Err(format!(
            "corners: invalid value {corners}; must be between 0.0 and 1.0"
        ));
    }
    if amount == 0.0 || corners == 0.0 {
        return Ok(part.clone());
    }

    let label = part.name.as_deref().unwrap_or_else(|| part.kind.prefix());
    let eff_seed = seed.unwrap_or_else(|| derive_chip_seed(build_seed, label));

    match &part.primitive {
        Primitive::Box {
            width,
            height,
            depth,
            taper: (sx, sz),
            bevel: None,
            wall: None,
            ..
        } if part.deforms.is_empty() => {
            let hx = width * 0.5;
            let hy = height * 0.5;
            let hz = depth * 0.5;
            let thx = hx * sx;
            let thz = hz * sz;
            let local_corners = [
                Vec3::new(-hx, -hy, -hz),  // 0: (-x, -y, -z)
                Vec3::new(hx, -hy, -hz),   // 1: (+x, -y, -z)
                Vec3::new(-hx, -hy, hz),   // 2: (-x, -y, +z)
                Vec3::new(hx, -hy, hz),    // 3: (+x, -y, +z)
                Vec3::new(-thx, hy, -thz), // 4: (-x, +y, -z)
                Vec3::new(thx, hy, -thz),  // 5: (+x, +y, -z)
                Vec3::new(-thx, hy, thz),  // 6: (-x, +y, +z)
                Vec3::new(thx, hy, thz),   // 7: (+x, +y, +z)
            ];
            let mut world_corners = local_corners.map(|p| part.transform.transform_point(p));
            let reflected = part.transform.is_reflected();
            if reflected {
                // Swap X-mirror pair indices so standard quad windings stay outward CCW
                world_corners.swap(0, 1);
                world_corners.swap(2, 3);
                world_corners.swap(4, 5);
                world_corners.swap(6, 7);
            }

            let mut textures = Vec::new();
            let mut palette_colors = vec![part.color.clone()];
            let (side_tex_idx, wood_axis, wood_end_tex_idx) = if let Some(ref tex) = part.texture {
                if let Some(ref acc) = tex.accent {
                    push_unique_color(&mut palette_colors, acc);
                }
                if let Some(ref g) = tex.grime {
                    push_unique_color(&mut palette_colors, &g.color);
                }
                if let Some(ref st) = tex.streaks {
                    push_unique_color(&mut palette_colors, &st.color);
                }
                let idx = textures.len();
                textures.push(tex.clone());
                if tex.kind == TextureKind::Wood {
                    let mut end_spec = tex.clone();
                    end_spec.kind = TextureKind::WoodEnd;
                    let end_idx = textures.len();
                    textures.push(end_spec);
                    (Some(idx), Some(longest_aabb_axis(part.bounds())), Some(end_idx))
                } else {
                    (Some(idx), None, None)
                }
            } else {
                (None, None, None)
            };

            let tris = chip_hexahedron(
                world_corners,
                0,
                &part.color,
                side_tex_idx,
                wood_axis,
                wood_end_tex_idx,
                amount,
                corners,
                eff_seed,
            );

            Ok(Part {
                name: part.name.clone(),
                kind: part.kind,
                primitive: Primitive::Baked {
                    triangles: tris,
                    colors: vec![part.color.clone()],
                    palette_colors,
                    textures,
                    has_baked_smooth: false,
                    pinch_points: Vec::new(),
                    curved_info: Vec::new(),
                },
                color: part.color.clone(),
                transform: RigidTransform::IDENTITY,
                joint: part.joint.clone(),
                texture: part.texture.clone(),
                material: part.material.clone(),
                baked_materials: part.baked_materials.clone(),
                baked_tri_materials: Vec::new(),
                from_copy_op: part.from_copy_op,
                is_mirrored_copy: part.is_mirrored_copy,
                deforms: Vec::new(),
                smooth_crease: part.smooth_crease,
                skin_binding: part.skin_binding.clone(),
                detail_tag: part.detail_tag,
                outline: part.outline,
                glow: part.glow.clone(),
                needs_general_unwrap: part.needs_general_unwrap,
                is_displaced: part.is_displaced,
                split_volume_ratio: part.split_volume_ratio,
                bake_source: part.bake_source.clone(),
                soft_covers: part.soft_covers.clone(),
                cover_shell: part.cover_shell.clone(),
                baked_meta: part.baked_meta.clone(),
                decals: part.decals.clone(),
                stains: part.stains.clone(),
                auto_far_budget: part.auto_far_budget,
                game: crate::scene::PartGameMeta {
                    source_id: crate::instancing::next_part_source_id(),
                    library_tag: 0,
                    collision: part.game.collision,
                    shade: part.game.shade,
                    morphs: Vec::new(),
                    shape_post: None,
                    texels: part.game.texels,
                    follow_skin: None,
                    apparel_over: None,
                },
            })
        }
        Primitive::Baked { .. } => {
            // Build world-space base mesh (keeping deferred soft covers/shells for whole-asset
            // resolution), extract disconnected 8-vertex / 12-triangle box components (such as
            // merged block courses), and chip each block independently. If none are unchipped
            // 8-corner boxes (e.g. a merged curved part), chip sharp rim/corner vertices.
            let pm = part.build_base_mesh_with_options(
                label.to_string(),
                String::new(),
                None,
                ShadingMode::Flat,
            );
            let (out_tris, out_textures) = match chip_baked_mesh(&pm, amount, corners, eff_seed) {
                Ok(res) => res,
                Err(_) => chip_general_mesh(&pm, amount, corners, eff_seed),
            };
            Ok(Part {
                name: part.name.clone(),
                kind: part.kind,
                primitive: Primitive::Baked {
                    triangles: out_tris,
                    colors: pm.colors,
                    palette_colors: pm.palette_colors,
                    textures: out_textures,
                    has_baked_smooth: pm.is_smooth,
                    pinch_points: pm.pinch_points,
                    curved_info: pm.curved_info,
                },
                color: part.color.clone(),
                transform: RigidTransform::IDENTITY,
                joint: part.joint.clone(),
                texture: part.texture.clone(),
                material: part.material.clone(),
                baked_materials: part.baked_materials.clone(),
                baked_tri_materials: Vec::new(),
                from_copy_op: part.from_copy_op,
                is_mirrored_copy: part.is_mirrored_copy,
                deforms: Vec::new(),
                smooth_crease: part.smooth_crease,
                skin_binding: part.skin_binding.clone(),
                detail_tag: part.detail_tag,
                outline: part.outline,
                glow: part.glow.clone(),
                needs_general_unwrap: part.needs_general_unwrap,
                is_displaced: part.is_displaced,
                split_volume_ratio: part.split_volume_ratio,
                bake_source: part.bake_source.clone(),
                soft_covers: part.soft_covers.clone(),
                cover_shell: part.cover_shell.clone(),
                baked_meta: Some(Arc::new(BakedMeta {
                    lathe_band_source: part.capture_lathe_band_source(),
                    detail_replay: Some(DetailReplay::Chip {
                        source: Box::new(part.clone()),
                        amount,
                        corners,
                        eff_seed,
                    }),
                    gradient_spec: part.capture_gradient_spec(),
                    cover_sets: None,
                })),
                decals: part.decals.clone(),
                stains: part.stains.clone(),
                auto_far_budget: part.auto_far_budget,
                game: crate::scene::PartGameMeta {
                    source_id: crate::instancing::next_part_source_id(),
                    library_tag: 0,
                    collision: part.game.collision,
                    shade: part.game.shade,
                    morphs: Vec::new(),
                    shape_post: None,
                    texels: part.game.texels,
                    follow_skin: None,
                    apparel_over: None,
                },
            })
        }
        _ => {
            // Curved, bevelled, hollow, extruded, wall, or deformed parts: chip sharp crease
            // corners/rim vertices inward while keeping the mesh closed, watertight, and UVs intact.
            let pm = part.build_base_mesh_with_options(
                label.to_string(),
                String::new(),
                None,
                ShadingMode::Flat,
            );
            let (out_tris, out_textures) = chip_general_mesh(&pm, amount, corners, eff_seed);
            Ok(Part {
                name: part.name.clone(),
                kind: part.kind,
                primitive: Primitive::Baked {
                    triangles: out_tris,
                    colors: pm.colors,
                    palette_colors: pm.palette_colors,
                    textures: out_textures,
                    has_baked_smooth: pm.is_smooth,
                    pinch_points: pm.pinch_points,
                    curved_info: pm.curved_info,
                },
                color: part.color.clone(),
                transform: RigidTransform::IDENTITY,
                joint: part.joint.clone(),
                texture: part.texture.clone(),
                material: part.material.clone(),
                baked_materials: part.baked_materials.clone(),
                baked_tri_materials: Vec::new(),
                from_copy_op: part.from_copy_op,
                is_mirrored_copy: part.is_mirrored_copy,
                deforms: Vec::new(),
                smooth_crease: part.smooth_crease,
                skin_binding: part.skin_binding.clone(),
                detail_tag: part.detail_tag,
                outline: part.outline,
                glow: part.glow.clone(),
                needs_general_unwrap: part.needs_general_unwrap,
                is_displaced: part.is_displaced,
                split_volume_ratio: part.split_volume_ratio,
                bake_source: part.bake_source.clone(),
                soft_covers: part.soft_covers.clone(),
                cover_shell: part.cover_shell.clone(),
                baked_meta: Some(Arc::new(BakedMeta {
                    lathe_band_source: part.capture_lathe_band_source(),
                    detail_replay: Some(DetailReplay::Chip {
                        source: Box::new(part.clone()),
                        amount,
                        corners,
                        eff_seed,
                    }),
                    gradient_spec: part.capture_gradient_spec(),
                    cover_sets: None,
                })),
                decals: part.decals.clone(),
                stains: part.stains.clone(),
                auto_far_budget: part.auto_far_budget,
                game: crate::scene::PartGameMeta {
                    source_id: crate::instancing::next_part_source_id(),
                    library_tag: 0,
                    collision: part.game.collision,
                    shade: part.game.shade,
                    morphs: Vec::new(),
                    shape_post: None,
                    texels: part.game.texels,
                    follow_skin: None,
                    apparel_over: None,
                },
            })
        }
    }
}

pub(crate) fn chip_part_from_mesh(
    part: &Part,
    pm: PartMesh,
    amount: f64,
    corners: f64,
    eff_seed: i64,
) -> Part {
    let (out_tris, out_textures) = match &part.primitive {
        Primitive::Baked { .. } => match chip_baked_mesh(&pm, amount, corners, eff_seed) {
            Ok(res) => res,
            Err(_) => chip_general_mesh(&pm, amount, corners, eff_seed),
        },
        _ => chip_general_mesh(&pm, amount, corners, eff_seed),
    };
    Part {
        name: part.name.clone(),
        kind: part.kind,
        primitive: Primitive::Baked {
            triangles: out_tris,
            colors: pm.colors,
            palette_colors: pm.palette_colors,
            textures: out_textures,
            has_baked_smooth: pm.is_smooth,
            pinch_points: pm.pinch_points,
            curved_info: pm.curved_info,
        },
        color: part.color.clone(),
        transform: RigidTransform::IDENTITY,
        joint: part.joint.clone(),
        texture: part.texture.clone(),
        material: part.material.clone(),
        baked_materials: part.baked_materials.clone(),
        baked_tri_materials: Vec::new(),
        from_copy_op: part.from_copy_op,
        is_mirrored_copy: part.is_mirrored_copy,
        deforms: Vec::new(),
        smooth_crease: part.smooth_crease,
        skin_binding: part.skin_binding.clone(),
        detail_tag: part.detail_tag,
        outline: part.outline,
        glow: part.glow.clone(),
        needs_general_unwrap: part.needs_general_unwrap,
        is_displaced: part.is_displaced,
        split_volume_ratio: part.split_volume_ratio,
        bake_source: part.bake_source.clone(),
        soft_covers: part.soft_covers.clone(),
        cover_shell: part.cover_shell.clone(),
        baked_meta: None,
        decals: part.decals.clone(),
        stains: part.stains.clone(),
        auto_far_budget: part.auto_far_budget,
        game: crate::scene::PartGameMeta {
            source_id: crate::instancing::next_part_source_id(),
            library_tag: 0,
            collision: part.game.collision,
            shade: part.game.shade,
            morphs: Vec::new(),
            shape_post: None,
            texels: part.game.texels,
            follow_skin: None,
            apparel_over: None,
        },
    }
}

/// Apply seeded corner bevels across a `Group` (e.g. a `blocks()` wall or group of boxes).
/// Skips `*_core` wall parts inside `blocks()` groups so mortar cores stay intact.
pub fn chip_group(
    group: &Group,
    amount: f64,
    corners: f64,
    seed: Option<i64>,
    build_seed: i64,
) -> Result<Group, String> {
    validate_non_negative_finite("amount", amount)?;
    validate_finite("corners", corners)?;
    if !(0.0..=1.0).contains(&corners) {
        return Err(format!(
            "corners: invalid value {corners}; must be between 0.0 and 1.0"
        ));
    }
    if amount == 0.0 || corners == 0.0 {
        return Ok(group.clone());
    }

    let base_seed = seed.unwrap_or_else(|| derive_chip_seed(build_seed, &group.name));
    let mut chipped_any = false;
    let mut children = Vec::with_capacity(group.children.len());

    for (idx, child) in group.children.iter().enumerate() {
        let child_seed = mix64(
            (base_seed as u64) ^ ((idx as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)),
        ) as i64;
        match child {
            SceneNode::Part(p) => {
                // Inside a blocks() group, keep the recessed mortar core wall intact.
                let is_blocks_core = (matches!(p.primitive, Primitive::Wall { .. })
                    || p.kind == PartKind::Wall)
                    && p.name.as_deref().is_some_and(|n| n.ends_with("_core"));
                if is_blocks_core {
                    children.push(SceneNode::Part(p.clone()));
                } else {
                    let chipped = chip_part(p, amount, corners, Some(child_seed), build_seed)?;
                    chipped_any = true;
                    children.push(SceneNode::Part(chipped));
                }
            }
            SceneNode::Group(g) => {
                let chipped = chip_group(g, amount, corners, Some(child_seed), build_seed)?;
                chipped_any = true;
                children.push(SceneNode::Group(chipped));
            }
            SceneNode::Socket(s) => children.push(SceneNode::Socket(s.clone())),
            SceneNode::Skeleton(sk) => children.push(SceneNode::Skeleton(sk.clone())),
            SceneNode::Collider(c) => children.push(SceneNode::Collider(c.clone())),
        }
    }

    if !chipped_any {
        return Err(format!(
            "chip: group {:?} contains no boxes or blocks to chip",
            group.name
        ));
    }

    Ok(Group {
        name: group.name.clone(),
        children,
        joint: group.joint.clone(),
        ridge_line: group.ridge_line,
    })
}

/// Chip every 8-vertex, 12-triangle box component inside a `PartMesh` independently.
fn chip_baked_mesh(
    pm: &PartMesh,
    amount: f64,
    corners: f64,
    base_seed: i64,
) -> Result<(Vec<Triangle>, Vec<TextureSpec>), String> {
    let tris = &pm.triangles;
    if tris.is_empty() {
        return Ok((Vec::new(), pm.textures.clone()));
    }

    // Build vertex -> triangle adjacency using 1 um quantized positions.
    let mut vert_to_tris: HashMap<(i64, i64, i64), Vec<usize>> = HashMap::new();
    for (ti, tri) in tris.iter().enumerate() {
        for &v in &tri.v {
            vert_to_tris.entry(qpos(v)).or_default().push(ti);
        }
    }

    let mut visited = vec![false; tris.len()];
    let mut out_tris = Vec::with_capacity(tris.len() * 2);
    let out_textures = pm.textures.clone();
    let mut comp_idx = 0_usize;
    let mut any_chipped = false;

    for start in 0..tris.len() {
        if visited[start] {
            continue;
        }
        let mut comp = Vec::new();
        let mut queue = VecDeque::new();
        visited[start] = true;
        queue.push_back(start);
        while let Some(cur) = queue.pop_front() {
            comp.push(cur);
            for &v in &tris[cur].v {
                if let Some(nbrs) = vert_to_tris.get(&qpos(v)) {
                    for &nb in nbrs {
                        if !visited[nb] {
                            visited[nb] = true;
                            queue.push_back(nb);
                        }
                    }
                }
            }
        }

        let comp_seed = mix64(
            (base_seed as u64) ^ ((comp_idx as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9)),
        ) as i64;
        comp_idx += 1;

        if let Some(corners8) = extract_box_corners(tris, &comp) {
            let first = &tris[comp[0]];
            let color_idx = first.color_idx;
            let color = &pm.colors[color_idx];
            let tex_idx = first.texture_idx;
            let (wood_axis, wood_end_idx) = match tex_idx.and_then(|ti| out_textures.get(ti)) {
                Some(spec) if spec.kind == TextureKind::Wood => {
                    let b = crate::math::Aabb::from_points(&corners8);
                    let end_idx = out_textures
                        .iter()
                        .position(|t| t.kind == TextureKind::WoodEnd && t.color == spec.color);
                    (Some(longest_aabb_axis(b)), end_idx)
                }
                _ => (None, None),
            };
            let chipped = chip_hexahedron(
                corners8,
                color_idx,
                color,
                tex_idx,
                wood_axis,
                wood_end_idx,
                amount,
                corners,
                comp_seed,
            );
            out_tris.extend(chipped);
            any_chipped = true;
        } else {
            // Component is already chipped or not an 8-corner box: preserve as-is.
            for &ti in &comp {
                out_tris.push(tris[ti]);
            }
        }
    }

    if !any_chipped {
        return Err(format!(
            "chip: part {:?} has no unchipped box components to chip",
            pm.name
        ));
    }

    Ok((out_tris, out_textures))
}

/// If `comp` is a 12-triangle, 8-vertex closed hexahedron (a box or tapered box), recover its 8
/// vertices in canonical `(ix, iy, iz)` corner order `0..8` so outward windings stay CCW.
fn extract_box_corners(tris: &[Triangle], comp: &[usize]) -> Option<[Vec3; 8]> {
    if comp.len() != 12 {
        return None;
    }
    let mut uniq_map: HashMap<(i64, i64, i64), Vec3> = HashMap::new();
    for &ti in comp {
        for &v in &tris[ti].v {
            uniq_map.entry(qpos(v)).or_insert(v);
        }
    }
    if uniq_map.len() != 8 {
        return None;
    }

    // Group the 12 triangles into 6 coplanar pairs (6 quad faces).
    let mut face_verts: Vec<(Vec3, Vec<Vec3>)> = Vec::with_capacity(6);
    let mut used = vec![false; 12];
    for i in 0..12 {
        if used[i] {
            continue;
        }
        let ti = tris[comp[i]];
        let mut pair_idx = None;
        for j in (i + 1)..12 {
            if !used[j] && ti.normal.dot(tris[comp[j]].normal) > 0.9999 {
                pair_idx = Some(j);
                break;
            }
        }
        let j = pair_idx?;
        used[i] = true;
        used[j] = true;
        let mut fpts: Vec<Vec3> = Vec::with_capacity(4);
        let mut fkeys: HashSet<(i64, i64, i64)> = HashSet::new();
        for &v in ti.v.iter().chain(tris[comp[j]].v.iter()) {
            if fkeys.insert(qpos(v)) {
                fpts.push(v);
            }
        }
        if fpts.len() != 4 {
            return None;
        }
        face_verts.push((ti.normal, fpts));
    }
    if face_verts.len() != 6 {
        return None;
    }

    // Pick face 0 as "bottom" (-Y local), find its opposite face ("top", +Y local) sharing 0 vertices.
    let f0_keys: HashSet<(i64, i64, i64)> = face_verts[0].1.iter().map(|&v| qpos(v)).collect();
    let opp_idx = (1..6).find(|&k| {
        face_verts[k]
            .1
            .iter()
            .all(|&v| !f0_keys.contains(&qpos(v)))
    })?;

    // Order the 4 vertices of face 0 in CCW order when viewed from OUTSIDE face 0 (normal n0).
    let n0 = face_verts[0].0;
    let bot_ccw = order_quad_ccw(&face_verts[0].1, n0);
    // In our canonical corner ordering for bottom (-Y) face with outward normal -Y:
    // Bottom face CCW from outside is [c0, c1, c3, c2] (see BOX_QUADS below!).
    let c0 = bot_ccw[0];
    let c1 = bot_ccw[1];
    let c3 = bot_ccw[2];
    let c2 = bot_ccw[3];

    // Each side face shares 2 adjacent bottom vertices and 2 corresponding top vertices.
    // Find the top vertex connected by a side-face edge to each bottom vertex!
    let top_pts = &face_verts[opp_idx].1;
    let find_top_partner = |bot_v: Vec3, bot_nbr: Vec3| -> Option<Vec3> {
        let bk = qpos(bot_v);
        let nk = qpos(bot_nbr);
        // Find the side face containing both bot_v and bot_nbr
        let side = (1..6).find(|&k| {
            if k == opp_idx {
                return false;
            }
            let ks: HashSet<(i64, i64, i64)> = face_verts[k].1.iter().map(|&v| qpos(v)).collect();
            ks.contains(&bk) && ks.contains(&nk)
        })?;
        // On this side quad (ordered CCW around its outward normal), find which top vertex is
        // adjacent to bot_v (not bot_nbr)!
        let ordered = order_quad_ccw(&face_verts[side].1, face_verts[side].0);
        let pos = ordered.iter().position(|&v| qpos(v) == bk)?;
        let prev = ordered[(pos + 3) % 4];
        let next = ordered[(pos + 1) % 4];
        let cand = if qpos(prev) == nk { next } else { prev };
        let ck = qpos(cand);
        top_pts.iter().copied().find(|&tv| qpos(tv) == ck)
    };

    let c4 = find_top_partner(c0, c1)?;
    let c5 = find_top_partner(c1, c3)?;
    let c7 = find_top_partner(c3, c2)?;
    let c6 = find_top_partner(c2, c0)?;

    let out = [c0, c1, c2, c3, c4, c5, c6, c7];
    // Sanity check: verify all 8 unique vertices are present
    let check_keys: HashSet<(i64, i64, i64)> = out.iter().map(|&v| qpos(v)).collect();
    if check_keys.len() != 8 {
        return None;
    }
    Some(out)
}

fn order_quad_ccw(pts: &[Vec3], normal: Vec3) -> [Vec3; 4] {
    let center = pts[0].add(pts[1]).add(pts[2]).add(pts[3]).scale(0.25);
    let u_axis = pts[0].sub(center).normalize();
    let v_axis = normal.cross(u_axis).normalize();
    let mut keyed: Vec<(f64, Vec3)> = pts
        .iter()
        .map(|&p| {
            let d = p.sub(center);
            let ang = d.dot(v_axis).atan2(d.dot(u_axis));
            (ang, p)
        })
        .collect();
    keyed.sort_by(|a, b| a.0.total_cmp(&b.0));
    [keyed[0].1, keyed[1].1, keyed[2].1, keyed[3].1]
}

/// Canonical 6 CCW outward quads for corners `0..8`:
/// 0:(-,-,-) 1:(+,-,-) 2:(-,-,+) 3:(+,-,+) 4:(-,+,-) 5:(+,+,-) 6:(-,+,+) 7:(+,+,+)
const BOX_QUADS: [[usize; 4]; 6] = [
    [2, 3, 7, 6], // Front (+Z)
    [1, 0, 4, 5], // Back  (-Z)
    [3, 1, 5, 7], // Left  (+X)
    [0, 2, 6, 4], // Right (-X)
    [6, 7, 5, 4], // Top   (+Y)
    [0, 1, 3, 2], // Bottom(-Y)
];

/// For each corner `0..8`, its 3 edge-neighbour corner indices `[nx, ny, nz]`.
const CORNER_NBRS: [[usize; 3]; 8] = [
    [1, 4, 2], // 0 -> x:1, y:4, z:2
    [0, 5, 3], // 1 -> x:0, y:5, z:3
    [3, 6, 0], // 2 -> x:3, y:6, z:0
    [2, 7, 1], // 3 -> x:2, y:7, z:1
    [5, 0, 6], // 4 -> x:5, y:0, z:6
    [4, 1, 7], // 5 -> x:4, y:1, z:7
    [7, 2, 4], // 6 -> x:7, y:2, z:4
    [6, 3, 5], // 7 -> x:6, y:3, z:5
];

/// Build a closed, watertight corner-bevelled mesh from 8 hexahedron corners.
#[allow(clippy::too_many_arguments)]
fn chip_hexahedron(
    c: [Vec3; 8],
    color_idx: usize,
    color: &Color,
    texture_idx: Option<usize>,
    wood_axis: Option<usize>,
    wood_end_tex_idx: Option<usize>,
    amount: f64,
    corners_share: f64,
    seed: i64,
) -> Vec<Triangle> {
    let mut rng = DetRng::new(seed);

    // Choose which corners to chip using stochastic rounding of `8 * corners_share` so
    // `corners=0.5` always chips 4 corners, `corners=1.0` chips all 8, and small shares stay unbiased.
    let expected = 8.0 * corners_share;
    let base_count = expected.floor() as usize;
    let extra = if rng.next_f64() < (expected - base_count as f64) {
        1
    } else {
        0
    };
    let n_chip = (base_count + extra).min(8);

    let mut order = [0_usize, 1, 2, 3, 4, 5, 6, 7];
    // Fisher-Yates shuffle
    for i in (1..8).rev() {
        let j = rng.next_usize(i + 1);
        order.swap(i, j);
    }
    let mut is_chipped = [false; 8];
    for &idx in order.iter().take(n_chip) {
        is_chipped[idx] = true;
    }

    // For each chipped corner k and each of its 3 incident edges (k -> nbr), compute the exact
    // cut fraction `t in (0, 0.42]` along that edge so adjacent corner cuts can never cross.
    let mut cut_t = [[0.0_f64; 8]; 8];
    for k in 0..8 {
        if !is_chipped[k] {
            continue;
        }
        let d_base = amount * (0.45 + 0.55 * rng.next_f64());
        for &nb in &CORNER_NBRS[k] {
            let edge_len = c[nb].sub(c[k]).length();
            if edge_len <= 1e-9 {
                continue;
            }
            let d_axis = d_base * (0.70 + 0.30 * rng.next_f64());
            let max_d = 0.42 * edge_len;
            let t = (d_axis.min(max_d) / edge_len).clamp(1e-4, 0.42);
            cut_t[k][nb] = t;
        }
    }

    let base_lin = color.to_linear_rgb();
    let pale_lin = pale_worn_linear(color);
    let edge_worn_lin = [
        base_lin[0] + (pale_lin[0] - base_lin[0]) * 0.38,
        base_lin[1] + (pale_lin[1] - base_lin[1]) * 0.38,
        base_lin[2] + (pale_lin[2] - base_lin[2]) * 0.38,
    ];

    let center = c.iter().fold(Vec3::ZERO, |acc, &p| acc.add(p)).scale(0.125);
    let mut tris = Vec::with_capacity(12 + 4 * n_chip);

    // 1. Emit the 6 trimmed box faces (each is a convex 4..=8-gon fan-triangulated cleanly).
    for quad in BOX_QUADS {
        let mut poly: Vec<(Vec3, bool)> = Vec::with_capacity(8);
        for i in 0..4 {
            let cur = quad[i];
            let prev = quad[(i + 3) % 4];
            let next = quad[(i + 1) % 4];
            if is_chipped[cur] {
                let t_prev = cut_t[cur][prev];
                let t_next = cut_t[cur][next];
                let p_in = lerp_vec3(c[cur], c[prev], t_prev);
                let p_out = lerp_vec3(c[cur], c[next], t_next);
                poly.push((p_in, true));
                poly.push((p_out, true));
            } else {
                poly.push((c[cur], false));
            }
        }
        if poly.len() < 3 {
            continue;
        }
        // Compute face outward normal from the original quad corners
        let mut n = c[quad[1]]
            .sub(c[quad[0]])
            .cross(c[quad[2]].sub(c[quad[0]]))
            .normalize();
        let quad_mid = c[quad[0]]
            .add(c[quad[1]])
            .add(c[quad[2]])
            .add(c[quad[3]])
            .scale(0.25);
        if n.dot(quad_mid.sub(center)) < 0.0 {
            n = n.scale(-1.0);
        }

        let p0 = poly[0];
        for i in 1..(poly.len() - 1) {
            let p1 = poly[i];
            let p2 = poly[i + 1];
            let mut v = [p0.0, p1.0, p2.0];
            let mut worn = [p0.1, p1.1, p2.1];
            if v[1].sub(v[0]).cross(v[2].sub(v[0])).dot(n) < 0.0 {
                v.swap(1, 2);
                worn.swap(1, 2);
            }
            let (uv, tri_tex) = match (texture_idx, wood_axis) {
                (Some(ti), Some(axis)) => {
                    let (u, is_end) = wood_project_tri(v, n, axis);
                    let chosen = if is_end { wood_end_tex_idx.or(Some(ti)) } else { Some(ti) };
                    (u, chosen)
                }
                (ti, _) => (box_project_tri(v, n), ti),
            };
            // On untextured chipped boxes, apply subtle pale vertex tint along cut edges;
            // on textured boxes, keep full base texture on main faces (bevel facets carry pale COLOR_0).
            let (vertex_colors, chip_role) = if tri_tex.is_none() && n_chip > 0 {
                (
                    Some([
                        if worn[0] { edge_worn_lin } else { base_lin },
                        if worn[1] { edge_worn_lin } else { base_lin },
                        if worn[2] { edge_worn_lin } else { base_lin },
                    ]),
                    ChipRole::EdgeTint,
                )
            } else {
                (None, ChipRole::None)
            };
            tris.push(Triangle {
                v,
                normal: n,
                v_normals: [n, n, n],
                color_idx,
                vertex_colors,
                uv,
                texture_idx: tri_tex,
                chip_role,
            });
        }
    }

    // 2. Emit 1 watertight triangular bevel facet per chipped corner (pale worn vertex colour).
    for k in 0..8 {
        if !is_chipped[k] {
            continue;
        }
        let nbrs = CORNER_NBRS[k];
        let mut v = [
            lerp_vec3(c[k], c[nbrs[0]], cut_t[k][nbrs[0]]),
            lerp_vec3(c[k], c[nbrs[1]], cut_t[k][nbrs[1]]),
            lerp_vec3(c[k], c[nbrs[2]], cut_t[k][nbrs[2]]),
        ];
        let outward = c[k].sub(center);
        let mut n = v[1].sub(v[0]).cross(v[2].sub(v[0])).normalize();
        if n.dot(outward) < 0.0 {
            v.swap(1, 2);
            n = n.scale(-1.0);
        }
        let uv = box_project_tri(v, n);
        tris.push(Triangle {
            v,
            normal: n,
            v_normals: [n, n, n],
            color_idx,
            vertex_colors: Some([pale_lin, pale_lin, pale_lin]),
            uv,
            texture_idx: None,
            chip_role: ChipRole::Bevel,
        });
    }

    tris
}

/// Chip a general closed mesh (tubes, sweeps, lathes, bevelled/hollow boxes, arched walls, bends)
/// by pushing a seeded `corners` fraction of sharp rim/crease vertices inward along their average
/// outward normal (clamped to prevent triangle flips) and tinting chipped facets paler.
fn chip_general_mesh(
    pm: &PartMesh,
    amount: f64,
    corners: f64,
    seed: i64,
) -> (Vec<Triangle>, Vec<TextureSpec>) {
    let tris = &pm.triangles;
    if tris.is_empty() {
        return (Vec::new(), pm.textures.clone());
    }

    // Group triangles by 1 um welded vertex position.
    let mut keys: Vec<(i64, i64, i64)> = Vec::new();
    let mut key_to_idx: HashMap<(i64, i64, i64), usize> = HashMap::new();
    let mut vert_tris: Vec<Vec<usize>> = Vec::new();
    let mut vert_min_edge: Vec<f64> = Vec::new();

    for (ti, tri) in tris.iter().enumerate() {
        let mut vidx = [0_usize; 3];
        for c in 0..3 {
            let k = qpos(tri.v[c]);
            let id = *key_to_idx.entry(k).or_insert_with(|| {
                let id = keys.len();
                keys.push(k);
                vert_tris.push(Vec::new());
                vert_min_edge.push(f64::INFINITY);
                id
            });
            vidx[c] = id;
            vert_tris[id].push(ti);
        }
        for c in 0..3 {
            let e_len = tri.v[(c + 1) % 3].sub(tri.v[c]).length();
            if e_len > 1e-9 {
                let a = vidx[c];
                let b = vidx[(c + 1) % 3];
                if e_len < vert_min_edge[a] {
                    vert_min_edge[a] = e_len;
                }
                if e_len < vert_min_edge[b] {
                    vert_min_edge[b] = e_len;
                }
            }
        }
    }

    // Compute average outward normal and max dihedral angle at each welded vertex.
    let n_verts = keys.len();
    let mut avg_normals = vec![Vec3::ZERO; n_verts];
    let mut sharp_candidates: Vec<usize> = Vec::new();
    let sharp_cos = 35.0_f64.to_radians().cos();

    for vi in 0..n_verts {
        let incident = &vert_tris[vi];
        let mut sum_n = Vec3::ZERO;
        let mut is_sharp = false;
        for (a_i, &ta) in incident.iter().enumerate() {
            let na = tris[ta].normal;
            sum_n = sum_n.add(na);
            if !is_sharp {
                for &tb in &incident[(a_i + 1)..] {
                    if na.dot(tris[tb].normal) < sharp_cos {
                        is_sharp = true;
                        break;
                    }
                }
            }
        }
        let len = sum_n.length();
        avg_normals[vi] = if len > 1e-12 {
            sum_n.scale(1.0 / len)
        } else {
            Vec3::new(0.0, 1.0, 0.0)
        };
        if is_sharp {
            sharp_candidates.push(vi);
        }
    }

    let mut candidates = if !sharp_candidates.is_empty() {
        sharp_candidates
    } else {
        (0..n_verts).collect()
    };

    // Deterministic seeded selection of `corners` share of candidate vertices.
    let mut rng = DetRng::new(seed);
    let target = ((candidates.len() as f64) * corners)
        .round()
        .clamp(1.0, candidates.len() as f64) as usize;
    for i in 0..candidates.len() {
        let j = i + rng.next_usize(candidates.len() - i);
        candidates.swap(i, j);
    }
    candidates.truncate(target);

    let mut offsets = vec![Vec3::ZERO; n_verts];
    let mut chipped_vert = vec![false; n_verts];
    for &vi in &candidates {
        let max_safe = (vert_min_edge[vi] * 0.28).min(amount);
        if !max_safe.is_finite() || max_safe <= 1e-6 {
            continue;
        }
        let mut depth = (amount * (0.45 + 0.55 * rng.next_f64())).min(max_safe);
        // Back off if any incident triangle would flip or become degenerate.
        let mut accepted = false;
        for _ in 0..4 {
            let candidate_off = avg_normals[vi].scale(-depth);
            let mut ok = true;
            for &ti in &vert_tris[vi] {
                let tri = &tris[ti];
                let mut tv = tri.v;
                for c in 0..3 {
                    if qpos(tv[c]) == keys[vi] {
                        tv[c] = tv[c].add(candidate_off);
                    }
                }
                let cross = tv[1].sub(tv[0]).cross(tv[2].sub(tv[0]));
                let clen = cross.length();
                if clen <= 1e-12 || cross.scale(1.0 / clen).dot(tri.normal) < 0.2 {
                    ok = false;
                    break;
                }
            }
            if ok {
                offsets[vi] = candidate_off;
                chipped_vert[vi] = true;
                accepted = true;
                break;
            }
            depth *= 0.5;
        }
        let _ = accepted;
    }

    let mut out_tris = Vec::with_capacity(tris.len());
    for tri in tris {
        let mut new_tri = *tri;
        let mut n_chip = 0_usize;
        let mut worn = [false; 3];
        for c in 0..3 {
            let vi = key_to_idx[&qpos(tri.v[c])];
            if chipped_vert[vi] {
                new_tri.v[c] = new_tri.v[c].add(offsets[vi]);
                worn[c] = true;
                n_chip += 1;
            }
        }
        if n_chip > 0 {
            let cross = new_tri.v[1]
                .sub(new_tri.v[0])
                .cross(new_tri.v[2].sub(new_tri.v[0]));
            let clen = cross.length();
            if clen > 1e-12 {
                let n = cross.scale(1.0 / clen);
                new_tri.normal = n;
                if !pm.is_smooth {
                    new_tri.v_normals = [n, n, n];
                }
            }
            let base_col = &pm.colors[new_tri.color_idx];
            let base_lin = base_col.to_linear_rgb();
            let pale_lin = pale_worn_linear(base_col);
            let edge_worn_lin = [
                base_lin[0] + (pale_lin[0] - base_lin[0]) * 0.55,
                base_lin[1] + (pale_lin[1] - base_lin[1]) * 0.55,
                base_lin[2] + (pale_lin[2] - base_lin[2]) * 0.55,
            ];
            if n_chip >= 2 {
                // Chipped rim/corner facet: pale worn tone, order-independent with texture().
                new_tri.vertex_colors = Some([pale_lin, pale_lin, pale_lin]);
                new_tri.texture_idx = None;
                new_tri.chip_role = ChipRole::Bevel;
            } else if new_tri.texture_idx.is_none() && new_tri.vertex_colors.is_none() {
                new_tri.vertex_colors = Some([
                    if worn[0] { edge_worn_lin } else { base_lin },
                    if worn[1] { edge_worn_lin } else { base_lin },
                    if worn[2] { edge_worn_lin } else { base_lin },
                ]);
                new_tri.chip_role = ChipRole::EdgeTint;
            }
        }
        out_tris.push(new_tri);
    }

    (out_tris, pm.textures.clone())
}

#[inline]
fn lerp_vec3(a: Vec3, b: Vec3, t: f64) -> Vec3 {
    Vec3::new(
        a.x + (b.x - a.x) * t,
        a.y + (b.y - a.y) * t,
        a.z + (b.z - a.z) * t,
    )
}

#[inline]
fn qpos(p: Vec3) -> (i64, i64, i64) {
    (
        (p.x * 1e6).round() as i64,
        (p.y * 1e6).round() as i64,
        (p.z * 1e6).round() as i64,
    )
}

#[inline]
fn mix64(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn derive_chip_seed(build_seed: i64, name: &str) -> i64 {
    let mut h = mix64((build_seed as u64) ^ 0xC419_BEAE_1234_5678u64);
    for &b in name.as_bytes() {
        h = mix64(h ^ (b as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    }
    h as i64
}

fn push_unique_color(list: &mut Vec<Color>, c: &Color) {
    if !list.iter().any(|existing| existing == c) {
        list.push(c.clone());
    }
}

// =========================================================================
// Slice 9b: Irregular facet-cut corner & edge chipping (`part.chip(count, size=, edges=)`)
// =========================================================================

/// Which geometric features `chip(count, ..., edges=...)` targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChipEdges {
    Corners,
    Edges,
    All,
}

impl ChipEdges {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "corners" | "corner" => Ok(Self::Corners),
            "edges" | "edge" => Ok(Self::Edges),
            "all" | "both" => Ok(Self::All),
            _ => Err(format!(
                "edges: invalid value {raw:?}; expected 'corners', 'edges', or 'all'"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Corners => "corners",
            Self::Edges => "edges",
            Self::All => "all",
        }
    }
}

/// Knock `count` seeded, irregular planar chips off a closed `Part`'s corners and/or edges using
/// watertight half-space clipping (`clip_closed_mesh_by_plane`), keeping UVs, materials, and texture.
pub fn chip_part_irregular(
    part: &Part,
    count: usize,
    size: f64,
    edges: ChipEdges,
    seed: Option<i64>,
    build_seed: i64,
) -> Result<Part, String> {
    validate_non_negative_finite("size", size)?;
    if count == 0 || size == 0.0 {
        return Ok(part.clone());
    }

    let label = part.name.as_deref().unwrap_or_else(|| part.kind.prefix());
    let eff_seed = seed.unwrap_or_else(|| derive_chip_seed(build_seed, label));
    let mut rng = DetRng::new(eff_seed ^ 0x51A7_9B01);

    let pm = part.build_base_mesh_with_options(
        label.to_string(),
        String::new(),
        None,
        ShadingMode::Flat,
    );
    if pm.triangles.len() < 4 {
        return Ok(part.clone());
    }

    let (sx, sy, sz) = pm.bounds.size();
    let min_dim = sx.min(sy).min(sz).max(1e-4);
    let max_safe_depth = (min_dim * 0.36).max(1e-4);
    let center = pm.bounds.center();

    // Collect candidate sharp corner vertices and sharp edge bisectors from the base mesh.
    let mut vert_normals: HashMap<(i64, i64, i64), (Vec3, Vec<Vec3>)> = HashMap::new();
    type UndirEdge = ((i64, i64, i64), (i64, i64, i64));
    let mut edge_faces: HashMap<UndirEdge, (Vec3, Vec3, Vec<Vec3>)> = HashMap::new();

    for tri in &pm.triangles {
        let qs = [qpos(tri.v[0]), qpos(tri.v[1]), qpos(tri.v[2])];
        for i in 0..3 {
            let entry = vert_normals
                .entry(qs[i])
                .or_insert_with(|| (tri.v[i], Vec::new()));
            if !entry.1.iter().any(|n| n.dot(tri.normal) > 0.99) {
                entry.1.push(tri.normal);
            }
            let j = (i + 1) % 3;
            let (ek, pa, pb) = if qs[i] <= qs[j] {
                ((qs[i], qs[j]), tri.v[i], tri.v[j])
            } else {
                ((qs[j], qs[i]), tri.v[j], tri.v[i])
            };
            let ee = edge_faces
                .entry(ek)
                .or_insert_with(|| (pa, pb, Vec::new()));
            ee.2.push(tri.normal);
        }
    }

    // 1. Sharp corners: vertices with >= 3 distinct face normals (or >= 2 sharp normals meeting at > 40 deg)
    let mut corner_cands: Vec<(Vec3, Vec3)> = Vec::new();
    for (_, (pos, norms)) in &vert_normals {
        if norms.len() < 2 {
            continue;
        }
        let mut min_dot = 1.0_f64;
        for a in 0..norms.len() {
            for b in (a + 1)..norms.len() {
                min_dot = min_dot.min(norms[a].dot(norms[b]));
            }
        }
        if norms.len() >= 3 && min_dot < 0.78 {
            let mut sum = Vec3::ZERO;
            for &n in norms {
                sum = sum.add(n);
            }
            let out_n = if sum.length_sq() > 1e-12 {
                sum.normalize()
            } else {
                pos.sub(center).normalize()
            };
            corner_cands.push((*pos, out_n));
        }
    }
    // Sort deterministically so seeded selection is independent of HashMap iteration order.
    corner_cands.sort_by(|a, b| {
        qpos(a.0).cmp(&qpos(b.0))
    });

    // 2. Sharp edges: edges whose two incident faces meet at dihedral > 35 deg (dot < 0.82)
    let mut edge_cands: Vec<(Vec3, Vec3, Vec3)> = Vec::new(); // (pt, outward_bisector, edge_dir)
    for (_, (pa, pb, norms)) in &edge_faces {
        if norms.len() < 2 {
            continue;
        }
        let dot = norms[0].dot(norms[1]);
        let elen = pb.sub(*pa).length();
        if dot < 0.82 && elen > 1e-4 {
            let sum = norms[0].add(norms[1]);
            let out_n = if sum.length_sq() > 1e-12 {
                sum.normalize()
            } else {
                pa.add(*pb).scale(0.5).sub(center).normalize()
            };
            let ed = pb.sub(*pa).normalize();
            // Sample endpoint-biased & mid points along the edge
            let mid = pa.add(*pb).scale(0.5);
            edge_cands.push((mid, out_n, ed));
        }
    }
    edge_cands.sort_by(|a, b| qpos(a.0).cmp(&qpos(b.0)));

    // Build combined candidate list of `(anchor_point, base_outward_normal, optional_edge_dir)`
    let mut targets: Vec<(Vec3, Vec3, Option<Vec3>)> = Vec::new();
    match edges {
        ChipEdges::Corners => {
            for (p, n) in &corner_cands {
                targets.push((*p, *n, None));
            }
            if targets.is_empty() {
                for (p, n, d) in &edge_cands {
                    targets.push((*p, *n, Some(*d)));
                }
            }
        }
        ChipEdges::Edges => {
            for (p, n, d) in &edge_cands {
                targets.push((*p, *n, Some(*d)));
            }
            if targets.is_empty() {
                for (p, n) in &corner_cands {
                    targets.push((*p, *n, None));
                }
            }
        }
        ChipEdges::All => {
            for (p, n) in &corner_cands {
                targets.push((*p, *n, None));
            }
            for (p, n, d) in &edge_cands {
                targets.push((*p, *n, Some(*d)));
            }
        }
    }

    if targets.is_empty() {
        // Fallback for smooth spheres/lathes: sample seeded outward directions from surface vertices.
        let mut pts: Vec<Vec3> = vert_normals.values().map(|(p, _)| *p).collect();
        pts.sort_by_key(|p| qpos(*p));
        for p in pts {
            let dir = p.sub(center);
            if dir.length_sq() > 1e-12 {
                targets.push((p, dir.normalize(), None));
            }
        }
    }

    if targets.is_empty() {
        return Ok(part.clone());
    }

    // Deterministic Fisher-Yates shuffle of targets
    for i in (1..targets.len()).rev() {
        let j = rng.next_usize(i + 1);
        targets.swap(i, j);
    }

    let mut cur_tris = pm.triangles;
    let mut cur_mats = pm.tri_material;

    for i in 0..count {
        let (_cand_pt, base_n, edge_dir_opt) = targets[i % targets.len()];

        // Add seeded asymmetric tilt so each chip reads as an irregular hand-broken spall,
        // never a uniform chamfer.
        let (t1, t2) = {
            let up = if base_n.y.abs() < 0.9 {
                Vec3::new(0.0, 1.0, 0.0)
            } else {
                Vec3::new(1.0, 0.0, 0.0)
            };
            let a = up.cross(base_n).normalize();
            let b = base_n.cross(a).normalize();
            (a, b)
        };
        let wob1 = (rng.next_f64() * 2.0 - 1.0) * 0.28;
        let wob2 = (rng.next_f64() * 2.0 - 1.0) * 0.28;
        let mut cut_n = base_n.add(t1.scale(wob1)).add(t2.scale(wob2));
        if let Some(ed) = edge_dir_opt {
            // Oblique edge spall tilt along the edge direction (10..24 deg) so we knock an irregular
            // spall off the edge rather than cleanly chamfering its full length.
            let sign = if rng.next_f64() < 0.5 { -1.0 } else { 1.0 };
            let tilt = sign * (0.18 + rng.next_f64() * 0.24);
            cut_n = cut_n.add(ed.scale(tilt));
        }
        let cut_n = cut_n.normalize();

        // Anchor the plane at the farthest current mesh vertex along `cut_n` minus seeded depth,
        // so consecutive chips cleanly compound without ever cutting past the safe core.
        let mut max_proj = f64::NEG_INFINITY;
        let mut min_proj = f64::INFINITY;
        for tri in &cur_tris {
            for &v in &tri.v {
                let d = v.dot(cut_n);
                max_proj = max_proj.max(d);
                min_proj = min_proj.min(d);
            }
        }
        let span_along = max_proj - min_proj;
        if span_along <= 1e-4 {
            continue;
        }
        let depth = (size * (0.65 + 0.50 * rng.next_f64()))
            .min(max_safe_depth)
            .min(span_along * 0.30);
        let plane_d = max_proj - depth;

        let (next_tris, next_mats) =
            crate::rock::clip_closed_mesh_by_plane(&cur_tris, &cur_mats, cut_n, plane_d);
        if next_tris.len() >= 4 {
            cur_tris = next_tris;
            cur_mats = next_mats;
        }
    }

    Ok(Part {
        name: part.name.clone(),
        kind: part.kind,
        primitive: Primitive::Baked {
            triangles: cur_tris,
            colors: pm.colors,
            palette_colors: pm.palette_colors,
            textures: pm.textures,
            has_baked_smooth: pm.is_smooth,
            pinch_points: pm.pinch_points,
            curved_info: pm.curved_info,
        },
        color: part.color.clone(),
        transform: RigidTransform::IDENTITY,
        joint: part.joint.clone(),
        texture: part.texture.clone(),
        material: part.material.clone(),
        baked_materials: part.baked_materials.clone(),
        baked_tri_materials: cur_mats,
        from_copy_op: part.from_copy_op,
        is_mirrored_copy: part.is_mirrored_copy,
        deforms: Vec::new(),
        smooth_crease: part.smooth_crease,
        skin_binding: part.skin_binding.clone(),
        detail_tag: part.detail_tag,
        outline: part.outline,
        glow: part.glow.clone(),
        needs_general_unwrap: part.needs_general_unwrap,
        is_displaced: part.is_displaced,
        split_volume_ratio: part.split_volume_ratio,
        bake_source: part.bake_source.clone(),
        soft_covers: part.soft_covers.clone(),
        cover_shell: part.cover_shell.clone(),
        baked_meta: part.baked_meta.clone(),
        decals: part.decals.clone(),
        stains: part.stains.clone(),
        auto_far_budget: part.auto_far_budget,
        game: crate::scene::PartGameMeta {
            source_id: crate::instancing::next_part_source_id(),
            library_tag: 0,
            collision: part.game.collision,
            shade: part.game.shade,
            morphs: Vec::new(),
            shape_post: None,
            texels: part.game.texels,
            follow_skin: None,
            apparel_over: None,
        },
    })
}

/// Apply irregular count-based corner/edge chips across a `Group`.
pub fn chip_group_irregular(
    group: &Group,
    count: usize,
    size: f64,
    edges: ChipEdges,
    seed: Option<i64>,
    build_seed: i64,
) -> Result<Group, String> {
    validate_non_negative_finite("size", size)?;
    if count == 0 || size == 0.0 {
        return Ok(group.clone());
    }
    let base_seed = seed.unwrap_or_else(|| derive_chip_seed(build_seed, &group.name));
    let mut children = Vec::with_capacity(group.children.len());
    for (idx, child) in group.children.iter().enumerate() {
        let child_seed = mix64(
            (base_seed as u64) ^ ((idx as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)),
        ) as i64;
        match child {
            SceneNode::Part(p) => {
                let is_blocks_core = (matches!(p.primitive, Primitive::Wall { .. })
                    || p.kind == PartKind::Wall)
                    && p.name.as_deref().is_some_and(|n| n.ends_with("_core"));
                if is_blocks_core {
                    children.push(SceneNode::Part(p.clone()));
                } else {
                    children.push(SceneNode::Part(chip_part_irregular(
                        p,
                        count,
                        size,
                        edges,
                        Some(child_seed),
                        build_seed,
                    )?));
                }
            }
            SceneNode::Group(g) => {
                children.push(SceneNode::Group(chip_group_irregular(
                    g,
                    count,
                    size,
                    edges,
                    Some(child_seed),
                    build_seed,
                )?));
            }
            other => children.push(other.clone()),
        }
    }
    let mut out = group.clone();
    out.children = children;
    Ok(out)
}
