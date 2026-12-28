//! Slice 23b: built-in splat layers are the engine's own palette.
//!
//! `mw.splat(grass="up", rock="steep", ...)` gives each named layer a built-in material whose
//! colour a script cannot know, so `off_palette` listed them on every terrain with a palette.
//! Their colours are no longer checked; a layer the script colours itself
//! (`grass=("up", pal.moss)` or `grass=("up", mw.material("soil", tint=pal.moss))`) is.
//! The soil layer the engine adds for the slab's sides counts as built-in, and so does a cliff's
//! rock unless the script gave the cliff a material or recoloured the `steep` layer.

use crate::scene::{Part, Primitive};
use crate::terrain::{default_layer_material, SplatLayer};

/// True when `layer` uses the engine's built-in look (no colour or material from the script).
pub fn layer_is_builtin(layer: &SplatLayer) -> bool {
    if layer.color.is_some() {
        return false;
    }
    match &layer.material {
        None => true,
        Some(m) => default_layer_material(&layer.name, m.seed).as_ref() == Some(m),
    }
}

/// Stop `off_palette` checking a part's colours (its colours are the engine's own).
pub fn clear_palette(part: &mut Part) {
    if let Primitive::Baked { palette_colors, .. } = &mut part.primitive {
        palette_colors.clear();
    }
}
