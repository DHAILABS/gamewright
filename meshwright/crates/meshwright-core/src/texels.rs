//! Slice 35: texture space on large sets (rooms, castles, valleys).
//!
//! - `part.texels(weight=2)`: a part seen close gets more texture (its charts are packed at
//!   `weight` times the asset's density); `weight=0` gives a token chart (faces no view sees).
//! - `part.texels(share=False)`: never share texture space with equal copies.
//! - `part.copy()`: a plain copy that shares texture space with its original.
//! - `mw.asset(..., texel_density=200)`: a minimum px/m for parts at weight 1 at `--quality final`;
//!   a smaller `texture_size=` grows (up to 2048) to reach it, and `texel_density` warns when the
//!   final sheet cannot.
//! - `mw.asset(..., texture_size=1024)`: the sheet size at `final` (standard bakes half of it,
//!   draft a quarter). `textures=` stays what it always was: a cap that only warns.
//! - the `atlas` report says why each set of equal parts did or did not share (`sharing`).

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};

use crate::checks::{CheckOutput, ReportIssue};
use crate::scene::{Group, Part, PartMesh, SceneMesh, SceneNode};
use crate::style::BakeQuality;

/// Largest sheet the engine bakes. A 2048 sheet peaks near 750 MB while baking; 4096 needs more
/// than the 2 GiB a build may use, so a set that needs more texture is split into several assets.
pub const MAX_TEXTURE_SIZE: u32 = 2048;
/// Largest per-part weight.
pub const MAX_TEXEL_WEIGHT: f64 = 16.0;
/// Density factor of a token chart (`weight=0`, or faces no view can see).
pub const TOKEN_DENSITY_SCALE: f64 = 0.02;

/// True when packed chart `cid` was laid out at token density (below 2.5 times
/// `TOKEN_DENSITY_SCALE` of the atlas density), or holds a single texel: its faces are ones no
/// view sees, or too small to carry a seam. The packer gives a chart `ceil(span * ppm) + 1` px
/// and spreads its UVs over all but one, so the chart's own density is `(px - 1) / span`.
pub(crate) fn is_token_chart(layout: &crate::atlas::AtlasLayout, cid: usize) -> bool {
    let Some(c) = layout.charts.get(cid) else { return false };
    let span = (c.u_max - c.u_min).max(c.v_max - c.v_min);
    if span <= 1e-6 || layout.texel_density_ppm <= 0.0 {
        return false;
    }
    let px = (c.px_w.max(c.px_h) as f64 - 1.0).max(0.0);
    px <= 1.0 || px / (span * layout.texel_density_ppm) < 2.5 * TOKEN_DENSITY_SCALE
}
/// Without a `texel_density=` target, the atlas density (weight-1 parts, at `final`) below which
/// `texel_density` warns: below this a set has collapsed (a metre is a few texels).
pub const DEFAULT_MIN_PPM_FINAL: f64 = 4.0;

/// Per-part texture options (`part.texels(...)`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TexelOpts {
    /// Density multiplier for this part's charts (1 = the asset's density, 0 = a token chart).
    pub weight: f64,
    /// False when the part must never share texture space with equal copies.
    pub share: bool,
}

impl Default for TexelOpts {
    fn default() -> Self {
        Self { weight: 1.0, share: true }
    }
}

impl TexelOpts {
    pub fn is_default(&self) -> bool {
        self.weight == 1.0 && self.share
    }

    /// The factor applied to this part's chart density in the atlas.
    pub fn density_factor(&self) -> f64 {
        if self.weight <= 0.0 {
            TOKEN_DENSITY_SCALE
        } else {
            self.weight
        }
    }

    pub fn hash_into(&self, h: &mut u64) {
        if self.is_default() {
            return;
        }
        *h = (*h ^ (0x7e7e_1000 + (self.weight * 10000.0).round() as i64 as u64))
            .wrapping_mul(0x9e37_79b9_7f4a_7c15);
        *h ^= *h >> 30;
        *h = (*h ^ (0x7e7e_2000 + self.share as u64)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        *h ^= *h >> 30;
    }
}

/// Asset-level options for large sets (`mw.asset(texel_density=, texture_size=, interior=)`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LargeSet {
    /// Minimum px/m for weight-1 parts at `--quality final`.
    pub texel_density: Option<f64>,
    /// Sheet size at `--quality final` (standard half, draft a quarter).
    pub texture_size: Option<u32>,
    /// The asset is a room or a set seen from inside: checks also judge from inside views.
    pub interior: bool,
    /// Points the script names (`interior=[(0, 1.6, 2), ...]`) that the inside views look from,
    /// beside the automatic ones (at most 16).
    pub eyes: Vec<[f64; 3]>,
}

/// Most eye points `interior=` takes.
pub const MAX_INTERIOR_EYES: usize = 16;

impl LargeSet {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

pub fn validate_texel_weight(w: f64) -> Result<f64, String> {
    if !w.is_finite() || !(0.0..=MAX_TEXEL_WEIGHT).contains(&w) {
        return Err(format!(
            "texels: weight {w} is out of range; give 0 (a token chart for faces nobody sees) to {MAX_TEXEL_WEIGHT} (1 is the asset's density, 2 doubles it on each side)"
        ));
    }
    Ok(w)
}

pub fn validate_texture_size(s: u32) -> Result<u32, String> {
    if !(256..=MAX_TEXTURE_SIZE).contains(&s) || !s.is_power_of_two() {
        return Err(format!(
            "texture_size: {s} is not a sheet size; give 256, 512, 1024 or 2048 (the size at --quality final; 4096 needs more memory than a build may use, so split a set that needs more into several assets)"
        ));
    }
    Ok(s)
}

pub fn validate_texel_density(d: f64) -> Result<f64, String> {
    if !d.is_finite() || d <= 0.0 || d > 100_000.0 {
        return Err(format!(
            "texel_density: {d} is not a density; give the px per metre parts at weight 1 need at --quality final (e.g. 100 for a room seen from inside, 30 for a castle seen from the yard)"
        ));
    }
    Ok(d)
}

/// `part.texels(weight=, share=)`.
pub fn part_with_texels(part: &Part, weight: Option<f64>, share: Option<bool>) -> Result<Part, String> {
    let mut next = part.clone();
    if let Some(w) = weight {
        next.game.texels.weight = validate_texel_weight(w)?;
    }
    if let Some(s) = share {
        next.game.texels.share = s;
    }
    Ok(next)
}

/// `part.copy(name=None)`: an equal part that the engine knows is a copy, so it shares texture space.
pub fn part_copy(part: &Part, name: Option<String>) -> Part {
    let mut next = part.clone();
    next.from_copy_op = true;
    if name.is_some() {
        next.name = name;
    }
    next
}

fn map_node(node: &SceneNode, f: &dyn Fn(&Part) -> Result<Part, String>) -> Result<SceneNode, String> {
    Ok(match node {
        SceneNode::Part(p) => SceneNode::Part(f(p)?),
        SceneNode::Group(g) => SceneNode::Group(map_group(g, f)?),
        other => other.clone(),
    })
}

fn map_group(g: &Group, f: &dyn Fn(&Part) -> Result<Part, String>) -> Result<Group, String> {
    let mut children = Vec::with_capacity(g.children.len());
    for c in &g.children {
        children.push(map_node(c, f)?);
    }
    Ok(Group {
        name: g.name.clone(),
        children,
        joint: g.joint.clone(),
        ridge_line: g.ridge_line,
    })
}

/// `group.texels(weight=, share=)`: the same for every part in the group.
pub fn group_with_texels(g: &Group, weight: Option<f64>, share: Option<bool>) -> Result<Group, String> {
    if let Some(w) = weight {
        validate_texel_weight(w)?;
    }
    map_group(g, &|p| part_with_texels(p, weight, share))
}

/// `group.copy(name=None)`: every part copied (each shares with its original).
pub fn group_copy(g: &Group, name: Option<String>) -> Result<Group, String> {
    let mut out = map_group(g, &|p| Ok(part_copy(p, None)))?;
    if let Some(n) = name {
        out.name = n;
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// Sheet size
// ---------------------------------------------------------------------------------------------

fn quality_shift(q: BakeQuality) -> u32 {
    match q {
        BakeQuality::Draft => 2,
        BakeQuality::Standard => 1,
        BakeQuality::Final => 0,
    }
}

/// The sheet size for `scene` at `quality`, before a density target is applied.
pub fn base_atlas_size(scene: &SceneMesh, quality: BakeQuality) -> u32 {
    match scene.large.texture_size {
        Some(s) => (s >> quality_shift(quality)).max(256),
        None => quality.atlas_size(),
    }
}

/// Gutter for a sheet of `size` px (the same steps as the quality tiers: 4, 6, 8).
pub fn gutter_for_size(size: u32) -> u32 {
    match size {
        0..=512 => 4,
        513..=1024 => 6,
        _ => 8,
    }
}

fn size_cache() -> &'static Mutex<HashMap<u64, u32>> {
    static C: OnceLock<Mutex<HashMap<u64, u32>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The sheet size the bakers use for `scene` at `quality`: `texture_size=` sets it, and at
/// `final` a `texel_density=` target grows a smaller one (up to 2048) until weight-1 parts reach it.
pub fn atlas_size_for(scene: &SceneMesh, quality: BakeQuality) -> u32 {
    let base = base_atlas_size(scene, quality);
    let target = match scene.large.texel_density {
        Some(t) if quality == BakeQuality::Final => t,
        _ => return base,
    };
    let key = {
        let mut k = crate::bake::compute_bake_cache_key(scene, base, gutter_for_size(base), 0.0, 0);
        k ^= (target * 1000.0).round() as u64;
        k
    };
    if let Ok(g) = size_cache().lock() {
        if let Some(&s) = g.get(&key) {
            return s;
        }
    }
    let mut size = base;
    while size < MAX_TEXTURE_SIZE {
        let ppm = crate::atlas::packed_density(scene, size, gutter_for_size(size)).unwrap_or(0.0);
        if ppm >= target {
            break;
        }
        size *= 2;
    }
    if let Ok(mut g) = size_cache().lock() {
        if g.len() > 64 {
            g.clear();
        }
        g.insert(key, size);
    }
    size
}

/// Gutter the bakers use for `scene` at `quality`.
pub fn gutter_for(scene: &SceneMesh, quality: BakeQuality) -> u32 {
    if scene.large.is_default() {
        return quality.gutter_px();
    }
    gutter_for_size(atlas_size_for(scene, quality))
}

/// Sheet size and gutter together (what replaces `quality.atlas_size()` / `quality.gutter_px()`).
pub fn atlas_dims(scene: &SceneMesh, quality: BakeQuality) -> (u32, u32) {
    if scene.large.is_default() {
        return (quality.atlas_size(), quality.gutter_px());
    }
    let s = atlas_size_for(scene, quality);
    (s, gutter_for_size(s))
}

// ---------------------------------------------------------------------------------------------
// Sharing reasons
// ---------------------------------------------------------------------------------------------

/// Why one part cannot share texture space with its equal copies (`None` when it can).
pub fn share_refusal(pm: &PartMesh) -> Option<&'static str> {
    if pm.bake_source.is_some() {
        return Some("bake_from(high) bakes each copy from its own high shape");
    }
    if !pm.tri_cover_blend.is_empty() || !pm.soft_covers.is_empty() || pm.cover_shell_meta.is_some() {
        return Some("cover() depends on where each copy stands");
    }
    if !pm.stains.is_empty() {
        return Some("stain() depends on each copy's height above the ground");
    }
    if !pm.decals.is_empty() {
        return Some("decals are placed on one copy");
    }
    if pm.materials.iter().any(|m| !m.deposits.is_empty()) {
        return Some("deposits (snow, dust, moss) depend on where each copy stands");
    }
    if pm.materials.iter().any(|m| m.base.is_natural_stone()) {
        return Some("granite, sandstone, limestone and slate are patterned in world space; use concrete or terracotta tinted, or a picture without kind=\"stone\"");
    }
    if !pm.texels.share {
        return Some("texels(share=False)");
    }
    None
}

/// One set of equal parts (same shape, material and triangle count) in the `atlas` report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SharingEntry {
    /// Up to six of the parts' names.
    pub parts: Vec<String>,
    /// How many equal parts there are.
    pub count: usize,
    /// How many of them share one patch of texture.
    pub shared: usize,
    /// Why the rest did not share (absent when all share).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Report every set of two or more equal parts and whether (and why not) they share.
pub fn sharing_report(scene: &SceneMesh, groups: &[crate::atlas::CopyGroup]) -> Vec<SharingEntry> {
    if scene.unique_uv {
        return Vec::new();
    }
    let mut group_of = vec![usize::MAX; scene.meshes.len()];
    for (gi, g) in groups.iter().enumerate() {
        for &m in &g.members {
            group_of[m] = gi;
        }
    }
    let mut sets: Vec<((u64, usize), Vec<usize>)> = Vec::new();
    let mut index: HashMap<(u64, usize), usize> = HashMap::new();
    for (mi, pm) in scene.meshes.iter().enumerate() {
        if pm.copy_signature == 0 || pm.triangles.is_empty() || crate::cards::is_card_mesh(pm) {
            continue;
        }
        let key = (pm.copy_signature, pm.triangles.len());
        let i = *index.entry(key).or_insert_with(|| {
            sets.push((key, Vec::new()));
            sets.len() - 1
        });
        sets[i].1.push(mi);
    }
    let mut out = Vec::new();
    for (_, members) in sets {
        if members.len() < 2 {
            continue;
        }
        let shared = members
            .iter()
            .filter(|&&m| groups.get(group_of[m]).is_some_and(|g| g.members.len() > 1))
            .count();
        let reason = if shared == members.len() {
            None
        } else if let Some(r) = members.iter().find_map(|&m| share_refusal(&scene.meshes[m])) {
            Some(r.to_string())
        } else if !members.iter().any(|&m| scene.meshes[m].from_copy_op) {
            Some("placed one by one; make them with part.copy() (or repeat, around, mirrored) to share".to_string())
        } else {
            Some("not all are copies; make each with part.copy()".to_string())
        };
        out.push(SharingEntry {
            parts: members.iter().take(6).map(|&m| scene.meshes[m].name.clone()).collect(),
            count: members.len(),
            shared,
            reason,
        });
    }
    out.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.parts.cmp(&b.parts)));
    out.truncate(40);
    out
}

// ---------------------------------------------------------------------------------------------
// The texel_density warning
// ---------------------------------------------------------------------------------------------

/// Everything slice 35 adds to a baked build's report: `atlas.sharing`, `atlas.target_ppm`, the
/// absolute `texel_density` warning, and the relative one judged among weight-1 parts only.
pub fn apply_large_set_checks(
    check: &mut CheckOutput,
    scene: &SceneMesh,
    layout: &crate::atlas::AtlasLayout,
    quality: BakeQuality,
) {
    for m in &layout.part_metrics {
        if let Some(pr) = check.parts.get_mut(m.mesh_idx) {
            if m.texel_density_ppm.is_finite() && !crate::cards::is_card_mesh(&scene.meshes[m.mesh_idx]) {
                pr.px_per_m = Some((m.texel_density_ppm * 10.0).round() / 10.0);
            }
        }
    }
    let sharing = sharing_report(scene, &layout.copy_groups);
    if let Some(a) = check.atlas.as_mut() {
        if !sharing.is_empty() {
            a.sharing = Some(sharing);
        }
    }
    if scene.meshes.iter().any(|m| m.texels.weight != 1.0) {
        rejudge_relative_density(check, scene, layout);
    }
    apply_texel_density_target(check, scene, layout, quality);
    apply_text_readability_check(check, scene, layout, quality);
}

/// Slice 39c, round 2: the fewest atlas pixels a text decal's capital needs to read.
pub const TEXT_MIN_CAP_PX: f64 = 10.0;

/// Slice 39c, round 2: `text_unreadable`, once per part, when a `part.text(...)` decal's capitals get
/// fewer than `TEXT_MIN_CAP_PX` atlas pixels (a 1 m sign at standard quality blurs its letters).
pub fn apply_text_readability_check(
    check: &mut CheckOutput,
    scene: &SceneMesh,
    layout: &crate::atlas::AtlasLayout,
    quality: BakeQuality,
) {
    if check.warnings.iter().any(|w| w.code == "text_unreadable") {
        return;
    }
    for m in &layout.part_metrics {
        let Some(pm) = scene.meshes.get(m.mesh_idx) else { continue };
        let ppm = m.texel_density_ppm;
        if !ppm.is_finite() || ppm <= 0.0 {
            continue;
        }
        let worst = pm
            .decals
            .iter()
            .filter_map(|d| crate::text::decal_cap_height_m(d).map(|c| (c, d)))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((cap_m, d)) = worst else { continue };
        let cap_px = cap_m * ppm;
        if cap_px >= TEXT_MIN_CAP_PX {
            continue;
        }
        let name = d.image.data.as_ref().map(|x| x.name.clone()).unwrap_or_else(|| "text".to_string());
        let q = match quality {
            BakeQuality::Final => "final",
            BakeQuality::Standard => "standard",
            BakeQuality::Draft => "draft",
        };
        let mut issue = ReportIssue::new(
            "text_unreadable",
            format!(
                "{name} on part '{}' has capitals {:.0} mm tall, {:.1} px in this {q} build's {} px atlas: under {TEXT_MIN_CAP_PX:.0} px letters blur. Make the letters geometry with part.emboss(mw.text(...), 0.002), or give them about {:.1}x the texels: a higher part.texels(weight=), or texture_size=2048 with quality=\"final\".",
                m.part_name,
                cap_m * 1000.0,
                cap_px,
                layout.atlas_size,
                TEXT_MIN_CAP_PX / cap_px
            ),
        );
        issue.part = Some(m.part_name.clone());
        issue.texel_density_ppm = Some((ppm * 10000.0).round() / 10000.0);
        check.warnings.push(issue);
    }
}

/// The relative `texel_density` warning (below half the median) compares parts at weight 1 only:
/// a part given another weight has the density its script asked for.
fn rejudge_relative_density(check: &mut CheckOutput, scene: &SceneMesh, layout: &crate::atlas::AtlasLayout) {
    check.warnings.retain(|w| !(w.code == "texel_density" && w.issue_class.is_none()));
    let unit = |mi: usize| scene.meshes.get(mi).is_some_and(|m| m.texels.weight == 1.0);
    let mut d: Vec<f64> = layout
        .part_metrics
        .iter()
        .filter(|m| unit(m.mesh_idx) && m.world_area_m2 > 1e-5 && m.texel_density_ppm.is_finite() && m.texel_density_ppm > 0.0)
        .map(|m| m.texel_density_ppm)
        .collect();
    if d.is_empty() {
        return;
    }
    d.sort_by(|a, b| a.total_cmp(b));
    let median = if d.len() % 2 == 1 { d[d.len() / 2] } else { 0.5 * (d[d.len() / 2 - 1] + d[d.len() / 2]) };
    for m in &layout.part_metrics {
        if unit(m.mesh_idx) && m.world_area_m2 > 1e-5 && m.texel_density_ppm < median * 0.5 {
            let mut issue = ReportIssue::new(
                "texel_density",
                format!(
                    "Part '{}' has texel density {:.1} px/m, below half the asset median ({:.1} px/m); it may look blurry.",
                    m.part_name, m.texel_density_ppm, median
                ),
            );
            issue.part = Some(m.part_name.clone());
            issue.texel_density_ppm = Some((m.texel_density_ppm * 10000.0).round() / 10000.0);
            check.warnings.push(issue);
        }
    }
}

/// Absolute density check (class `fixable`): weight-1 parts below the asset's `texel_density=`
/// (or below a collapse floor) at the size this build baked. Targets are for `final`; a draft or
/// standard build compares against the target scaled to its sheet.
pub fn apply_texel_density_target(
    check: &mut CheckOutput,
    scene: &SceneMesh,
    layout: &crate::atlas::AtlasLayout,
    quality: BakeQuality,
) {
    let size = layout.atlas_size;
    let final_size = match quality {
        BakeQuality::Final => size,
        _ => atlas_size_for(scene, BakeQuality::Final).max(size),
    };
    let scale = size as f64 / final_size as f64;
    let (target_final, explicit) = match scene.large.texel_density {
        Some(t) => (t, true),
        None => (DEFAULT_MIN_PPM_FINAL, false),
    };
    let target_here = target_final * scale;
    let ppm = layout.texel_density_ppm;
    if let Some(a) = check.atlas.as_mut() {
        if explicit {
            a.target_ppm = Some((target_here * 100.0).round() / 100.0);
        }
    }
    if ppm >= target_here {
        return;
    }
    // Largest parts by area (one entry per shared patch: copies cost their area once).
    let mut areas: Vec<(f64, String)> = Vec::new();
    let mut is_rep = vec![false; scene.meshes.len()];
    for g in &layout.copy_groups {
        is_rep[g.rep_mesh_idx] = true;
    }
    for m in &layout.part_metrics {
        if is_rep.get(m.mesh_idx).copied().unwrap_or(true) {
            let w = scene.meshes[m.mesh_idx].texels.density_factor();
            areas.push((m.world_area_m2 * w * w, m.part_name.clone()));
        }
    }
    areas.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let total: f64 = areas.iter().map(|a| a.0).sum::<f64>().max(1e-9);
    let top: Vec<String> = areas
        .iter()
        .take(5)
        .map(|(a, n)| format!("{n} ({a:.1} m², {:.0}%)", 100.0 * a / total))
        .collect();
    let what = if explicit {
        format!("the asset's texel_density={target_final:.0} px/m at final ({target_here:.1} px/m at this {size} px sheet)")
    } else {
        format!("{target_here:.1} px/m at this {size} px sheet, where a set's texture has collapsed")
    };
    let mut issue = ReportIssue::new(
        "texel_density",
        format!(
            "Texture is {ppm:.2} px/m on parts at weight 1, below {what}. The {} charts cover {total:.0} m² of surface; largest by area: {}. To fix: give faces nobody sees part.texels(weight=0) and the parts seen close weight=2 or more; make equal pieces with part.copy() so they share; build with --quality final; give big plain walls and ground a lower weight; or split the set into several assets (each gets its own sheet).",
            layout.charts.len(),
            top.join(", ")
        ),
    );
    issue.texel_density_ppm = Some((ppm * 10000.0).round() / 10000.0);
    issue.parts = Some(areas.iter().take(5).map(|a| a.1.clone()).collect());
    issue.issue_class = Some("fixable".to_string());
    check.warnings.push(issue);
}
