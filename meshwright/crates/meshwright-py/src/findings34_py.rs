//! Slice 34: small binding helpers for the carousel findings.

use meshwright_core::math::Color;
use meshwright_core::scene::SceneNode;
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

/// The name carried by the colour of a shape made without `color=` or `material=`.
pub(crate) const UNSET: &str = "(no color)";

/// The stand-in colour of a shape made without `color=` or `material=`.
pub(crate) fn unset_color() -> Color {
    Color { r: 128, g: 128, b: 128, hex: "#808080".to_string(), name: Some(UNSET.to_string()) }
}

/// Whether `c` is the stand-in colour.
pub(crate) fn is_unset(c: &Color) -> bool {
    c.name.as_deref() == Some(UNSET)
}

/// `mw.asset(...)` refuses a part that still has no colour or material.
pub(crate) fn refuse_uncoloured(nodes: &[SceneNode]) -> PyResult<()> {
    fn walk(n: &SceneNode) -> Option<String> {
        match n {
            SceneNode::Part(p) if p.material.is_none() && is_unset(&p.color) => {
                Some(p.name.clone().unwrap_or_else(|| "(unnamed)".to_string()))
            }
            SceneNode::Group(g) => g.children.iter().find_map(walk),
            _ => None,
        }
    }
    if let Some(name) = nodes.iter().find_map(walk) {
        return Err(PyValueError::new_err(format!(
            "color: part {name:?} has neither color= nor material=; give it one where it is made \
             (a shape passed to mw.stuffed(..., material=) takes the stuffed shape's)"
        )));
    }
    Ok(())
}
