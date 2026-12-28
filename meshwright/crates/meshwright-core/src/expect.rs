//! Slice 9b: script expectations (`expect_contact`, `expect_gap`, `expect_within`),
//! named allowances (`allow`, `allow_overlap`), five new geometry/physics checks
//! (`inside_out`, `repeated_geometry`, `coplanar_overlap`, `joint_far`, `tips_over`),
//! warning classification (`defect` vs `advice`), and top-level `clean` finalization.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::checks::{CheckOutput, ReportIssue, CONTACT_TOLERANCE_M};
use crate::fit::{collect_group_triangles, collect_part_triangles, triangles_aabb};
use crate::math::{round4, triangle_triangle_dist_sq, Aabb, Vec3};
use crate::scene::{Asset, Group, JointKind, Part, PartMesh, SceneMesh, Triangle};

/// Axis selector for `expect_gap`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GapAxis {
    X,
    Y,
    Z,
}

impl GapAxis {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "x" | "left" | "right" => Ok(Self::X),
            "y" | "up" | "down" | "top" | "bottom" => Ok(Self::Y),
            "z" | "front" | "back" => Ok(Self::Z),
            _ => Err(format!(
                "axis: invalid axis {raw:?}; expected 'x', 'y', 'z' (or 'left'/'right'/'up'/'down'/'front'/'back')"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::X => "x",
            Self::Y => "y",
            Self::Z => "z",
        }
    }
}

/// Reference to a part or group target in an expectation, capturing both its name (for lookup
/// inside the final `SceneMesh`) and a snapshot of its triangles/bounds (for unnamed shapes).
#[derive(Debug, Clone)]
pub struct ExpectRef {
    pub label: String,
    pub explicit_name: Option<String>,
    pub fallback_tris: Vec<Triangle>,
    pub fallback_bounds: Aabb,
}

impl PartialEq for ExpectRef {
    fn eq(&self, other: &Self) -> bool {
        self.label == other.label && self.explicit_name == other.explicit_name
    }
}

impl ExpectRef {
    pub fn from_part(part: &Part) -> Self {
        let (tris, bounds, _) = collect_part_triangles(part);
        let explicit_name = part.name.clone();
        let label = explicit_name
            .clone()
            .unwrap_or_else(|| part.kind.prefix().to_string());
        Self {
            label,
            explicit_name,
            fallback_tris: tris,
            fallback_bounds: bounds,
        }
    }

    pub fn from_group(group: &Group) -> Self {
        let (tris, bounds, _) = collect_group_triangles(group);
        Self {
            label: group.name.clone(),
            explicit_name: Some(group.name.clone()),
            fallback_tris: tris,
            fallback_bounds: bounds,
        }
    }

    pub fn from_name(name: String) -> Self {
        Self {
            label: name.clone(),
            explicit_name: Some(name),
            fallback_tris: Vec::new(),
            fallback_bounds: Aabb {
                min: Vec3::ZERO,
                max: Vec3::ZERO,
            },
        }
    }

    fn resolve_in_scene(&self, scene: &SceneMesh) -> (Vec<Triangle>, Aabb) {
        if let Some(ref name) = self.explicit_name {
            let mut matched: Vec<Triangle> = Vec::new();
            for pm in &scene.meshes {
                if pm.name == *name || pm.path.split('/').any(|seg| seg == name) {
                    matched.extend_from_slice(&pm.triangles);
                }
            }
            if !matched.is_empty() {
                let b = triangles_aabb(&matched);
                return (matched, b);
            }
        }
        if !self.fallback_tris.is_empty() {
            return (self.fallback_tris.clone(), self.fallback_bounds);
        }
        (Vec::new(), self.fallback_bounds)
    }
}

/// Script-declared expectation checked at build time.
#[derive(Debug, Clone, PartialEq)]
pub enum ExpectationSpec {
    Contact {
        a: ExpectRef,
        b: ExpectRef,
        max_gap_m: f64,
    },
    Gap {
        a: ExpectRef,
        b: ExpectRef,
        axis: Option<GapAxis>,
        min_gap_m: f64,
        max_gap_m: Option<f64>,
    },
    Within {
        inner: ExpectRef,
        outer: ExpectRef,
        margin_m: f64,
    },
}

/// Named check exemption declared in the script with a critic-visible reason.
#[derive(Debug, Clone, PartialEq)]
pub struct AllowanceSpec {
    pub check: String,
    pub parts: Vec<String>,
    pub reason: String,
}

impl AllowanceSpec {
    pub fn new(check: &str, parts: Vec<String>, reason: &str) -> Result<Self, String> {
        let chk = check.trim().to_ascii_lowercase();
        if chk.is_empty() {
            return Err("allow: check name must not be empty".to_string());
        }
        let r = reason.trim();
        if r.is_empty() {
            return Err("allow: reason must be a non-empty string explaining why this exemption is intended".to_string());
        }
        Ok(Self {
            check: chk,
            parts,
            reason: r.to_string(),
        })
    }

    pub fn matches_code(&self, code: &str) -> bool {
        if self.check == code {
            return true;
        }
        match self.check.as_str() {
            "floating" => matches!(
                code,
                "floating_parts" | "floating_when_moved" | "floating_pieces" | "scatter_floating"
            ),
            "overlap" | "interpenetration" => {
                matches!(code, "coplanar_overlap" | "cloth_through" | "scatter_overlap")
            }
            _ => false,
        }
    }

    fn matches_issue(&self, issue: &ReportIssue) -> bool {
        if !self.matches_code(&issue.code) {
            return false;
        }
        if self.parts.is_empty() {
            return true;
        }
        // Slice 39c: a warning about the whole asset (`tips_over`, `not_grounded`) names no part, so
        // any allowance for its check covers it, whatever parts the allowance lists.
        if matches!(issue.code.as_str(), "tips_over" | "not_grounded" | "painted_value" | "outline_budget" | "texture_budget")
            && issue.part.is_none()
            && issue.node.is_none()
            && issue.clip.is_none()
            && issue.parts.as_ref().is_none_or(|p| p.is_empty())
            && issue.clusters.as_ref().is_none_or(|c| c.is_empty())
        {
            return true;
        }
        if let Some(ref p) = issue.part {
            if self.parts.iter().any(|ap| ap == p) {
                return true;
            }
        }
        if let Some(ref node) = issue.node {
            if self.parts.iter().any(|ap| ap == node) {
                return true;
            }
        }
        // Slice 9c: `mw.clip(..., loose=True)` allows a check for one clip as `clip:<name>`.
        if let Some(ref c) = issue.clip {
            if self.parts.iter().any(|ap| ap.strip_prefix("clip:") == Some(c.as_str())) {
                return true;
            }
        }
        if let Some(ref ps) = issue.parts {
            // Pairwise overlap/duplicate issues list the pair in `issue.parts`; match if every
            // part mentioned in the issue is covered OR the allowed pair matches the issue pair.
            if ps.iter().all(|p| self.parts.iter().any(|ap| ap == p)) {
                return true;
            }
            if ps.iter().any(|p| self.parts.iter().any(|ap| ap == p))
                && self.parts.len() == 1
                && issue.code != "coplanar_overlap"
            {
                return true;
            }
        }
        if let Some(ref clusters) = issue.clusters {
            // For floating_parts: if all but one cluster consists purely of allowed parts, suppress!
            let non_allowed_clusters = clusters
                .iter()
                .filter(|cl| !cl.parts.iter().all(|p| self.parts.iter().any(|ap| ap == p)))
                .count();
            if non_allowed_clusters <= 1 {
                return true;
            }
        }
        false
    }
}

/// Serialized result of one script expectation in `report["expectations"]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExpectationReport {
    pub kind: String,
    pub a: String,
    pub b: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub axis: Option<String>,
    pub passed: bool,
    pub measured_m: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_m: Option<f64>,
    pub message: String,
}

/// Serialized allowance record in `report["allowances"]` so critics can review every exemption.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AllowanceReport {
    pub check: String,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub parts: Vec<String>,
    pub reason: String,
    pub used: bool,
}

// =========================================================================
// Warning classification: `defect` (blocks library) vs `advice` (never blocks)
// =========================================================================

/// Classify a warning code into `"defect"` (structural/physical asset bug that blocks
/// `add_to_library` unless explicitly allowed with a reason) or `"advice"` (UV/texture/style
/// guidance that never blocks the library and is recorded on the entry).
pub fn warning_class(code: &str) -> &'static str {
    match code {
        // Physical, structural, or broken-asset defects:
        "not_grounded"
        | "sunk_too_deep"
        | "floating_parts"
        | "floating_pieces"
        | "floating_when_moved"
        | "hinge_off_part"
        | "joint_far"
        | "socket_outside"
        | "inside_out"
        | "repeated_geometry"
        | "coplanar_overlap"
        | "tips_over"
        | "sweep_pinch"
        | "clip_below_ground"
        | "clip_foot_slide"
        | "cloth_through"
        | "cloth_floating"
        | "rope_floating"
        | "settle_incomplete"
        | "collision_missing"
        | "lightmap_uv_overlap"
        | "glow_unlit"
        | "glass_thin"
        | "transparent_inside"
        | "decal_off_surface"
        | "bake_miss"
        | "garment_pokes_through"
        | "rigid_part_bends"
        | "stiff_part_stretches"
        | "attachment_slips"
        | "tile_seam" => "defect",
        // Advice warnings (UV stretch, atlas seams, texel density, style/polish guidance):
        _ => "advice",
    }
}

// =========================================================================
// Geometry helpers for expectations
// =========================================================================

fn exact_triangles_distance(a: &[Triangle], _a_bounds: Aabb, b: &[Triangle], b_bounds: Aabb) -> f64 {
    if a.is_empty() || b.is_empty() {
        return f64::INFINITY;
    }
    let a_boxes: Vec<Aabb> = a.iter().map(|t| Aabb::from_points(&t.v)).collect();
    let b_boxes: Vec<Aabb> = b.iter().map(|t| Aabb::from_points(&t.v)).collect();
    let mut best_sq = f64::INFINITY;
    for (ta, ba) in a.iter().zip(a_boxes.iter()) {
        if ba.distance_sq_to(b_bounds) >= best_sq {
            continue;
        }
        for (tb, bb) in b.iter().zip(b_boxes.iter()) {
            if ba.distance_sq_to(*bb) >= best_sq {
                continue;
            }
            let d2 = triangle_triangle_dist_sq(ta.v, tb.v);
            if d2 < best_sq {
                best_sq = d2;
                if best_sq <= 1e-14 {
                    return 0.0;
                }
            }
        }
    }
    best_sq.sqrt()
}

/// Measure directional clearance along `axis` between `a` and `b`.
/// Handles both separated side-by-side shapes AND a part inside a surrounding frame (such as a
/// door inside a 4-rail frame where `b`'s outer AABB wraps around `a`).
fn measure_axis_gap(
    a_tris: &[Triangle],
    a_bounds: Aabb,
    b_tris: &[Triangle],
    b_bounds: Aabb,
    axis: GapAxis,
) -> f64 {
    let (a_lo, a_hi) = match axis {
        GapAxis::X => (a_bounds.min.x, a_bounds.max.x),
        GapAxis::Y => (a_bounds.min.y, a_bounds.max.y),
        GapAxis::Z => (a_bounds.min.z, a_bounds.max.z),
    };
    let overlaps_other = |tb: Aabb| -> bool {
        let eps = 1e-5;
        match axis {
            GapAxis::X => {
                tb.max.y > a_bounds.min.y + eps
                    && tb.min.y < a_bounds.max.y - eps
                    && tb.max.z > a_bounds.min.z + eps
                    && tb.min.z < a_bounds.max.z - eps
            }
            GapAxis::Y => {
                tb.max.x > a_bounds.min.x + eps
                    && tb.min.x < a_bounds.max.x - eps
                    && tb.max.z > a_bounds.min.z + eps
                    && tb.min.z < a_bounds.max.z - eps
            }
            GapAxis::Z => {
                tb.max.x > a_bounds.min.x + eps
                    && tb.min.x < a_bounds.max.x - eps
                    && tb.max.y > a_bounds.min.y + eps
                    && tb.min.y < a_bounds.max.y - eps
            }
        }
    };

    // Find closest b-triangle interval along `axis` on either side of `a` (that actually overlaps
    // `a` in the other two axes).
    let mut best_gap = f64::INFINITY;
    let mut any_overlap = false;
    let mut max_penetration = 0.0_f64;

    for t in b_tris {
        let tb = Aabb::from_points(&t.v);
        if !overlaps_other(tb) {
            continue;
        }
        let (b_lo, b_hi) = match axis {
            GapAxis::X => (tb.min.x, tb.max.x),
            GapAxis::Y => (tb.min.y, tb.max.y),
            GapAxis::Z => (tb.min.z, tb.max.z),
        };
        if b_hi <= a_lo + 1e-7 {
            let g = (a_lo - b_hi).max(0.0);
            best_gap = best_gap.min(g);
        } else if b_lo >= a_hi - 1e-7 {
            let g = (b_lo - a_hi).max(0.0);
            best_gap = best_gap.min(g);
        } else {
            // Check true 3D triangle intersection vs merely overlapping slab (e.g. a rail above/below)
            let d3 = exact_triangles_distance(a_tris, a_bounds, &[*t], tb);
            if d3 <= 1e-6 {
                any_overlap = true;
                let pen = (a_hi.min(b_hi) - a_lo.max(b_lo)).max(0.0);
                max_penetration = max_penetration.max(pen);
            }
        }
    }

    if any_overlap {
        return -max_penetration;
    }
    if best_gap.is_finite() {
        return best_gap;
    }
    // Fallback to outer AABB interval gap along `axis`
    let (b_lo, b_hi) = match axis {
        GapAxis::X => (b_bounds.min.x, b_bounds.max.x),
        GapAxis::Y => (b_bounds.min.y, b_bounds.max.y),
        GapAxis::Z => (b_bounds.min.z, b_bounds.max.z),
    };
    if b_hi <= a_lo {
        a_lo - b_hi
    } else if b_lo >= a_hi {
        b_lo - a_hi
    } else {
        exact_triangles_distance(a_tris, a_bounds, b_tris, b_bounds)
    }
}

/// Evaluate all script expectations on `scene`, returning `(reports, error_issues)`.
pub fn evaluate_expectations(
    specs: &[ExpectationSpec],
    scene: &SceneMesh,
) -> (Vec<ExpectationReport>, Vec<ReportIssue>) {
    let mut reports = Vec::with_capacity(specs.len());
    let mut errors = Vec::new();

    for spec in specs {
        match spec {
            ExpectationSpec::Contact { a, b, max_gap_m } => {
                let (at, ab) = a.resolve_in_scene(scene);
                let (bt, bb) = b.resolve_in_scene(scene);
                let dist = exact_triangles_distance(&at, ab, &bt, bb);
                let dist_r = round4(dist);
                let passed = dist <= *max_gap_m + 1e-6;
                let msg = if passed {
                    format!(
                        "expect_contact({}, {}): passed (measured {:.4} m <= {:.4} m).",
                        a.label, b.label, dist, max_gap_m
                    )
                } else {
                    format!(
                        "expect_contact({}, {}): failed — measured distance {:.4} m exceeds max {:.4} m.",
                        a.label, b.label, dist, max_gap_m
                    )
                };
                if !passed {
                    let mut err = ReportIssue::new("expectation_failed", msg.clone());
                    err.parts = Some(vec![a.label.clone(), b.label.clone()]);
                    err.distance_m = Some(dist_r);
                    errors.push(err);
                }
                reports.push(ExpectationReport {
                    kind: "contact".to_string(),
                    a: a.label.clone(),
                    b: b.label.clone(),
                    axis: None,
                    passed,
                    measured_m: dist_r,
                    min_m: None,
                    max_m: Some(round4(*max_gap_m)),
                    message: msg,
                });
            }
            ExpectationSpec::Gap {
                a,
                b,
                axis,
                min_gap_m,
                max_gap_m,
            } => {
                let (at, ab) = a.resolve_in_scene(scene);
                let (bt, bb) = b.resolve_in_scene(scene);
                let measured = match axis {
                    Some(ax) => measure_axis_gap(&at, ab, &bt, bb, *ax),
                    None => exact_triangles_distance(&at, ab, &bt, bb),
                };
                let meas_r = round4(measured);
                let ok_min = measured >= *min_gap_m - 1e-6;
                let ok_max = max_gap_m.is_none_or(|mx| measured <= mx + 1e-6);
                let passed = ok_min && ok_max;
                let axis_desc = axis
                    .map(|ax| format!(" along {}", ax.as_str()))
                    .unwrap_or_default();
                let range_desc = match max_gap_m {
                    Some(mx) => format!("[{:.4}, {:.4}] m", min_gap_m, mx),
                    None => format!(">= {:.4} m", min_gap_m),
                };
                let msg = if passed {
                    format!(
                        "expect_gap({}, {}{}): passed (measured {:.4} m in {}).",
                        a.label, b.label, axis_desc, measured, range_desc
                    )
                } else {
                    format!(
                        "expect_gap({}, {}{}): failed — measured gap {:.4} m outside {}.",
                        a.label, b.label, axis_desc, measured, range_desc
                    )
                };
                if !passed {
                    let mut err = ReportIssue::new("expectation_failed", msg.clone());
                    err.parts = Some(vec![a.label.clone(), b.label.clone()]);
                    err.distance_m = Some(meas_r);
                    errors.push(err);
                }
                reports.push(ExpectationReport {
                    kind: "gap".to_string(),
                    a: a.label.clone(),
                    b: b.label.clone(),
                    axis: axis.map(|ax| ax.as_str().to_string()),
                    passed,
                    measured_m: meas_r,
                    min_m: Some(round4(*min_gap_m)),
                    max_m: max_gap_m.map(round4),
                    message: msg,
                });
            }
            ExpectationSpec::Within {
                inner,
                outer,
                margin_m,
            } => {
                let (_, ib) = inner.resolve_in_scene(scene);
                let (_, ob) = outer.resolve_in_scene(scene);
                let m_x0 = ib.min.x - ob.min.x;
                let m_x1 = ob.max.x - ib.max.x;
                let m_y0 = ib.min.y - ob.min.y;
                let m_y1 = ob.max.y - ib.max.y;
                let m_z0 = ib.min.z - ob.min.z;
                let m_z1 = ob.max.z - ib.max.z;
                let min_margin = m_x0.min(m_x1).min(m_y0).min(m_y1).min(m_z0).min(m_z1);
                let meas_r = round4(min_margin);
                let passed = min_margin >= *margin_m - 1e-6;
                let msg = if passed {
                    format!(
                        "expect_within({}, {}): passed (measured clearance {:.4} m >= {:.4} m).",
                        inner.label, outer.label, min_margin, margin_m
                    )
                } else {
                    format!(
                        "expect_within({}, {}): failed — measured clearance {:.4} m is below required margin {:.4} m.",
                        inner.label, outer.label, min_margin, margin_m
                    )
                };
                if !passed {
                    let mut err = ReportIssue::new("expectation_failed", msg.clone());
                    err.parts = Some(vec![inner.label.clone(), outer.label.clone()]);
                    err.distance_m = Some(meas_r);
                    errors.push(err);
                }
                reports.push(ExpectationReport {
                    kind: "within".to_string(),
                    a: inner.label.clone(),
                    b: outer.label.clone(),
                    axis: None,
                    passed,
                    measured_m: meas_r,
                    min_m: Some(round4(*margin_m)),
                    max_m: None,
                    message: msg,
                });
            }
        }
    }

    (reports, errors)
}

// =========================================================================
// Five new Slice 9b checks
// =========================================================================

#[inline]
fn q3_mm(p: Vec3) -> (i64, i64, i64) {
    (
        (p.x * 1e4).round() as i64,
        (p.y * 1e4).round() as i64,
        (p.z * 1e4).round() as i64,
    )
}

#[inline]
fn q3_fine(p: Vec3) -> (i64, i64, i64) {
    (
        (p.x * 1e5).round() as i64,
        (p.y * 1e5).round() as i64,
        (p.z * 1e5).round() as i64,
    )
}

/// 1. `inside_out`: detect parts with inverted winding (negative signed volume on closed
/// components, or flipped triangles creating conflicting half-edge orientation).
fn check_inside_out(scene: &SceneMesh) -> Vec<ReportIssue> {
    let mut warnings = Vec::new();
    for pm in &scene.meshes {
        if pm.triangles.len() < 4 {
            continue;
        }
        // Build edge-adjacency to split merged parts into connected components
        type UEdge = ((i64, i64, i64), (i64, i64, i64));
        let mut undir_edges: HashMap<UEdge, Vec<usize>> = HashMap::with_capacity(pm.triangles.len() * 2);
        let mut dir_edges: HashMap<UEdge, usize> = HashMap::with_capacity(pm.triangles.len() * 3);

        for (ti, tri) in pm.triangles.iter().enumerate() {
            let qs = [q3_fine(tri.v[0]), q3_fine(tri.v[1]), q3_fine(tri.v[2])];
            for e in 0..3 {
                let a = qs[e];
                let b = qs[(e + 1) % 3];
                if a == b {
                    continue;
                }
                *dir_edges.entry((a, b)).or_insert(0) += 1;
                let uk = if a < b { (a, b) } else { (b, a) };
                undir_edges.entry(uk).or_default().push(ti);
            }
        }

        let mut adj: Vec<Vec<usize>> = vec![Vec::new(); pm.triangles.len()];
        for list in undir_edges.values() {
            if list.len() == 2 {
                adj[list[0]].push(list[1]);
                adj[list[1]].push(list[0]);
            }
        }

        let mut visited = vec![false; pm.triangles.len()];
        let mut bad_reason: Option<&'static str> = None;

        for start in 0..pm.triangles.len() {
            if visited[start] {
                continue;
            }
            visited[start] = true;
            let mut stack = vec![start];
            let mut comp = Vec::new();
            while let Some(u) = stack.pop() {
                comp.push(u);
                for &v in &adj[u] {
                    if !visited[v] {
                        visited[v] = true;
                        stack.push(v);
                    }
                }
            }
            if comp.len() < 4 {
                continue;
            }

            // Check if component is closed and compute signed volume about component centroid
            let mut c_sum = Vec3::ZERO;
            let mut c_cnt = 0usize;
            let mut total_e = 0usize;
            let mut open_e = 0usize;
            let mut flipped_e = 0usize;
            let mut comp_dir: HashMap<UEdge, usize> = HashMap::with_capacity(comp.len() * 3);
            for &ti in &comp {
                let tri = &pm.triangles[ti];
                for &v in &tri.v {
                    c_sum = c_sum.add(v);
                    c_cnt += 1;
                }
                let qs = [q3_fine(tri.v[0]), q3_fine(tri.v[1]), q3_fine(tri.v[2])];
                for e in 0..3 {
                    let a = qs[e];
                    let b = qs[(e + 1) % 3];
                    if a != b {
                        *comp_dir.entry((a, b)).or_insert(0) += 1;
                    }
                }
            }
            for (&(a, b), &cnt) in &comp_dir {
                total_e += cnt;
                let rev = comp_dir.get(&(b, a)).copied().unwrap_or(0);
                if cnt > 1 && rev == 0 {
                    flipped_e += 1;
                } else if cnt != rev {
                    open_e += cnt.abs_diff(rev);
                }
            }
            if flipped_e > 0 {
                bad_reason = Some("faces with conflicting/flipped winding across shared edges");
                break;
            }
            let mut is_closed = total_e > 0 && (open_e as f64) <= 0.05 * (total_e as f64);
            if is_closed && open_e > 0 {
                // A finely cut open sheet (a disc of skin, a cap) has few open edges but no
                // volume: its face areas do not cancel, as a closed shell's do.
                let (mut net, mut area) = (Vec3::ZERO, 0.0_f64);
                for &ti in &comp {
                    let t = &pm.triangles[ti];
                    let a = t.v[1].sub(t.v[0]).cross(t.v[2].sub(t.v[0]));
                    net = net.add(a);
                    area += a.length();
                }
                is_closed = net.length() <= 0.3 * area;
            }
            if is_closed {
                let ref_p = c_sum.scale(1.0 / c_cnt.max(1) as f64);
                let mut signed_vol6 = 0.0_f64;
                for &ti in &comp {
                    let tri = &pm.triangles[ti];
                    let v0 = tri.v[0].sub(ref_p);
                    let v1 = tri.v[1].sub(ref_p);
                    let v2 = tri.v[2].sub(ref_p);
                    signed_vol6 += v0.dot(v1.cross(v2));
                }
                if signed_vol6 < -1e-8 {
                    bad_reason = Some("inverted face winding (negative signed volume, back faces seen from outside)");
                    break;
                }
            }
        }

        if let Some(reason) = bad_reason {
            let mut issue = ReportIssue::new(
                "inside_out",
                format!(
                    "Part '{}' has {}. Reverse polygon winding or check mirror transforms.",
                    pm.name, reason
                ),
            );
            issue.part = Some(pm.name.clone());
            warnings.push(issue);
        }
    }
    warnings
}

/// 2. `repeated_geometry`: two distinct parts sitting in the exact same place with matching geometry.
fn check_repeated_geometry(scene: &SceneMesh) -> Vec<ReportIssue> {
    let mut warnings = Vec::new();
    let n = scene.meshes.len();
    if n < 2 {
        return warnings;
    }
    let aabb_close = |a: Aabb, b: Aabb| -> bool {
        let tol = 0.002;
        (a.min.x - b.min.x).abs() <= tol
            && (a.min.y - b.min.y).abs() <= tol
            && (a.min.z - b.min.z).abs() <= tol
            && (a.max.x - b.max.x).abs() <= tol
            && (a.max.y - b.max.y).abs() <= tol
            && (a.max.z - b.max.z).abs() <= tol
    };

    for i in 0..n {
        let mi = &scene.meshes[i];
        if mi.triangles.len() < 4 || mi.cover_shell_meta.is_some() {
            continue;
        }
        for j in (i + 1)..n {
            let mj = &scene.meshes[j];
            if mj.triangles.len() != mi.triangles.len() || mj.cover_shell_meta.is_some() {
                continue;
            }
            if !aabb_close(mi.bounds, mj.bounds) {
                continue;
            }
            // Compare sorted quantized triangle centroids (within 2 mm)
            let mut ci: Vec<(i64, i64, i64)> = mi
                .triangles
                .iter()
                .map(|t| {
                    let c = t.v[0].add(t.v[1]).add(t.v[2]).scale(1.0 / 3.0);
                    (
                        (c.x * 500.0).round() as i64,
                        (c.y * 500.0).round() as i64,
                        (c.z * 500.0).round() as i64,
                    )
                })
                .collect();
            let mut cj: Vec<(i64, i64, i64)> = mj
                .triangles
                .iter()
                .map(|t| {
                    let c = t.v[0].add(t.v[1]).add(t.v[2]).scale(1.0 / 3.0);
                    (
                        (c.x * 500.0).round() as i64,
                        (c.y * 500.0).round() as i64,
                        (c.z * 500.0).round() as i64,
                    )
                })
                .collect();
            ci.sort_unstable();
            cj.sort_unstable();
            let matches = ci.iter().zip(cj.iter()).filter(|(a, b)| a == b).count();
            if matches * 10 >= ci.len() * 9 {
                let mut issue = ReportIssue::new(
                    "repeated_geometry",
                    format!(
                        "Parts '{}' and '{}' have identical geometry in the same place. Remove the duplicate part or move one of them.",
                        mi.name, mj.name
                    ),
                );
                issue.parts = Some(vec![mi.name.clone(), mj.name.clone()]);
                warnings.push(issue);
            }
        }
    }
    warnings
}

/// Exact 2D convex-polygon intersection of two coplanar triangles projected onto their shared plane.
/// Returns `(area, u_min, u_max, v_min, v_max, world_centroid)`.
fn coplanar_tri_overlap_stats(
    a: [Vec3; 3],
    b: [Vec3; 3],
    normal: Vec3,
) -> (f64, f64, f64, f64, f64, Vec3) {
    let up = if normal.y.abs() < 0.9 {
        Vec3::new(0.0, 1.0, 0.0)
    } else {
        Vec3::new(1.0, 0.0, 0.0)
    };
    let u = up.cross(normal).normalize();
    let v = normal.cross(u).normalize();
    let proj = |p: Vec3| -> [f64; 2] { [p.dot(u), p.dot(v)] };
    let mut poly: Vec<[f64; 2]> = a.iter().map(|&p| proj(p)).collect();
    let mut clip: [[f64; 2]; 3] = [proj(b[0]), proj(b[1]), proj(b[2])];

    let area2 = (clip[1][0] - clip[0][0]) * (clip[2][1] - clip[0][1])
        - (clip[1][1] - clip[0][1]) * (clip[2][0] - clip[0][0]);
    if area2.abs() < 1e-12 {
        return (0.0, 0.0, 0.0, 0.0, 0.0, Vec3::ZERO);
    }
    if area2 < 0.0 {
        clip.swap(1, 2);
    }

    for e in 0..3 {
        if poly.is_empty() {
            return (0.0, 0.0, 0.0, 0.0, 0.0, Vec3::ZERO);
        }
        let c0 = clip[e];
        let c1 = clip[(e + 1) % 3];
        let ex = c1[0] - c0[0];
        let ey = c1[1] - c0[1];
        let side = |p: [f64; 2]| -> f64 { ex * (p[1] - c0[1]) - ey * (p[0] - c0[0]) };

        let mut next: Vec<[f64; 2]> = Vec::with_capacity(poly.len() + 1);
        for i in 0..poly.len() {
            let p0 = poly[i];
            let p1 = poly[(i + 1) % poly.len()];
            let d0 = side(p0);
            let d1 = side(p1);
            let in0 = d0 >= -1e-10;
            let in1 = d1 >= -1e-10;
            if in0 && in1 {
                next.push(p1);
            } else if in0 && !in1 {
                let t = d0 / (d0 - d1);
                next.push([p0[0] + (p1[0] - p0[0]) * t, p0[1] + (p1[1] - p0[1]) * t]);
            } else if !in0 && in1 {
                let t = d0 / (d0 - d1);
                next.push([p0[0] + (p1[0] - p0[0]) * t, p0[1] + (p1[1] - p0[1]) * t]);
                next.push(p1);
            }
        }
        poly = next;
    }

    if poly.len() < 3 {
        return (0.0, 0.0, 0.0, 0.0, 0.0, Vec3::ZERO);
    }
    let mut sum = 0.0_f64;
    let mut u_min = f64::INFINITY;
    let mut u_max = f64::NEG_INFINITY;
    let mut v_min = f64::INFINITY;
    let mut v_max = f64::NEG_INFINITY;
    let mut cu = 0.0_f64;
    let mut cv = 0.0_f64;
    for i in 0..poly.len() {
        let p0 = poly[i];
        let p1 = poly[(i + 1) % poly.len()];
        sum += p0[0] * p1[1] - p1[0] * p0[1];
        u_min = u_min.min(p0[0]);
        u_max = u_max.max(p0[0]);
        v_min = v_min.min(p0[1]);
        v_max = v_max.max(p0[1]);
        cu += p0[0];
        cv += p0[1];
    }
    let area = 0.5 * sum.abs();
    let inv_n = 1.0 / (poly.len() as f64);
    let d_plane = normal.dot(a[0]);
    let world_c = u
        .scale(cu * inv_n)
        .add(v.scale(cv * inv_n))
        .add(normal.scale(d_plane));
    (area, u_min, u_max, v_min, v_max, world_c)
}

/// True when a point on a face is either immediately buried against an opposite-facing surface
/// of another part (within 15 mm along `+normal`, e.g. resting on a stump or inside a 12 mm
/// mortar joint), or completely enclosed in a covered cavity (all 5 front-cone rays hit other
/// parts). Such hidden faces cannot visibly Z-fight in normal views.
fn is_face_point_occluded_by_other(
    scene: &SceneMesh,
    skip_i: usize,
    skip_j: usize,
    pt: Vec3,
    normal: Vec3,
) -> bool {
    let ray_hits_other = |origin: Vec3, dir: Vec3, max_t: f64, require_opposing: bool| -> bool {
        for (k, mk) in scene.meshes.iter().enumerate() {
            if k == skip_i || k == skip_j || mk.cover_shell_meta.is_some() {
                continue;
            }
            // Fast ray-AABB reject
            let mut tmin = -0.002_f64;
            let mut tmax = max_t;
            let o = [origin.x, origin.y, origin.z];
            let d = [dir.x, dir.y, dir.z];
            let bmin = [mk.bounds.min.x - 0.002, mk.bounds.min.y - 0.002, mk.bounds.min.z - 0.002];
            let bmax = [mk.bounds.max.x + 0.002, mk.bounds.max.y + 0.002, mk.bounds.max.z + 0.002];
            let mut hit_box = true;
            for a in 0..3 {
                if d[a].abs() < 1e-12 {
                    if o[a] < bmin[a] || o[a] > bmax[a] {
                        hit_box = false;
                        break;
                    }
                } else {
                    let inv = 1.0 / d[a];
                    let mut t0 = (bmin[a] - o[a]) * inv;
                    let mut t1 = (bmax[a] - o[a]) * inv;
                    if t0 > t1 {
                        std::mem::swap(&mut t0, &mut t1);
                    }
                    tmin = tmin.max(t0);
                    tmax = tmax.min(t1);
                    if tmin > tmax {
                        hit_box = false;
                        break;
                    }
                }
            }
            if !hit_box {
                continue;
            }
            for tri in &mk.triangles {
                if require_opposing && tri.normal.dot(dir) > -0.5 {
                    continue;
                }
                let e1 = tri.v[1].sub(tri.v[0]);
                let e2 = tri.v[2].sub(tri.v[0]);
                let pvec = dir.cross(e2);
                let det = e1.dot(pvec);
                if det.abs() < 1e-12 {
                    continue;
                }
                let inv_det = 1.0 / det;
                let tvec = origin.sub(tri.v[0]);
                let u = tvec.dot(pvec) * inv_det;
                if !(-1e-5..=1.0 + 1e-5).contains(&u) {
                    continue;
                }
                let qvec = tvec.cross(e1);
                let v = dir.dot(qvec) * inv_det;
                if v < -1e-5 || u + v > 1.0 + 1e-5 {
                    continue;
                }
                let t = e2.dot(qvec) * inv_det;
                if (-0.001..=max_t).contains(&t) {
                    return true;
                }
            }
        }
        false
    };

    let origin = pt.sub(normal.scale(0.0005));
    // 1. Immediate opposing contact / mortar joint occlusion within 15 mm
    if ray_hits_other(origin, normal, 0.015, true) {
        return true;
    }
    // 2. Enclosed cavity check: if +normal and all 4 38-deg tilted rays hit other parts, it is buried
    let up = if normal.y.abs() < 0.9 {
        Vec3::new(0.0, 1.0, 0.0)
    } else {
        Vec3::new(1.0, 0.0, 0.0)
    };
    let u = up.cross(normal).normalize();
    let v = normal.cross(u).normalize();
    let c = 38.0_f64.to_radians().cos();
    let s = 38.0_f64.to_radians().sin();
    let cone_rays = [
        normal,
        normal.scale(c).add(u.scale(s)).normalize(),
        normal.scale(c).sub(u.scale(s)).normalize(),
        normal.scale(c).add(v.scale(s)).normalize(),
        normal.scale(c).sub(v.scale(s)).normalize(),
    ];
    let probe = pt.add(normal.scale(0.002));
    cone_rays
        .iter()
        .all(|&dir| ray_hits_other(probe, dir, 100.0, false))
}

/// True when two meshes are engine-generated sibling sub-parts of the same `mw.blocks`
/// (`<g>_core` + `<g>_c*`, even after splitting a course) or `mw.roof`
/// (`<g>_gable_*` + `<g>_gable_*`) group that share flush outer boundary planes by construction.
fn is_engine_compound_sibling(mi: &crate::scene::PartMesh, mj: &crate::scene::PartMesh) -> bool {
    if let Some(base) = mi.name.strip_suffix("_core") {
        let course_prefix = format!("{base}_c");
        if mj
            .name
            .strip_prefix(&course_prefix)
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
        {
            return true;
        }
    }
    if let Some(base) = mj.name.strip_suffix("_core") {
        let course_prefix = format!("{base}_c");
        if mi
            .name
            .strip_prefix(&course_prefix)
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
        {
            return true;
        }
    }
    let parent_i = mi.path.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
    let parent_j = mj.path.rsplit_once('/').map(|(p, _)| p).unwrap_or("");
    if !parent_i.is_empty() && parent_i == parent_j {
        let group_leaf = parent_i.rsplit('/').next().unwrap_or(parent_i);
        let gable_prefix = format!("{group_leaf}_gable_");
        if mi.name.starts_with(&gable_prefix) && mj.name.starts_with(&gable_prefix) {
            return true;
        }
    }
    false
}

/// 3. `coplanar_overlap`: two same-facing triangles from different parts lying in the exact same
/// plane (< 0.25 mm apart) with significant overlapping 2D area (> 2 cm² and > 15% of the smaller
/// triangle) that will Z-fight/flicker in a real-time renderer.
fn check_coplanar_overlap(scene: &SceneMesh) -> Vec<ReportIssue> {
    let mut warnings = Vec::new();
    let n = scene.meshes.len();
    if n < 2 {
        return warnings;
    }

    // Skip repeated_geometry pairs (already reported as repeated_geometry)
    let mut reported_pairs: HashSet<(usize, usize)> = HashSet::new();
    for i in 0..n {
        let mi = &scene.meshes[i];
        if mi.cover_shell_meta.is_some()
            || mi.soft_meta.is_some()
            || mi.triangles.is_empty()
        {
            continue;
        }
        for j in (i + 1)..n {
            let mj = &scene.meshes[j];
            if mj.cover_shell_meta.is_some()
                || mj.soft_meta.is_some()
                || mj.triangles.is_empty()
            {
                continue;
            }
            if is_engine_compound_sibling(mi, mj) {
                continue;
            }
            // Fast AABB reject
            if mi.bounds.distance_to(mj.bounds) > 0.001 {
                continue;
            }
            // Skip exact duplicate parts (handled by `repeated_geometry`)
            if mi.triangles.len() == mj.triangles.len()
                && (mi.bounds.min.sub(mj.bounds.min).length() < 0.002)
                && (mi.bounds.max.sub(mj.bounds.max).length() < 0.002)
            {
                continue;
            }

            // Accumulate coplanar overlap grouped by plane (normal, d) so we evaluate the full
            // exposed face patch rather than individual thin edge strips or ground undersides.
            struct PlaneOverlap {
                normal: Vec3,
                d: f64,
                area: f64,
                u_min: f64,
                u_max: f64,
                v_min: f64,
                v_max: f64,
                sample_pt: Vec3,
            }
            let mut planes: Vec<PlaneOverlap> = Vec::new();

            // Precompute AABBs for mj only when candidate pair passes coarse AABB overlap
            let bj_boxes: Vec<Aabb> = mj.triangles.iter().map(|t| Aabb::from_points(&t.v)).collect();
            let floor_y = scene.bounds.min.y + 0.003;

            for ta in &mi.triangles {
                // Skip ground-resting undersides (two parts sitting on the floor at y=0 never Z-fight)
                if ta.normal.y < -0.95 && ta.v[0].y <= floor_y {
                    continue;
                }
                let area_a = 0.5 * ta.v[1].sub(ta.v[0]).cross(ta.v[2].sub(ta.v[0])).length();
                if area_a < 1e-4 {
                    continue;
                }
                let ba = Aabb::from_points(&ta.v);
                if ba.distance_to(mj.bounds) > 0.0005 {
                    continue;
                }
                let da = ta.normal.dot(ta.v[0]);
                for (tb, bb) in mj.triangles.iter().zip(bj_boxes.iter()) {
                    if ba.distance_to(*bb) > 0.0005 {
                        continue;
                    }
                    if ta.normal.dot(tb.normal) < 0.9995 {
                        continue;
                    }
                    let db = ta.normal.dot(tb.v[0]);
                    if (da - db).abs() > 0.00025 {
                        continue;
                    }
                    let area_b = 0.5 * tb.v[1].sub(tb.v[0]).cross(tb.v[2].sub(tb.v[0])).length();
                    if area_b < 1e-4 {
                        continue;
                    }
                    let (ov, u0, u1, v0, v1, wc) = coplanar_tri_overlap_stats(ta.v, tb.v, ta.normal);
                    if ov > 1e-5 {
                        if let Some(po) = planes.iter_mut().find(|p| {
                            p.normal.dot(ta.normal) > 0.9995 && (p.d - da).abs() <= 0.0005
                        }) {
                            po.area += ov;
                            po.u_min = po.u_min.min(u0);
                            po.u_max = po.u_max.max(u1);
                            po.v_min = po.v_min.min(v0);
                            po.v_max = po.v_max.max(v1);
                            po.sample_pt = wc;
                        } else {
                            planes.push(PlaneOverlap {
                                normal: ta.normal,
                                d: da,
                                area: ov,
                                u_min: u0,
                                u_max: u1,
                                v_min: v0,
                                v_max: v1,
                                sample_pt: wc,
                            });
                        }
                    }
                }
            }

            // Find the largest broad, exposed coplanar overlap plane between mi and mj.
            let mut best_exposed: Option<(f64, Vec3)> = None;
            for po in &planes {
                let span_u = po.u_max - po.u_min;
                let span_v = po.v_max - po.v_min;
                // Rotation-invariant effective width (area / longest span): ignores narrow
                // thickness-edge strips (< 4.5 cm wide, e.g. board/batten/rail/stile/book-spine edges)
                // even when rotated diagonally in the plane.
                let eff_width = po.area / span_u.max(span_v).max(1e-6);
                if po.area < 5e-4 || span_u.min(span_v) < 0.045 || eff_width < 0.045 {
                    continue;
                }
                // Measure each part's total face area lying in this exact plane
                let mut plane_area_i = 0.0_f64;
                for t in &mi.triangles {
                    if t.normal.dot(po.normal) > 0.9995
                        && (t.normal.dot(t.v[0]) - po.d).abs() <= 0.0005
                    {
                        plane_area_i +=
                            0.5 * t.v[1].sub(t.v[0]).cross(t.v[2].sub(t.v[0])).length();
                    }
                }
                let mut plane_area_j = 0.0_f64;
                for t in &mj.triangles {
                    if t.normal.dot(po.normal) > 0.9995
                        && (t.normal.dot(t.v[0]) - po.d).abs() <= 0.0005
                    {
                        plane_area_j +=
                            0.5 * t.v[1].sub(t.v[0]).cross(t.v[2].sub(t.v[0])).length();
                    }
                }
                let share_i = po.area / plane_area_i.max(1e-9);
                let share_j = po.area / plane_area_j.max(1e-9);
                // Require substantial overlap on one face (>= 50%, e.g. flush plate/panel/door)
                // OR significant overlap on both faces (>= 25% of each) so perpendicular boards/battens
                // crossing at a single joint do not false-positive.
                if share_i.max(share_j) < 0.50 && (share_i < 0.25 || share_j < 0.25) {
                    continue;
                }
                // Ignore faces completely buried against another solid part (hidden inside a joint)
                if is_face_point_occluded_by_other(scene, i, j, po.sample_pt, po.normal) {
                    continue;
                }
                if best_exposed.is_none_or(|(a, _)| po.area > a) {
                    best_exposed = Some((po.area, po.sample_pt));
                }
            }

            if let Some((ov_area, sample_pt)) = best_exposed {
                if reported_pairs.insert((i, j)) {
                    let mut issue = ReportIssue::new(
                        "coplanar_overlap",
                        format!(
                            "Parts '{}' and '{}' have coplanar overlapping faces ({:.1} cm²) that will flicker (Z-fight) in a game. Offset one part by at least 1 mm or recess it cleanly.",
                            mi.name,
                            mj.name,
                            ov_area * 10000.0
                        ),
                    );
                    issue.parts = Some(vec![mi.name.clone(), mj.name.clone()]);
                    issue.point_m = Some(sample_pt.rounded4());
                    warnings.push(issue);
                }
            }
        }
    }
    warnings
}

/// 4. `joint_far`: a hinge, spin, or slider joint whose pivot is far (> 5 cm) from the part it moves,
/// or a slider whose travel range exceeds the moving shape's own extent along the slide axis.
fn check_joint_far(scene: &SceneMesh) -> Vec<ReportIssue> {
    let mut warnings = Vec::new();
    for rj in &scene.joints {
        let dist = rj.shape_bounds.distance_to_point(rj.joint.pivot);
        if dist > 0.05 + 1e-9 {
            let d_r = round4(dist);
            let mut issue = ReportIssue::new(
                "joint_far",
                format!(
                    "{} joint on '{}' has pivot {:?} which is {:.4} m from the part it moves (limit 0.05 m). Place the pivot on the part's edge or centre.",
                    rj.joint.kind.as_str(),
                    rj.node,
                    rj.joint.pivot.rounded4(),
                    d_r
                ),
            );
            issue.node = Some(rj.node.clone());
            issue.distance_m = Some(d_r);
            warnings.push(issue);
            continue;
        }
        if rj.joint.kind == JointKind::Slider {
            let (sx, sy, sz) = rj.shape_bounds.size();
            let ax = rj.joint.axis.normalize();
            let extent = sx * ax.x.abs() + sy * ax.y.abs() + sz * ax.z.abs();
            let travel = rj.joint.max.abs().max(rj.joint.min.abs());
            if extent > 1e-4 && travel > extent * 1.15 + 0.05 {
                let mut issue = ReportIssue::new(
                    "joint_far",
                    format!(
                        "Slider joint on '{}' travels {:.4} m along its slide axis, far past its own {:.4} m extent. Reduce max travel so the sliding part stays attached.",
                        rj.node, travel, extent
                    ),
                );
                issue.node = Some(rj.node.clone());
                issue.distance_m = Some(round4(travel - extent));
                warnings.push(issue);
            }
        }
    }
    warnings
}

/// 2D Andrew's monotone chain convex hull on `(x, z)` points.
fn convex_hull_2d(mut pts: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    if pts.len() <= 2 {
        return pts;
    }
    pts.sort_by(|a, b| a[0].total_cmp(&b[0]).then_with(|| a[1].total_cmp(&b[1])));
    pts.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6);
    if pts.len() <= 2 {
        return pts;
    }
    let cross = |o: [f64; 2], a: [f64; 2], b: [f64; 2]| -> f64 {
        (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
    };
    let mut lower: Vec<[f64; 2]> = Vec::new();
    for &p in &pts {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<[f64; 2]> = Vec::new();
    for &p in pts.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// Signed distance from 2D point `p` to convex CCW polygon `hull` (`<= 0` inside, `> 0` outside).
fn point_distance_outside_hull(p: [f64; 2], hull: &[[f64; 2]]) -> f64 {
    if hull.is_empty() {
        return 0.0;
    }
    if hull.len() == 1 {
        return (p[0] - hull[0][0]).hypot(p[1] - hull[0][1]);
    }
    if hull.len() == 2 {
        let a = hull[0];
        let b = hull[1];
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let l2 = dx * dx + dy * dy;
        let t = if l2 > 1e-12 {
            (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        return (p[0] - (a[0] + dx * t)).hypot(p[1] - (a[1] + dy * t));
    }
    let mut inside = true;
    let mut min_dist = f64::INFINITY;
    for i in 0..hull.len() {
        let a = hull[i];
        let b = hull[(i + 1) % hull.len()];
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let c = dx * (p[1] - a[1]) - dy * (p[0] - a[0]);
        if c < -1e-9 {
            inside = false;
        }
        let l2 = dx * dx + dy * dy;
        let t = if l2 > 1e-12 {
            (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let d = (p[0] - (a[0] + dx * t)).hypot(p[1] - (a[1] + dy * t));
        min_dist = min_dist.min(d);
    }
    if inside {
        0.0
    } else {
        min_dist
    }
}

/// 5. `tips_over`: centre of mass outside the ground support polygon for a free-standing asset.
fn check_tips_over(asset: &Asset, scene: &SceneMesh) -> Vec<ReportIssue> {
    // Only applies to free-standing multi-part grounded static assets (not modular kit tiles,
    // not rigged creatures/characters, not single curved/tilted primitives, not floating or buried).
    let non_shell_parts = scene
        .meshes
        .iter()
        .filter(|m| m.cover_shell_meta.is_none())
        .count();
    if asset.tile.is_some()
        || !scene.skeletons.is_empty()
        || non_shell_parts < 2
        || scene.bounds.min.y > 0.01
        || scene.bounds.min.y < -0.02
    {
        return Vec::new();
    }
    let (sw, sh, sd) = scene.bounds.size();
    if sh < 0.05 || sw.max(sd) < 0.01 {
        return Vec::new();
    }

    // Compute volume-weighted 3D centre of mass (using signed tetrahedra per part, falling back
    // to triangle area if a part is open/thin).
    let mut total_weight = 0.0_f64;
    let mut com_sum = Vec3::ZERO;
    let mut ground_pts: Vec<[f64; 2]> = Vec::new();
    let ground_band = scene.bounds.min.y + 0.015;

    for pm in &scene.meshes {
        if pm.cover_shell_meta.is_some() {
            continue;
        }
        let ref_p = pm.bounds.center();
        let mut vol6_sum = 0.0_f64;
        let mut vol_c_sum = Vec3::ZERO;
        let mut area_sum = 0.0_f64;
        let mut area_c_sum = Vec3::ZERO;

        for tri in &pm.triangles {
            for &v in &tri.v {
                if v.y <= ground_band {
                    ground_pts.push([v.x, v.z]);
                }
            }
            // Also sample edges crossing y = ground_band
            for e in 0..3 {
                let a = tri.v[e];
                let b = tri.v[(e + 1) % 3];
                if (a.y - ground_band) * (b.y - ground_band) < 0.0 {
                    let t = (ground_band - a.y) / (b.y - a.y);
                    ground_pts.push([a.x + (b.x - a.x) * t, a.z + (b.z - a.z) * t]);
                }
            }
            let a_v = tri.v[0].sub(ref_p);
            let b_v = tri.v[1].sub(ref_p);
            let c_v = tri.v[2].sub(ref_p);
            let v6 = a_v.dot(b_v.cross(c_v));
            let tet_c = ref_p.add(a_v.add(b_v).add(c_v).scale(0.25));
            vol6_sum += v6;
            vol_c_sum = vol_c_sum.add(tet_c.scale(v6));

            let area = 0.5 * tri.v[1].sub(tri.v[0]).cross(tri.v[2].sub(tri.v[0])).length();
            let tc = tri.v[0].add(tri.v[1]).add(tri.v[2]).scale(1.0 / 3.0);
            area_sum += area;
            area_c_sum = area_c_sum.add(tc.scale(area));
        }

        if vol6_sum > 1e-8 {
            let vol = vol6_sum / 6.0;
            let part_com = vol_c_sum.scale(1.0 / vol6_sum);
            total_weight += vol;
            com_sum = com_sum.add(part_com.scale(vol));
        } else if area_sum > 1e-8 {
            let w = area_sum * 0.005;
            let part_com = area_c_sum.scale(1.0 / area_sum);
            total_weight += w;
            com_sum = com_sum.add(part_com.scale(w));
        }
    }

    if total_weight <= 1e-10 || ground_pts.len() < 3 {
        return Vec::new();
    }

    let com = com_sum.scale(1.0 / total_weight);
    let hull = convex_hull_2d(ground_pts);
    let overhang = point_distance_outside_hull([com.x, com.z], &hull);
    // Tolerance: 1.5 cm outside the support polygon counts as genuinely tipping over
    let tol = (0.015_f64).max(0.02 * sw.max(sd));
    if overhang > tol {
        let mut issue = ReportIssue::new(
            "tips_over",
            format!(
                "Centre of mass ({:.3}, {:.3}) lies {:.4} m outside the ground support footprint; widen the base or rebalance overhanging parts so the asset stands stably.",
                com.x, com.z, overhang
            ),
        );
        issue.distance_m = Some(round4(overhang));
        issue.point_m = Some(com.rounded4());
        return vec![issue];
    }
    Vec::new()
}

/// Stage 1 (called inside `run_checks`):
/// 1. Run the 5 new Slice 9b checks (`inside_out`, `repeated_geometry`, `coplanar_overlap`, `joint_far`, `tips_over`).
/// 2. Evaluate script expectations (`expect_contact`, `expect_gap`, `expect_within`); failed expectations are errors.
pub fn apply_slice9b_checks_and_expectations(
    check: &mut CheckOutput,
    asset: &Asset,
    scene: &SceneMesh,
) {
    check.warnings.extend(check_inside_out(scene));
    check.warnings.extend(check_repeated_geometry(scene));
    check.warnings.extend(check_coplanar_overlap(scene));
    check.warnings.extend(check_joint_far(scene));
    check.warnings.extend(check_tips_over(asset, scene));
    check.warnings.extend(crate::pieces::check_floating_pieces(scene));
    check.warnings.extend(crate::cuts::warnings(asset));

    if !asset.expectations.is_empty() {
        let (exp_reports, exp_errors) = evaluate_expectations(&asset.expectations, scene);
        check.expectations = exp_reports;
        check.errors.extend(exp_errors);
    }
    check.ok = check.errors.is_empty();
    check.clean = check.ok && check.warnings.is_empty();
}

/// Stage 2 (idempotent; called at the end of `run_checks` AND right before returning from
/// `build_asset_with_options` after all post-render/post-bake checks have added their warnings):
/// 1. Filter `check.warnings` against `asset.allowances` and record every allowance with `used`.
/// 2. Stamp `class` (`"defect"` | `"advice"`) on every remaining warning.
/// 3. Update `ok` and top-level `clean` (`ok && errors.is_empty() && warnings.is_empty()`).
pub fn finalize_check_output(check: &mut CheckOutput, asset: &Asset) {
    if !asset.allowances.is_empty() {
        let mut used_flags: Vec<bool> = if check.allowances.len() == asset.allowances.len() {
            check.allowances.iter().map(|a| a.used).collect()
        } else {
            vec![false; asset.allowances.len()]
        };
        let mut kept_warnings = Vec::with_capacity(check.warnings.len());
        for w in check.warnings.drain(..) {
            let mut matched_idx = None;
            for (ai, allow) in asset.allowances.iter().enumerate() {
                if allow.matches_issue(&w) {
                    matched_idx = Some(ai);
                    break;
                }
            }
            if let Some(ai) = matched_idx {
                used_flags[ai] = true;
            } else {
                kept_warnings.push(w);
            }
        }
        check.warnings = kept_warnings;
        check.allowances = asset
            .allowances
            .iter()
            .zip(used_flags.into_iter())
            .map(|(a, used)| AllowanceReport {
                check: a.check.clone(),
                parts: a.parts.clone(),
                reason: a.reason.clone(),
                used,
            })
            .collect();
    }

    for w in &mut check.warnings {
        if w.issue_class.is_none() {
            w.issue_class = Some(warning_class(&w.code).to_string());
        }
    }

    check.ok = check.errors.is_empty();
    check.clean = check.ok && check.warnings.is_empty();
}

/// Expose `CONTACT_TOLERANCE_M` for expectation defaults.
pub const DEFAULT_CONTACT_MAX_GAP_M: f64 = CONTACT_TOLERANCE_M;

/// Quiet unused helper if needed
#[allow(dead_code)]
fn _keep_pm(_pm: &PartMesh) {}
#[allow(dead_code)]
fn _keep_q3_mm(p: Vec3) -> (i64, i64, i64) {
    q3_mm(p)
}
