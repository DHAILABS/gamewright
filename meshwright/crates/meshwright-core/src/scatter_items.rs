//! Slice 23c: what a scattered item keeps.
//!
//! - `carry_settings`: `merge=True` joins every copy into one part; the part keeps the settings
//!   its copies' parts agree on (outline, glow, detail tag, smoothing crease, shading,
//!   collision). Where they differ, the outline that covers most triangles wins.
//! - `join_item_parts`: a scattered group exports one node per part per copy (774 nodes for a
//!   hillside of tufts and ferns). Parts of one item that look the same (same colours,
//!   materials, textures, shading and settings, and nothing tied to the part alone such as a
//!   joint, a skin, covers, stains or decals) are joined into one mesh before copying, when at
//!   least `MIN_ALIKE` share a look, so each copy has one node per look and copies still share
//!   meshes.

use crate::outline::OutlineOverride;
use crate::scene::{Group, Part, SceneNode};

/// Parts alike are joined only when at least this many share a look: a stem and a cap keep
/// their own nodes and names; blades, fronds and petals become one mesh.
pub const MIN_ALIKE: usize = 3;

fn leaves<'a>(node: &'a SceneNode, out: &mut Vec<&'a Part>) {
    match node {
        SceneNode::Part(p) => out.push(p),
        SceneNode::Group(g) => g.children.iter().for_each(|c| leaves(c, out)),
        _ => {}
    }
}

fn label(p: &Part) -> String {
    p.name.clone().unwrap_or_else(|| p.kind.prefix().to_string())
}

/// Give a merged scatter part the settings of the copies it was made from.
pub fn carry_settings(merged: &mut Part, copies: &[SceneNode]) {
    let mut parts: Vec<&Part> = Vec::new();
    for c in copies {
        leaves(c, &mut parts);
    }
    let Some(first) = parts.first() else { return };
    // Outline: the setting that covers most triangles.
    let mut tally: Vec<(OutlineOverride, usize)> = Vec::new();
    for p in &parts {
        let n = p.triangle_count();
        match tally.iter_mut().find(|(o, _)| *o == p.outline) {
            Some(e) => e.1 += n,
            None => tally.push((p.outline, n)),
        }
    }
    if let Some((o, _)) = tally.iter().fold(None::<&(OutlineOverride, usize)>, |best, e| match best {
        Some(b) if b.1 >= e.1 => Some(b),
        _ => Some(e),
    }) {
        merged.outline = *o;
    }
    if parts.iter().all(|p| p.glow == first.glow) {
        merged.glow = first.glow.clone();
    }
    if parts.iter().all(|p| p.detail_tag == first.detail_tag) {
        merged.detail_tag = first.detail_tag;
    }
    if parts.iter().all(|p| p.smooth_crease == first.smooth_crease) {
        merged.smooth_crease = first.smooth_crease;
    }
    if parts.iter().all(|p| p.game.shade == first.game.shade) {
        merged.game.shade = first.game.shade;
    }
    if parts.iter().all(|p| p.game.collision == first.game.collision) {
        merged.game.collision = first.game.collision;
    }
}

/// What makes two parts of one item look the same.
#[derive(PartialEq)]
struct Look {
    colors: Vec<crate::math::Color>,
    materials: Vec<crate::material::MaterialSpec>,
    textures: Vec<crate::texture::TextureSpec>,
    smooth: bool,
    outline: OutlineOverride,
    glow: Option<crate::glow::GlowSpec>,
    detail_tag: crate::toon::DetailTag,
    smooth_crease: Option<f64>,
    shade: Option<crate::shade::ShadeMode>,
    displaced: bool,
    unwrap: bool,
    mirrored: bool,
}

fn look_of(p: &Part) -> Option<Look> {
    let own = p.joint.is_some()
        || p.skin_binding.is_some()
        || p.cover_shell.is_some()
        || p.bake_source.is_some()
        || !p.soft_covers.is_empty()
        || !p.stains.is_empty()
        || !p.decals.is_empty()
        || !p.game.morphs.is_empty()
        || p.game.collision.is_some()
        || p.baked_meta.as_ref().is_some_and(|m| m.cover_sets.is_some());
    if own {
        return None;
    }
    let pm = p.build_mesh(label(p), String::new());
    Some(Look {
        colors: pm.colors,
        materials: pm.materials,
        textures: pm.textures,
        smooth: pm.is_smooth,
        outline: p.outline,
        glow: p.glow.clone(),
        detail_tag: p.detail_tag,
        smooth_crease: p.smooth_crease,
        shade: p.game.shade,
        displaced: p.is_displaced,
        unwrap: p.needs_general_unwrap,
        mirrored: p.is_mirrored_copy,
    })
}

/// Join the parts of a scattered group that look the same (see the module docs). A part, or a
/// group with no two parts alike, comes back unchanged.
pub fn join_item_parts(node: &SceneNode) -> Result<SceneNode, String> {
    let SceneNode::Group(g) = node else {
        return Ok(node.clone());
    };
    // Only plain groups of parts and groups: anything else keeps its tree.
    let mut parts: Vec<&Part> = Vec::new();
    leaves(node, &mut parts);
    if parts.len() < 2 || g.joint.is_some() || has_other(node) {
        return Ok(node.clone());
    }
    let looks: Vec<Option<Look>> = parts.iter().map(|p| look_of(p)).collect();
    // Classes of parts alike, in order of first appearance.
    let mut class_of: Vec<usize> = vec![usize::MAX; parts.len()];
    let mut classes: Vec<Vec<usize>> = Vec::new();
    for i in 0..parts.len() {
        if class_of[i] != usize::MAX {
            continue;
        }
        let k = classes.len();
        class_of[i] = k;
        let mut members = vec![i];
        if let Some(li) = &looks[i] {
            for j in i + 1..parts.len() {
                if class_of[j] == usize::MAX && looks[j].as_ref() == Some(li) {
                    class_of[j] = k;
                    members.push(j);
                }
            }
        }
        classes.push(members);
    }
    if classes.iter().all(|m| m.len() < MIN_ALIKE) {
        return Ok(node.clone());
    }
    let mut children: Vec<SceneNode> = Vec::with_capacity(classes.len());
    for members in &classes {
        if members.len() < MIN_ALIKE {
            children.extend(members.iter().map(|&i| SceneNode::Part(parts[i].clone())));
            continue;
        }
        if members.len() == 1 {
            children.push(SceneNode::Part(parts[members[0]].clone()));
            continue;
        }
        let first = parts[members[0]];
        let shapes: Vec<SceneNode> = members.iter().map(|&i| SceneNode::Part(parts[i].clone())).collect();
        let mut joined = Part::merge(label(first), shapes)?;
        joined.outline = first.outline;
        joined.glow = first.glow.clone();
        joined.detail_tag = first.detail_tag;
        joined.smooth_crease = first.smooth_crease;
        joined.game.shade = first.game.shade;
        joined.is_mirrored_copy = first.is_mirrored_copy;
        children.push(SceneNode::Part(joined));
    }
    Ok(SceneNode::Group(Group {
        name: g.name.clone(),
        children,
        joint: None,
        ridge_line: g.ridge_line.clone(),
    }))
}

fn has_other(node: &SceneNode) -> bool {
    match node {
        SceneNode::Part(_) => false,
        SceneNode::Group(g) => g.joint.is_some() || g.children.iter().any(has_other),
        _ => true,
    }
}
