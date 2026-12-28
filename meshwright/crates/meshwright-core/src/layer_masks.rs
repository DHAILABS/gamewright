//! Slice 23b: scatter masks for splat layers and carves.
//!
//! `mw.scatter(..., over=ground, mask="not stream")` keeps copies off the triangles of the
//! terrain's splat layer painted by the `stream` rule; `mask="grass"` keeps them on the `grass`
//! layer. A mask name matches a layer's own name (`"grass"`, `"gravel"`) or the rule it is
//! painted by (`"path"`, `"stream"`, `"steep"`, ...), so the carves are reached through the layers
//! that paint them. The terrain registers its layers here by its part's source id when it is
//! built (moving or placing the part keeps the id).

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use crate::math::Vec3;
use crate::scatter::TriGrid;
use crate::scene::SceneNode;

/// (layer name, rule name) per layer index, which is each triangle's `color_idx`.
type Layers = Vec<(String, String)>;

fn registry() -> &'static Mutex<HashMap<u64, Layers>> {
    static REG: OnceLock<Mutex<HashMap<u64, Layers>>> = OnceLock::new();
    REG.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Record a terrain part's splat layers.
pub fn register_layers(source_id: u64, layers: Layers) {
    if source_id == 0 || layers.is_empty() {
        return;
    }
    registry().lock().unwrap_or_else(|e| e.into_inner()).insert(source_id, layers);
}

fn layers_of(source_id: u64) -> Option<Layers> {
    registry().lock().unwrap_or_else(|e| e.into_inner()).get(&source_id).cloned()
}

/// Triangles of `node`'s splat layers named (or painted by the rule) `which`, as a grid that
/// tells whether a point lies on them.
pub struct LayerMask {
    grid: Option<TriGrid>,
}

impl LayerMask {
    /// 1.0 on the layer, 0.0 elsewhere.
    pub fn weight(&self, p: Vec3) -> f64 {
        match &self.grid {
            Some(g) if g.nearest_within(p, 2e-4).is_some() => 1.0,
            _ => 0.0,
        }
    }
}

/// Build the mask for `which` over `surface`, or an error naming what can be given.
pub fn layer_mask(surface: Option<&SceneNode>, which: &str) -> Result<LayerMask, String> {
    let mut known: Vec<String> = Vec::new();
    let mut tris: Vec<[Vec3; 3]> = Vec::new();
    let mut any_terrain = false;
    fn visit(n: &SceneNode, which: &str, known: &mut Vec<String>, tris: &mut Vec<[Vec3; 3]>, any: &mut bool) {
        match n {
            SceneNode::Part(p) => {
                let Some(layers) = layers_of(p.game.source_id) else { return };
                *any = true;
                let hits: Vec<bool> = layers.iter().map(|(name, rule)| name == which || rule == which).collect();
                for (name, rule) in &layers {
                    for s in [name, rule] {
                        if !known.contains(s) {
                            known.push(s.clone());
                        }
                    }
                }
                if !hits.iter().any(|h| *h) {
                    return;
                }
                let label = p.name.clone().unwrap_or_default();
                let pm = p.build_mesh(label.clone(), label);
                tris.extend(pm.triangles.iter().filter(|t| hits.get(t.color_idx).copied().unwrap_or(false)).map(|t| t.v));
            }
            SceneNode::Group(g) => g.children.iter().for_each(|c| visit(c, which, known, tris, any)),
            _ => {}
        }
    }
    if let Some(s) = surface {
        visit(s, which, &mut known, &mut tris, &mut any_terrain);
    }
    if !any_terrain {
        return Err(format!(
            "mask: unknown mask {which:?}; give 'cover' (where the surface's soft cover lies), 'stain', a splat layer or carve of a terrain given as over= (such as 'not stream'), 'not ...' of any of these, or an mw.image(...) seen from the top (white keeps)"
        ));
    }
    if !known.iter().any(|k| k == which) {
        return Err(format!(
            "mask: unknown mask {which:?}; the terrain's splat layers and rules are {}",
            known.iter().map(|k| format!("'{k}'")).collect::<Vec<_>>().join(", ")
        ));
    }
    Ok(LayerMask { grid: if tris.is_empty() { None } else { Some(TriGrid::new(tris)) } })
}
