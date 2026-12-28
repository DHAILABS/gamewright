//! Slice 23b: `scatter_short`, a scatter that placed clearly fewer copies than its `count=` or
//! `density=` asked for (class `fixable`).
//!
//! `scatter_empty` already covers nothing placed (a defect) and under half (advice). This warning
//! covers the rest of a clear shortfall: at least half placed but more than one copy in ten
//! missing (`SHORT_SHARE`), and at least `SHORT_MIN_MISSING` copies missing, so a single
//! copy short of a small count stays quiet. The message names the scatter, the numbers and the
//! reason that turned down the most points, in words that say what to change.

use crate::checks::ReportIssue;
use crate::scatter::ScatterRecord;

/// Warn when fewer than this share of the copies asked for were placed.
pub const SHORT_SHARE: f64 = 0.9;
/// ... and at least this many copies are missing.
pub const SHORT_MIN_MISSING: usize = 2;

/// Reasons points were turned down, largest first: (count, words, what to change).
fn reasons(rec: &ScatterRecord) -> Vec<(usize, &'static str, String)> {
    let r = &rec.rejected;
    let facing = match &rec.facing {
        Some(_) => "widen facing= or within=".to_string(),
        None => "widen slope=".to_string(),
    };
    let candidates: [(usize, &'static str, String); 10] = [
        (r.covered, "covered ground", "scatter where nothing of the terrain lies overhead".to_string()),
        (r.facing, "facing", facing),
        (r.height, "height", "widen height=".to_string()),
        (r.mask, "mask", "loosen mask=".to_string()),
        (r.cluster, "cluster", "give more or wider clusters=".to_string()),
        (r.avoid, "avoid", "move or shrink the avoid= parts".to_string()),
        (r.crowded, "crowding", "lower spacing= or scale=".to_string()),
        (r.off_path, "path length", "lengthen the path or lower scale=".to_string()),
        (r.ground, "ground depth", "lower sink=".to_string()),
        (r.edge, "the surface's edge", "keep copies off the edge with within= or a smaller tilt=".to_string()),
    ];
    let mut out: Vec<(usize, &'static str, String)> = candidates.into_iter().filter(|c| c.0 > 0).collect();
    out.sort_by(|a, b| b.0.cmp(&a.0));
    out
}

/// `scatter_short` for a scatter that placed `placed` copies, or `None`.
pub fn short_issue(rec: &ScatterRecord, placed: usize) -> Option<ReportIssue> {
    let wanted = rec.wanted?;
    if placed == 0 || placed * 2 < wanted || placed >= wanted {
        return None;
    }
    let missing = wanted - placed;
    if missing < SHORT_MIN_MISSING || (placed as f64) >= SHORT_SHARE * wanted as f64 {
        return None;
    }
    let asked = if rec.density.is_some() { "density=" } else { "count=" };
    let rs = reasons(rec);
    let msg = match rs.first() {
        Some((n, why, fix)) => {
            // Crowding is what finally stops a scatter: name it too when it is a large share.
            let crowd = rs
                .iter()
                .skip(1)
                .find(|r| r.1 == "crowding" && r.0 * 5 >= rec.tried)
                .map(|r| (format!(" and {} by crowding", r.0), format!(", {}", r.2)))
                .unwrap_or_default();
            format!(
                "Scatter '{}': {placed} of {wanted} copies placed on '{}'; of {} points tried, {n} were rejected by {why} (the largest reason){}. {}{}{} or lower {asked}.",
                rec.name,
                rec.on,
                rec.tried,
                crowd.0,
                fix[..1].to_uppercase(),
                &fix[1..],
                crowd.1
            )
        }
        None => format!(
            "Scatter '{}': {placed} of {wanted} copies placed on '{}'; the surface ran out of room. Lower {asked} or scale=, or scatter over more surface.",
            rec.name, rec.on
        ),
    };
    let mut issue = ReportIssue::new("scatter_short", msg);
    issue.node = Some(rec.name.clone());
    issue.part = Some(rec.name.clone());
    issue.issue_class = Some("fixable".to_string());
    Some(issue)
}
