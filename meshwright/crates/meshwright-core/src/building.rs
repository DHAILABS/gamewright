use std::f64::consts::PI;

use crate::curves::DetailLevel;
use crate::math::{Aabb, Color, DetRng, Direction, Mat3, RigidTransform, Vec3};
use crate::outline::OutlineOverride;
use crate::scene::{
    validate_finite, validate_name, validate_positive_finite, Group, Part, PartKind, Primitive,
    SceneNode,
};
use crate::toon::DetailTag;

/// Top profile style for a wall or board opening.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OpeningTop {
    #[default]
    Flat,
    Round,
    Pointed,
    Segment,
}

impl OpeningTop {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "flat" => Ok(Self::Flat),
            "round" => Ok(Self::Round),
            "pointed" => Ok(Self::Pointed),
            "segment" => Ok(Self::Segment),
            _ => Err(format!(
                "top: invalid opening top {s:?}; expected 'flat', 'round', 'pointed', or 'segment'"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Flat => "flat",
            Self::Round => "round",
            Self::Pointed => "pointed",
            Self::Segment => "segment",
        }
    }
}

/// An opening through a wall or board cladding (flat or arched top).
#[derive(Debug, Clone, PartialEq)]
pub struct Opening {
    /// Distance of opening centre along the wall from `start` (metres).
    pub at: f64,
    /// Opening width along the wall (metres).
    pub width: f64,
    /// Opening total height from sill to crown (metres).
    pub height: f64,
    /// Height of opening bottom above the wall's base (metres; 0.0 for doors).
    pub sill: f64,
    /// Top shape: flat, round (semicircular/elliptical), pointed (Gothic two-arc), or segment.
    pub top: OpeningTop,
    /// Optional arch rise in metres (height from spring line to crown).
    pub rise: Option<f64>,
    /// Optional name (`opening_1`, `opening_2`, ... if None).
    pub name: Option<String>,
}

impl Opening {
    pub fn new(
        at: f64,
        width: f64,
        height: f64,
        sill: f64,
        name: Option<String>,
    ) -> Result<Self, String> {
        Self::new_with_top(at, width, height, sill, OpeningTop::Flat, None, name)
    }

    pub fn new_with_top(
        at: f64,
        width: f64,
        height: f64,
        sill: f64,
        top: OpeningTop,
        rise: Option<f64>,
        name: Option<String>,
    ) -> Result<Self, String> {
        validate_finite("at", at)?;
        validate_positive_finite("width", width)?;
        validate_positive_finite("height", height)?;
        validate_finite("sill", sill)?;
        if sill < 0.0 {
            return Err(format!("sill: invalid value {sill}; must be >= 0"));
        }
        if let Some(r) = rise {
            validate_positive_finite("rise", r)?;
            if top == OpeningTop::Flat {
                return Err(
                    "rise: cannot specify rise when top='flat'; use top='round', 'pointed', or 'segment'"
                        .to_string(),
                );
            }
            if r > height + 1e-9 {
                return Err(format!(
                    "rise: invalid value {r}; must be <= opening height ({height})"
                ));
            }
            if top == OpeningTop::Segment && r > width * 0.5 + 1e-9 {
                return Err(format!(
                    "rise: invalid value {r} for top='segment'; must be <= width / 2 ({})",
                    width * 0.5
                ));
            }
        } else if top == OpeningTop::Round && width * 0.5 > height + 1e-9 {
            return Err(format!(
                "opening: top='round' default rise (width / 2 = {}) exceeds opening height ({height}); pass an explicit rise <= height",
                width * 0.5
            ));
        }
        if let Some(ref n) = name {
            validate_name("name", n)?;
        }
        Ok(Self {
            at,
            width,
            height,
            sill,
            top,
            rise,
            name,
        })
    }

    pub fn resolved_rise(&self) -> f64 {
        match self.top {
            OpeningTop::Flat => 0.0,
            OpeningTop::Round => self.rise.unwrap_or(self.width * 0.5).min(self.height),
            OpeningTop::Pointed => self
                .rise
                .unwrap_or_else(|| (self.width * 0.65).min(self.height))
                .min(self.height),
            OpeningTop::Segment => self
                .rise
                .unwrap_or_else(|| (self.width * 0.25).min(self.height))
                .min(self.height)
                .min(self.width * 0.5),
        }
    }
}

/// Validated opening resolved to `[u_min, u_max] x [v_min, v_max]` in wall coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedOpening {
    pub name: String,
    pub u_min: f64,
    pub u_max: f64,
    pub v_min: f64,
    pub v_max: f64,
    pub top: OpeningTop,
    pub rise: f64,
}

impl ResolvedOpening {
    #[inline]
    pub fn is_arched(&self) -> bool {
        self.top != OpeningTop::Flat && self.rise > 1e-9
    }

    #[inline]
    pub fn v_spring(&self) -> f64 {
        self.v_max - self.rise
    }

    #[inline]
    pub fn u_mid(&self) -> f64 {
        0.5 * (self.u_min + self.u_max)
    }

    /// Exact opening ceiling height at wall coordinate `u in [u_min, u_max]`.
    pub fn arch_top_at(&self, u: f64) -> f64 {
        if !self.is_arched() {
            return self.v_max;
        }
        let hw = 0.5 * (self.u_max - self.u_min);
        let dx = (u - self.u_mid()).abs().min(hw);
        let vs = self.v_spring();
        match self.top {
            OpeningTop::Flat => self.v_max,
            OpeningTop::Round => {
                let frac = (dx / hw).clamp(0.0, 1.0);
                vs + self.rise * (1.0 - frac * frac).max(0.0).sqrt()
            }
            OpeningTop::Pointed => {
                let r_arc = (hw * hw + self.rise * self.rise) / (2.0 * hw);
                // Distance from center of left arc (at u_min + r_arc) to u = u_mid - dx
                // Since dx = u_mid - u: dist_from_center = (r_arc - hw) + dx
                let d_c = (r_arc - hw) + dx;
                vs + (r_arc * r_arc - d_c * d_c).max(0.0).sqrt()
            }
            OpeningTop::Segment => {
                let r_arc = (hw * hw + self.rise * self.rise) / (2.0 * self.rise);
                let cy = self.v_max - r_arc;
                cy + (r_arc * r_arc - dx * dx).max(0.0).sqrt()
            }
        }
    }

    /// Exact horizontal opening interval `[u_lo, u_hi]` at height `v in [v_min, v_max]`.
    pub fn arch_u_span_at(&self, v: f64) -> Option<(f64, f64)> {
        if v <= self.v_min || v >= self.v_max {
            return None;
        }
        if !self.is_arched() || v <= self.v_spring() {
            return Some((self.u_min, self.u_max));
        }
        let hw = 0.5 * (self.u_max - self.u_min);
        let dy = (v - self.v_spring()).clamp(0.0, self.rise);
        let half_w = match self.top {
            OpeningTop::Flat => hw,
            OpeningTop::Round => {
                let frac = (dy / self.rise).clamp(0.0, 1.0);
                hw * (1.0 - frac * frac).max(0.0).sqrt()
            }
            OpeningTop::Pointed => {
                let r_arc = (hw * hw + self.rise * self.rise) / (2.0 * hw);
                let d_c = (r_arc * r_arc - dy * dy).max(0.0).sqrt();
                (d_c - (r_arc - hw)).clamp(0.0, hw)
            }
            OpeningTop::Segment => {
                let r_arc = (hw * hw + self.rise * self.rise) / (2.0 * self.rise);
                let y_from_center = v - (self.v_max - r_arc);
                (r_arc * r_arc - y_from_center * y_from_center).max(0.0).sqrt().min(hw)
            }
        };
        if half_w <= 1e-6 {
            None
        } else {
            Some((self.u_mid() - half_w, self.u_mid() + half_w))
        }
    }

    /// Sample the left half of the arch from `(u_min, v_spring)` to crown `(u_mid, v_max)`,
    /// and the right half from crown `(u_mid, v_max)` to `(u_max, v_spring)`.
    pub fn sample_arch_halves(&self, detail: DetailLevel) -> (Vec<(f64, f64)>, Vec<(f64, f64)>) {
        let hw = 0.5 * (self.u_max - self.u_min);
        let um = self.u_mid();
        let vs = self.v_spring();
        let (left_half, right_half) = match self.top {
            OpeningTop::Flat => (vec![(self.u_min, self.v_max), (um, self.v_max)], vec![(um, self.v_max), (self.u_max, self.v_max)]),
            OpeningTop::Round => {
                let n = detail.segments_for_angle(90.0).max(2);
                let mut left = Vec::with_capacity(n + 1);
                let mut right = Vec::with_capacity(n + 1);
                for i in 0..=n {
                    let a = PI - 0.5 * PI * (i as f64 / n as f64);
                    left.push((um + hw * a.cos(), vs + self.rise * a.sin()));
                }
                for i in 0..=n {
                    let a = 0.5 * PI - 0.5 * PI * (i as f64 / n as f64);
                    right.push((um + hw * a.cos(), vs + self.rise * a.sin()));
                }
                (left, right)
            }
            OpeningTop::Pointed => {
                let r_arc = (hw * hw + self.rise * self.rise) / (2.0 * hw);
                let sweep = self.rise.atan2(r_arc - hw);
                let n = detail.segments_for_angle(sweep.to_degrees()).max(2);
                let c_left = self.u_min + r_arc;
                let c_right = self.u_max - r_arc;
                let mut left = Vec::with_capacity(n + 1);
                let mut right = Vec::with_capacity(n + 1);
                for i in 0..=n {
                    let a = PI - sweep * (i as f64 / n as f64);
                    left.push((c_left + r_arc * a.cos(), vs + r_arc * a.sin()));
                }
                for i in 0..=n {
                    let a = sweep * (1.0 - i as f64 / n as f64);
                    right.push((c_right + r_arc * a.cos(), vs + r_arc * a.sin()));
                }
                (left, right)
            }
            OpeningTop::Segment => {
                let r_arc = (hw * hw + self.rise * self.rise) / (2.0 * self.rise);
                let cy = self.v_max - r_arc;
                let half_sweep = hw.atan2(r_arc - self.rise);
                let n = detail.segments_for_angle(half_sweep.to_degrees()).max(2);
                let mut left = Vec::with_capacity(n + 1);
                let mut right = Vec::with_capacity(n + 1);
                for i in 0..=n {
                    let a = 0.5 * PI + half_sweep * (1.0 - i as f64 / n as f64);
                    left.push((um + r_arc * a.cos(), cy + r_arc * a.sin()));
                }
                for i in 0..=n {
                    let a = 0.5 * PI - half_sweep * (i as f64 / n as f64);
                    right.push((um + r_arc * a.cos(), cy + r_arc * a.sin()));
                }
                (left, right)
            }
        };
        let mut l = left_half;
        let mut r = right_half;
        // Snap exact endpoints to eliminate floating-point seam drift
        if let Some(first) = l.first_mut() {
            *first = (self.u_min, vs);
        }
        if let Some(last) = l.last_mut() {
            *last = (um, self.v_max);
        }
        if let Some(first) = r.first_mut() {
            *first = (um, self.v_max);
        }
        if let Some(last) = r.last_mut() {
            *last = (self.u_max, vs);
        }
        (l, r)
    }
}

/// Orientation of a boundary or reveal quad on a wall.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WallSideDir {
    PosU,
    NegU,
    PosV,
    NegV,
}

/// A boundary or reveal quad spanning from `-thickness/2` to `+thickness/2` in wall local coords.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WallSideQuad {
    pub dir: WallSideDir,
    /// Coordinate along the fixed axis (`u` for PosU/NegU, `v` for PosV/NegV), in `[0, length]` or `[0, height]`.
    pub fixed: f64,
    /// Start and end along the varying axis (`v` for PosU/NegU, `u` for PosV/NegV).
    pub span0: f64,
    pub span1: f64,
}

/// Roof style: two-slope gable or single-slope shed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoofKind {
    Gable,
    Shed,
}

impl RoofKind {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "gable" => Ok(Self::Gable),
            "shed" => Ok(Self::Shed),
            _ => Err(format!(
                "kind: invalid roof kind {s:?}; expected 'gable' or 'shed'"
            )),
        }
    }
}

/// Board orientation along a wall.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoardRun {
    Up,
    Along,
}

impl BoardRun {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "up" => Ok(Self::Up),
            "along" => Ok(Self::Along),
            _ => Err(format!(
                "run: invalid board direction {s:?}; expected 'up' or 'along'"
            )),
        }
    }
}

/// Swap `left`/`right`, `front`/`back`, or `top`/`bottom`+`up`/`down` tokens in a name,
/// or append `_mirror` if no token matches the mirror axis.
pub fn swap_mirror_name(old: &str, across: Direction) -> String {
    let pairs: &[(&str, &str)] = match across {
        Direction::Left | Direction::Right => &[("left", "right")],
        Direction::Front | Direction::Back => &[("front", "back")],
        Direction::Up | Direction::Down => &[("top", "bottom"), ("up", "down")],
    };
    let mut changed = false;
    let parts: Vec<String> = old
        .split('_')
        .map(|tok| {
            let lower = tok.to_ascii_lowercase();
            for &(a, b) in pairs {
                if lower == a {
                    changed = true;
                    return b.to_string();
                } else if lower == b {
                    changed = true;
                    return a.to_string();
                }
            }
            tok.to_string()
        })
        .collect();
    if changed {
        parts.join("_")
    } else {
        format!("{old}_mirror")
    }
}

/// Compute orthonormal right-handed frame `(u_along, v_up, f_front, length, center_base)` for a wall
/// from `start` to `end`. `f_front = u × v` is the side to the right looking from `start` to `end`
/// from above.
pub fn compute_wall_frame(
    fn_name: &str,
    start: Vec3,
    end: Vec3,
) -> Result<(Vec3, Vec3, Vec3, f64), String> {
    if (start.y - end.y).abs() > 1e-9 {
        return Err(format!(
            "{fn_name}: start.y ({}) and end.y ({}) must match; a wall stands on a level line",
            start.y, end.y
        ));
    }
    let dx = end.x - start.x;
    let dz = end.z - start.z;
    let length = (dx * dx + dz * dz).sqrt();
    if !length.is_finite() || length <= 1e-6 {
        return Err(format!(
            "{fn_name}: start and end must be distinct points (distance {length})"
        ));
    }
    let u = Vec3::new(dx / length, 0.0, dz / length);
    let v = Vec3::new(0.0, 1.0, 0.0);
    let f = u.cross(v).normalize();
    Ok((u, v, f, length))
}

/// Validate openings against wall dimensions `[0, length] x [0, height]` and resolve names.
pub fn resolve_openings(
    wall_label: &str,
    length: f64,
    height: f64,
    openings: &[Opening],
) -> Result<Vec<ResolvedOpening>, String> {
    const EPS: f64 = 1e-9;
    let mut used_names = std::collections::HashSet::new();
    for op in openings {
        if let Some(ref n) = op.name {
            if !used_names.insert(n.clone()) {
                return Err(format!(
                    "openings: duplicate opening name {n:?} in {wall_label}"
                ));
            }
        }
    }

    let mut resolved = Vec::with_capacity(openings.len());
    let mut auto_idx = 0_usize;
    for op in openings {
        let op_name = match &op.name {
            Some(n) => n.clone(),
            None => loop {
                auto_idx += 1;
                let cand = format!("opening_{auto_idx}");
                if used_names.insert(cand.clone()) {
                    break cand;
                }
            },
        };
        let u_min = op.at - op.width * 0.5;
        let u_max = op.at + op.width * 0.5;
        let v_min = op.sill;
        let v_max = op.sill + op.height;

        if u_min < -EPS || u_max > length + EPS {
            return Err(format!(
                "opening {op_name:?} in {wall_label} spans [{u_min:.4}, {u_max:.4}] m along wall of length {length:.4} m (out of bounds)"
            ));
        }
        if v_min < -EPS || v_max > height + EPS {
            return Err(format!(
                "opening {op_name:?} in {wall_label} spans [{v_min:.4}, {v_max:.4}] m vertically inside wall of height {height:.4} m (out of bounds)"
            ));
        }
        resolved.push(ResolvedOpening {
            name: op_name,
            u_min: u_min.clamp(0.0, length),
            u_max: u_max.clamp(0.0, length),
            v_min: v_min.clamp(0.0, height),
            v_max: v_max.clamp(0.0, height),
            top: op.top,
            rise: op.resolved_rise(),
        });
    }

    // Check pairwise overlap
    for i in 0..resolved.len() {
        for j in (i + 1)..resolved.len() {
            let a = &resolved[i];
            let b = &resolved[j];
            if a.u_min < b.u_max - EPS
                && b.u_min < a.u_max - EPS
                && a.v_min < b.v_max - EPS
                && b.v_min < a.v_max - EPS
            {
                return Err(format!(
                    "openings {:?} and {:?} overlap in {wall_label}",
                    a.name, b.name
                ));
            }
        }
    }

    Ok(resolved)
}

fn dedup_sorted(vals: &mut Vec<f64>) {
    vals.sort_by(|a, b| a.total_cmp(b));
    let mut out: Vec<f64> = Vec::with_capacity(vals.len());
    for &v in vals.iter() {
        if out.last().is_none_or(|&prev| (v - prev).abs() > 1e-9) {
            out.push(v);
        }
    }
    *vals = out;
}

/// Decompose a wall `[0, length] x [0, height]` minus `openings` into minimal front/back
/// rectangles and merged boundary/reveal quads.
pub fn decompose_wall(
    wall_label: &str,
    length: f64,
    height: f64,
    openings: &[ResolvedOpening],
) -> Result<(Vec<[f64; 4]>, Vec<WallSideQuad>), String> {
    let mut us = Vec::with_capacity(2 + openings.len() * 2);
    let mut vs = Vec::with_capacity(2 + openings.len() * 2);
    us.push(0.0);
    us.push(length);
    vs.push(0.0);
    vs.push(height);
    for op in openings {
        us.push(op.u_min);
        us.push(op.u_max);
        vs.push(op.v_min);
        vs.push(op.v_max);
        if op.is_arched() {
            us.push(op.u_mid());
            vs.push(op.v_spring());
        }
    }
    dedup_sorted(&mut us);
    dedup_sorted(&mut vs);

    let nu = us.len() - 1;
    let nv = vs.len() - 1;
    let mut solid = vec![vec![true; nv]; nu];
    let mut any_solid = false;

    for iu in 0..nu {
        let um = 0.5 * (us[iu] + us[iu + 1]);
        for iv in 0..nv {
            let vm = 0.5 * (vs[iv] + vs[iv + 1]);
            let in_opening = openings
                .iter()
                .any(|op| um > op.u_min && um < op.u_max && vm > op.v_min && vm < op.v_max);
            if in_opening {
                solid[iu][iv] = false;
            } else {
                any_solid = true;
            }
        }
    }

    if !any_solid && !openings.iter().any(ResolvedOpening::is_arched) {
        return Err(format!(
            "{wall_label}: openings cover the entire wall, leaving no solid geometry"
        ));
    }

    // Greedy maximal rectangle merging for front/back wall faces.
    // When any opening is arched, emit unmerged grid cells so every edge shared with an arch
    // spandrel matches vertex-for-vertex with zero T-junctions.
    let any_arched = openings.iter().any(ResolvedOpening::is_arched);
    let mut used = vec![vec![false; nv]; nu];
    let mut face_rects = Vec::new();
    for iv in 0..nv {
        for iu in 0..nu {
            if !solid[iu][iv] || used[iu][iv] {
                continue;
            }
            if any_arched {
                used[iu][iv] = true;
                face_rects.push([us[iu], us[iu + 1], vs[iv], vs[iv + 1]]);
                continue;
            }
            let mut iu_end = iu + 1;
            while iu_end < nu && solid[iu_end][iv] && !used[iu_end][iv] {
                iu_end += 1;
            }
            let mut iv_end = iv + 1;
            'grow_v: while iv_end < nv {
                for k in iu..iu_end {
                    if !solid[k][iv_end] || used[k][iv_end] {
                        break 'grow_v;
                    }
                }
                iv_end += 1;
            }
            for k in iu..iu_end {
                for m in iv..iv_end {
                    used[k][m] = true;
                }
            }
            face_rects.push([us[iu], us[iu_end], vs[iv], vs[iv_end]]);
        }
    }

    // Emit merged boundary & reveal quads along grid lines.
    // For arched openings, the spandrel fills [v_spring, v_max], so vertical jambs along u_min/u_max
    // inside [v_spring, v_max] and the horizontal lintel at v_max inside [u_min, u_max] are internal
    // (solid-to-solid with the spandrel) and must NOT emit interior reveals.
    let mut side_quads = Vec::new();
    let is_spandrel_cell = |iu: usize, iv: usize| -> bool {
        let um = 0.5 * (us[iu] + us[iu + 1]);
        let vm = 0.5 * (vs[iv] + vs[iv + 1]);
        openings.iter().any(|op| {
            op.is_arched()
                && um > op.u_min
                && um < op.u_max
                && vm > op.v_spring()
                && vm < op.v_max
        })
    };

    // Vertical grid lines (constant u = us[k])
    for k in 0..=nu {
        let mut iv = 0;
        while iv < nv {
            let left_solid = k > 0 && (solid[k - 1][iv] || is_spandrel_cell(k - 1, iv));
            let right_solid = k < nu && (solid[k][iv] || is_spandrel_cell(k, iv));
            if left_solid != right_solid {
                let dir = if left_solid {
                    WallSideDir::PosU
                } else {
                    WallSideDir::NegU
                };
                let start_iv = iv;
                iv += 1;
                while !any_arched && iv < nv {
                    let ls = k > 0 && (solid[k - 1][iv] || is_spandrel_cell(k - 1, iv));
                    let rs = k < nu && (solid[k][iv] || is_spandrel_cell(k, iv));
                    if ls == left_solid && rs == right_solid {
                        iv += 1;
                    } else {
                        break;
                    }
                }
                side_quads.push(WallSideQuad {
                    dir,
                    fixed: us[k],
                    span0: vs[start_iv],
                    span1: vs[iv],
                });
            } else {
                iv += 1;
            }
        }
    }

    // Horizontal grid lines (constant v = vs[k])
    for k in 0..=nv {
        let mut iu = 0;
        while iu < nu {
            let below_solid = k > 0 && (solid[iu][k - 1] || is_spandrel_cell(iu, k - 1));
            let above_solid = k < nv && (solid[iu][k] || is_spandrel_cell(iu, k));
            if below_solid != above_solid {
                // Skip the internal horizontal edge at v_spring between opening air and spandrel
                // (the curved arch reveal closes that boundary instead!)
                let is_arch_spring_line = k > 0
                    && k < nv
                    && !solid[iu][k - 1]
                    && !is_spandrel_cell(iu, k - 1)
                    && is_spandrel_cell(iu, k);
                if is_arch_spring_line {
                    iu += 1;
                    continue;
                }
                let dir = if below_solid {
                    WallSideDir::PosV
                } else {
                    WallSideDir::NegV
                };
                let start_iu = iu;
                iu += 1;
                while !any_arched && iu < nu {
                    let bs = k > 0 && (solid[iu][k - 1] || is_spandrel_cell(iu, k - 1));
                    let as_ = k < nv && (solid[iu][k] || is_spandrel_cell(iu, k));
                    let next_spring = k > 0
                        && k < nv
                        && !solid[iu][k - 1]
                        && !is_spandrel_cell(iu, k - 1)
                        && is_spandrel_cell(iu, k);
                    if bs == below_solid && as_ == above_solid && !next_spring {
                        iu += 1;
                    } else {
                        break;
                    }
                }
                side_quads.push(WallSideQuad {
                    dir,
                    fixed: vs[k],
                    span0: us[start_iu],
                    span1: us[iu],
                });
            } else {
                iu += 1;
            }
        }
    }

    Ok((face_rects, side_quads))
}

/// Subtract open intervals from `[lo, hi]` and return remaining solid intervals longer than `min_len`.
fn subtract_intervals(lo: f64, hi: f64, cuts: &[(f64, f64)], min_len: f64) -> Vec<(f64, f64)> {
    let mut segs = vec![(lo, hi)];
    for &(c0, c1) in cuts {
        let mut next = Vec::with_capacity(segs.len() + 1);
        for (a, b) in segs {
            if c1 <= a + 1e-9 || c0 >= b - 1e-9 {
                next.push((a, b));
            } else {
                if c0 > a + min_len {
                    next.push((a, c0));
                }
                if c1 < b - min_len {
                    next.push((c1, b));
                }
            }
        }
        segs = next;
    }
    segs.into_iter().filter(|&(a, b)| b - a > min_len).collect()
}

/// Build a Group of individual board Parts along `start -> end`, cut around `openings`.
#[allow(clippy::too_many_arguments)]
pub fn build_boards_group(
    start: Vec3,
    end: Vec3,
    height: f64,
    thickness: f64,
    board_width: f64,
    colors: Vec<Color>,
    run: BoardRun,
    gap: f64,
    openings: &[Opening],
    jitter: f64,
    ragged: f64,
    seed: i64,
    name: String,
) -> Result<Group, String> {
    validate_name("name", &name)?;
    validate_positive_finite("height", height)?;
    validate_positive_finite("thickness", thickness)?;
    validate_positive_finite("board_width", board_width)?;
    validate_finite("gap", gap)?;
    if gap < 0.0 {
        return Err(format!("gap: invalid value {gap}; must be >= 0"));
    }
    validate_finite("jitter", jitter)?;
    if jitter < 0.0 {
        return Err(format!("jitter: invalid value {jitter}; must be >= 0"));
    }
    validate_finite("ragged", ragged)?;
    if ragged < 0.0 {
        return Err(format!("ragged: invalid value {ragged}; must be >= 0"));
    }
    if colors.is_empty() {
        return Err("colors: must contain at least one colour".to_string());
    }

    let (u, v, f, length) = compute_wall_frame("boards", start, end)?;
    let wall_label = format!("boards {name:?}");
    let resolved_openings = resolve_openings(&wall_label, length, height, openings)?;
    let rot = Mat3::from_columns(u, v, f);
    let mut rng = DetRng::new(seed);

    let span = match run {
        BoardRun::Up => length,
        BoardRun::Along => height,
    };
    let step = board_width + gap;
    let mut strips: Vec<(f64, f64)> = Vec::new();
    let mut pos = 0.0;
    while pos < span - 1e-6 {
        let hi = (pos + board_width).min(span);
        if hi - pos > 1e-4 {
            strips.push((pos, hi));
        }
        pos += step;
    }

    let color_indices = rng.shade_indices(colors.len(), strips.len());
    let mut pieces: Vec<(f64, f64, f64, f64, f64, Color)> = Vec::new(); // (u0, u1, v0, v1, out_j, color)
    const MIN_PIECE: f64 = 1e-4;

    match run {
        BoardRun::Up => {
            for (idx, &(u0, u1)) in strips.iter().enumerate() {
                let col = colors[color_indices[idx]].clone();
                let out_j = if jitter > 0.0 {
                    rng.uniform(-jitter, jitter)
                } else {
                    0.0
                };
                let top_drop = if ragged > 0.0 {
                    rng.uniform(0.0, ragged)
                } else {
                    0.0
                };
                let board_top = (height - top_drop).max(MIN_PIECE);

                // Split strip horizontally at any opening vertical edge strictly inside (u0, u1)
                let mut sub_us = vec![u0, u1];
                for op in &resolved_openings {
                    if op.u_min > u0 + MIN_PIECE && op.u_min < u1 - MIN_PIECE {
                        sub_us.push(op.u_min);
                    }
                    if op.u_max > u0 + MIN_PIECE && op.u_max < u1 - MIN_PIECE {
                        sub_us.push(op.u_max);
                    }
                }
                dedup_sorted(&mut sub_us);

                for win in sub_us.windows(2) {
                    let su0 = win[0];
                    let su1 = win[1];
                    if su1 - su0 <= MIN_PIECE {
                        continue;
                    }
                    let um = 0.5 * (su0 + su1);
                    let v_cuts: Vec<(f64, f64)> = resolved_openings
                        .iter()
                        .filter(|op| um > op.u_min && um < op.u_max)
                        .map(|op| {
                            let arch_top = if op.is_arched() {
                                // Use the higher arch height across the board's width so no board
                                // corner pokes down into the arched opening.
                                let t0 = op.arch_top_at(su0.clamp(op.u_min, op.u_max));
                                let t1 = op.arch_top_at(su1.clamp(op.u_min, op.u_max));
                                let tm = op.arch_top_at(um);
                                t0.max(t1).max(tm)
                            } else {
                                op.v_max
                            };
                            // If opening reaches wall top, cut all the way past top_jitter too
                            let vmax = if arch_top >= height - 1e-6 {
                                board_top.max(arch_top) + 1.0
                            } else {
                                arch_top
                            };
                            (op.v_min, vmax)
                        })
                        .collect();
                    for (sv0, sv1) in subtract_intervals(0.0, board_top, &v_cuts, MIN_PIECE) {
                        pieces.push((su0, su1, sv0, sv1, out_j, col.clone()));
                    }
                }
            }
        }
        BoardRun::Along => {
            for (idx, &(v0, v1)) in strips.iter().enumerate() {
                let col = colors[color_indices[idx]].clone();
                let out_j = if jitter > 0.0 {
                    rng.uniform(-jitter, jitter)
                } else {
                    0.0
                };
                let top_drop = if ragged > 0.0 {
                    rng.uniform(0.0, ragged.min((v1 - v0) * 0.5))
                } else {
                    0.0
                };
                let strip_top = (v1 - top_drop).max(v0 + MIN_PIECE);

                let mut sub_vs = vec![v0, strip_top];
                for op in &resolved_openings {
                    if op.v_min > v0 + MIN_PIECE && op.v_min < strip_top - MIN_PIECE {
                        sub_vs.push(op.v_min);
                    }
                    if op.v_max > v0 + MIN_PIECE && op.v_max < strip_top - MIN_PIECE {
                        sub_vs.push(op.v_max);
                    }
                }
                dedup_sorted(&mut sub_vs);

                for win in sub_vs.windows(2) {
                    let sv0 = win[0];
                    let sv1 = win[1];
                    if sv1 - sv0 <= MIN_PIECE {
                        continue;
                    }
                    let vm = 0.5 * (sv0 + sv1);
                    let u_cuts: Vec<(f64, f64)> = resolved_openings
                        .iter()
                        .filter_map(|op| {
                            if vm <= op.v_min || vm >= op.v_max {
                                return None;
                            }
                            if op.is_arched() {
                                // Use the wider horizontal arch span at sv0/sv1/vm so no board juts into the arch.
                                let s0 = op.arch_u_span_at(sv0.max(op.v_min + 1e-6).min(op.v_max - 1e-6));
                                let s1 = op.arch_u_span_at(sv1.max(op.v_min + 1e-6).min(op.v_max - 1e-6));
                                let sm = op.arch_u_span_at(vm);
                                let mut lo = f64::INFINITY;
                                let mut hi = f64::NEG_INFINITY;
                                for span in [s0, s1, sm].into_iter().flatten() {
                                    lo = lo.min(span.0);
                                    hi = hi.max(span.1);
                                }
                                if lo < hi { Some((lo, hi)) } else { None }
                            } else {
                                Some((op.u_min, op.u_max))
                            }
                        })
                        .collect();
                    for (su0, su1) in subtract_intervals(0.0, length, &u_cuts, MIN_PIECE) {
                        pieces.push((su0, su1, sv0, sv1, out_j, col.clone()));
                    }
                }
            }
        }
    }

    if pieces.is_empty() {
        return Err(format!(
            "{wall_label}: openings remove every board, leaving no geometry"
        ));
    }

    let mut children = Vec::with_capacity(pieces.len());
    for (i, (u0, u1, v0, v1, out_j, col)) in pieces.into_iter().enumerate() {
        let bw = u1 - u0;
        let bh = v1 - v0;
        let uc = 0.5 * (u0 + u1);
        let vc = 0.5 * (v0 + v1);
        let center = start
            .add(u.scale(uc))
            .add(v.scale(vc))
            .add(f.scale(out_j));
        let part = Part {
            name: Some(format!("{name}_{}", i + 1)),
            kind: PartKind::Box,
            primitive: Primitive::Box {
                width: bw,
                height: bh,
                depth: thickness,
                taper: (1.0, 1.0),
                bevel: None,
                round: false,
                wall: None,
                open: None,
            },
            color: col,
            transform: RigidTransform {
                rot,
                translation: center,
            },
            joint: None,
            texture: None,
            material: None,
            baked_materials: Vec::new(),
            baked_tri_materials: Vec::new(),
            from_copy_op: false,
            is_mirrored_copy: false,
            deforms: Vec::new(),
            smooth_crease: None,
            skin_binding: None,
            detail_tag: DetailTag::Main,
            outline: OutlineOverride::Inherit,
            glow: None,
            needs_general_unwrap: false,
            is_displaced: false,
            split_volume_ratio: None,
            bake_source: None,
            soft_covers: Vec::new(),
            cover_shell: None,
            baked_meta: None,
            decals: Vec::new(),
            stains: Vec::new(),
            auto_far_budget: None,
            game: crate::scene::PartGameMeta::fresh(),
        };
        children.push(SceneNode::Part(part));
    }

    Group::new(name, children)
}

/// Build an extruded prism whose 2D profile lies in `(s_dir, +Y)` and extrudes along `r_dir`
/// from `r_center - r_len/2` to `r_center + r_len/2`.
#[allow(clippy::too_many_arguments)]
fn make_oriented_prism(
    profile_sy: &[(f64, f64)],
    extrude_len: f64,
    s_origin: Vec3,
    s_dir: Vec3,
    r_dir: Vec3,
    color: Color,
    name: String,
) -> Result<Part, String> {
    let raw = Part::new_extrude(profile_sy, extrude_len, color, Some(name))?;
    // Part::new_extrude centres the 2D outline at (0, 0) in local (X, Y) and Z in [-len/2, +len/2].
    let mut min_s = f64::INFINITY;
    let mut max_s = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for &(s, y) in profile_sy {
        if s < min_s {
            min_s = s;
        }
        if s > max_s {
            max_s = s;
        }
        if y < min_y {
            min_y = y;
        }
        if y > max_y {
            max_y = y;
        }
    }
    let cs = 0.5 * (min_s + max_s);
    let cy = 0.5 * (min_y + max_y);

    // Ensure right-handed orthonormal frame (x_col, y_col, z_col) where x_col = ±s_dir, y_col = +Y, z_col = r_dir.
    let y_col = Vec3::new(0.0, 1.0, 0.0);
    let z_col = r_dir.normalize();
    let x_col = y_col.cross(z_col).normalize();
    let s_sign = if x_col.dot(s_dir) >= 0.0 { 1.0 } else { -1.0 };

    // If s_sign < 0, we mirror local X in the profile so s_dir maps to local +X cleanly without reflection!
    let part = if s_sign < 0.0 {
        let flipped: Vec<(f64, f64)> = profile_sy.iter().map(|&(s, y)| (-s, y)).collect();
        let name_str = raw.name.clone();
        Part::new_extrude(&flipped, extrude_len, raw.color.clone(), name_str)?
    } else {
        raw
    };

    let rot = Mat3::from_columns(x_col, y_col, z_col);
    let center = s_origin
        .add(s_dir.scale(cs))
        .add(Vec3::new(0.0, cy, 0.0));

    Ok(Part {
        transform: RigidTransform {
            rot,
            translation: center,
        },
        ..part
    })
}

/// Build a gable or shed roof sitting on top of `on_bounds`, with optional shingle courses and gables.
#[allow(clippy::too_many_arguments)]
pub fn build_roof_group(
    on_bounds: Aabb,
    pitch: f64,
    thickness: f64,
    color: Color,
    overhang: f64,
    eaves: Option<f64>,
    ridge: Direction,
    kind: RoofKind,
    high: Direction,
    courses: usize,
    colors: Option<Vec<Color>>,
    jitter: f64,
    gables: Option<Color>,
    seed: i64,
    name: String,
) -> Result<Group, String> {
    validate_name("name", &name)?;
    validate_positive_finite("pitch", pitch)?;
    if pitch >= 85.0 {
        return Err(format!(
            "pitch: invalid value {pitch}; must be > 0 and < 85 degrees"
        ));
    }
    validate_positive_finite("thickness", thickness)?;
    validate_finite("overhang", overhang)?;
    if overhang < 0.0 {
        return Err(format!("overhang: invalid value {overhang}; must be >= 0"));
    }
    let eaves_val = match eaves {
        Some(e) => {
            validate_finite("eaves", e)?;
            if e < 0.0 {
                return Err(format!("eaves: invalid value {e}; must be >= 0"));
            }
            e
        }
        None => overhang,
    };
    validate_finite("jitter", jitter)?;
    if jitter < 0.0 {
        return Err(format!("jitter: invalid value {jitter}; must be >= 0"));
    }

    let course_colors = match colors {
        Some(cs) => {
            if cs.is_empty() {
                return Err("colors: must contain at least one colour".to_string());
            }
            cs
        }
        None => vec![color.clone()],
    };

    let (bx, _by, bz) = on_bounds.size();
    let cx = 0.5 * (on_bounds.min.x + on_bounds.max.x);
    let cz = 0.5 * (on_bounds.min.z + on_bounds.max.z);
    let y_base = on_bounds.max.y;

    let rad = pitch.to_radians();
    let tan_p = rad.tan();
    let cos_p = rad.cos();
    let v_thick = thickness / cos_p;
    let mut rng = DetRng::new(seed);

    let mut children: Vec<SceneNode> = Vec::new();
    let ridge_line: (Vec3, Vec3);

    match kind {
        RoofKind::Gable => {
            let (r_dir, s_dir, l_base, w_base, pos_slope_word, neg_slope_word, pos_gable_word, neg_gable_word) =
                match ridge {
                    Direction::Left | Direction::Right => (
                        Vec3::new(1.0, 0.0, 0.0),  // ridge along +X (left)
                        Vec3::new(0.0, 0.0, 1.0),  // slopes face +Z (front) and -Z (back)
                        bx,
                        bz,
                        "front",
                        "back",
                        "left",
                        "right",
                    ),
                    Direction::Front | Direction::Back => (
                        Vec3::new(0.0, 0.0, 1.0),  // ridge along +Z (front)
                        Vec3::new(1.0, 0.0, 0.0),  // slopes face +X (left) and -X (right)
                        bz,
                        bx,
                        "left",
                        "right",
                        "front",
                        "back",
                    ),
                    Direction::Up | Direction::Down => {
                        return Err(
                            "ridge: must be a horizontal direction ('left', 'right', 'front', or 'back')"
                                .to_string(),
                        );
                    }
                };

            let half_span = w_base * 0.5;
            let run_s = half_span + eaves_val;
            let l_total = l_base + 2.0 * overhang;
            let y_ridge_under = y_base + half_span * tan_p;
            let y_eave_under = y_base - eaves_val * tan_p;
            let y_ridge_top = y_ridge_under + v_thick;
            let base_origin = Vec3::new(cx, 0.0, cz);

            let half_l = l_total * 0.5;
            let r_p0 = base_origin
                .add(r_dir.scale(-half_l))
                .add(Vec3::new(0.0, y_ridge_top, 0.0));
            let r_p1 = base_origin
                .add(r_dir.scale(half_l))
                .add(Vec3::new(0.0, y_ridge_top, 0.0));
            ridge_line = (r_p0, r_p1);

            for &(sign, slope_word) in &[(1.0_f64, pos_slope_word), (-1.0_f64, neg_slope_word)] {
                let slope_name = format!("{name}_{slope_word}");
                let slope_s_dir = s_dir.scale(sign);

                if courses == 0 {
                    let profile = [
                        (0.0, y_ridge_under),
                        (run_s, y_eave_under),
                        (run_s, y_eave_under + v_thick),
                        (0.0, y_ridge_top),
                    ];
                    let part = make_oriented_prism(
                        &profile,
                        l_total,
                        base_origin,
                        slope_s_dir,
                        r_dir,
                        color.clone(),
                        slope_name,
                    )?;
                    children.push(SceneNode::Part(part));
                } else {
                    let c_indices = rng.shade_indices(course_colors.len(), courses);
                    let mut course_nodes = Vec::with_capacity(courses);
                    let step_s = run_s / (courses as f64);
                    for i in 0..courses {
                        // i = 0 is bottom/eave course, i = courses - 1 is top/ridge course
                        let s_lo = run_s * ((courses - 1 - i) as f64) / (courses as f64);
                        let nominal_hi = run_s * ((courses - i) as f64) / (courses as f64);
                        let edge_j = if jitter > 0.0 {
                            let max_j = jitter.min(step_s * 0.35);
                            rng.uniform(-max_j, max_j)
                        } else {
                            0.0
                        };
                        let thick_j = if jitter > 0.0 {
                            rng.uniform(-jitter * 0.3, jitter * 0.3)
                        } else {
                            0.0
                        };
                        let s_hi = (nominal_hi + edge_j).max(s_lo + step_s * 0.25);
                        let y_lo = y_ridge_under - s_lo * tan_p;
                        let y_hi = y_ridge_under - s_hi * tan_p;
                        let top_t = if i + 1 == courses {
                            v_thick
                        } else {
                            (v_thick * 0.72).max(1e-4)
                        };
                        let butt_t = (v_thick * 1.32 + thick_j).max(top_t + 1e-4);

                        let profile = [
                            (s_lo, y_lo),
                            (s_hi, y_hi),
                            (s_hi, y_hi + butt_t),
                            (s_lo, y_lo + top_t),
                        ];
                        let part = make_oriented_prism(
                            &profile,
                            l_total,
                            base_origin,
                            slope_s_dir,
                            r_dir,
                            course_colors[c_indices[i]].clone(),
                            format!("{slope_name}_{}", i + 1),
                        )?;
                        course_nodes.push(SceneNode::Part(part));
                    }
                    children.push(SceneNode::Group(Group::new(slope_name, course_nodes)?));
                }
            }

            if let Some(gable_color) = gables {
                let gable_t = (l_base * 0.08).clamp(0.04, 0.20).min(l_base * 0.45);
                let tri_profile = [
                    (-half_span, y_base),
                    (half_span, y_base),
                    (0.0, y_ridge_under),
                ];
                for &(sign, g_word) in &[(1.0_f64, pos_gable_word), (-1.0_f64, neg_gable_word)] {
                    let g_offset = sign * (l_base * 0.5 - gable_t * 0.5);
                    let g_origin = base_origin.add(r_dir.scale(g_offset));
                    let gable_part = make_oriented_prism(
                        &tri_profile,
                        gable_t,
                        g_origin,
                        s_dir,
                        r_dir,
                        gable_color.clone(),
                        format!("{name}_gable_{g_word}"),
                    )?;
                    children.push(SceneNode::Part(gable_part));
                }
            }
        }
        RoofKind::Shed => {
            // `high` points toward the high edge; `s_dir` points down-slope toward the low eave.
            let (s_dir, r_dir, span_s, span_r, pos_gable_word, neg_gable_word, high_word) =
                match high {
                    Direction::Back => (
                        Vec3::new(0.0, 0.0, 1.0),   // slopes down toward front (+Z)
                        Vec3::new(1.0, 0.0, 0.0),   // high edge runs left-right (+X)
                        bz,
                        bx,
                        "left",
                        "right",
                        "back",
                    ),
                    Direction::Front => (
                        Vec3::new(0.0, 0.0, -1.0),  // slopes down toward back (-Z)
                        Vec3::new(1.0, 0.0, 0.0),
                        bz,
                        bx,
                        "left",
                        "right",
                        "front",
                    ),
                    Direction::Right => (
                        Vec3::new(1.0, 0.0, 0.0),   // slopes down toward left (+X)
                        Vec3::new(0.0, 0.0, 1.0),
                        bx,
                        bz,
                        "front",
                        "back",
                        "right",
                    ),
                    Direction::Left => (
                        Vec3::new(-1.0, 0.0, 0.0),  // slopes down toward right (-X)
                        Vec3::new(0.0, 0.0, 1.0),
                        bx,
                        bz,
                        "front",
                        "back",
                        "left",
                    ),
                    Direction::Up | Direction::Down => {
                        return Err(
                            "high: must be a horizontal direction ('back', 'front', 'left', or 'right')"
                                .to_string(),
                        );
                    }
                };

            let half_s = span_s * 0.5;
            let l_total = span_r + 2.0 * overhang;
            // s = -half_s is high wall edge, s = +half_s is low wall edge (where underside hits y_base)
            let s_high_edge = -(half_s + eaves_val);
            let s_low_edge = half_s + eaves_val;
            let y_under = |s: f64| -> f64 { y_base + (half_s - s) * tan_p };
            let y_high_top = y_under(s_high_edge) + v_thick;
            let base_origin = Vec3::new(cx, 0.0, cz);

            let half_l = l_total * 0.5;
            let r_p0 = base_origin
                .add(s_dir.scale(s_high_edge))
                .add(r_dir.scale(-half_l))
                .add(Vec3::new(0.0, y_high_top, 0.0));
            let r_p1 = base_origin
                .add(s_dir.scale(s_high_edge))
                .add(r_dir.scale(half_l))
                .add(Vec3::new(0.0, y_high_top, 0.0));
            ridge_line = (r_p0, r_p1);

            let slope_name = format!("{name}_slope");
            if courses == 0 {
                let profile = [
                    (s_high_edge, y_under(s_high_edge)),
                    (s_low_edge, y_under(s_low_edge)),
                    (s_low_edge, y_under(s_low_edge) + v_thick),
                    (s_high_edge, y_under(s_high_edge) + v_thick),
                ];
                let part = make_oriented_prism(
                    &profile,
                    l_total,
                    base_origin,
                    s_dir,
                    r_dir,
                    color.clone(),
                    slope_name,
                )?;
                children.push(SceneNode::Part(part));
            } else {
                let c_indices = rng.shade_indices(course_colors.len(), courses);
                let mut course_nodes = Vec::with_capacity(courses);
                let total_run = s_low_edge - s_high_edge;
                let step_s = total_run / (courses as f64);
                for i in 0..courses {
                    let s_lo = s_high_edge + total_run * ((courses - 1 - i) as f64) / (courses as f64);
                    let nominal_hi = s_high_edge + total_run * ((courses - i) as f64) / (courses as f64);
                    let edge_j = if jitter > 0.0 {
                        let max_j = jitter.min(step_s * 0.35);
                        rng.uniform(-max_j, max_j)
                    } else {
                        0.0
                    };
                    let thick_j = if jitter > 0.0 {
                        rng.uniform(-jitter * 0.3, jitter * 0.3)
                    } else {
                        0.0
                    };
                    let s_hi = (nominal_hi + edge_j).max(s_lo + step_s * 0.25);
                    let y_lo = y_under(s_lo);
                    let y_hi = y_under(s_hi);
                    let top_t = if i + 1 == courses {
                        v_thick
                    } else {
                        (v_thick * 0.72).max(1e-4)
                    };
                    let butt_t = (v_thick * 1.32 + thick_j).max(top_t + 1e-4);

                    let profile = [
                        (s_lo, y_lo),
                        (s_hi, y_hi),
                        (s_hi, y_hi + butt_t),
                        (s_lo, y_lo + top_t),
                    ];
                    let part = make_oriented_prism(
                        &profile,
                        l_total,
                        base_origin,
                        s_dir,
                        r_dir,
                        course_colors[c_indices[i]].clone(),
                        format!("{slope_name}_{}", i + 1),
                    )?;
                    course_nodes.push(SceneNode::Part(part));
                }
                children.push(SceneNode::Group(Group::new(slope_name, course_nodes)?));
            }

            if let Some(gable_color) = gables {
                let gable_t = (span_r * 0.08).clamp(0.04, 0.20).min(span_r * 0.45);
                let y_high_wall = y_under(-half_s);
                let tri_profile = [
                    (-half_s, y_base),
                    (half_s, y_base),
                    (-half_s, y_high_wall),
                ];
                for &(sign, g_word) in &[(1.0_f64, pos_gable_word), (-1.0_f64, neg_gable_word)] {
                    let g_offset = sign * (span_r * 0.5 - gable_t * 0.5);
                    let g_origin = base_origin.add(r_dir.scale(g_offset));
                    let gable_part = make_oriented_prism(
                        &tri_profile,
                        gable_t,
                        g_origin,
                        s_dir,
                        r_dir,
                        gable_color.clone(),
                        format!("{name}_gable_{g_word}"),
                    )?;
                    children.push(SceneNode::Part(gable_part));
                }
                // High-side riser closing the tall edge between y_base and roof underside
                let riser_h = y_high_wall - y_base;
                if riser_h > 1e-4 {
                    let riser_t = (span_s * 0.08).clamp(0.04, 0.20).min(span_s * 0.45);
                    let riser_offset = -(half_s - riser_t * 0.5);
                    let riser_center = base_origin
                        .add(s_dir.scale(riser_offset))
                        .add(Vec3::new(0.0, y_base + riser_h * 0.5, 0.0));
                    let y_col = Vec3::new(0.0, 1.0, 0.0);
                    let z_col = s_dir.normalize();
                    let x_col = y_col.cross(z_col).normalize();
                    let riser = Part {
                        name: Some(format!("{name}_gable_{high_word}")),
                        kind: PartKind::Box,
                        primitive: Primitive::Box {
                            width: span_r,
                            height: riser_h,
                            depth: riser_t,
                            taper: (1.0, 1.0),
                            bevel: None,
                            round: false,
                            wall: None,
                            open: None,
                        },
                        color: gable_color,
                        transform: RigidTransform {
                            rot: Mat3::from_columns(x_col, y_col, z_col),
                            translation: riser_center,
                        },
                        joint: None,
                        texture: None,
                        material: None,
                        baked_materials: Vec::new(),
                        baked_tri_materials: Vec::new(),
                        from_copy_op: false,
                        is_mirrored_copy: false,
                        deforms: Vec::new(),
                        smooth_crease: None,
                        skin_binding: None,
                        detail_tag: DetailTag::Main,
                        outline: OutlineOverride::Inherit,
                        glow: None,
                        needs_general_unwrap: false,
                        is_displaced: false,
                        split_volume_ratio: None,
                        bake_source: None,
                        soft_covers: Vec::new(),
                        cover_shell: None,
                        baked_meta: None,
                        decals: Vec::new(),
                        stains: Vec::new(),
                        auto_far_budget: None,
                        game: crate::scene::PartGameMeta::fresh(),
                    };
                    children.push(SceneNode::Part(riser));
                }
            }
        }
    }

    let mut group = Group::new(name, children)?;
    group.ridge_line = Some(ridge_line);
    Ok(group)
}
