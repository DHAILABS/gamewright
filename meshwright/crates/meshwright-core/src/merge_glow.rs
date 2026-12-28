//! Slice 34 (finding 4d): `mw.merge` dropped every leaf's `.glow(...)`. Glow belongs to a whole
//! part, so a merged part keeps it when every leaf glows alike; a merge of glowing and plain (or
//! differently glowing) leaves is refused with what to do, instead of silently losing the glow.

use crate::glow::GlowSpec;
use crate::scene::Part;

/// The glow every leaf shares, or None when no leaf glows or they differ.
pub(crate) fn shared(leaves: &[&Part]) -> Option<GlowSpec> {
    let first = leaves.first()?.glow.clone()?;
    leaves.iter().all(|p| p.glow.as_ref() == Some(&first)).then_some(first)
}

/// Refuse a merge whose leaves glow unlike each other.
pub(crate) fn check(name: &str, leaves: &[&Part]) -> Result<(), String> {
    let glowing = leaves.iter().filter(|p| p.glow.is_some()).count();
    if glowing == 0 || shared(leaves).is_some() {
        return Ok(());
    }
    let label = |p: &Part| p.name.clone().unwrap_or_else(|| p.kind.prefix().to_string());
    let lit: Vec<String> = leaves.iter().filter(|p| p.glow.is_some()).map(|p| label(p)).take(4).collect();
    Err(format!(
        "merge({name:?}): {glowing} of {} parts glow ({}) and the rest do not, or not alike; a merged part has \
         one glow, so merge the glowing parts apart from the plain ones, or call .glow(...) on the merged part",
        leaves.len(),
        lit.join(", ")
    ))
}
