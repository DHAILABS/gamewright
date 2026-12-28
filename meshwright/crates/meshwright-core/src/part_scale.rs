//! Slice 28: `part.scale(x, y, z, around=...)` and `group.scale(...)`.
//!
//! A non-uniform scale along the asset's axes about a pivot (the shape's bounding-box centre
//! unless `around=` is given). The part is baked to triangles at its current state (like
//! `displace` or `merge`) and remembers how, so an asset's `detail=` rebuilds it at that level.
//! Anchors follow from the new geometry; joints, sockets, the bones of a skeleton carried in a
//! group, the high-poly bake source and morph targets are scaled with it; normals are carried
//! through the inverse scale so smooth shading stays smooth.

use std::sync::Arc;

use crate::curves::{DetailLevel, ShadingMode};
use crate::math::{Aabb, Vec3};
use crate::morph::{MorphSource, MorphSpec};
use crate::rig::SkinBinding;
use crate::scene::{
    BakedMeta, DetailReplay, Group, Joint, JointKind, Part, PartGameMeta, PartMesh, Primitive,
    SceneNode, Socket,
};

/// Smallest accepted factor (a scale of 0 flattens the shape).
pub const MIN_FACTOR: f64 = 1e-3;

pub fn validate_factors(f: Vec3) -> Result<(), String> {
    for (axis, v) in [("x", f.x), ("y", f.y), ("z", f.z)] {
        if !v.is_finite() {
            return Err(format!("scale: {axis} factor {v} must be finite"));
        }
        if v < MIN_FACTOR {
            return Err(format!(
                "scale: {axis} factor {v} must be positive (at least {MIN_FACTOR}); use .mirrored(...) to flip a shape"
            ));
        }
    }
    Ok(())
}

#[inline]
pub fn scale_point(p: Vec3, f: Vec3, c: Vec3) -> Vec3 {
    Vec3::new(
        c.x + (p.x - c.x) * f.x,
        c.y + (p.y - c.y) * f.y,
        c.z + (p.z - c.z) * f.z,
    )
}

/// A direction (axis, normal) carried through the scale: normals by the inverse scale.
#[inline]
fn scale_normal(n: Vec3, f: Vec3) -> Vec3 {
    let m = Vec3::new(n.x / f.x, n.y / f.y, n.z / f.z);
    if m.length() > 1e-12 {
        m.normalize()
    } else {
        n
    }
}

#[inline]
fn scale_axis(a: Vec3, f: Vec3) -> Vec3 {
    let m = Vec3::new(a.x * f.x, a.y * f.y, a.z * f.z);
    if m.length() > 1e-12 {
        m.normalize()
    } else {
        a
    }
}

fn is_unit(f: Vec3) -> bool {
    (f.x - 1.0).abs() < 1e-12 && (f.y - 1.0).abs() < 1e-12 && (f.z - 1.0).abs() < 1e-12
}

/// Scale a part about `pivot` (default: its bounding-box centre).
pub fn scale_part(part: &Part, f: Vec3, pivot: Option<Vec3>) -> Result<Part, String> {
    validate_factors(f)?;
    let c = pivot.unwrap_or_else(|| part.bounds().center());
    scale_part_about(part, f, c)
}

fn scale_part_about(part: &Part, f: Vec3, c: Vec3) -> Result<Part, String> {
    if is_unit(f) {
        return Ok(part.clone());
    }
    let label = part.name.clone().unwrap_or_else(|| part.kind.prefix().to_string());
    if !part.decals.is_empty() {
        return Err(format!(
            "scale: part {label:?} carries decals; call .scale(...) before .decal(...)"
        ));
    }
    if let Some(SkinBinding::BlobField(_)) = part.skin_binding {
        return Err(format!(
            "scale: blob {label:?} is skinned by its shapes; scale the blob before .skin(...)"
        ));
    }
    let pm = part.build_base_mesh_without_morphs(label.clone(), String::new(), None, ShadingMode::Flat);
    let mut out = scale_mesh_to_part(part, pm, f, c);
    // Morph targets follow the shape.
    let mut morphs = Vec::with_capacity(part.game.morphs.len());
    for m in &part.game.morphs {
        morphs.push(scale_morph(m, f, c)?);
    }
    out.game.morphs = morphs;
    out.game.collision = part.game.collision;
    out.game.library_tag = part.game.library_tag;
    Ok(out)
}

fn scale_morph(m: &MorphSpec, f: Vec3, c: Vec3) -> Result<MorphSpec, String> {
    let source = match &m.source {
        MorphSource::TargetPart(p) => MorphSource::TargetPart(Box::new(scale_part_about(p, f, c)?)),
        MorphSource::CageVerts(vs) => MorphSource::CageVerts(std::sync::Arc::new(
            vs.iter().map(|p| scale_point(*p, f, c)).collect(),
        )),
        MorphSource::TriVerts(ts) => MorphSource::TriVerts(std::sync::Arc::new(
            ts.iter()
                .map(|t| [scale_point(t[0], f, c), scale_point(t[1], f, c), scale_point(t[2], f, c)])
                .collect(),
        )),
        MorphSource::Scale {
            scale,
            anchor,
            at,
            radius,
        } => MorphSource::Scale {
            scale: *scale,
            anchor: *anchor,
            at: at.map(|p| scale_point(p, f, c)),
            radius: radius.map(|r| r * (f.x * f.y * f.z).cbrt()),
        },
    };
    Ok(MorphSpec {
        name: m.name.clone(),
        source,
    })
}

/// Bake `pm` (built from `source`) scaled by `f` about `c` into a new part keeping `source`'s
/// materials, shading, bindings and metadata, with a replay so `detail=` rebuilds it.
/// True when the three factors are equal (a plain resize, which keeps every angle).
pub fn is_uniform(f: Vec3) -> bool {
    let hi = f.x.max(f.y).max(f.z);
    let lo = f.x.min(f.y).min(f.z);
    hi - lo <= 1e-9 * hi
}

pub fn scale_mesh_to_part(source: &Part, mut pm: PartMesh, f: Vec3, c: Vec3) -> Part {
    let uv_scale = if is_uniform(f) { f.x } else { 1.0 };
    for tri in &mut pm.triangles {
        for uv in &mut tri.uv {
            uv[0] *= uv_scale;
            uv[1] *= uv_scale;
        }
        tri.v = [
            scale_point(tri.v[0], f, c),
            scale_point(tri.v[1], f, c),
            scale_point(tri.v[2], f, c),
        ];
        tri.v_normals = [
            scale_normal(tri.v_normals[0], f),
            scale_normal(tri.v_normals[1], f),
            scale_normal(tri.v_normals[2], f),
        ];
        let cr = tri.v[1].sub(tri.v[0]).cross(tri.v[2].sub(tri.v[0]));
        if cr.length() > 1e-18 {
            tri.normal = cr.normalize();
        } else {
            tri.normal = scale_normal(tri.normal, f);
        }
    }
    let pinch_points: Vec<Vec3> = pm.pinch_points.iter().map(|&p| scale_point(p, f, c)).collect();
    let joint = source.joint.as_ref().map(|j| scale_joint(j, f, c));
    let bake_source = source
        .bake_source
        .as_ref()
        .and_then(|hi| scale_part_about(hi, f, c).ok().map(Box::new));
    let cover_sets = source.baked_meta.as_ref().and_then(|m| m.cover_sets.clone());
    let gradient_spec = source.baked_meta.as_ref().and_then(|m| m.gradient_spec);
    let lathe_band_source = source
        .baked_meta
        .as_ref()
        .and_then(|m| m.lathe_band_source.clone());
    let mut game = PartGameMeta::fresh();
    game.collision = source.game.collision;
    game.library_tag = source.game.library_tag;
    game.morphs = source.game.morphs.clone();
    Part {
        name: source.name.clone(),
        kind: source.kind,
        primitive: Primitive::Baked {
            triangles: pm.triangles,
            colors: pm.colors,
            palette_colors: pm.palette_colors,
            textures: pm.textures,
            has_baked_smooth: pm.is_smooth,
            pinch_points,
            curved_info: pm.curved_info,
        },
        color: source.color.clone(),
        transform: crate::math::RigidTransform::IDENTITY,
        joint,
        texture: source.texture.clone(),
        material: source.material.clone(),
        baked_materials: source.baked_materials.clone(),
        baked_tri_materials: source.baked_tri_materials.clone(),
        from_copy_op: source.from_copy_op,
        is_mirrored_copy: source.is_mirrored_copy,
        deforms: Vec::new(),
        smooth_crease: source.smooth_crease,
        skin_binding: source.skin_binding.clone(),
        detail_tag: source.detail_tag,
        outline: source.outline,
        glow: source.glow.clone(),
        // World-metre UVs follow a uniform scale exactly; a stretch would distort them, so a
        // non-uniform scale asks the atlas for a fresh unwrap instead.
        needs_general_unwrap: source.needs_general_unwrap || !is_uniform(f),
        is_displaced: source.is_displaced,
        split_volume_ratio: source.split_volume_ratio,
        bake_source,
        soft_covers: source.soft_covers.clone(),
        cover_shell: source.cover_shell.clone(),
        baked_meta: Some(Arc::new(BakedMeta {
            lathe_band_source,
            detail_replay: Some(DetailReplay::Scale {
                source: Box::new(source.clone()),
                factors: f,
                pivot: c,
            }),
            gradient_spec,
            cover_sets,
        })),
        decals: Vec::new(),
        stains: source.stains.clone(),
        auto_far_budget: source.auto_far_budget,
        game,
    }
}

/// Slice 34: a stuffed part that was scaled (as in a scaled group) is still a stuffed shape to the
/// checks: its gathers are not a coarse round outline (`faceted_curve` skips soft parts).
pub fn scaled_stuffed_meta(part: &Part) -> Option<crate::settle::SoftMeshMeta> {
    let mut p = part;
    for _ in 0..16 {
        match &p.primitive {
            Primitive::Stuffed { meta, .. } => return Some((**meta).clone()),
            Primitive::Baked { .. } => match p.baked_meta.as_ref().and_then(|m| m.detail_replay.as_ref()) {
                Some(DetailReplay::Scale { source, .. }) => p = source,
                _ => return None,
            },
            _ => return None,
        }
    }
    None
}

/// Replay of a scale at an asset's detail level.
pub fn replay_scale(source: &Part, f: Vec3, c: Vec3, detail: DetailLevel, label: &str) -> Part {
    let pm = source.build_base_mesh_without_morphs(
        label.to_string(),
        String::new(),
        Some(detail),
        ShadingMode::Flat,
    );
    scale_mesh_to_part(source, pm, f, c)
}

fn scale_joint(j: &Joint, f: Vec3, c: Vec3) -> Joint {
    let stretched = Vec3::new(j.axis.x * f.x, j.axis.y * f.y, j.axis.z * f.z).length();
    let (min, max) = match j.kind {
        JointKind::Hinge => (j.min, j.max),
        _ => (j.min * stretched, j.max * stretched),
    };
    Joint {
        kind: j.kind,
        pivot: scale_point(j.pivot, f, c),
        axis: scale_axis(j.axis, f),
        min,
        max,
    }
}

fn scale_socket(s: &Socket, f: Vec3, c: Vec3) -> Socket {
    Socket {
        name: s.name.clone(),
        position: scale_point(s.position, f, c),
        facing: scale_axis(s.facing, f),
        bone: s.bone.clone(),
    }
}

fn scale_node(node: &SceneNode, f: Vec3, c: Vec3) -> Result<SceneNode, String> {
    Ok(match node {
        SceneNode::Part(p) => SceneNode::Part(scale_part_about(p, f, c)?),
        SceneNode::Group(g) => SceneNode::Group(scale_group_about(g, f, c)?),
        SceneNode::Socket(s) => SceneNode::Socket(scale_socket(s, f, c)),
        SceneNode::Skeleton(sk) => {
            let mut next = sk.clone();
            for b in &mut next.bones {
                b.head = scale_point(b.head, f, c);
                b.tail = scale_point(b.tail, f, c);
            }
            SceneNode::Skeleton(next)
        }
        SceneNode::Collider(col) => {
            let mut next = col.clone();
            next.shape = scale_part_about(&col.shape, f, c)?;
            SceneNode::Collider(next)
        }
    })
}

/// Scale a group (its parts, nested groups, sockets, joint and any skeleton it carries) about
/// `pivot` (default: the group's bounding-box centre).
pub fn scale_group(g: &Group, f: Vec3, pivot: Option<Vec3>) -> Result<Group, String> {
    validate_factors(f)?;
    let c = pivot.unwrap_or_else(|| g.bounds().center());
    scale_group_about(g, f, c)
}

fn scale_group_about(g: &Group, f: Vec3, c: Vec3) -> Result<Group, String> {
    let mut children = Vec::with_capacity(g.children.len());
    for ch in &g.children {
        children.push(scale_node(ch, f, c)?);
    }
    Ok(Group {
        name: g.name.clone(),
        children,
        joint: g.joint.as_ref().map(|j| scale_joint(j, f, c)),
        ridge_line: g
            .ridge_line
            .map(|(a, b)| (scale_point(a, f, c), scale_point(b, f, c))),
    })
}

/// A skeleton with every bone's head and tail mapped through `f` (rest frames stay world-aligned).
pub fn map_skeleton<F: Fn(Vec3) -> Vec3>(sk: &crate::rig::Skeleton, f: F) -> crate::rig::Skeleton {
    let mut next = sk.clone();
    for b in &mut next.bones {
        b.head = f(b.head);
        b.tail = f(b.tail);
    }
    next
}

/// Bounding box of points (helper for tests).
pub fn bounds_of(points: &[Vec3]) -> Aabb {
    Aabb::from_points(points)
}
