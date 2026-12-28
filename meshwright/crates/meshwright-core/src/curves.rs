use std::collections::HashMap;
use std::f64::consts::PI;

use crate::math::{
    clean_zero, validate_and_triangulate_polygon, Aabb, Direction, Mat3, RigidTransform, Vec3,
};
use crate::scene::{ChipRole, PartMesh, Triangle};
use crate::uv::box_project_tri;

/// Detail level controlling maximum turn per segment on curved geometry.
/// - Low: 22.5 deg (16 sides around 360 deg, 4 per 90 deg)
/// - Medium (default): 15.0 deg (24 sides around 360 deg, 6 per 90 deg)
/// - High: 7.5 deg (48 sides around 360 deg, 12 per 90 deg)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DetailLevel {
    Low,
    #[default]
    Medium,
    High,
}

impl DetailLevel {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "low" => Ok(Self::Low),
            "medium" => Ok(Self::Medium),
            "high" => Ok(Self::High),
            _ => Err(format!(
                "detail: invalid value {s:?}; expected 'low', 'medium', or 'high'"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }

    /// Maximum allowed turning angle (degrees) per curve segment.
    pub fn max_turn_deg(self) -> f64 {
        match self {
            Self::Low => 22.5,
            Self::Medium => 15.0,
            Self::High => 7.5,
        }
    }

    /// Default number of sides around a full 360-degree circle (always a multiple of 4).
    pub fn circle_sides(self) -> usize {
        match self {
            Self::Low => 16,
            Self::Medium => 24,
            Self::High => 48,
        }
    }

    /// Number of segments for an angular sweep of `angle_deg` degrees.
    pub fn segments_for_angle(self, angle_deg: f64) -> usize {
        (angle_deg.abs() / self.max_turn_deg()).ceil().max(1.0) as usize
    }
}

/// Asset-wide default shading mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShadingMode {
    #[default]
    Flat,
    Smooth,
}

impl ShadingMode {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "flat" => Ok(Self::Flat),
            "smooth" => Ok(Self::Smooth),
            _ => Err(format!(
                "shading: invalid value {s:?}; expected 'flat' or 'smooth'"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Flat => "flat",
            Self::Smooth => "smooth",
        }
    }
}

/// Metadata recorded on curved parts for the `faceted_curve` check.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CurvedSurfaceInfo {
    pub turn_deg: f64,
    pub radius: f64,
}

/// Face specification for hollow boxes/extrusions (`open=`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenFace {
    Top,
    Bottom,
    Front,
    Back,
    Left,
    Right,
}

impl OpenFace {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "top" => Ok(Self::Top),
            "bottom" => Ok(Self::Bottom),
            "front" => Ok(Self::Front),
            "back" => Ok(Self::Back),
            "left" => Ok(Self::Left),
            "right" => Ok(Self::Right),
            _ => Err(format!(
                "open: invalid face {s:?}; expected 'top', 'bottom', 'front', 'back', 'left', or 'right'"
            )),
        }
    }
}

/// A 3D curve/path representation sampled adaptively by the engine.
#[derive(Debug, Clone, PartialEq)]
pub enum PathKind {
    Points {
        points: Vec<Vec3>,
        smooth: bool,
        closed: bool,
    },
    Arc {
        center: Vec3,
        radius: f64,
        e1: Vec3,
        e2: Vec3,
        sweep_rad: f64,
    },
    Ring {
        center: Vec3,
        radius: f64,
        e1: Vec3,
        e2: Vec3,
        axis: Vec3,
    },
    Helix {
        center: Vec3,
        radius: f64,
        height: f64,
        turns: f64,
        e1: Vec3,
        e2: Vec3,
        axis: Vec3,
    },
    Hang {
        start: Vec3,
        end: Vec3,
        sag: f64,
        /// Horizontal unit direction from start to end
        horiz_dir: Vec3,
        /// Horizontal span L
        horiz_len: f64,
        /// Catenary parameters: y(u) = y_offset + a * cosh((u - u0) / a) for u in [-L/2, L/2]
        a: f64,
        u0: f64,
        y_offset: f64,
    },
    Compound {
        segments: Vec<CurvePath>,
    },
    Coil(crate::settle::CoilSpec),
}

#[derive(Debug, Clone, PartialEq)]
pub struct CurvePath {
    pub kind: PathKind,
    /// Precomputed dense arc-length lookup table for accurate `.length`.
    lut_pts: Vec<Vec3>,
    lut_s: Vec<f64>,
    /// Sampled polyline at default `DetailLevel::Medium` with matching arc-length table so
    /// `path.at(t)` lies on the exact curve and parameter that `mw.tube(path, ...)` sweeps.
    sample_pts: Vec<Vec3>,
    sample_s: Vec<f64>,
    sample_total: f64,
    pub total_length: f64,
    pub closed: bool,
}

impl CurvePath {
    fn from_kind(kind: PathKind, closed: bool) -> Result<Self, String> {
        let lut_pts = build_lut_points(&kind);
        if lut_pts.len() < 2 {
            return Err("path: path has degenerate length".to_string());
        }
        let mut lut_s = Vec::with_capacity(lut_pts.len());
        let mut acc = 0.0;
        lut_s.push(0.0);
        for w in lut_pts.windows(2) {
            acc += w[1].sub(w[0]).length();
            lut_s.push(acc);
        }
        if acc <= 1e-12 {
            return Err("path: total path length must be > 0".to_string());
        }
        let mut sample_pts = sample_path_kind(&kind, DetailLevel::Medium);
        if closed && !sample_pts.is_empty() {
            sample_pts.push(sample_pts[0]);
        }
        if sample_pts.len() < 2 {
            sample_pts = lut_pts.clone();
        }
        let mut sample_s = Vec::with_capacity(sample_pts.len());
        let mut s_acc = 0.0;
        sample_s.push(0.0);
        for w in sample_pts.windows(2) {
            s_acc += w[1].sub(w[0]).length();
            sample_s.push(s_acc);
        }
        let sample_total = if s_acc > 1e-12 { s_acc } else { acc };
        Ok(Self {
            kind,
            lut_pts,
            lut_s,
            sample_pts,
            sample_s,
            sample_total,
            total_length: acc,
            closed,
        })
    }

    pub fn from_points(mut points: Vec<Vec3>, smooth: bool, closed: bool) -> Result<Self, String> {
        if closed && points.len() >= 2 {
            if points.first().unwrap().sub(*points.last().unwrap()).length() <= 1e-9 {
                points.pop();
            }
        }
        let min_pts = if closed { 3 } else { 2 };
        if points.len() < min_pts {
            return Err(format!(
                "path: got {} point(s); {} path requires at least {min_pts} distinct points",
                points.len(),
                if closed { "closed" } else { "open" }
            ));
        }
        for i in 0..points.len() {
            let j = (i + 1) % points.len();
            if !closed && j == 0 {
                break;
            }
            if points[j].sub(points[i]).length() <= 1e-9 {
                return Err(format!(
                    "path: duplicate consecutive points at index {i} and {j} ({:?})",
                    points[i]
                ));
            }
        }
        Self::from_kind(
            PathKind::Points {
                points,
                smooth,
                closed,
            },
            closed,
        )
    }

    pub fn new_arc(start: Vec3, through: Vec3, end: Vec3) -> Result<Self, String> {
        let u = through.sub(start);
        let v = end.sub(start);
        if u.length() <= 1e-9 || v.length() <= 1e-9 || end.sub(through).length() <= 1e-9 {
            return Err("arc: start, through, and end must be three distinct points".to_string());
        }
        let cross = u.cross(v);
        let cross_len = cross.length();
        if cross_len <= 1e-10 {
            return Err(
                "arc: start, through, and end are collinear; cannot define a circular arc"
                    .to_string(),
            );
        }

        let u2 = u.dot(u);
        let v2 = v.dot(v);
        let uv = u.dot(v);
        let denom = 2.0 * (u2 * v2 - uv * uv);
        if denom.abs() <= 1e-18 {
            return Err(
                "arc: start, through, and end are nearly collinear; cannot define a circular arc"
                    .to_string(),
            );
        }
        let alpha = v2 * (u2 - uv) / denom;
        let beta = u2 * (v2 - uv) / denom;
        let center = start.add(u.scale(alpha)).add(v.scale(beta));
        let radius = start.sub(center).length();

        let mut n = cross.scale(1.0 / cross_len);
        let e1 = start.sub(center).normalize();
        let mut e2 = n.cross(e1).normalize();

        let angle_of = |p: Vec3, b1: Vec3, b2: Vec3| -> f64 {
            let rel = p.sub(center);
            let mut a = rel.dot(b2).atan2(rel.dot(b1));
            if a <= 0.0 {
                a += 2.0 * PI;
            }
            a
        };

        let mut theta_b = angle_of(through, e1, e2);
        let mut theta_c = angle_of(end, e1, e2);
        if theta_b > theta_c {
            n = n.scale(-1.0);
            e2 = n.cross(e1).normalize();
            theta_b = angle_of(through, e1, e2);
            theta_c = angle_of(end, e1, e2);
        }
        let _ = theta_b;

        Self::from_kind(
            PathKind::Arc {
                center,
                radius,
                e1,
                e2,
                sweep_rad: theta_c,
            },
            false,
        )
    }

    pub fn new_ring(center: Vec3, radius: f64, about: Direction) -> Result<Self, String> {
        if !radius.is_finite() || radius <= 0.0 {
            return Err(format!(
                "radius: invalid value {radius}; must be a finite number > 0"
            ));
        }
        let axis = about.unit_vec();
        let (e1, e2) = circle_basis_for_axis(axis);
        Self::from_kind(
            PathKind::Ring {
                center,
                radius,
                e1,
                e2,
                axis,
            },
            true,
        )
    }

    pub fn new_helix(
        center: Vec3,
        radius: f64,
        height: f64,
        turns: f64,
        about: Direction,
    ) -> Result<Self, String> {
        if !radius.is_finite() || radius <= 0.0 {
            return Err(format!(
                "radius: invalid value {radius}; must be a finite number > 0"
            ));
        }
        if !height.is_finite() {
            return Err(format!(
                "height: invalid value {height}; must be a finite number"
            ));
        }
        if !turns.is_finite() || turns.abs() <= 1e-9 {
            return Err(format!(
                "turns: invalid value {turns}; must be a non-zero finite number"
            ));
        }
        let axis = about.unit_vec();
        let (e1, e2) = circle_basis_for_axis(axis);
        Self::from_kind(
            PathKind::Helix {
                center,
                radius,
                height,
                turns,
                e1,
                e2,
                axis,
            },
            false,
        )
    }

    pub fn new_hang(start: Vec3, end: Vec3, sag: f64) -> Result<Self, String> {
        if !sag.is_finite() || sag <= 0.0 {
            return Err(format!(
                "sag: invalid value {sag}; must be a finite number > 0"
            ));
        }
        let dx = end.x - start.x;
        let dz = end.z - start.z;
        let horiz_len = (dx * dx + dz * dz).sqrt();
        if !horiz_len.is_finite() || horiz_len <= 1e-6 {
            return Err(
                "hang: start and end must have non-zero horizontal separation".to_string(),
            );
        }
        let horiz_dir = Vec3::new(dx / horiz_len, 0.0, dz / horiz_len);
        let dy = end.y - start.y;
        let y_mid = 0.5 * (start.y + end.y);
        let h = 0.5 * horiz_len;

        // Solve f(a) = a * sqrt(1 + (dy / (2*a*sinh(h/a)))^2) * (cosh(h/a) - 1) - sag = 0
        // f(a) is strictly decreasing on (0, +inf) with f(0+) = +inf and f(+inf) = -sag < 0.
        let eval_f = |a: f64| -> f64 {
            let x = h / a;
            if x > 500.0 {
                return f64::INFINITY;
            }
            let sh = x.sinh();
            let ch_m1 = x.cosh() - 1.0;
            let sinh_u0 = if dy.abs() <= 1e-15 {
                0.0
            } else {
                -dy / (2.0 * a * sh)
            };
            let cosh_u0 = (1.0 + sinh_u0 * sinh_u0).sqrt();
            a * cosh_u0 * ch_m1 - sag
        };

        let mut a_lo = (h * h / (2.0 * sag)).max(1e-6);
        let mut a_hi = a_lo;
        while eval_f(a_lo) <= 0.0 && a_lo > 1e-9 {
            a_lo *= 0.5;
        }
        while eval_f(a_hi) >= 0.0 && a_hi < 1e9 {
            a_hi *= 2.0;
        }
        for _ in 0..90 {
            let mid = 0.5 * (a_lo + a_hi);
            if eval_f(mid) > 0.0 {
                a_lo = mid;
            } else {
                a_hi = mid;
            }
        }
        let a = 0.5 * (a_lo + a_hi);
        let sinh_u0 = if dy.abs() <= 1e-15 {
            0.0
        } else {
            -dy / (2.0 * a * (h / a).sinh())
        };
        let u0 = a * sinh_u0.asinh();
        let y_offset = y_mid - sag - a * (u0 / a).cosh();

        Self::from_kind(
            PathKind::Hang {
                start,
                end,
                sag,
                horiz_dir,
                horiz_len,
                a,
                u0,
                y_offset,
            },
            false,
        )
    }

    pub fn new_coil(spec: crate::settle::CoilSpec) -> Result<Self, String> {
        spec.validate()?;
        Self::from_kind(PathKind::Coil(spec), false)
    }

    pub fn coil_spec(&self) -> Option<&crate::settle::CoilSpec> {
        match &self.kind {
            PathKind::Coil(c) => Some(c),
            _ => None,
        }
    }

    pub fn then(&self, other: &CurvePath) -> Result<Self, String> {
        if self.closed {
            return Err("then: cannot chain after a closed path".to_string());
        }
        if other.closed {
            return Err("then: cannot chain a closed path".to_string());
        }
        let p_end = self.end_point();
        let p_start = other.start_point();
        let gap = p_end.sub(p_start).length();
        if gap > 0.001 + 1e-9 {
            return Err(format!(
                "then: end of first path ({:?}) and start of next path ({:?}) are {:.4} m apart (limit 0.001 m)",
                p_end.rounded4(),
                p_start.rounded4(),
                gap
            ));
        }

        let mut segments = Vec::new();
        match &self.kind {
            PathKind::Compound { segments: segs } => segments.extend(segs.iter().cloned()),
            _ => segments.push(self.clone()),
        }
        match &other.kind {
            PathKind::Compound { segments: segs } => segments.extend(segs.iter().cloned()),
            _ => segments.push(other.clone()),
        }
        Self::from_kind(PathKind::Compound { segments }, false)
    }

    pub fn start_point(&self) -> Vec3 {
        self.lut_pts[0]
    }

    pub fn end_point(&self) -> Vec3 {
        *self.lut_pts.last().unwrap()
    }

    pub fn length(&self) -> f64 {
        self.total_length
    }

    pub fn at(&self, fraction: f64) -> Result<Vec3, String> {
        let f = validate_fraction("fraction", fraction)?;
        let target_s = f * self.sample_total;
        let idx = find_lut_index(&self.sample_s, target_s);
        let s0 = self.sample_s[idx];
        let s1 = self.sample_s[idx + 1];
        let t = if (s1 - s0).abs() > 1e-15 {
            ((target_s - s0) / (s1 - s0)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let p0 = self.sample_pts[idx];
        let p1 = self.sample_pts[idx + 1];
        Ok(p0.add(p1.sub(p0).scale(t)))
    }

    pub fn direction(&self, fraction: f64) -> Result<Vec3, String> {
        let f = validate_fraction("fraction", fraction)?;
        match &self.kind {
            PathKind::Arc {
                e1, e2, sweep_rad, ..
            } => {
                let a = f * sweep_rad;
                Ok(e1.scale(-a.sin()).add(e2.scale(a.cos())).normalize())
            }
            PathKind::Ring { e1, e2, .. } => {
                let a = f * 2.0 * PI;
                Ok(e1.scale(-a.sin()).add(e2.scale(a.cos())).normalize())
            }
            PathKind::Helix {
                radius,
                height,
                turns,
                e1,
                e2,
                axis,
                ..
            } => {
                let omega = 2.0 * PI * turns;
                let a = f * omega;
                let tan = e1
                    .scale(-radius * omega * a.sin())
                    .add(e2.scale(radius * omega * a.cos()))
                    .add(axis.scale(*height));
                Ok(tan.normalize())
            }
            _ => {
                let target_s = f * self.sample_total;
                let idx = find_lut_index(&self.sample_s, target_s);
                let p0 = self.sample_pts[idx];
                let p1 = self.sample_pts[idx + 1];
                let d = p1.sub(p0);
                if d.length() > 1e-15 {
                    Ok(d.normalize())
                } else {
                    Ok(Vec3::new(0.0, 0.0, 1.0))
                }
            }
        }
    }

    /// Sample this path into a polyline respecting `detail.max_turn_deg()`.
    /// For closed paths, the returned Vec contains `n` distinct points (the loop wraps `n-1 -> 0`).
    pub fn sample(&self, detail: DetailLevel) -> Vec<Vec3> {
        sample_path_kind(&self.kind, detail)
    }

    /// Return an orthonormal parallel-transport frame `(u_across, v_up, t_dir)` at arc-length `fraction`.
    pub fn frame_at(&self, fraction: f64, detail: DetailLevel) -> Result<(Vec3, Vec3, Vec3), String> {
        let f = validate_fraction("fraction", fraction)?;
        let pts = self.sample(detail);
        let frames = compute_parallel_transport_frames(&pts, self.closed, &self.kind);
        let mut s_vals = Vec::with_capacity(pts.len() + usize::from(self.closed));
        s_vals.push(0.0);
        let mut total = 0.0;
        for i in 0..(pts.len() - 1) {
            total += pts[i + 1].sub(pts[i]).length();
            s_vals.push(total);
        }
        if self.closed {
            total += pts[0].sub(*pts.last().unwrap()).length();
            s_vals.push(total);
        }
        let target = f * total;
        let idx = find_lut_index(&s_vals, target);
        let s0 = s_vals[idx];
        let s1 = s_vals[idx + 1];
        let t = if (s1 - s0).abs() > 1e-15 {
            ((target - s0) / (s1 - s0)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let f0 = frames[idx % frames.len()];
        let f1 = frames[(idx + 1) % frames.len()];
        let tangent = self.direction(f)?;
        // Interpolate V and re-orthogonalize against exact tangent
        let v_interp = f0.1.scale(1.0 - t).add(f1.1.scale(t));
        let v_proj = v_interp.sub(tangent.scale(v_interp.dot(tangent)));
        let v = if v_proj.length() > 1e-9 {
            v_proj.normalize()
        } else {
            let ref_up = if tangent.x.abs() < 1e-6 && tangent.z.abs() < 1e-6 {
                Vec3::new(0.0, 0.0, 1.0)
            } else {
                Vec3::new(0.0, 1.0, 0.0)
            };
            ref_up.sub(tangent.scale(ref_up.dot(tangent))).normalize()
        };
        let u = v.cross(tangent).normalize();
        Ok((u, v, tangent))
    }
}

fn validate_fraction(arg_name: &str, f: f64) -> Result<f64, String> {
    if !f.is_finite() {
        return Err(format!(
            "{arg_name}: invalid value {f}; must be a finite number in [0.0, 1.0]"
        ));
    }
    if !(-1e-9..=1.0 + 1e-9).contains(&f) {
        return Err(format!(
            "{arg_name}: invalid value {f}; must be between 0.0 and 1.0"
        ));
    }
    Ok(f.clamp(0.0, 1.0))
}

fn find_lut_index(s: &[f64], target: f64) -> usize {
    let n = s.len();
    if n <= 2 || target <= s[0] {
        return 0;
    }
    if target >= s[n - 1] {
        return n - 2;
    }
    match s.binary_search_by(|v| v.total_cmp(&target)) {
        Ok(i) => i.min(n - 2),
        Err(i) => i.saturating_sub(1).min(n - 2),
    }
}

fn circle_basis_for_axis(axis: Vec3) -> (Vec3, Vec3) {
    let e1 = if axis.x.abs() < 1e-6 && axis.z.abs() < 1e-6 {
        // Vertical axis: start at front (+Z), proceed toward left (+X) for about="up"
        Vec3::new(0.0, 0.0, 1.0)
    } else {
        // Non-vertical axis: start at top (+Y projected perpendicular to axis)
        let world_up = Vec3::new(0.0, 1.0, 0.0);
        world_up.sub(axis.scale(world_up.dot(axis))).normalize()
    };
    let e2 = axis.cross(e1).normalize();
    (e1, e2)
}

/// Evaluate centripetal Catmull-Rom spline (alpha = 0.5) on 4 control points for u in [0, 1].
pub fn catmull_rom_centripetal(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, u: f64) -> Vec3 {
    let d01 = p1.sub(p0).length().sqrt().max(1e-9);
    let d12 = p2.sub(p1).length().sqrt().max(1e-9);
    let d23 = p3.sub(p2).length().sqrt().max(1e-9);
    let t0 = 0.0;
    let t1 = t0 + d01;
    let t2 = t1 + d12;
    let t3 = t2 + d23;
    let t = t1 + u * (t2 - t1);

    let lerp = |a: Vec3, b: Vec3, ta: f64, tb: f64| -> Vec3 {
        let denom = tb - ta;
        if denom.abs() <= 1e-15 {
            return a;
        }
        a.scale((tb - t) / denom).add(b.scale((t - ta) / denom))
    };

    let a1 = lerp(p0, p1, t0, t1);
    let a2 = lerp(p1, p2, t1, t2);
    let a3 = lerp(p2, p3, t2, t3);
    let b1 = lerp(a1, a2, t0, t2);
    let b2 = lerp(a2, a3, t1, t3);
    lerp(b1, b2, t1, t2)
}

fn catmull_rom_quad(points: &[Vec3], seg_idx: usize, closed: bool) -> (Vec3, Vec3, Vec3, Vec3) {
    let n = points.len();
    if closed {
        let p0 = points[(seg_idx + n - 1) % n];
        let p1 = points[seg_idx % n];
        let p2 = points[(seg_idx + 1) % n];
        let p3 = points[(seg_idx + 2) % n];
        (p0, p1, p2, p3)
    } else {
        let p1 = points[seg_idx];
        let p2 = points[seg_idx + 1];
        let p0 = if seg_idx == 0 {
            p1.scale(2.0).sub(p2)
        } else {
            points[seg_idx - 1]
        };
        let p3 = if seg_idx + 2 >= n {
            p2.scale(2.0).sub(p1)
        } else {
            points[seg_idx + 2]
        };
        (p0, p1, p2, p3)
    }
}

fn eval_hang_at_u(
    start: Vec3,
    horiz_dir: Vec3,
    horiz_len: f64,
    a: f64,
    u0: f64,
    y_offset: f64,
    u: f64,
) -> Vec3 {
    let along = u + 0.5 * horiz_len;
    let x = start.x + horiz_dir.x * along;
    let z = start.z + horiz_dir.z * along;
    let y = y_offset + a * ((u - u0) / a).cosh();
    Vec3::new(x, y, z)
}

fn build_lut_points(kind: &PathKind) -> Vec<Vec3> {
    match kind {
        PathKind::Points {
            points,
            smooth,
            closed,
        } => {
            if !smooth || (!closed && points.len() == 2) {
                let mut out = points.clone();
                if *closed {
                    out.push(points[0]);
                }
                return out;
            }
            let num_segs = if *closed { points.len() } else { points.len() - 1 };
            let steps_per_seg = 64_usize;
            let mut out = Vec::with_capacity(num_segs * steps_per_seg + 1);
            for i in 0..num_segs {
                let (p0, p1, p2, p3) = catmull_rom_quad(points, i, *closed);
                for s in 0..steps_per_seg {
                    let u = s as f64 / steps_per_seg as f64;
                    out.push(catmull_rom_centripetal(p0, p1, p2, p3, u));
                }
            }
            out.push(if *closed {
                points[0]
            } else {
                *points.last().unwrap()
            });
            out
        }
        PathKind::Arc {
            center,
            radius,
            e1,
            e2,
            sweep_rad,
        } => {
            let steps = 256_usize;
            (0..=steps)
                .map(|i| {
                    let a = sweep_rad * (i as f64 / steps as f64);
                    center
                        .add(e1.scale(radius * a.cos()))
                        .add(e2.scale(radius * a.sin()))
                })
                .collect()
        }
        PathKind::Ring {
            center,
            radius,
            e1,
            e2,
            ..
        } => {
            let steps = 256_usize;
            (0..=steps)
                .map(|i| {
                    let a = 2.0 * PI * (i as f64 / steps as f64);
                    center
                        .add(e1.scale(radius * a.cos()))
                        .add(e2.scale(radius * a.sin()))
                })
                .collect()
        }
        PathKind::Helix {
            center,
            radius,
            height,
            turns,
            e1,
            e2,
            axis,
        } => {
            let steps = ((turns.abs() * 128.0).ceil() as usize).clamp(128, 2048);
            (0..=steps)
                .map(|i| {
                    let f = i as f64 / steps as f64;
                    let a = 2.0 * PI * turns * f;
                    center
                        .add(e1.scale(radius * a.cos()))
                        .add(e2.scale(radius * a.sin()))
                        .add(axis.scale(height * f))
                })
                .collect()
        }
        PathKind::Hang {
            start,
            horiz_dir,
            horiz_len,
            a,
            u0,
            y_offset,
            ..
        } => {
            let steps = 256_usize;
            let h = 0.5 * horiz_len;
            (0..=steps)
                .map(|i| {
                    let f = i as f64 / steps as f64;
                    let u = -h + horiz_len * f;
                    eval_hang_at_u(*start, *horiz_dir, *horiz_len, *a, *u0, *y_offset, u)
                })
                .collect()
        }
        PathKind::Compound { segments } => {
            let mut out = Vec::new();
            for (idx, seg) in segments.iter().enumerate() {
                let pts = build_lut_points(&seg.kind);
                if idx == 0 {
                    out.extend(pts);
                } else {
                    out.extend(pts.into_iter().skip(1));
                }
            }
            out
        }
        PathKind::Coil(spec) => {
            crate::settle::build_coil_centerline(spec, spec.rope_radius_hint, 64)
        }
    }
}

/// Adaptively sample a parametric curve `eval(t)` for `t in [0, 1]` so consecutive chords never turn
/// by more than `max_turn_rad`.
fn adaptive_sample_curve<F>(eval: F, max_turn_rad: f64) -> Vec<Vec3>
where
    F: Fn(f64) -> Vec3,
{
    fn subdivide<F: Fn(f64) -> Vec3>(
        eval: &F,
        t0: f64,
        p0: Vec3,
        t1: f64,
        p1: Vec3,
        max_turn_rad: f64,
        depth: usize,
        out: &mut Vec<Vec3>,
    ) {
        let tm = 0.5 * (t0 + t1);
        let pm = eval(tm);
        if depth >= 7 {
            out.push(pm);
            out.push(p1);
            return;
        }
        let d0 = pm.sub(p0);
        let d1 = p1.sub(pm);
        let l0 = d0.length();
        let l1 = d1.length();
        if l0 <= 1e-10 || l1 <= 1e-10 {
            out.push(p1);
            return;
        }
        let cos_a = d0.dot(d1) / (l0 * l1);
        let angle = cos_a.clamp(-1.0, 1.0).acos();
        // For a circular arc of sweep `theta`, `turn_angle(p0, pm, p1) == theta / 2`, so splitting
        // whenever `angle > max_turn_rad * 0.5` (and emitting just `p1` at leaves) guarantees every
        // consecutive segment turns by at most `max_turn_rad` without redundant leaf doubling.
        let half_limit = max_turn_rad * 0.5;
        let need_split = if depth == 0 {
            let q1 = eval(0.25 * (3.0 * t0 + t1));
            let q3 = eval(0.25 * (t0 + 3.0 * t1));
            let a1 = turn_angle(p0, q1, pm);
            let a2 = turn_angle(pm, q3, p1);
            angle > half_limit || a1 > half_limit || a2 > half_limit
        } else {
            angle > half_limit
        };

        if need_split {
            subdivide(eval, t0, p0, tm, pm, max_turn_rad, depth + 1, out);
            subdivide(eval, tm, pm, t1, p1, max_turn_rad, depth + 1, out);
        } else {
            out.push(p1);
        }
    }

    let p0 = eval(0.0);
    let p1 = eval(1.0);
    let mut out = vec![p0];
    subdivide(&eval, 0.0, p0, 1.0, p1, max_turn_rad, 0, &mut out);
    out
}

fn turn_angle(a: Vec3, b: Vec3, c: Vec3) -> f64 {
    let d0 = b.sub(a);
    let d1 = c.sub(b);
    let l0 = d0.length();
    let l1 = d1.length();
    if l0 <= 1e-10 || l1 <= 1e-10 {
        return 0.0;
    }
    (d0.dot(d1) / (l0 * l1)).clamp(-1.0, 1.0).acos()
}

fn sample_path_kind(kind: &PathKind, detail: DetailLevel) -> Vec<Vec3> {
    let max_turn_rad = detail.max_turn_deg().to_radians();
    match kind {
        PathKind::Points {
            points,
            smooth,
            closed,
        } => {
            if !smooth || (!closed && points.len() == 2) {
                return points.clone();
            }
            let num_segs = if *closed { points.len() } else { points.len() - 1 };
            let mut out = Vec::new();
            for i in 0..num_segs {
                let (p0, p1, p2, p3) = catmull_rom_quad(points, i, *closed);
                let seg_pts = adaptive_sample_curve(
                    |u| catmull_rom_centripetal(p0, p1, p2, p3, u),
                    max_turn_rad,
                );
                if i == 0 {
                    out.extend(seg_pts);
                } else {
                    out.extend(seg_pts.into_iter().skip(1));
                }
            }
            if *closed && out.len() > 1 {
                out.pop();
            }
            out
        }
        PathKind::Arc {
            center,
            radius,
            e1,
            e2,
            sweep_rad,
        } => {
            let deg = sweep_rad.to_degrees();
            let n = detail.segments_for_angle(deg).max(2);
            (0..=n)
                .map(|i| {
                    let a = sweep_rad * (i as f64 / n as f64);
                    center
                        .add(e1.scale(radius * a.cos()))
                        .add(e2.scale(radius * a.sin()))
                })
                .collect()
        }
        PathKind::Ring {
            center,
            radius,
            e1,
            e2,
            ..
        } => {
            let n = detail.circle_sides();
            (0..n)
                .map(|i| {
                    let a = 2.0 * PI * (i as f64 / n as f64);
                    center
                        .add(e1.scale(radius * a.cos()))
                        .add(e2.scale(radius * a.sin()))
                })
                .collect()
        }
        PathKind::Helix {
            center,
            radius,
            height,
            turns,
            e1,
            e2,
            axis,
        } => {
            let total_deg = 360.0 * turns.abs();
            let n = detail.segments_for_angle(total_deg).max(3);
            (0..=n)
                .map(|i| {
                    let f = i as f64 / n as f64;
                    let a = 2.0 * PI * turns * f;
                    center
                        .add(e1.scale(radius * a.cos()))
                        .add(e2.scale(radius * a.sin()))
                        .add(axis.scale(height * f))
                })
                .collect()
        }
        PathKind::Hang {
            start,
            horiz_dir,
            horiz_len,
            a,
            u0,
            y_offset,
            ..
        } => {
            let h = 0.5 * horiz_len;
            adaptive_sample_curve(
                |f| {
                    let u = -h + horiz_len * f;
                    eval_hang_at_u(*start, *horiz_dir, *horiz_len, *a, *u0, *y_offset, u)
                },
                max_turn_rad,
            )
        }
        PathKind::Compound { segments } => {
            let mut out = Vec::new();
            for (idx, seg) in segments.iter().enumerate() {
                let pts = sample_path_kind(&seg.kind, detail);
                if idx == 0 {
                    out.extend(pts);
                } else {
                    out.extend(pts.into_iter().skip(1));
                }
            }
            out
        }
        PathKind::Coil(spec) => {
            let per_turn = detail.circle_sides();
            crate::settle::build_coil_centerline(spec, spec.rope_radius_hint, per_turn)
        }
    }
}

/// Compute rotation-minimizing (parallel transport) orthonormal frames `(U, V, T)` at every sampled point.
/// `U × V = T`. Starts with `V_0` toward asset `+Y` (or `+Z` if `T_0` is vertical).
fn compute_parallel_transport_frames(
    pts: &[Vec3],
    closed: bool,
    kind: &PathKind,
) -> Vec<(Vec3, Vec3, Vec3)> {
    let n = pts.len();
    debug_assert!(n >= 2);

    let mut tangents = Vec::with_capacity(n);
    if closed {
        for i in 0..n {
            let prev = pts[(i + n - 1) % n];
            let curr = pts[i];
            let next = pts[(i + 1) % n];
            let d0 = curr.sub(prev).normalize();
            let d1 = next.sub(curr).normalize();
            let sum = d0.add(d1);
            let t = if sum.length() > 1e-9 {
                sum.normalize()
            } else {
                d1
            };
            tangents.push(t);
        }
    } else {
        for i in 0..n {
            let t = if i == 0 {
                pts[1].sub(pts[0]).normalize()
            } else if i == n - 1 {
                pts[n - 1].sub(pts[n - 2]).normalize()
            } else {
                let d0 = pts[i].sub(pts[i - 1]).normalize();
                let d1 = pts[i + 1].sub(pts[i]).normalize();
                let sum = d0.add(d1);
                if sum.length() > 1e-9 {
                    sum.normalize()
                } else {
                    d1
                }
            };
            tangents.push(t);
        }
    }

    let t0 = tangents[0];
    let v0 = match kind {
        // For a Ring, using the radial outward vector e1 when axis is horizontal gives clean radial alignment,
        // and using world up when axis is vertical keeps the profile upright.
        PathKind::Ring { axis, e1, .. } if axis.x.abs() > 1e-6 || axis.z.abs() > 1e-6 => {
            e1.sub(t0.scale(e1.dot(t0))).normalize()
        }
        _ => {
            let ref_up = if t0.x.abs() < 1e-6 && t0.z.abs() < 1e-6 {
                Vec3::new(0.0, 0.0, 1.0)
            } else {
                Vec3::new(0.0, 1.0, 0.0)
            };
            ref_up.sub(t0.scale(ref_up.dot(t0))).normalize()
        }
    };
    let u0 = v0.cross(t0).normalize();

    let mut frames = Vec::with_capacity(n);
    frames.push((u0, v0, t0));

    let transport = |prev_u: Vec3, prev_v: Vec3, prev_t: Vec3, next_t: Vec3| -> (Vec3, Vec3, Vec3) {
        let axis = prev_t.cross(next_t);
        let sin_a = axis.length();
        let cos_a = prev_t.dot(next_t).clamp(-1.0, 1.0);
        let mut next_v = if sin_a > 1e-10 {
            let rot = Mat3::from_axis_angle_deg(axis.scale(1.0 / sin_a), sin_a.atan2(cos_a).to_degrees());
            rot.mul_vec(prev_v)
        } else if cos_a < 0.0 {
            // 180 degree flip: rotate around prev_u
            prev_v.scale(-1.0)
        } else {
            prev_v
        };
        next_v = next_v.sub(next_t.scale(next_v.dot(next_t)));
        let v = if next_v.length() > 1e-9 {
            next_v.normalize()
        } else {
            let fallback = prev_u.cross(next_t);
            if fallback.length() > 1e-9 {
                fallback.normalize()
            } else {
                prev_v
            }
        };
        let u = v.cross(next_t).normalize();
        (u, v, next_t)
    };

    for i in 1..n {
        let (pu, pv, pt) = frames[i - 1];
        frames.push(transport(pu, pv, pt, tangents[i]));
    }

    // For closed loops, eliminate any accumulated holonomy twist smoothly around the loop
    if closed {
        let (last_u, last_v, last_t) = *frames.last().unwrap();
        let (_, v_back, _) = transport(last_u, last_v, last_t, t0);
        let residual = v_back.dot(u0).atan2(v_back.dot(v0));
        if residual.abs() > 1e-9 {
            let mut s_acc = vec![0.0; n];
            let mut total = 0.0;
            for i in 1..n {
                total += pts[i].sub(pts[i - 1]).length();
                s_acc[i] = total;
            }
            total += pts[0].sub(pts[n - 1]).length();
            if total > 1e-12 {
                for i in 1..n {
                    let corr = -residual * (s_acc[i] / total);
                    let (u, v, t) = frames[i];
                    let c = corr.cos();
                    let s = corr.sin();
                    let new_v = v.scale(c).add(u.scale(s)).normalize();
                    let new_u = new_v.cross(t).normalize();
                    frames[i] = (new_u, new_v, t);
                }
            }
        }
    }

    frames
}

/// Circle outline helper: CCW 2D points of radius `r` centered at `(0, 0)`.
pub fn circle_outline(radius: f64, sides: usize) -> Result<Vec<(f64, f64)>, String> {
    if !radius.is_finite() || radius <= 0.0 {
        return Err(format!(
            "radius: invalid value {radius}; must be a finite number > 0"
        ));
    }
    if sides < 3 {
        return Err(format!("sides: invalid value {sides}; must be >= 3"));
    }
    Ok((0..sides)
        .map(|i| {
            let a = 2.0 * PI * (i as f64 / sides as f64);
            (clean_zero(radius * a.cos()), clean_zero(radius * a.sin()))
        })
        .collect())
}

/// Rectangle outline helper with optional corner rounding radius `round`.
pub fn rect_outline(width: f64, height: f64, round: f64) -> Result<Vec<(f64, f64)>, String> {
    if !width.is_finite() || width <= 0.0 {
        return Err(format!(
            "width: invalid value {width}; must be a finite number > 0"
        ));
    }
    if !height.is_finite() || height <= 0.0 {
        return Err(format!(
            "height: invalid value {height}; must be a finite number > 0"
        ));
    }
    if !round.is_finite() || round < 0.0 {
        return Err(format!(
            "round: invalid value {round}; must be a finite number >= 0"
        ));
    }
    let hw = width * 0.5;
    let hh = height * 0.5;
    let max_r = hw.min(hh);
    if round > max_r + 1e-9 {
        return Err(format!(
            "round: invalid value {round}; must be <= min(width, height) / 2 ({max_r})"
        ));
    }
    let r = round.min(max_r);
    if r <= 1e-9 {
        return Ok(vec![(-hw, -hh), (hw, -hh), (hw, hh), (-hw, hh)]);
    }

    let segs = 4_usize; // 22.5 deg per corner segment (smooth and compact for swept profiles)
    let corners = [
        (hw - r, -hh + r, -0.5 * PI, 0.0),
        (hw - r, hh - r, 0.0, 0.5 * PI),
        (-hw + r, hh - r, 0.5 * PI, PI),
        (-hw + r, -hh + r, PI, 1.5 * PI),
    ];
    let mut pts: Vec<(f64, f64)> = Vec::with_capacity(4 * (segs + 1));
    for (cx, cy, a0, a1) in corners {
        for k in 0..=segs {
            let a = a0 + (a1 - a0) * (k as f64 / segs as f64);
            let pt = (clean_zero(cx + r * a.cos()), clean_zero(cy + r * a.sin()));
            if pts.last().is_none_or(|&(px, py)| {
                (pt.0 - px).hypot(pt.1 - py) > 1e-9
            }) {
                pts.push(pt);
            }
        }
    }
    if pts.len() >= 2 {
        let first = pts[0];
        let last = *pts.last().unwrap();
        if (first.0 - last.0).hypot(first.1 - last.1) <= 1e-9 {
            pts.pop();
        }
    }
    Ok(pts)
}

/// Detect pinch points along a swept or tubed path where curvature radius is smaller than section extent.
fn detect_pinch_points(
    pts: &[Vec3],
    frames: &[(Vec3, Vec3, Vec3)],
    rings: &[Vec<Vec3>],
    closed: bool,
) -> Vec<Vec3> {
    let n = pts.len();
    let mut pinches = Vec::new();
    if n < 3 {
        return pinches;
    }

    let start_i = if closed { 0 } else { 1 };
    let end_i = if closed { n } else { n - 1 };

    for i in start_i..end_i {
        let prev = pts[(i + n - 1) % n];
        let curr = pts[i];
        let next = pts[(i + 1) % n];
        let d0 = curr.sub(prev);
        let d1 = next.sub(curr);
        let l0 = d0.length();
        let l1 = d1.length();
        if l0 <= 1e-9 || l1 <= 1e-9 {
            continue;
        }
        let t0 = d0.scale(1.0 / l0);
        let t1 = d1.scale(1.0 / l1);
        let cos_a = t0.dot(t1).clamp(-1.0, 1.0);
        let theta = cos_a.acos();
        if theta <= 1e-4 {
            continue;
        }
        // Local turning radius from circumscribed circle of (prev, curr, next)
        let chord = next.sub(prev).length();
        let sin_theta = theta.sin();
        if sin_theta <= 1e-9 {
            continue;
        }
        let r_curv = chord / (2.0 * sin_theta);
        // Inward bend direction (points toward center of curvature)
        let bend_vec = t1.sub(t0);
        let bend_len = bend_vec.length();
        if bend_len <= 1e-9 {
            continue;
        }
        let inward = bend_vec.scale(1.0 / bend_len);
        // Project current ring's radial extent along `inward`
        let mut max_inward = 0.0_f64;
        // Slice 9c: the vertices that fold (inside the turning circle, or on a backward edge).
        let mut folded: Vec<Vec3> = Vec::new();
        for v in &rings[i] {
            let proj = v.sub(curr).dot(inward);
            if proj > max_inward {
                max_inward = proj;
            }
            if proj > r_curv * 1.001 {
                folded.push(*v);
            }
        }
        // Also check direct section crossing: edge from prev ring to next ring runs backwards along segment tangent
        let mut crosses = max_inward > r_curv * 1.001;
        {
            let prev_ring = &rings[(i + n - 1) % n];
            let curr_ring = &rings[i];
            let next_ring = &rings[(i + 1) % n];
            let seg_dir = frames[i].2;
            if prev_ring.len() == curr_ring.len() && next_ring.len() == curr_ring.len() {
                for k in 0..curr_ring.len() {
                    if curr_ring[k].sub(prev_ring[k]).dot(t0) < -1e-6
                        || next_ring[k].sub(curr_ring[k]).dot(t1) < -1e-6
                        || next_ring[k].sub(prev_ring[k]).dot(seg_dir) < -1e-6
                    {
                        crosses = true;
                        folded.push(curr_ring[k]);
                    }
                }
            }
        }
        // A tight but clean bend: the fold stays inside the tube's own volume and cannot be seen.
        if crosses && crate::pinch::fold_is_buried(pts, rings, closed, i, &folded) {
            crosses = false;
        }
        if crosses {
            // Avoid reporting multiple nearly identical adjacent pinch points
            if pinches
                .last()
                .is_none_or(|p: &Vec3| p.sub(curr).length() > 0.01)
            {
                pinches.push(curr);
            }
        }
    }
    pinches
}

/// Build triangles for a `tube(path, ...)` in local space (before `transform`).
#[allow(clippy::too_many_arguments)]
pub fn build_tube_local(
    path: &CurvePath,
    radii: &[f64],
    explicit_sides: Option<usize>,
    caps: bool,
    detail: DetailLevel,
) -> (Vec<Triangle>, Vec<Vec3>, Vec<CurvedSurfaceInfo>) {
    let pts = path.sample(detail);
    let n_pts = pts.len();
    let sides = explicit_sides.unwrap_or_else(|| detail.circle_sides());
    let frames = compute_parallel_transport_frames(&pts, path.closed, &path.kind);

    // Cumulative arc-length in metres & normalized fractions along sampled points
    let mut arc_m = Vec::with_capacity(n_pts);
    arc_m.push(0.0);
    let mut total = 0.0;
    for i in 1..n_pts {
        total += pts[i].sub(pts[i - 1]).length();
        arc_m.push(total);
    }
    let total_closed = if path.closed {
        total + pts[0].sub(pts[n_pts - 1]).length()
    } else {
        total
    };
    let fracs: Vec<f64> = if total_closed > 1e-12 {
        arc_m.iter().map(|&a| a / total_closed).collect()
    } else {
        vec![0.0; n_pts]
    };

    let eval_radius = |f: f64| -> f64 {
        if radii.len() == 1 {
            return radii[0];
        }
        let scaled = f.clamp(0.0, 1.0) * (radii.len() - 1) as f64;
        let i0 = (scaled.floor() as usize).min(radii.len() - 2);
        let t = scaled - i0 as f64;
        radii[i0] + (radii[i0 + 1] - radii[i0]) * t
    };

    let circle_pts: Vec<(f64, f64)> = (0..sides)
        .map(|s| {
            let a = 2.0 * PI * (s as f64 / sides as f64);
            (a.cos(), a.sin())
        })
        .collect();

    let mut station_radii = Vec::with_capacity(n_pts);
    let mut rings: Vec<Vec<Vec3>> = Vec::with_capacity(n_pts);
    let mut max_r = 0.0_f64;
    for i in 0..n_pts {
        let r = eval_radius(fracs[i]).max(0.0);
        if r > max_r {
            max_r = r;
        }
        station_radii.push(r);
        let (u, v, _) = frames[i];
        let c = pts[i];
        if r <= 1e-12 {
            rings.push(vec![c]);
        } else {
            let ring = circle_pts
                .iter()
                .map(|&(cx, cy)| c.add(u.scale(r * cx)).add(v.scale(r * cy)))
                .collect();
            rings.push(ring);
        }
    }

    let pinches = detect_pinch_points(&pts, &frames, &rings, path.closed);

    let seg_count = if path.closed { n_pts } else { n_pts - 1 };
    let mut tris = Vec::with_capacity(seg_count * sides * 2 + 2 * sides);

    // Average circumference in metres for world-scale U around the tube
    let mean_r = {
        let pos_rs: Vec<f64> = station_radii.iter().copied().filter(|&r| r > 1e-12).collect();
        if pos_rs.is_empty() {
            max_r.max(1e-6)
        } else {
            pos_rs.iter().sum::<f64>() / (pos_rs.len() as f64)
        }
    };
    let circ_m = (2.0 * PI * mean_r).max(1e-6);

    for i in 0..seg_count {
        let j = (i + 1) % n_pts;
        let v0 = -arc_m[i];
        let v1 = if path.closed && i + 1 == n_pts {
            -total_closed
        } else {
            -arc_m[j]
        };
        let r0 = station_radii[i];
        let r1 = station_radii[j];
        if r0 > 1e-12 && r1 > 1e-12 {
            let ring0 = &rings[i];
            let ring1 = &rings[j];
            for k in 0..sides {
                let k1 = (k + 1) % sides;
                let u0 = circ_m * (k as f64 / sides as f64);
                let u1 = circ_m * ((k + 1) as f64 / sides as f64);
                let a = ring0[k];
                let b = ring0[k1];
                let c = ring1[k1];
                let d = ring1[k];
                push_tri_uv(&mut tris, a, b, c, [[u0, v0], [u1, v0], [u1, v1]], 0);
                push_tri_uv(&mut tris, a, c, d, [[u0, v0], [u1, v1], [u0, v1]], 0);
            }
        } else if r0 > 1e-12 && r1 <= 1e-12 {
            let ring0 = &rings[i];
            let tip = pts[j];
            for k in 0..sides {
                let k1 = (k + 1) % sides;
                let u0 = circ_m * (k as f64 / sides as f64);
                let u1 = circ_m * ((k + 1) as f64 / sides as f64);
                let um = 0.5 * (u0 + u1);
                push_tri_uv(&mut tris, ring0[k], ring0[k1], tip, [[u0, v0], [u1, v0], [um, v1]], 0);
            }
        } else if r0 <= 1e-12 && r1 > 1e-12 {
            let tip = pts[i];
            let ring1 = &rings[j];
            for k in 0..sides {
                let k1 = (k + 1) % sides;
                let u0 = circ_m * (k as f64 / sides as f64);
                let u1 = circ_m * ((k + 1) as f64 / sides as f64);
                let um = 0.5 * (u0 + u1);
                push_tri_uv(&mut tris, tip, ring1[k1], ring1[k], [[um, v0], [u1, v1], [u0, v1]], 0);
            }
        }
    }

    if caps && !path.closed {
        if station_radii[0] > 1e-12 {
            let r = station_radii[0];
            let ring0 = &rings[0];
            let v0 = ring0[0];
            let uv0 = [r * circle_pts[0].0, r * circle_pts[0].1];
            for k in 1..(sides - 1) {
                let uva = [r * circle_pts[k + 1].0, r * circle_pts[k + 1].1];
                let uvb = [r * circle_pts[k].0, r * circle_pts[k].1];
                push_tri_uv(&mut tris, v0, ring0[k + 1], ring0[k], [uv0, uva, uvb], 0);
            }
        }
        if station_radii[n_pts - 1] > 1e-12 {
            let r = station_radii[n_pts - 1];
            let ring_end = &rings[n_pts - 1];
            let v0 = ring_end[0];
            let uv0 = [r * circle_pts[0].0, r * circle_pts[0].1];
            for k in 1..(sides - 1) {
                let uva = [r * circle_pts[k].0, r * circle_pts[k].1];
                let uvb = [r * circle_pts[k + 1].0, r * circle_pts[k + 1].1];
                push_tri_uv(&mut tris, v0, ring_end[k], ring_end[k + 1], [uv0, uva, uvb], 0);
            }
        }
    }

    let curved_info = vec![CurvedSurfaceInfo {
        turn_deg: 360.0 / (sides as f64),
        radius: max_r,
    }];
    (tris, pinches, curved_info)
}

/// Build triangles for a `sweep(outline, path, ...)` in local space (before `transform`).
pub fn build_sweep_local(
    outline_ccw: &[(f64, f64)],
    face_tris: &[[usize; 3]],
    path: &CurvePath,
    twist_deg: f64,
    caps: bool,
    detail: DetailLevel,
) -> (Vec<Triangle>, Vec<Vec3>, Vec<CurvedSurfaceInfo>) {
    let pts = path.sample(detail);
    let n_pts = pts.len();
    let n_out = outline_ccw.len();
    let mut frames = compute_parallel_transport_frames(&pts, path.closed, &path.kind);

    let mut arc_m = Vec::with_capacity(n_pts);
    arc_m.push(0.0);
    let mut total = 0.0;
    for i in 1..n_pts {
        total += pts[i].sub(pts[i - 1]).length();
        arc_m.push(total);
    }
    let total_closed = if path.closed {
        total + pts[0].sub(pts[n_pts - 1]).length()
    } else {
        total
    };
    let fracs: Vec<f64> = if total_closed > 1e-12 {
        arc_m.iter().map(|&a| a / total_closed).collect()
    } else {
        vec![0.0; n_pts]
    };

    if twist_deg.abs() > 1e-12 {
        for i in 0..n_pts {
            let rad = (twist_deg * fracs[i]).to_radians();
            let c = rad.cos();
            let s = rad.sin();
            let (u, v, t) = frames[i];
            let new_u = u.scale(c).add(v.scale(s)).normalize();
            let new_v = t.cross(new_u).normalize();
            frames[i] = (new_u, new_v, t);
        }
    }

    let rings: Vec<Vec<Vec3>> = (0..n_pts)
        .map(|i| {
            let (u, v, _) = frames[i];
            let p = pts[i];
            outline_ccw
                .iter()
                .map(|&(ox, oy)| p.add(u.scale(ox)).add(v.scale(oy)))
                .collect()
        })
        .collect();

    let pinches = detect_pinch_points(&pts, &frames, &rings, path.closed);

    // Cumulative perimeter u in metres around outline_ccw
    let mut cum_u = vec![0.0_f64; n_out + 1];
    for k in 0..n_out {
        let (x0, y0) = outline_ccw[k];
        let (x1, y1) = outline_ccw[(k + 1) % n_out];
        cum_u[k + 1] = cum_u[k] + (x1 - x0).hypot(y1 - y0);
    }

    let seg_count = if path.closed { n_pts } else { n_pts - 1 };
    let mut tris = Vec::with_capacity(seg_count * n_out * 2 + face_tris.len() * 2);

    for i in 0..seg_count {
        let j = (i + 1) % n_pts;
        let v0 = -arc_m[i];
        let v1 = if path.closed && i + 1 == n_pts {
            -total_closed
        } else {
            -arc_m[j]
        };
        let ring0 = &rings[i];
        let ring1 = &rings[j];
        for k in 0..n_out {
            let k1 = (k + 1) % n_out;
            let u0 = cum_u[k];
            let u1 = cum_u[k + 1];
            let a = ring0[k];
            let b = ring0[k1];
            let c = ring1[k1];
            let d = ring1[k];
            push_tri_uv(&mut tris, a, b, c, [[u0, v0], [u1, v0], [u1, v1]], 0);
            push_tri_uv(&mut tris, a, c, d, [[u0, v0], [u1, v1], [u0, v1]], 0);
        }
    }

    if caps && !path.closed {
        let ring0 = &rings[0];
        for &[i0, i1, i2] in face_tris {
            push_tri_uv(
                &mut tris,
                ring0[i0],
                ring0[i2],
                ring0[i1],
                [
                    [outline_ccw[i0].0, outline_ccw[i0].1],
                    [outline_ccw[i2].0, outline_ccw[i2].1],
                    [outline_ccw[i1].0, outline_ccw[i1].1],
                ],
                0,
            );
        }
        let ring_end = &rings[n_pts - 1];
        for &[i0, i1, i2] in face_tris {
            push_tri_uv(
                &mut tris,
                ring_end[i0],
                ring_end[i1],
                ring_end[i2],
                [
                    [outline_ccw[i0].0, outline_ccw[i0].1],
                    [outline_ccw[i1].0, outline_ccw[i1].1],
                    [outline_ccw[i2].0, outline_ccw[i2].1],
                ],
                0,
            );
        }
    }

    let curved_info = Vec::new();
    (tris, pinches, curved_info)
}

#[inline]
pub fn push_tri_uv(
    tris: &mut Vec<Triangle>,
    v0: Vec3,
    v1: Vec3,
    v2: Vec3,
    uv: [[f64; 2]; 3],
    color_idx: usize,
) {
    let cross = v1.sub(v0).cross(v2.sub(v0));
    let len = cross.length();
    if len <= 1e-14 {
        return;
    }
    let n = cross.scale(1.0 / len);
    tris.push(Triangle {
        v: [v0, v1, v2],
        normal: n,
        v_normals: [n, n, n],
        color_idx,
        vertex_colors: None,
        uv,
        texture_idx: None,
        chip_role: ChipRole::None,
    });
}

#[inline]
pub fn push_tri(tris: &mut Vec<Triangle>, v0: Vec3, v1: Vec3, v2: Vec3, color_idx: usize) {
    let cross = v1.sub(v0).cross(v2.sub(v0));
    let len = cross.length();
    if len <= 1e-14 {
        return;
    }
    let n = cross.scale(1.0 / len);
    let uv = box_project_tri([v0, v1, v2], n);
    tris.push(Triangle {
        v: [v0, v1, v2],
        normal: n,
        v_normals: [n, n, n],
        color_idx,
        vertex_colors: None,
        uv,
        texture_idx: None,
        chip_role: ChipRole::None,
    });
}

/// Build a closed hollow lathe profile `(radius, height)` loop with thickness `wall`.
/// The returned profile is a closed sequence of points going up the outside, across the rim,
/// and back down the inside so `build_lathe_mesh` produces a closed watertight shell with
/// inward-pointing interior normals.
pub fn hollow_lathe_profile(outer: &[(f64, f64)], wall: f64) -> Result<Vec<(f64, f64)>, String> {
    if !wall.is_finite() || wall <= 0.0 {
        return Err(format!(
            "wall: invalid value {wall}; must be a finite number > 0"
        ));
    }
    if outer.len() < 2 {
        return Err("profile: must contain at least 2 points".to_string());
    }
    let r_first = outer.first().unwrap().0;
    let h_first = outer.first().unwrap().1;
    let r_last = outer.last().unwrap().0;
    let h_last = outer.last().unwrap().1;
    let total_h = (h_last - h_first).abs();

    let bottom_open = r_first > 1e-9 && r_last <= 1e-9;
    let top_open = r_last > 1e-9;

    if !bottom_open && !top_open {
        return Err(
            "wall: cannot hollow a lathe when both profile ends are on the axis (radius 0); leave one end off the axis for the opening"
                .to_string(),
        );
    }

    if bottom_open {
        // Bell / dome: open at bottom (r_first > 0), closed at top (r_last == 0)
        if r_first <= wall + 1e-6 {
            return Err(format!(
                "wall: thickness {wall} is too large for bottom opening radius {r_first}"
            ));
        }
        if total_h <= wall + 1e-6 {
            return Err(format!(
                "wall: thickness {wall} is too large for lathe height {total_h}"
            ));
        }
        let inner = offset_profile_inward(outer, wall);
        let mut pts = Vec::with_capacity(outer.len() * 2 + 2);
        // Outer from bottom to top (ending at r=0)
        pts.extend_from_slice(outer);
        // Inner from top (r=0, h_last - wall) down to bottom (r_first - wall, h_first)
        let inner_top_h = (h_last - wall).max(h_first + 1e-5);
        pts.push((0.0, inner_top_h));
        for &(r, h) in inner.iter().rev().skip(1) {
            if h < inner_top_h && h > h_first + 1e-6 {
                pts.push((r.max(1e-5), h));
            }
        }
        pts.push(((r_first - wall).max(1e-5), h_first));
        // Close bottom rim back to outer start
        pts.push((r_first, h_first));
        Ok(pts)
    } else {
        // Pot / bucket / cup: open at top (r_last > 0), closed at bottom
        if r_last <= wall + 1e-6 {
            return Err(format!(
                "wall: thickness {wall} is too large for top opening radius {r_last}"
            ));
        }
        if total_h <= wall + 1e-6 {
            return Err(format!(
                "wall: thickness {wall} is too large for lathe height {total_h}"
            ));
        }
        let inner = offset_profile_inward(outer, wall);
        let mut pts = Vec::with_capacity(outer.len() * 2 + 4);
        if r_first > 1e-9 {
            // Solid bottom from axis out to r_first
            pts.push((0.0, h_first));
        }
        pts.extend_from_slice(outer);
        // Top rim: horizontal step inward from (r_last, h_last) to (r_last - wall, h_last)
        let inner_floor_h = (h_first + wall).min(h_last - 1e-5);
        pts.push(((r_last - wall).max(1e-5), h_last));
        // Inner wall going down from top toward inner floor
        for &(r, h) in inner.iter().rev().skip(1) {
            if h > inner_floor_h + 1e-6 && h < h_last - 1e-6 {
                pts.push((r.max(1e-5), h));
            }
        }
        // Inner floor corner and center on axis
        let r_at_floor = sample_profile_r(&inner, inner_floor_h).max(1e-5);
        if r_first > 1e-9 {
            pts.push((r_at_floor, inner_floor_h));
        }
        pts.push((0.0, inner_floor_h));
        Ok(pts)
    }
}

fn sample_profile_r(prof: &[(f64, f64)], target_h: f64) -> f64 {
    for w in prof.windows(2) {
        let (r0, h0) = w[0];
        let (r1, h1) = w[1];
        if (h0 <= target_h && target_h <= h1) || (h1 <= target_h && target_h <= h0) {
            let dh = h1 - h0;
            if dh.abs() <= 1e-12 {
                return r0.max(r1);
            }
            let t = ((target_h - h0) / dh).clamp(0.0, 1.0);
            return r0 + (r1 - r0) * t;
        }
    }
    prof.first().map(|p| p.0).unwrap_or(0.0)
}

/// Offset a 2D `(radius, height)` profile inward (toward smaller radius / concave interior) by `wall`.
fn offset_profile_inward(outer: &[(f64, f64)], wall: f64) -> Vec<(f64, f64)> {
    let n = outer.len();
    let mut normals: Vec<(f64, f64)> = Vec::with_capacity(n - 1);
    for w in outer.windows(2) {
        let dr = w[1].0 - w[0].0;
        let dh = w[1].1 - w[0].1;
        let len = dr.hypot(dh);
        if len > 1e-12 {
            // Outer runs upward (dh > 0): inward normal points (-dh, +dr) / len
            normals.push((-dh / len, dr / len));
        } else {
            normals.push((-1.0, 0.0));
        }
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let (nr, nh) = if i == 0 {
            normals[0]
        } else if i == n - 1 {
            normals[n - 2]
        } else {
            let a = normals[i - 1];
            let b = normals[i];
            let sr = a.0 + b.0;
            let sh = a.1 + b.1;
            let sl = sr.hypot(sh);
            if sl > 1e-9 {
                let ur = sr / sl;
                let uh = sh / sl;
                let cos_half = (ur * a.0 + uh * a.1).max(0.5);
                (ur / cos_half, uh / cos_half)
            } else {
                a
            }
        };
        let r = (outer[i].0 + nr * wall).max(0.0);
        let h = outer[i].1 + nh * wall;
        out.push((r, h));
    }
    out
}

/// Sample a smooth 2D `(radius, height)` profile using centripetal Catmull-Rom at `detail`.
pub fn sample_smooth_profile(raw: &[(f64, f64)], detail: DetailLevel) -> Vec<(f64, f64)> {
    if raw.len() <= 2 {
        return raw.to_vec();
    }
    let pts3: Vec<Vec3> = raw.iter().map(|&(r, h)| Vec3::new(r, h, 0.0)).collect();
    let max_turn_rad = detail.max_turn_deg().to_radians();
    let mut out: Vec<(f64, f64)> = Vec::new();
    for i in 0..(pts3.len() - 1) {
        let (p0, p1, p2, p3) = catmull_rom_quad(&pts3, i, false);
        let seg = adaptive_sample_curve(
            |u| catmull_rom_centripetal(p0, p1, p2, p3, u),
            max_turn_rad,
        );
        let skip = usize::from(i > 0);
        for p in seg.into_iter().skip(skip) {
            out.push((p.x.max(0.0), p.y));
        }
    }
    // Preserve exact endpoint radii (especially 0.0 cone tips)
    if let Some(first) = out.first_mut() {
        *first = raw[0];
    }
    if let Some(last) = out.last_mut() {
        *last = *raw.last().unwrap();
    }
    out
}

/// Convert a 3D `CurvePath` sampled at `detail` into `(radius, height)` pairs normalized to `h0 == 0`.
pub fn path_to_lathe_profile(path: &CurvePath, detail: DetailLevel) -> Result<Vec<(f64, f64)>, String> {
    let pts = path.sample(detail);
    if pts.len() < 2 {
        return Err("profile: path must contain at least 2 points".to_string());
    }
    let h0 = pts[0].y;
    let mut prof: Vec<(f64, f64)> = pts
        .into_iter()
        .map(|p| (p.x.hypot(p.z), p.y - h0))
        .collect();
    let min_h = prof.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
    let max_h = prof.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
    if max_h - min_h <= 1e-12 {
        return Err("profile: path must span a positive height along up (+Y)".to_string());
    }
    // Shift so lowest point starts at 0 if needed while keeping order
    for p in &mut prof {
        p.1 = clean_zero(p.1 - min_h);
    }
    if !prof.iter().any(|&(r, _)| r > 1e-9) {
        return Err("profile: at least one point on the path must have radius > 0".to_string());
    }
    Ok(prof)
}

/// Build a bevelled or rounded box in local space (centred at origin), optionally tapered.
pub fn build_beveled_box_local(
    width: f64,
    height: f64,
    depth: f64,
    taper: (f64, f64),
    bevel: f64,
    round: bool,
    detail: DetailLevel,
) -> (Vec<Triangle>, Vec<CurvedSurfaceInfo>) {
    let hx = width * 0.5;
    let hy = height * 0.5;
    let hz = depth * 0.5;
    let ix = hx - bevel;
    let iy = hy - bevel;
    let iz = hz - bevel;
    let k = if round {
        detail.segments_for_angle(90.0)
    } else {
        1
    };

    let apply_taper = |p: Vec3| -> Vec3 {
        if (taper.0 - 1.0).abs() <= 1e-12 && (taper.1 - 1.0).abs() <= 1e-12 {
            return p;
        }
        let frac = ((p.y + hy) / height).clamp(0.0, 1.0);
        let sx = 1.0 + (taper.0 - 1.0) * frac;
        let sz = 1.0 + (taper.1 - 1.0) * frac;
        Vec3::new(p.x * sx, p.y, p.z * sz)
    };

    // Helper: evaluate unit-octant point (nx, ny, nz) >= 0 at integer barycentric coords (a, b, c) with a+b+c = k.
    // On the 3 boundary edges (where one coordinate is 0), uses exact circular trig so edges match cylindrical arcs!
    let octant_dir = |a: usize, b: usize, c: usize| -> (f64, f64, f64) {
        let kf = k as f64;
        if a == 0 {
            let theta = 0.5 * PI * (b as f64 / kf);
            (0.0, theta.sin(), theta.cos())
        } else if b == 0 {
            let theta = 0.5 * PI * (a as f64 / kf);
            (theta.sin(), 0.0, theta.cos())
        } else if c == 0 {
            let theta = 0.5 * PI * (b as f64 / kf);
            (theta.cos(), theta.sin(), 0.0)
        } else {
            let fx = a as f64 / kf;
            let fy = b as f64 / kf;
            let fz = c as f64 / kf;
            let inv = 1.0 / (fx * fx + fy * fy + fz * fz).sqrt();
            (fx * inv, fy * inv, fz * inv)
        }
    };

    let octant_pt = |sx: f64, sy: f64, sz: f64, a: usize, b: usize, c: usize| -> Vec3 {
        let (dx, dy, dz) = octant_dir(a, b, c);
        apply_taper(Vec3::new(
            sx * (ix + bevel * dx),
            sy * (iy + bevel * dy),
            sz * (iz + bevel * dz),
        ))
    };

    let mut tris = Vec::with_capacity(12 + 24 * k + 8 * k * k);

    // 1. Six flat faces (each 2 triangles)
    let faces: [[Vec3; 4]; 6] = [
        // +Z front
        [
            octant_pt(-1.0, -1.0, 1.0, 0, 0, k),
            octant_pt(1.0, -1.0, 1.0, 0, 0, k),
            octant_pt(1.0, 1.0, 1.0, 0, 0, k),
            octant_pt(-1.0, 1.0, 1.0, 0, 0, k),
        ],
        // -Z back
        [
            octant_pt(1.0, -1.0, -1.0, 0, 0, k),
            octant_pt(-1.0, -1.0, -1.0, 0, 0, k),
            octant_pt(-1.0, 1.0, -1.0, 0, 0, k),
            octant_pt(1.0, 1.0, -1.0, 0, 0, k),
        ],
        // +X left
        [
            octant_pt(1.0, -1.0, 1.0, k, 0, 0),
            octant_pt(1.0, -1.0, -1.0, k, 0, 0),
            octant_pt(1.0, 1.0, -1.0, k, 0, 0),
            octant_pt(1.0, 1.0, 1.0, k, 0, 0),
        ],
        // -X right
        [
            octant_pt(-1.0, -1.0, -1.0, k, 0, 0),
            octant_pt(-1.0, -1.0, 1.0, k, 0, 0),
            octant_pt(-1.0, 1.0, 1.0, k, 0, 0),
            octant_pt(-1.0, 1.0, -1.0, k, 0, 0),
        ],
        // +Y top
        [
            octant_pt(-1.0, 1.0, 1.0, 0, k, 0),
            octant_pt(1.0, 1.0, 1.0, 0, k, 0),
            octant_pt(1.0, 1.0, -1.0, 0, k, 0),
            octant_pt(-1.0, 1.0, -1.0, 0, k, 0),
        ],
        // -Y bottom
        [
            octant_pt(-1.0, -1.0, -1.0, 0, k, 0),
            octant_pt(1.0, -1.0, -1.0, 0, k, 0),
            octant_pt(1.0, -1.0, 1.0, 0, k, 0),
            octant_pt(-1.0, -1.0, 1.0, 0, k, 0),
        ],
    ];
    for q in faces {
        push_tri(&mut tris, q[0], q[1], q[2], 0);
        push_tri(&mut tris, q[0], q[2], q[3], 0);
    }

    // Helper to push an outward-oriented quad given expected outward direction hint
    let mut push_quad_outward = |v0: Vec3, v1: Vec3, v2: Vec3, v3: Vec3, hint: Vec3| {
        let n = v1.sub(v0).cross(v2.sub(v0));
        if n.dot(hint) >= 0.0 {
            push_tri(&mut tris, v0, v1, v2, 0);
            push_tri(&mut tris, v0, v2, v3, 0);
        } else {
            push_tri(&mut tris, v0, v2, v1, 0);
            push_tri(&mut tris, v0, v3, v2, 0);
        }
    };

    // 2. Twelve cylindrical edge strips (4 along X, 4 along Y, 4 along Z)
    for &sy in &[-1.0_f64, 1.0] {
        for &sz in &[-1.0_f64, 1.0] {
            // Edges along X: a = 0, b = j, c = k - j
            for j in 0..k {
                let p00 = octant_pt(-1.0, sy, sz, 0, j, k - j);
                let p10 = octant_pt(1.0, sy, sz, 0, j, k - j);
                let p11 = octant_pt(1.0, sy, sz, 0, j + 1, k - j - 1);
                let p01 = octant_pt(-1.0, sy, sz, 0, j + 1, k - j - 1);
                push_quad_outward(p00, p10, p11, p01, Vec3::new(0.0, sy, sz));
            }
        }
    }
    for &sx in &[-1.0_f64, 1.0] {
        for &sz in &[-1.0_f64, 1.0] {
            // Edges along Y: b = 0, a = j, c = k - j
            for j in 0..k {
                let p00 = octant_pt(sx, -1.0, sz, j, 0, k - j);
                let p10 = octant_pt(sx, 1.0, sz, j, 0, k - j);
                let p11 = octant_pt(sx, 1.0, sz, j + 1, 0, k - j - 1);
                let p01 = octant_pt(sx, -1.0, sz, j + 1, 0, k - j - 1);
                push_quad_outward(p00, p10, p11, p01, Vec3::new(sx, 0.0, sz));
            }
        }
    }
    for &sx in &[-1.0_f64, 1.0] {
        for &sy in &[-1.0_f64, 1.0] {
            // Edges along Z: c = 0, a = k - j, b = j
            for j in 0..k {
                let p00 = octant_pt(sx, sy, -1.0, k - j, j, 0);
                let p10 = octant_pt(sx, sy, 1.0, k - j, j, 0);
                let p11 = octant_pt(sx, sy, 1.0, k - j - 1, j + 1, 0);
                let p01 = octant_pt(sx, sy, -1.0, k - j - 1, j + 1, 0);
                push_quad_outward(p00, p10, p11, p01, Vec3::new(sx, sy, 0.0));
            }
        }
    }

    // 3. Eight octant corner patches (barycentric triangle grid of order k)
    for &sx in &[-1.0_f64, 1.0] {
        for &sy in &[-1.0_f64, 1.0] {
            for &sz in &[-1.0_f64, 1.0] {
                let hint = Vec3::new(sx, sy, sz);
                for a in 0..k {
                    for b in 0..(k - a) {
                        let c = k - a - b;
                        // Upward triangle: (a, b, c), (a+1, b, c-1), (a, b+1, c-1)
                        let v0 = octant_pt(sx, sy, sz, a, b, c);
                        let v1 = octant_pt(sx, sy, sz, a + 1, b, c - 1);
                        let v2 = octant_pt(sx, sy, sz, a, b + 1, c - 1);
                        if v1.sub(v0).cross(v2.sub(v0)).dot(hint) >= 0.0 {
                            push_tri(&mut tris, v0, v1, v2, 0);
                        } else {
                            push_tri(&mut tris, v0, v2, v1, 0);
                        }
                        // Downward triangle if c >= 2
                        if c >= 2 {
                            let u0 = octant_pt(sx, sy, sz, a + 1, b, c - 1);
                            let u1 = octant_pt(sx, sy, sz, a + 1, b + 1, c - 2);
                            let u2 = octant_pt(sx, sy, sz, a, b + 1, c - 1);
                            if u1.sub(u0).cross(u2.sub(u0)).dot(hint) >= 0.0 {
                                push_tri(&mut tris, u0, u1, u2, 0);
                            } else {
                                push_tri(&mut tris, u0, u2, u1, 0);
                            }
                        }
                    }
                }
            }
        }
    }

    let curved_info = if round {
        vec![CurvedSurfaceInfo {
            turn_deg: 90.0 / (k as f64),
            radius: bevel,
        }]
    } else {
        Vec::new()
    };
    (tris, curved_info)
}

/// Build a hollow box in local space (centred at origin) with wall thickness `wall` and open `face`.
pub fn build_hollow_box_local(
    width: f64,
    height: f64,
    depth: f64,
    wall: f64,
    open: OpenFace,
) -> Result<Vec<Triangle>, String> {
    // Map the chosen open face to canonical +Y (Top) via an orthonormal rotation matrix,
    // build the canonical open-top box with rotated dimensions, then transform vertices back.
    let (cw, ch, cd, rot) = match open {
        OpenFace::Top => (width, height, depth, Mat3::IDENTITY),
        OpenFace::Bottom => (
            width,
            height,
            depth,
            Mat3::from_axis_angle_deg(Vec3::new(1.0, 0.0, 0.0), 180.0),
        ),
        OpenFace::Front => (
            width,
            depth,
            height,
            Mat3::from_axis_angle_deg(Vec3::new(1.0, 0.0, 0.0), 90.0),
        ),
        OpenFace::Back => (
            width,
            depth,
            height,
            Mat3::from_axis_angle_deg(Vec3::new(1.0, 0.0, 0.0), -90.0),
        ),
        OpenFace::Left => (
            height,
            width,
            depth,
            Mat3::from_axis_angle_deg(Vec3::new(0.0, 0.0, 1.0), -90.0),
        ),
        OpenFace::Right => (
            height,
            width,
            depth,
            Mat3::from_axis_angle_deg(Vec3::new(0.0, 0.0, 1.0), 90.0),
        ),
    };

    if wall * 2.0 >= cw - 1e-6 || wall * 2.0 >= cd - 1e-6 || wall >= ch - 1e-6 {
        return Err(format!(
            "wall: thickness {wall} is too large for box ({width}, {height}, {depth}) with open={open:?}"
        ));
    }

    let hx = cw * 0.5;
    let hy = ch * 0.5;
    let hz = cd * 0.5;
    let ix = hx - wall;
    let iz = hz - wall;
    let iy_floor = -hy + wall;

    let mut tris = Vec::with_capacity(28);
    let mut quad = |a: Vec3, b: Vec3, c: Vec3, d: Vec3| {
        let va = rot.mul_vec(a);
        let vb = rot.mul_vec(b);
        let vc = rot.mul_vec(c);
        let vd = rot.mul_vec(d);
        push_tri(&mut tris, va, vb, vc, 0);
        push_tri(&mut tris, va, vc, vd, 0);
    };

    // Outer 5 faces:
    // Front (+Z)
    quad(
        Vec3::new(-hx, -hy, hz),
        Vec3::new(hx, -hy, hz),
        Vec3::new(hx, hy, hz),
        Vec3::new(-hx, hy, hz),
    );
    // Back (-Z)
    quad(
        Vec3::new(hx, -hy, -hz),
        Vec3::new(-hx, -hy, -hz),
        Vec3::new(-hx, hy, -hz),
        Vec3::new(hx, hy, -hz),
    );
    // Left (+X)
    quad(
        Vec3::new(hx, -hy, hz),
        Vec3::new(hx, -hy, -hz),
        Vec3::new(hx, hy, -hz),
        Vec3::new(hx, hy, hz),
    );
    // Right (-X)
    quad(
        Vec3::new(-hx, -hy, -hz),
        Vec3::new(-hx, -hy, hz),
        Vec3::new(-hx, hy, hz),
        Vec3::new(-hx, hy, -hz),
    );
    // Bottom (-Y)
    quad(
        Vec3::new(-hx, -hy, -hz),
        Vec3::new(hx, -hy, -hz),
        Vec3::new(hx, -hy, hz),
        Vec3::new(-hx, -hy, hz),
    );

    // Top rim (4 quads at y = +hy, normal +Y)
    // Front rim strip
    quad(
        Vec3::new(-hx, hy, hz),
        Vec3::new(hx, hy, hz),
        Vec3::new(ix, hy, iz),
        Vec3::new(-ix, hy, iz),
    );
    // Back rim strip
    quad(
        Vec3::new(hx, hy, -hz),
        Vec3::new(-hx, hy, -hz),
        Vec3::new(-ix, hy, -iz),
        Vec3::new(ix, hy, -iz),
    );
    // Left rim strip
    quad(
        Vec3::new(hx, hy, hz),
        Vec3::new(hx, hy, -hz),
        Vec3::new(ix, hy, -iz),
        Vec3::new(ix, hy, iz),
    );
    // Right rim strip
    quad(
        Vec3::new(-hx, hy, -hz),
        Vec3::new(-hx, hy, hz),
        Vec3::new(-ix, hy, iz),
        Vec3::new(-ix, hy, -iz),
    );

    // Inner cavity 5 faces (normals pointing INWARD into the cavity!)
    // Inner floor (+Y)
    quad(
        Vec3::new(-ix, iy_floor, iz),
        Vec3::new(ix, iy_floor, iz),
        Vec3::new(ix, iy_floor, -iz),
        Vec3::new(-ix, iy_floor, -iz),
    );
    // Inner front wall (-Z)
    quad(
        Vec3::new(ix, iy_floor, iz),
        Vec3::new(-ix, iy_floor, iz),
        Vec3::new(-ix, hy, iz),
        Vec3::new(ix, hy, iz),
    );
    // Inner back wall (+Z)
    quad(
        Vec3::new(-ix, iy_floor, -iz),
        Vec3::new(ix, iy_floor, -iz),
        Vec3::new(ix, hy, -iz),
        Vec3::new(-ix, hy, -iz),
    );
    // Inner left wall (-X)
    quad(
        Vec3::new(ix, iy_floor, -iz),
        Vec3::new(ix, iy_floor, iz),
        Vec3::new(ix, hy, iz),
        Vec3::new(ix, hy, -iz),
    );
    // Inner right wall (+X)
    quad(
        Vec3::new(-ix, iy_floor, iz),
        Vec3::new(-ix, iy_floor, -iz),
        Vec3::new(-ix, hy, -iz),
        Vec3::new(-ix, hy, iz),
    );

    Ok(tris)
}

/// Inset a CCW 2D simple polygon inward by `dist`.
pub fn inset_polygon_2d(pts: &[(f64, f64)], dist: f64) -> Result<Vec<(f64, f64)>, String> {
    let n = pts.len();
    if n < 3 {
        return Err("inset: polygon needs at least 3 points".to_string());
    }
    let mut lines: Vec<((f64, f64), (f64, f64))> = Vec::with_capacity(n);
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        let dx = b.0 - a.0;
        let dy = b.1 - a.1;
        let len = dx.hypot(dy);
        if len <= 1e-12 {
            return Err("inset: degenerate edge".to_string());
        }
        // Inward normal for CCW polygon is (-dy, dx) / len
        let nx = -dy / len;
        let ny = dx / len;
        let p = (a.0 + nx * dist, a.1 + ny * dist);
        let d = (dx / len, dy / len);
        lines.push((p, d));
    }

    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let (p0, d0) = lines[(i + n - 1) % n];
        let (p1, d1) = lines[i];
        let cross = d0.0 * d1.1 - d0.1 * d1.0;
        if cross.abs() <= 1e-9 {
            // Nearly parallel edges: average offset point
            out.push((0.5 * (p0.0 + p1.0), 0.5 * (p0.1 + p1.1)));
        } else {
            let rx = p1.0 - p0.0;
            let ry = p1.1 - p0.1;
            let t = (rx * d1.1 - ry * d1.0) / cross;
            out.push((p0.0 + d0.0 * t, p0.1 + d0.1 * t));
        }
    }

    // Validate the inset polygon has positive area and same CCW winding without self-intersections
    let mut area2 = 0.0;
    for i in 0..n {
        let j = (i + 1) % n;
        area2 += out[i].0 * out[j].1 - out[j].0 * out[i].1;
    }
    if area2 <= 1e-10 {
        return Err(format!(
            "offset {dist} is too large for the polygon outline (inner polygon collapsed)"
        ));
    }
    // Check that the inset polygon is simple (no self-intersections)
    validate_and_triangulate_polygon(&out).map_err(|_| {
        format!("offset {dist} is too large for the polygon outline (inner polygon self-intersects)")
    })?;
    Ok(out)
}

/// Build a hollow `extrude(outline, depth, wall=..., open="front"|"back")` in local space.
pub fn build_hollow_extrude_local(
    outer_ccw: &[(f64, f64)],
    outer_tris: &[[usize; 3]],
    depth: f64,
    wall: f64,
    open: OpenFace,
) -> Result<Vec<Triangle>, String> {
    if !matches!(open, OpenFace::Front | OpenFace::Back) {
        return Err(
            "open: hollow extrude() supports open='front' or open='back' (use .turn() to orient it)"
                .to_string(),
        );
    }
    if wall >= depth - 1e-6 {
        return Err(format!(
            "wall: thickness {wall} must be less than extrude depth {depth}"
        ));
    }
    let inner_ccw = inset_polygon_2d(outer_ccw, wall)?;
    // Ear-clip inner polygon (preserving exact vertex coordinates, without re-centring!)
    let inner_tris = triangulate_ccw_in_place(&inner_ccw)?;

    let hz = depth * 0.5;
    let n = outer_ccw.len();
    let flip = open == OpenFace::Back;
    let z_map = |z: f64| -> f64 { if flip { -z } else { z } };
    let mut tris = Vec::with_capacity(outer_tris.len() + inner_tris.len() + 6 * n);
    let mut emit = |a: Vec3, b: Vec3, c: Vec3| {
        if flip {
            push_tri(&mut tris, a, c, b, 0);
        } else {
            push_tri(&mut tris, a, b, c, 0);
        }
    };

    // Back closed face at z = -hz (normal -Z)
    for &[i0, i1, i2] in outer_tris {
        let a = Vec3::new(outer_ccw[i0].0, outer_ccw[i0].1, z_map(-hz));
        let b = Vec3::new(outer_ccw[i2].0, outer_ccw[i2].1, z_map(-hz));
        let c = Vec3::new(outer_ccw[i1].0, outer_ccw[i1].1, z_map(-hz));
        emit(a, b, c);
    }
    // Outer side walls
    for i in 0..n {
        let j = (i + 1) % n;
        let f0 = Vec3::new(outer_ccw[i].0, outer_ccw[i].1, z_map(hz));
        let f1 = Vec3::new(outer_ccw[j].0, outer_ccw[j].1, z_map(hz));
        let b1 = Vec3::new(outer_ccw[j].0, outer_ccw[j].1, z_map(-hz));
        let b0 = Vec3::new(outer_ccw[i].0, outer_ccw[i].1, z_map(-hz));
        emit(f0, b0, b1);
        emit(f0, b1, f1);
    }
    // Front rim at z = +hz (normal +Z)
    for i in 0..n {
        let j = (i + 1) % n;
        let o0 = Vec3::new(outer_ccw[i].0, outer_ccw[i].1, z_map(hz));
        let o1 = Vec3::new(outer_ccw[j].0, outer_ccw[j].1, z_map(hz));
        let n1 = Vec3::new(inner_ccw[j].0, inner_ccw[j].1, z_map(hz));
        let n0 = Vec3::new(inner_ccw[i].0, inner_ccw[i].1, z_map(hz));
        emit(o0, o1, n1);
        emit(o0, n1, n0);
    }
    // Inner cavity walls (z from +hz down to -hz + wall, inward normals)
    let z_floor = -hz + wall;
    for i in 0..n {
        let j = (i + 1) % n;
        let f0 = Vec3::new(inner_ccw[i].0, inner_ccw[i].1, z_map(hz));
        let f1 = Vec3::new(inner_ccw[j].0, inner_ccw[j].1, z_map(hz));
        let b1 = Vec3::new(inner_ccw[j].0, inner_ccw[j].1, z_map(z_floor));
        let b0 = Vec3::new(inner_ccw[i].0, inner_ccw[i].1, z_map(z_floor));
        emit(f0, f1, b1);
        emit(f0, b1, b0);
    }
    // Inner floor at z = -hz + wall (normal +Z)
    for &[i0, i1, i2] in &inner_tris {
        let a = Vec3::new(inner_ccw[i0].0, inner_ccw[i0].1, z_map(z_floor));
        let b = Vec3::new(inner_ccw[i1].0, inner_ccw[i1].1, z_map(z_floor));
        let c = Vec3::new(inner_ccw[i2].0, inner_ccw[i2].1, z_map(z_floor));
        emit(a, b, c);
    }

    Ok(tris)
}

/// Build a bevelled `extrude(outline, depth, bevel=..., round=...)` in local space.
pub fn build_beveled_extrude_local(
    outer_ccw: &[(f64, f64)],
    depth: f64,
    bevel: f64,
    round: bool,
    detail: DetailLevel,
) -> Result<(Vec<Triangle>, Vec<CurvedSurfaceInfo>), String> {
    if bevel * 2.0 >= depth - 1e-6 {
        return Err(format!(
            "bevel: width {bevel} must be strictly less than depth / 2 ({})",
            depth * 0.5
        ));
    }
    // Validate full inset works
    let _ = inset_polygon_2d(outer_ccw, bevel)?;

    let k = if round {
        detail.segments_for_angle(90.0)
    } else {
        1
    };
    let hz = depth * 0.5;
    let hz_inner = hz - bevel;
    let n = outer_ccw.len();

    // Build profile rings from back cap (-hz) -> back bevel -> side -> front bevel -> front cap (+hz)
    let mut rings: Vec<(Vec<(f64, f64)>, f64)> = Vec::with_capacity(2 * k + 2);
    // Back bevel: j = k down to 0
    for j in (0..=k).rev() {
        let phi = 0.5 * PI * (j as f64 / k as f64);
        let inset = bevel * (1.0 - phi.cos());
        let z = -hz_inner - bevel * phi.sin();
        let poly = if inset <= 1e-12 {
            outer_ccw.to_vec()
        } else {
            inset_polygon_2d(outer_ccw, inset)?
        };
        rings.push((poly, z));
    }
    // Front bevel: j = 0 up to k
    for j in 0..=k {
        let phi = 0.5 * PI * (j as f64 / k as f64);
        let inset = bevel * (1.0 - phi.cos());
        let z = hz_inner + bevel * phi.sin();
        let poly = if inset <= 1e-12 {
            outer_ccw.to_vec()
        } else {
            inset_polygon_2d(outer_ccw, inset)?
        };
        rings.push((poly, z));
    }

    let cap_tris = triangulate_ccw_in_place(&rings[0].0)?;
    let mut tris = Vec::with_capacity(cap_tris.len() * 2 + (rings.len() - 1) * n * 2);

    // Back cap (-Z)
    let (back_poly, back_z) = &rings[0];
    for &[i0, i1, i2] in &cap_tris {
        push_tri(
            &mut tris,
            Vec3::new(back_poly[i0].0, back_poly[i0].1, *back_z),
            Vec3::new(back_poly[i2].0, back_poly[i2].1, *back_z),
            Vec3::new(back_poly[i1].0, back_poly[i1].1, *back_z),
            0,
        );
    }

    // Side and bevel strips
    for r in 0..(rings.len() - 1) {
        let (p0, z0) = &rings[r];
        let (p1, z1) = &rings[r + 1];
        for i in 0..n {
            let j = (i + 1) % n;
            let a = Vec3::new(p0[i].0, p0[i].1, *z0);
            let b = Vec3::new(p0[j].0, p0[j].1, *z0);
            let c = Vec3::new(p1[j].0, p1[j].1, *z1);
            let d = Vec3::new(p1[i].0, p1[i].1, *z1);
            // Outward normal: (b - a) x (c - a) when moving in +Z along CCW perimeter
            push_tri(&mut tris, a, b, c, 0);
            push_tri(&mut tris, a, c, d, 0);
        }
    }

    // Front cap (+Z)
    let (front_poly, front_z) = rings.last().unwrap();
    for &[i0, i1, i2] in &cap_tris {
        push_tri(
            &mut tris,
            Vec3::new(front_poly[i0].0, front_poly[i0].1, *front_z),
            Vec3::new(front_poly[i1].0, front_poly[i1].1, *front_z),
            Vec3::new(front_poly[i2].0, front_poly[i2].1, *front_z),
            0,
        );
    }

    let curved_info = if round {
        vec![CurvedSurfaceInfo {
            turn_deg: 90.0 / (k as f64),
            radius: bevel,
        }]
    } else {
        Vec::new()
    };
    Ok((tris, curved_info))
}

/// Triangulate an already-validated CCW 2D polygon without re-centring it.
fn triangulate_ccw_in_place(pts: &[(f64, f64)]) -> Result<Vec<[usize; 3]>, String> {
    let (_, tris) = validate_and_triangulate_polygon(pts)?;
    // validate_and_triangulate_polygon preserves vertex ordering for CCW polygons
    Ok(tris)
}

/// Local-space deformation applied to a Part's triangulated mesh before `Part::transform`.
#[derive(Debug, Clone, PartialEq)]
pub enum DeformOp {
    Bend {
        degrees: f64,
        /// Unit axis along which the shape bends (in local space).
        along: Vec3,
        /// Unit axis toward which the shape bends (perpendicular to `along`, in local space).
        toward: Vec3,
        /// Coordinate along `along` that stays fixed.
        s_anchor: f64,
        /// Minimum coordinate along `along` of the bent shape/group.
        s_min: f64,
        /// Maximum coordinate along `along` of the bent shape/group.
        s_max: f64,
        /// Neutral-line coordinate along `toward`.
        v_ref: f64,
    },
    Twist {
        degrees: f64,
        /// Unit twist axis in local space.
        along: Vec3,
        /// Axis anchor point (shape/group centre) in local space.
        center: Vec3,
        s_min: f64,
        s_max: f64,
    },
    /// Subdivide along `along` using the exact same planes as a `Bend`/`Twist` without moving vertices
    /// (used so `part.morph("open", lambda p: p.bend(...))` matches the deformed target's topology).
    SliceOnly {
        along: Vec3,
        s_min: f64,
        s_max: f64,
        degrees_for_segs: f64,
    },
}

/// Apply a sequence of Bend / Twist deformations to a triangle list in local space,
/// subdividing cleanly along each deformation axis before deforming so the result stays watertight.
pub fn apply_deforms(
    mut tris: Vec<Triangle>,
    deforms: &[DeformOp],
    detail: DetailLevel,
) -> Vec<Triangle> {
    for op in deforms {
        match *op {
            DeformOp::Bend {
                degrees,
                along,
                toward,
                s_anchor,
                s_min,
                s_max,
                v_ref,
            } => {
                let len = s_max - s_min;
                if len <= 1e-9 || degrees.abs() <= 1e-9 {
                    continue;
                }
                let segs = detail.segments_for_angle(degrees).max(2);
                let planes: Vec<f64> = (1..segs)
                    .map(|k| s_min + len * (k as f64 / segs as f64))
                    .collect();
                tris = slice_triangles_along_axis(tris, along, &planes);

                let w = along.cross(toward).normalize();
                let theta_total = degrees.to_radians();
                let r = len / theta_total;

                let bend_pt = |p: Vec3| -> Vec3 {
                    let s_rel = p.dot(along) - s_anchor;
                    let v_rel = p.dot(toward) - v_ref;
                    let w_val = p.dot(w);
                    let alpha = s_rel / r;
                    let s_new = (r - v_rel) * alpha.sin();
                    let v_new = r - (r - v_rel) * alpha.cos();
                    along
                        .scale(s_anchor + s_new)
                        .add(toward.scale(v_ref + v_new))
                        .add(w.scale(w_val))
                };

                for tri in &mut tris {
                    tri.v = [bend_pt(tri.v[0]), bend_pt(tri.v[1]), bend_pt(tri.v[2])];
                    let n = tri.v[1]
                        .sub(tri.v[0])
                        .cross(tri.v[2].sub(tri.v[0]))
                        .normalize();
                    tri.normal = n;
                    tri.v_normals = [n, n, n];
                }
            }
            DeformOp::Twist {
                degrees,
                along,
                center,
                s_min,
                s_max,
            } => {
                let len = s_max - s_min;
                if len <= 1e-9 || degrees.abs() <= 1e-9 {
                    continue;
                }
                let segs = detail.segments_for_angle(degrees).max(2);
                let planes: Vec<f64> = (1..segs)
                    .map(|k| s_min + len * (k as f64 / segs as f64))
                    .collect();
                tris = slice_triangles_along_axis(tris, along, &planes);

                let twist_pt = |p: Vec3| -> Vec3 {
                    let frac = (p.dot(along) - s_min) / len;
                    let rot = Mat3::from_axis_angle_deg(along, degrees * frac);
                    rot.mul_vec(p.sub(center)).add(center)
                };

                for tri in &mut tris {
                    tri.v = [twist_pt(tri.v[0]), twist_pt(tri.v[1]), twist_pt(tri.v[2])];
                    let n = tri.v[1]
                        .sub(tri.v[0])
                        .cross(tri.v[2].sub(tri.v[0]))
                        .normalize();
                    tri.normal = n;
                    tri.v_normals = [n, n, n];
                }
            }
            DeformOp::SliceOnly {
                along,
                s_min,
                s_max,
                degrees_for_segs,
            } => {
                let len = s_max - s_min;
                if len <= 1e-9 || degrees_for_segs.abs() <= 1e-9 {
                    continue;
                }
                let segs = detail.segments_for_angle(degrees_for_segs).max(2);
                let planes: Vec<f64> = (1..segs)
                    .map(|k| s_min + len * (k as f64 / segs as f64))
                    .collect();
                tris = slice_triangles_along_axis(tris, along, &planes);
            }
        }
    }
    tris
}

/// Slice a triangle mesh cleanly along sorted planes `p · axis = plane_val` without creating T-junctions.
fn slice_triangles_along_axis(
    mut tris: Vec<Triangle>,
    axis: Vec3,
    planes: &[f64],
) -> Vec<Triangle> {
    const EPS: f64 = 1e-10;
    for &plane in planes {
        let mut next = Vec::with_capacity(tris.len() + tris.len() / 4);
        for tri in tris {
            let d = [
                tri.v[0].dot(axis) - plane,
                tri.v[1].dot(axis) - plane,
                tri.v[2].dot(axis) - plane,
            ];
            let all_neg = d[0] <= EPS && d[1] <= EPS && d[2] <= EPS;
            let all_pos = d[0] >= -EPS && d[1] >= -EPS && d[2] >= -EPS;
            if all_neg || all_pos {
                next.push(tri);
                continue;
            }

            // Canonical interpolation on edge (a, b) with signed distances (da, db) so shared edges
            // always produce the bit-identical intersection point regardless of edge direction.
            let intersect = |a: Vec3, da: f64, b: Vec3, db: f64| -> (Vec3, f64) {
                if da < db {
                    let t = (-da / (db - da)).clamp(0.0, 1.0);
                    (a.add(b.sub(a).scale(t)), t)
                } else {
                    let t = (-db / (da - db)).clamp(0.0, 1.0);
                    (b.add(a.sub(b).scale(t)), 1.0 - t)
                }
            };
            let lerp_vc = |ca: [f32; 3], cb: [f32; 3], t: f64| -> [f32; 3] {
                let tf = t as f32;
                [
                    ca[0] + (cb[0] - ca[0]) * tf,
                    ca[1] + (cb[1] - ca[1]) * tf,
                    ca[2] + (cb[2] - ca[2]) * tf,
                ]
            };
            let lerp_uv = |ua: [f64; 2], ub: [f64; 2], t: f64| -> [f64; 2] {
                [ua[0] + (ub[0] - ua[0]) * t, ua[1] + (ub[1] - ua[1]) * t]
            };
            let push_sub = |out: &mut Vec<Triangle>,
                            v0: Vec3,
                            v1: Vec3,
                            v2: Vec3,
                            color_idx: usize,
                            vc: Option<[[f32; 3]; 3]>,
                            uv: [[f64; 2]; 3],
                            texture_idx: Option<usize>,
                            chip_role: ChipRole| {
                let cross = v1.sub(v0).cross(v2.sub(v0));
                let len = cross.length();
                if len <= 1e-14 {
                    return;
                }
                let n = cross.scale(1.0 / len);
                out.push(Triangle {
                    v: [v0, v1, v2],
                    normal: n,
                    v_normals: [n, n, n],
                    color_idx,
                    vertex_colors: vc,
                    uv,
                    texture_idx,
                    chip_role,
                });
            };

            let side: [i8; 3] = [
                if d[0] > EPS {
                    1
                } else if d[0] < -EPS {
                    -1
                } else {
                    0
                },
                if d[1] > EPS {
                    1
                } else if d[1] < -EPS {
                    -1
                } else {
                    0
                },
                if d[2] > EPS {
                    1
                } else if d[2] < -EPS {
                    -1
                } else {
                    0
                },
            ];

            // Case 1: one vertex lies directly on the plane, the other two straddle it -> 2 triangles
            if let Some(zero_idx) = side.iter().position(|&s| s == 0) {
                let i0 = zero_idx;
                let i1 = (zero_idx + 1) % 3;
                let i2 = (zero_idx + 2) % 3;
                let (q, t12) = intersect(tri.v[i1], d[i1], tri.v[i2], d[i2]);
                let uv_q = lerp_uv(tri.uv[i1], tri.uv[i2], t12);
                let (vc1, vc2) = match tri.vertex_colors {
                    Some(vc) => {
                        let cq = lerp_vc(vc[i1], vc[i2], t12);
                        (Some([vc[i0], vc[i1], cq]), Some([vc[i0], cq, vc[i2]]))
                    }
                    None => (None, None),
                };
                push_sub(
                    &mut next,
                    tri.v[i0],
                    tri.v[i1],
                    q,
                    tri.color_idx,
                    vc1,
                    [tri.uv[i0], tri.uv[i1], uv_q],
                    tri.texture_idx,
                    tri.chip_role,
                );
                push_sub(
                    &mut next,
                    tri.v[i0],
                    q,
                    tri.v[i2],
                    tri.color_idx,
                    vc2,
                    [tri.uv[i0], uv_q, tri.uv[i2]],
                    tri.texture_idx,
                    tri.chip_role,
                );
                continue;
            }

            // Case 2: 1 vertex on one side, 2 on the other -> 3 triangles
            let pos_count = side.iter().filter(|&&s| s > 0).count();
            let lone_sign: i8 = if pos_count == 1 { 1 } else { -1 };
            let lone_idx = side.iter().position(|&s| s == lone_sign).unwrap();
            let i0 = lone_idx;
            let i1 = (lone_idx + 1) % 3;
            let i2 = (lone_idx + 2) % 3;
            let (q01, t01) = intersect(tri.v[i0], d[i0], tri.v[i1], d[i1]);
            let (q02, t02) = intersect(tri.v[i0], d[i0], tri.v[i2], d[i2]);
            let uv01 = lerp_uv(tri.uv[i0], tri.uv[i1], t01);
            let uv02 = lerp_uv(tri.uv[i0], tri.uv[i2], t02);
            let (vc1, vc2, vc3) = match tri.vertex_colors {
                Some(vc) => {
                    let c01 = lerp_vc(vc[i0], vc[i1], t01);
                    let c02 = lerp_vc(vc[i0], vc[i2], t02);
                    (
                        Some([vc[i0], c01, c02]),
                        Some([c01, vc[i1], vc[i2]]),
                        Some([c01, vc[i2], c02]),
                    )
                }
                None => (None, None, None),
            };
            push_sub(
                &mut next,
                tri.v[i0],
                q01,
                q02,
                tri.color_idx,
                vc1,
                [tri.uv[i0], uv01, uv02],
                tri.texture_idx,
                tri.chip_role,
            );
            push_sub(
                &mut next,
                q01,
                tri.v[i1],
                tri.v[i2],
                tri.color_idx,
                vc2,
                [uv01, tri.uv[i1], tri.uv[i2]],
                tri.texture_idx,
                tri.chip_role,
            );
            push_sub(
                &mut next,
                q01,
                tri.v[i2],
                q02,
                tri.color_idx,
                vc3,
                [uv01, tri.uv[i2], uv02],
                tri.texture_idx,
                tri.chip_role,
            );
        }
        tris = next;
    }
    tris
}

/// Parse a box edge specification (e.g. `"top front"`, `"left_back"`) into `(axis_mask, signs)`.
/// Returns the two fixed axes and their signs (+1 or -1), and the free axis index (0=X, 1=Y, 2=Z).
pub fn parse_box_edge(which: &str) -> Result<(usize, [(usize, f64); 2]), String> {
    let norm = which.trim().to_ascii_lowercase().replace(['-', ' '], "_");
    let tokens: Vec<&str> = norm.split('_').filter(|s| !s.is_empty()).collect();
    if tokens.len() != 2 {
        return Err(format!(
            "edge: invalid edge {which:?}; expected two orthogonal face words such as 'top front', 'bottom left', or 'front right'"
        ));
    }
    let parse_face = |tok: &str| -> Result<(usize, f64), String> {
        match tok {
            "left" => Ok((0, 1.0)),
            "right" => Ok((0, -1.0)),
            "top" => Ok((1, 1.0)),
            "bottom" => Ok((1, -1.0)),
            "front" => Ok((2, 1.0)),
            "back" => Ok((2, -1.0)),
            _ => Err(format!(
                "edge: unknown face word {tok:?} in {which:?}; expected two orthogonal words from top/bottom, left/right, front/back"
            )),
        }
    };
    let f0 = parse_face(tokens[0])?;
    let f1 = parse_face(tokens[1])?;
    if f0.0 == f1.0 {
        return Err(format!(
            "edge: {which:?} names two faces on the same axis; expected two orthogonal face words"
        ));
    }
    let free_axis = 3 - f0.0 - f1.0;
    Ok((free_axis, [f0, f1]))
}

/// Compute the 3D `CurvePath` of a named edge of a box (including taper and current transform).
pub fn box_edge_path(
    width: f64,
    height: f64,
    depth: f64,
    taper: (f64, f64),
    transform: RigidTransform,
    which: &str,
) -> Result<CurvePath, String> {
    let (free_axis, fixed) = parse_box_edge(which)?;
    let half = [width * 0.5, height * 0.5, depth * 0.5];

    let make_corner = |free_sign: f64| -> Vec3 {
        let mut coords = [0.0; 3];
        coords[fixed[0].0] = fixed[0].1 * half[fixed[0].0];
        coords[fixed[1].0] = fixed[1].1 * half[fixed[1].0];
        coords[free_axis] = free_sign * half[free_axis];
        // Apply taper on top face (y > 0)
        if coords[1] > 0.0 {
            coords[0] *= taper.0;
            coords[2] *= taper.1;
        }
        transform.transform_point(Vec3::new(coords[0], coords[1], coords[2]))
    };

    let p0 = make_corner(-1.0);
    let p1 = make_corner(1.0);
    CurvePath::from_points(vec![p0, p1], false, false)
}

/// Helper: check if a triangle mesh is a closed manifold (every undirected edge shared by an even
/// number of half-edges with opposite orientation). Useful for tests and verification.
pub fn is_mesh_closed(mesh: &PartMesh) -> bool {
    if mesh.triangles.is_empty() {
        return false;
    }
    let q = |v: Vec3| -> (i64, i64, i64) {
        (
            (v.x * 1e5).round() as i64,
            (v.y * 1e5).round() as i64,
            (v.z * 1e5).round() as i64,
        )
    };
    let mut directed: HashMap<((i64, i64, i64), (i64, i64, i64)), i32> = HashMap::new();
    for tri in &mesh.triangles {
        let vs = [q(tri.v[0]), q(tri.v[1]), q(tri.v[2])];
        for i in 0..3 {
            let a = vs[i];
            let b = vs[(i + 1) % 3];
            if a == b {
                continue;
            }
            if a < b {
                *directed.entry((a, b)).or_insert(0) += 1;
            } else {
                *directed.entry((b, a)).or_insert(0) -= 1;
            }
        }
    }
    directed.values().all(|&bal| bal == 0)
}

/// Compute placement fractions for `shape.along(path, ...)`.
pub fn compute_along_fractions(
    path: &CurvePath,
    count: Option<usize>,
    spacing: Option<f64>,
    start: f64,
    end: f64,
) -> Result<Vec<f64>, String> {
    if count.is_some() == spacing.is_some() {
        return Err(
            "along: provide exactly one of 'count' or 'spacing' (not both and not neither)"
                .to_string(),
        );
    }
    let s = validate_fraction("start", start)?;
    let e = validate_fraction("end", end)?;
    if e < s - 1e-9 {
        return Err(format!(
            "end: invalid range [start={start}, end={end}]; end must be >= start"
        ));
    }
    let span = (e - s).max(0.0);
    let full_closed = path.closed && s <= 1e-9 && e >= 1.0 - 1e-9;

    if let Some(n) = count {
        if n == 0 {
            return Err("count: invalid value 0; must be an integer >= 1".to_string());
        }
        if n == 1 {
            return Ok(vec![if full_closed { 0.0 } else { 0.5 * (s + e) }]);
        }
        if full_closed {
            Ok((0..n).map(|i| i as f64 / n as f64).collect())
        } else {
            Ok((0..n)
                .map(|i| s + span * (i as f64 / (n - 1) as f64))
                .collect())
        }
    } else {
        let sp = spacing.unwrap();
        if !sp.is_finite() || sp <= 0.0 {
            return Err(format!(
                "spacing: invalid value {sp}; must be a finite number > 0"
            ));
        }
        let span_len = path.length() * span;
        if full_closed {
            let n = (span_len / sp).floor().max(1.0) as usize;
            Ok((0..n).map(|i| i as f64 / n as f64).collect())
        } else {
            let steps = (span_len / sp).floor() as usize;
            let mut out = Vec::with_capacity(steps + 1);
            for i in 0..=steps {
                let frac = (s + (i as f64 * sp) / path.length()).min(e);
                out.push(frac);
            }
            Ok(out)
        }
    }
}

/// Compute `PartMesh` bounds from its triangles (fallback to `Vec3::ZERO` if empty).
pub fn bounds_of_triangles(tris: &[Triangle]) -> Aabb {
    let mut pts = Vec::with_capacity(tris.len() * 3);
    for t in tris {
        pts.push(t.v[0]);
        pts.push(t.v[1]);
        pts.push(t.v[2]);
    }
    if pts.is_empty() {
        Aabb {
            min: Vec3::ZERO,
            max: Vec3::ZERO,
        }
    } else {
        Aabb::from_points(&pts)
    }
}
