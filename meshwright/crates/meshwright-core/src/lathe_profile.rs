//! Slice 23b: lathe profiles whose height goes down again (a drum lid set below its rim, a bowl's
//! inner floor, a recessed cap, a bottle's punt).
//!
//! A profile may turn back down as long as it does not cross itself; `check_crossings` names the
//! two segments and the point where they meet. The mesh builder needs nothing new: its normals
//! come from the winding, so a segment going down at a smaller radius faces the axis (the inside
//! of a rim) and one going inward faces up (a recessed floor), and its UVs follow arc length.
//! `hollow_recessed` gives `wall=` for such profiles. Profiles whose height never goes down take
//! none of these paths, so every earlier lathe builds to the same bytes.

/// True when some point is lower than the one before it.
pub fn heights_decrease(profile: &[(f64, f64)]) -> bool {
    profile.windows(2).any(|w| w[1].1 + 1e-12 < w[0].1)
}

fn fmt_pt(p: (f64, f64)) -> String {
    let r4 = |v: f64| (v * 1e4).round() / 1e4;
    format!("({}, {})", r4(p.0), r4(p.1))
}

/// Where segments `a0-a1` and `b0-b1` meet, if they do (touching counts).
fn segment_meet(a0: (f64, f64), a1: (f64, f64), b0: (f64, f64), b1: (f64, f64)) -> Option<(f64, f64)> {
    const EPS: f64 = 1e-9;
    let d1 = (a1.0 - a0.0, a1.1 - a0.1);
    let d2 = (b1.0 - b0.0, b1.1 - b0.1);
    let cross = d1.0 * d2.1 - d1.1 * d2.0;
    let w = (b0.0 - a0.0, b0.1 - a0.1);
    let l1 = (d1.0 * d1.0 + d1.1 * d1.1).sqrt();
    let l2 = (d2.0 * d2.0 + d2.1 * d2.1).sqrt();
    if l1 <= EPS || l2 <= EPS {
        return None;
    }
    if cross.abs() <= 1e-12 * l1 * l2 {
        // Parallel: they meet only when collinear and overlapping.
        let off = (w.0 * d1.1 - w.1 * d1.0).abs() / l1;
        if off > EPS {
            return None;
        }
        let t0 = (w.0 * d1.0 + w.1 * d1.1) / (l1 * l1);
        let t1 = ((b1.0 - a0.0) * d1.0 + (b1.1 - a0.1) * d1.1) / (l1 * l1);
        let (lo, hi) = (t0.min(t1).max(0.0), t0.max(t1).min(1.0));
        if lo <= hi + EPS / l1 {
            let t = 0.5 * (lo + hi.max(lo));
            return Some((a0.0 + d1.0 * t, a0.1 + d1.1 * t));
        }
        return None;
    }
    let t = (w.0 * d2.1 - w.1 * d2.0) / cross;
    let u = (w.0 * d1.1 - w.1 * d1.0) / cross;
    let ta = EPS / l1;
    let tb = EPS / l2;
    if t >= -ta && t <= 1.0 + ta && u >= -tb && u <= 1.0 + tb {
        Some((a0.0 + d1.0 * t, a0.1 + d1.1 * t))
    } else {
        None
    }
}

/// The first crossing of a profile with itself: `(i, j, point)` for segments `i..i+1` and `j..j+1`.
pub fn first_crossing(profile: &[(f64, f64)]) -> Option<(usize, usize, (f64, f64))> {
    let n = profile.len();
    if n < 4 {
        return None;
    }
    let closed = {
        let (a, b) = (profile[0], profile[n - 1]);
        (a.0 - b.0).abs() <= 1e-12 && (a.1 - b.1).abs() <= 1e-12
    };
    for i in 0..n - 1 {
        for j in i + 2..n - 1 {
            if closed && i == 0 && j == n - 2 {
                continue;
            }
            if let Some(p) = segment_meet(profile[i], profile[i + 1], profile[j], profile[j + 1]) {
                // Two segments that only touch on the axis at a shared height pinch the solid
                // to a point there, which a lathe allows (as stacked cones do).
                if p.0.abs() <= 1e-9 {
                    continue;
                }
                return Some((i, j, p));
            }
        }
    }
    None
}

/// `Err` naming the crossing when `profile` crosses itself; `what` starts the message.
pub fn check_crossings(profile: &[(f64, f64)], what: &str) -> Result<(), String> {
    match first_crossing(profile) {
        None => Ok(()),
        Some((i, j, p)) => Err(format!(
            "{what}: the profile crosses itself: profile[{i}]-profile[{}] {} to {} meets profile[{j}]-profile[{}] {} to {} at {}; a profile may turn back down (a recessed lid, an inner floor) but must not cross its own line",
            i + 1,
            fmt_pt(profile[i]),
            fmt_pt(profile[i + 1]),
            j + 1,
            fmt_pt(profile[j]),
            fmt_pt(profile[j + 1]),
            fmt_pt(p)
        )),
    }
}

/// Offset an open polyline by `wall` to its left (into the solid when the profile runs up the
/// outside), mitred at each corner with a limit.
fn offset_left(pts: &[(f64, f64)], wall: f64) -> Vec<(f64, f64)> {
    let n = pts.len();
    let seg_n: Vec<(f64, f64)> = pts
        .windows(2)
        .map(|w| {
            let (dr, dh) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
            let len = dr.hypot(dh);
            if len > 1e-12 {
                (-dh / len, dr / len)
            } else {
                (0.0, 0.0)
            }
        })
        .collect();
    let normal_at = |k: usize, dir: i32| -> (f64, f64) {
        // nearest non-degenerate segment normal going back (dir < 0) or forward (dir > 0)
        let mut idx = k as i64;
        while idx >= 0 && (idx as usize) < seg_n.len() {
            let s = seg_n[idx as usize];
            if s.0 != 0.0 || s.1 != 0.0 {
                return s;
            }
            idx += dir as i64;
        }
        (0.0, 0.0)
    };
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let a = if i > 0 { normal_at(i - 1, -1) } else { (0.0, 0.0) };
        let b = if i + 1 < n { normal_at(i, 1) } else { (0.0, 0.0) };
        let (a, b) = match (a == (0.0, 0.0), b == (0.0, 0.0)) {
            (true, false) => (b, b),
            (false, true) => (a, a),
            _ => (a, b),
        };
        let m = (a.0 + b.0, a.1 + b.1);
        let ml = m.0.hypot(m.1);
        let (mx, my, scale) = if ml > 1e-9 {
            let m = (m.0 / ml, m.1 / ml);
            let cosv = (m.0 * a.0 + m.1 * a.1).max(0.35);
            (m.0, m.1, wall / cosv)
        } else {
            (a.0, a.1, wall)
        };
        out.push((pts[i].0 + mx * scale, pts[i].1 + my * scale));
    }
    out
}

/// `wall=` for a profile whose height goes down somewhere: the outside, the rim, and the inside
/// offset by `wall` and walked back, closed on the axis. Same openings as the monotone case: open
/// at the top when the last point is off the axis, open at the bottom when only the first is.
pub fn hollow_recessed(outer: &[(f64, f64)], wall: f64) -> Result<Vec<(f64, f64)>, String> {
    let (r_first, h_first) = outer[0];
    let (r_last, h_last) = *outer.last().unwrap();
    let top_open = r_last > 1e-9;
    let bottom_open = r_first > 1e-9 && !top_open;
    if !top_open && !bottom_open {
        return Err(
            "wall: cannot hollow a lathe when both profile ends are on the axis (radius 0); leave one end off the axis for the opening"
                .to_string(),
        );
    }
    let mut pts: Vec<(f64, f64)> = Vec::new();
    if top_open {
        if r_last <= wall + 1e-6 {
            return Err(format!("wall: thickness {wall} is too large for top opening radius {r_last}"));
        }
        // A solid bottom from the axis out, then the outside, offset as one line.
        let mut line: Vec<(f64, f64)> = Vec::new();
        if r_first > 1e-9 {
            line.push((0.0, h_first));
        }
        line.extend_from_slice(outer);
        let inner = offset_left(&line, wall);
        pts.extend_from_slice(&line);
        let mut back: Vec<(f64, f64)> = inner.into_iter().rev().collect();
        // The rim: straight across at the top, the inside ending on the axis. A rim that rolls
        // over and ends going down keeps the square cut its offset gives.
        let ends_down = outer.len() >= 2 && outer[outer.len() - 2].1 > h_last + 1e-9;
        if !ends_down {
            back[0] = ((r_last - wall).max(1e-5), h_last);
        }
        let last = back.len() - 1;
        back[last].0 = 0.0;
        for (k, p) in back.iter().enumerate() {
            if k != last && p.0 < 1e-5 {
                return Err(format!(
                    "wall: thickness {wall} is too large for this profile near {}; use a thinner wall= or draw the inside in the profile",
                    fmt_pt(*p)
                ));
            }
        }
        pts.extend(back);
    } else {
        if r_first <= wall + 1e-6 {
            return Err(format!("wall: thickness {wall} is too large for bottom opening radius {r_first}"));
        }
        let inner = offset_left(outer, wall);
        pts.extend_from_slice(outer);
        let mut back: Vec<(f64, f64)> = inner.into_iter().rev().collect();
        back[0].0 = 0.0;
        let last = back.len() - 1;
        back[last] = ((r_first - wall).max(1e-5), h_first);
        for (k, p) in back.iter().enumerate() {
            if k != 0 && p.0 < 1e-5 {
                return Err(format!(
                    "wall: thickness {wall} is too large for this profile near {}; use a thinner wall= or draw the inside in the profile",
                    fmt_pt(*p)
                ));
            }
        }
        pts.extend(back);
        pts.push((r_first, h_first));
    }
    check_crossings(&pts, "wall")
        .map_err(|e| format!("{e} (wall={wall} is too thick for this profile; use a thinner wall= or draw the inside in the profile)"))?;
    Ok(pts)
}
