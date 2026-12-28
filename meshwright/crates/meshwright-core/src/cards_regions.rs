//! Slice 24b: cards on chosen regions only (`fur(..., only=[patches])`), a registry of what each
//! card set grew from, the `cards_sparse` warning (class `fixable`), and `hidden_parts` counting a
//! part as seen when its cards are seen.
//!
//! The registry maps a card part's source id to the part it grew from and how much of that
//! part's skin its cards cover (card area per skin area, `density x mean card area`). Card sets
//! made of short cards at a coat's density cover too little: 184 cards of 1.8 cm on a 2 cm leg
//! read as pale specks on a dark leg, not as down.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

use crate::cards::{sheet_of, CardKind, CardPatch};
use crate::checks::{CheckOutput, ReportIssue};
use crate::math::{round4, Vec3};
use crate::scene::{Asset, SceneMesh, Triangle};

/// What a card set grew from.
#[derive(Debug, Clone, PartialEq)]
pub struct CardInfo {
    /// Name of the part the cards grew from (`None` for a feather row with no `on=`).
    pub source: Option<String>,
    pub kind: CardKind,
    /// Cards per square metre asked for.
    pub density: f64,
    pub cards: usize,
    /// Mean card length, metres.
    pub mean_length: f64,
    /// Card area per skin area (`density x mean card area`); 0 when it does not apply.
    pub coverage: f64,
    /// The source part's thickness as a radius (metres); 0 when it does not apply.
    pub part_radius: f64,
}

fn registry() -> &'static Mutex<HashMap<u64, CardInfo>> {
    static REG: OnceLock<Mutex<HashMap<u64, CardInfo>>> = OnceLock::new();
    REG.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Record a card part (by its source id).
pub fn register(source_id: u64, info: CardInfo) {
    if source_id == 0 {
        return;
    }
    registry().lock().unwrap_or_else(|e| e.into_inner()).insert(source_id, info);
}

/// What a card part grew from, if a card call made it in this process.
pub fn lookup(source_id: u64) -> Option<CardInfo> {
    if source_id == 0 {
        return None;
    }
    registry().lock().unwrap_or_else(|e| e.into_inner()).get(&source_id).cloned()
}

/// A changed card part (deformed, renamed into a new id) keeps its record.
pub fn copy_entry(from: u64, to: u64) {
    if let Some(info) = lookup(from) {
        register(to, info);
    }
}

/// Parts thinner than this radius (metres) show sparse cards as specks: a 2 cm leg holds a
/// couple of hundred cards, each seen on its own. On larger parts thin fur over a tinted skin
/// is a look of its own (slice 24's furball), so `cards_sparse` stays quiet there.
pub const SMALL_PART_RADIUS: f64 = 0.03;

/// Below this coverage a card set on a small part reads as specks rather than a coat.
pub fn min_coverage(kind: CardKind) -> f64 {
    match kind {
        CardKind::Fur => 3.0,
        CardKind::Hair => 2.0,
        CardKind::Feather => 1.5,
    }
}

/// Mean area a card shows (its strip tapers to 70% at the tip).
pub fn card_area(length: f64, width: f64) -> f64 {
    length * width * 0.85
}

/// `cards_sparse` for one card part, or `None`.
pub fn sparse_issue(card_part: &str, info: &CardInfo) -> Option<ReportIssue> {
    let source = info.source.as_ref()?;
    let need = min_coverage(info.kind);
    if info.coverage <= 0.0 || info.coverage >= need || info.part_radius <= 0.0 || info.part_radius >= SMALL_PART_RADIUS {
        return None;
    }
    let what = match info.kind {
        CardKind::Fur => "Fur",
        CardKind::Hair => "Hair",
        CardKind::Feather => "Feathers",
    };
    // Round the density to suggest up to two significant figures above what is needed.
    let want = info.density * need / info.coverage;
    let step = 10f64.powf((want.log10().floor() - 1.0).max(0.0));
    let suggest = (want / step).ceil() * step;
    let msg = format!(
        "{what} '{card_part}' covers its small part '{source}' (about {:.1} cm thick) only {:.1} times over ({} cards of about {:.1} cm at density {}); below {need} it reads as specks, not a coat. Raise density to about {}, or make the cards longer or wider (coverage grows with density x length x width), or give a part this small a fur-coloured material instead.",
        info.part_radius * 200.0,
        info.coverage,
        info.cards,
        info.mean_length * 100.0,
        round4(info.density),
        suggest,
    );
    let mut issue = ReportIssue::new("cards_sparse", msg);
    issue.part = Some(card_part.to_string());
    issue.parts = Some(vec![card_part.to_string(), source.clone()]);
    issue.issue_class = Some("fixable".to_string());
    Some(issue)
}

/// Add `cards_sparse` warnings for the asset's card parts.
pub fn apply_card_checks(out: &mut CheckOutput, asset: &Asset) {
    for part in &asset.parts {
        if !part.material.as_ref().is_some_and(|m| sheet_of(m).is_some()) {
            continue;
        }
        let Some(name) = part.name.as_deref() else { continue };
        let Some(info) = lookup(part.game.source_id) else { continue };
        if let Some(issue) = sparse_issue(name, &info) {
            out.warnings.push(issue);
        }
    }
}

/// Names of parts whose cards are seen: a part that only carries cards (a plume's root inside a
/// crest) counts as seen when its cards are.
pub fn parts_seen_through_cards(scene: &SceneMesh, visible: &[bool]) -> HashSet<String> {
    let mut out = HashSet::new();
    if scene.meshes.len() != visible.len() {
        return out;
    }
    for (pm, &vis) in scene.meshes.iter().zip(visible) {
        if !vis {
            continue;
        }
        if let Some(src) = lookup(pm.source_id).and_then(|i| i.source) {
            out.insert(src);
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// `only=`: cards on regions only
// ---------------------------------------------------------------------------------------------

pub fn validate_only(only: &[CardPatch]) -> Result<(), String> {
    for p in only {
        p.validate()?;
        if p.density <= 0.0 {
            return Err("fur: an only= patch with density=0 grows nothing; drop it, or put it in patches= to leave a bare spot".to_string());
        }
    }
    Ok(())
}

/// Weight of the `only` patches at `p`: the largest patch weight (1 inside 55% of a radius,
/// fading to 0 at it), so cards thin out at a region's edge.
pub fn only_weight(only: &[CardPatch], p: Vec3) -> f64 {
    only.iter().map(|o| o.weight(p)).fold(0.0, f64::max)
}

/// Which triangles can hold a root inside one of the `only` patches.
pub fn region_mask(tris: &[Triangle], only: &[CardPatch]) -> Vec<bool> {
    tris.iter()
        .map(|t| {
            let c = t.v[0].add(t.v[1]).add(t.v[2]).scale(1.0 / 3.0);
            let reach = t.v.iter().map(|v| v.sub(c).length()).fold(0.0, f64::max);
            only.iter().any(|o| o.at.sub(c).length() < o.radius + reach)
        })
        .collect()
}
