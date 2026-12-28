//! Slice 9c: which way a loft section's width runs.
//!
//! The rule (one line in the guide): **w runs along the asset's left-right, unless the path runs
//! left-right; then it lies flat across the path.** `section(..., w_along="front")` names it.
//!
//! Before 9c the width axis was `up x tangent` everywhere. On a path that is near vertical and leans
//! sideways that points front-back (an 8 mm by 34 mm jaw upright came out wide from the front). Now a
//! loft that rises more than it runs takes the asset's left-right, projected across the path. Where
//! that equals the old axis (paths in the up/front plane, and all flatter lofts) the old axis is kept
//! exactly, so those lofts are unchanged to the byte.

use crate::math::Vec3;
use crate::rig::Section;

/// Below this length the wanted direction runs (nearly) along the path and cannot lie across it.
const ACROSS_MIN: f64 = 0.2;
const SAME_AXIS: f64 = 1.0 - 1e-9;

/// Whether the loft rises more than it runs (first section to last).
pub fn loft_is_steep(sections: &[Section]) -> bool {
    let (Some(a), Some(b)) = (sections.first(), sections.last()) else {
        return false;
    };
    let d = b.at.sub(a.at);
    d.y.abs() > (d.x * d.x + d.z * d.z).sqrt()
}

/// Settle section `i`'s width axis. `cand` is the old axis (`up x tangent`, kept continuous).
pub fn settle_u_axis(cand: Vec3, tangent: Vec3, sec: &Section, steep: bool, i: usize) -> Result<Vec3, String> {
    let (want, named) = match sec.w_along {
        Some(dir) => (dir, true),
        None if steep => (Vec3::new(1.0, 0.0, 0.0), false),
        None => return Ok(cand),
    };
    let proj = want.sub(tangent.scale(want.dot(tangent)));
    let len = proj.length();
    if len < ACROSS_MIN {
        if named {
            return Err(format!(
                "sections[{i}]: w_along runs along the loft's path there, so the width cannot lie across it; name another direction (\"left\", \"front\" or \"up\")"
            ));
        }
        return Ok(cand);
    }
    let mut u = proj.scale(1.0 / len);
    if !named && u.dot(cand) < 0.0 {
        u = u.scale(-1.0);
    }
    if u.dot(cand) >= SAME_AXIS {
        return Ok(cand);
    }
    Ok(u)
}
