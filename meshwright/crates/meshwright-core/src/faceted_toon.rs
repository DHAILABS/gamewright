//! Slice 34: in toon, curved parts are smooth-shaded by default (`TOON_DEFAULT_CURVED_CREASE_DEG`),
//! so a part whose script asked for coarse sides and flat shading (the still's eight-sided glass
//! bottle, built clean in its own realistic style) came out with a faceted round outline that the
//! script never asked for, and `faceted_curve` blamed the script. It now speaks only to smoothing the
//! script chose.

use crate::scene::{Asset, Part, PartMesh, SceneMesh, SceneNode};
use crate::style::StyleKind;

/// Whether `mesh` is smooth only because toon smooths curved parts by default.
pub(crate) fn smoothed_by_toon(asset: &Asset, scene: &SceneMesh, mesh: &PartMesh) -> bool {
    let toon_smoothed = scene.style == StyleKind::Toon
        || scene.look.as_ref().is_some_and(|l| l.drops_fine_detail());
    if !toon_smoothed {
        return false;
    }
    fn find<'a>(nodes: &'a [SceneNode], name: &str) -> Option<&'a Part> {
        nodes.iter().find_map(|n| match n {
            SceneNode::Part(p) if p.name.as_deref() == Some(name) => Some(p),
            SceneNode::Group(g) => find(&g.children, name),
            _ => None,
        })
    }
    let part = asset
        .parts
        .iter()
        .find(|p| p.name.as_deref() == Some(mesh.name.as_str()))
        .or_else(|| find(&asset.children, &mesh.name));
    part.is_some_and(|p| p.smooth_crease.is_none() && p.game.shade.is_none() && p.is_curved_for_toon())
}
