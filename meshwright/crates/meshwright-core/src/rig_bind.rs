//! Slice 33: binding parts to a rig with automatic weights (`part.skin(rig)`, `rig.bind(...)`).

use crate::rig::{Skeleton, SkinBinding};
use crate::scene::{Group, Part, SceneNode};

/// Bones that carry weight: every bone except a root that only places the figure (`Root`, or a
/// bone named `root` in any case).
pub fn deform_bones(skel: &Skeleton) -> Vec<String> {
    let names: Vec<String> = skel
        .bones
        .iter()
        .filter(|b| !(b.parent.is_none() && b.name.eq_ignore_ascii_case("root") && skel.bones.len() > 1))
        .map(|b| b.name.clone())
        .collect();
    if names.is_empty() {
        skel.bones.iter().map(|b| b.name.clone()).collect()
    } else {
        names
    }
}

fn is_card_part(p: &Part) -> bool {
    crate::cards_regions::lookup(p.game.source_id).is_some()
}

/// A part bound to `skel` with automatic weights.
pub fn skin_auto_part(p: &Part, skel: &Skeleton) -> Result<Part, String> {
    if p.joint.is_some() {
        return Err(format!(
            "skin: part {:?} has a joint; a jointed part cannot be bound to a rig (put the joint's group .on(rig.bone(...)))",
            p.name.as_deref().unwrap_or("part")
        ));
    }
    let mut next = p.clone();
    next.skin_binding = Some(SkinBinding::Auto {
        bones: deform_bones(skel),
        cards: is_card_part(p),
    });
    Ok(next)
}

/// Nearest deforming bone to a point (for sockets inside a bound group).
fn nearest_bone(skel: &Skeleton, bones: &[String], p: crate::math::Vec3) -> String {
    let mut best = (f64::INFINITY, bones[0].clone());
    for name in bones {
        if let Some(i) = skel.bone_index(name) {
            let (d, _) = crate::auto_skin::segment_closest(p, skel.bones[i].head, skel.bones[i].tail);
            if d < best.0 - 1e-12 {
                best = (d, name.clone());
            }
        }
    }
    best.1
}

/// Any shape bound to `skel`: parts get automatic weights, groups bind every part inside them,
/// sockets go on their nearest bone.
pub fn skin_auto_node(node: &SceneNode, skel: &Skeleton) -> Result<SceneNode, String> {
    match node {
        SceneNode::Part(p) => Ok(SceneNode::Part(skin_auto_part(p, skel)?)),
        SceneNode::Group(g) => {
            if g.joint.is_some() {
                return Err(format!(
                    "bind: group {:?} has a joint; put it on one bone with .on(rig.bone(...)) instead",
                    g.name
                ));
            }
            let mut children = Vec::with_capacity(g.children.len());
            for c in &g.children {
                children.push(skin_auto_node(c, skel)?);
            }
            Ok(SceneNode::Group(Group {
                name: g.name.clone(),
                children,
                joint: None,
                ridge_line: g.ridge_line,
            }))
        }
        SceneNode::Socket(s) => {
            let bones = deform_bones(skel);
            let b = nearest_bone(skel, &bones, s.position);
            Ok(SceneNode::Socket(s.on_bone(b)?))
        }
        SceneNode::Skeleton(_) => Err("bind: cannot bind a Skeleton to a rig".to_string()),
        SceneNode::Collider(c) => Ok(SceneNode::Collider(c.clone())),
    }
}

/// The binding a card part copies from the body it grows on: an automatic binding becomes the
/// cards' form, which takes the body's weights.
pub fn card_binding(b: &Option<SkinBinding>) -> Option<SkinBinding> {
    match b {
        Some(SkinBinding::Auto { bones, .. }) => Some(SkinBinding::Auto { bones: bones.clone(), cards: true }),
        other => other.clone(),
    }
}

/// Validation at asset time: every bone of an automatic binding is in one skeleton.
pub fn validate_auto(part_name: &str, bones: &[String], skeletons: &[Skeleton]) -> Result<(), String> {
    let mut skel_idx: Option<usize> = None;
    for bname in bones {
        let found = skeletons.iter().position(|s| s.bone_index(bname).is_some());
        let Some(si) = found else {
            return Err(format!(
                "part {part_name:?}: bound to a rig whose bone {bname:?} is not in any Skeleton of this asset; pass the rig to mw.asset(...)"
            ));
        };
        if let Some(prev) = skel_idx {
            if prev != si {
                return Err(format!("part {part_name:?}: rig bones must all belong to one Skeleton"));
            }
        } else {
            skel_idx = Some(si);
        }
    }
    Ok(())
}
