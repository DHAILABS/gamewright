//! Rooms and passages whose walls lean and bulge: cross-sections interpolated
//! vertically by a cubic Hermite curve, built layer by layer as outlines for
//! collision and drawn as one continuous smooth skin.
use super::outline::{self, Region, SMOOTH, STRAY, SUB, Xz};
use super::*;
use glam::{DVec2, DVec3, Vec3};
use i_overlay::i_shape::int::shape::{IntContour, IntShape};

const MIN_SECTIONS: usize = 2;
const MAX_SECTIONS: usize = 64;
const MAX_SECTION_POINTS: usize = 1024;
const MAX_RESAMPLE_POINTS: usize = 512;
/// Margin in steps around a cell when indexing middle edges so any point
/// within `STRAY` of an edge finds it in its own cell.
const MARGIN: i64 = 4;

/// Twice the signed area of a 2D polygon in (x, z).
fn signed_area2(pts: &[DVec2]) -> f64 {
    let Some(&o) = pts.first() else { return 0. };
    (1..pts.len().saturating_sub(1))
        .map(|i| (pts[i] - o).perp_dot(pts[i + 1] - o))
        .sum()
}

/// Check that a raw outline has 3 to 1024 finite in-range points and forms a
/// single simple loop enclosing non-zero area.
fn validate_outline(pts: &[[f64; 2]], label: &str) -> Result<Vec<DVec2>, String> {
    if !(3..=MAX_SECTION_POINTS).contains(&pts.len()) {
        return Err(format!(
            "{label}: an outline needs 3 to {MAX_SECTION_POINTS} points"
        ));
    }
    outline::prepare(pts, Pose::default()).map_err(|e| format!("{label}: {e}"))?;
    Ok(pts.iter().map(|&[x, z]| DVec2::new(x, z)).collect())
}

/// Move each point of `base` along its inward bisector by `inset` (positive
/// shrinks, negative grows), scaled by `1 / max(bisector · edge normal, 0.5)`,
/// then add `shift`.
fn inset_shift(base: &[DVec2], inset: f64, shift: [f64; 2]) -> Vec<DVec2> {
    let shift = DVec2::new(shift[0], shift[1]);
    if inset == 0. {
        return base.iter().map(|&p| p + shift).collect();
    }
    let sign = if signed_area2(base) >= 0. { 1. } else { -1. };
    let n = base.len();
    let edge_dir = |from: usize, step: isize| -> DVec2 {
        let mut cur = from;
        for _ in 0..n {
            let next = (cur as isize + step).rem_euclid(n as isize) as usize;
            let d = if step > 0 {
                base[next] - base[cur]
            } else {
                base[cur] - base[next]
            };
            if let Some(u) = d.try_normalize() {
                return u;
            }
            cur = next;
        }
        DVec2::X
    };
    (0..n)
        .map(|i| {
            let e_prev = edge_dir(i, -1);
            let e_next = edge_dir(i, 1);
            let n_prev = DVec2::new(-e_prev.y, e_prev.x) * sign;
            let n_next = DVec2::new(-e_next.y, e_next.x) * sign;
            let bis = (n_prev + n_next).try_normalize().unwrap_or(n_next);
            let scale = 1. / bis.dot(n_next).max(0.5);
            base[i] + bis * (inset * scale) + shift
        })
        .collect()
}

/// Resolve one section to its validated local-cell polygon.
fn resolve_section(
    index: usize,
    section: &Section,
    base: Option<&[DVec2]>,
    base_sign: f64,
) -> Result<Vec<DVec2>, String> {
    let label = format!("section {index} (y {})", section.y);
    match (&section.outline, section.inset, section.shift) {
        (Some(_), Some(_), _) | (Some(_), _, Some(_)) => Err(format!(
            "{label}: cannot give both outline and inset or shift"
        )),
        (Some(own), None, None) => validate_outline(own, &label),
        (None, inset, shift) => {
            let Some(base) = base else {
                return Err(format!("{label}: needs an outline, or a top-level outline"));
            };
            let inset = inset.unwrap_or(0.);
            let shift = shift.unwrap_or([0., 0.]);
            if !inset.is_finite() {
                return Err(format!("{label}: inset must be a finite number"));
            }
            if !(shift[0].is_finite() && shift[1].is_finite()) {
                return Err(format!("{label}: shift must be two finite numbers"));
            }
            let pts = inset_shift(base, inset, shift);
            let raw: Vec<[f64; 2]> = pts.iter().map(|p| [p.x, p.y]).collect();
            outline::prepare(&raw, Pose::default()).map_err(|e| format!("{label}: {e}"))?;
            if signed_area2(&pts) * base_sign <= 0. {
                return Err(format!("{label}: the outline crosses or encloses no area"));
            }
            Ok(pts)
        }
    }
}

/// Resolve a sections step's lowest section outline in local cells, with any
/// `inset` and `shift` applied to the top-level `outline`.
pub fn lowest_section_outline(
    sections: &[Section],
    outline: Option<&[[f64; 2]]>,
) -> Result<Vec<[f64; 2]>, String> {
    let (index, lowest) = sections
        .iter()
        .enumerate()
        .min_by(|a, b| a.1.y.total_cmp(&b.1.y))
        .ok_or_else(|| "sections: expected at least one section".to_string())?;
    let base = match outline {
        Some(raw) if lowest.outline.is_none() => Some(validate_outline(raw, "sections outline")?),
        _ => None,
    };
    let base_sign = base
        .as_deref()
        .map_or(1., |b| if signed_area2(b) >= 0. { 1. } else { -1. });
    let pts = resolve_section(index, lowest, base.as_deref(), base_sign)?;
    Ok(pts.into_iter().map(|p| [p.x, p.y]).collect())
}

/// Resample a closed polygon by arc length to `target_n` points, starting where
/// the ray +X from its centroid first crosses it and wound with `want_sign`.
fn resample_polygon(pts: &[DVec2], target_n: usize, want_sign: f64) -> Vec<DVec2> {
    let mut poly = pts.to_vec();
    if signed_area2(&poly) * want_sign < 0. {
        poly.reverse();
    }
    let m = poly.len();
    let o = poly[0];
    let (mut a2, mut cx, mut cz) = (0., 0., 0.);
    for i in 0..m {
        let a = poly[i] - o;
        let b = poly[(i + 1) % m] - o;
        let cross = a.perp_dot(b);
        a2 += cross;
        cx += (a.x + b.x) * cross;
        cz += (a.y + b.y) * cross;
    }
    let centroid = if a2.abs() > 1e-12 {
        o + DVec2::new(cx, cz) / (3. * a2)
    } else {
        poly.iter().copied().sum::<DVec2>() / m as f64
    };
    let mut best: Option<(f64, usize, f64)> = None;
    for i in 0..m {
        let (a, b) = (poly[i], poly[(i + 1) % m]);
        if (a.y <= centroid.y) != (b.y <= centroid.y) {
            let t = (centroid.y - a.y) / (b.y - a.y);
            let x = a.x + t * (b.x - a.x);
            let dx = x - centroid.x;
            if dx >= -1e-9 && best.is_none_or(|prev| dx < prev.0) {
                best = Some((dx.max(0.), i, t.clamp(0., 1.)));
            }
        } else if (a.y - centroid.y).abs() < 1e-9 && (b.y - centroid.y).abs() < 1e-9 {
            let (lo, hi) = (a.x.min(b.x), a.x.max(b.x));
            if hi >= centroid.x - 1e-9 {
                let x = centroid.x.max(lo);
                let dx = (x - centroid.x).max(0.);
                let t = if (b.x - a.x).abs() > 1e-12 {
                    ((x - a.x) / (b.x - a.x)).clamp(0., 1.)
                } else {
                    0.
                };
                if best.is_none_or(|prev| dx < prev.0) {
                    best = Some((dx, i, t));
                }
            }
        }
    }
    let (_, i0, t0) = best.unwrap_or_else(|| {
        let (i, _) = poly
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.x.total_cmp(&b.1.x))
            .unwrap();
        (0., i, 0.)
    });
    let start = poly[i0].lerp(poly[(i0 + 1) % m], t0);
    let mut loop_pts = Vec::with_capacity(m + 2);
    loop_pts.push(start);
    for k in 1..=m {
        loop_pts.push(poly[(i0 + k) % m]);
    }
    loop_pts.push(start);
    let mut cum = Vec::with_capacity(loop_pts.len());
    cum.push(0.);
    for w in loop_pts.windows(2) {
        cum.push(cum.last().unwrap() + w[0].distance(w[1]));
    }
    let total = *cum.last().unwrap();
    let mut out = Vec::with_capacity(target_n);
    let mut seg = 0usize;
    for j in 0..target_n {
        let target = j as f64 / target_n as f64 * total;
        while seg + 1 < loop_pts.len() - 1 && cum[seg + 1] < target {
            seg += 1;
        }
        let len = cum[seg + 1] - cum[seg];
        let f = if len > 1e-12 {
            ((target - cum[seg]) / len).clamp(0., 1.)
        } else {
            0.
        };
        out.push(loop_pts[seg].lerp(loop_pts[seg + 1], f));
    }
    out
}

/// Catmull-Rom / cubic Hermite curves through matched section points in y.
struct Curves {
    ys: Vec<f64>,
    pts: Vec<Vec<DVec2>>,
    tangents: Vec<Vec<DVec2>>,
}

impl Curves {
    fn new(ys: Vec<f64>, pts: Vec<Vec<DVec2>>) -> Self {
        let m = ys.len();
        let n = pts[0].len();
        let mut tangents = vec![vec![DVec2::ZERO; n]; m];
        for (k, row) in tangents.iter_mut().enumerate() {
            let (prev, next) = if k == 0 {
                (0, 1)
            } else if k + 1 == m {
                (m - 2, m - 1)
            } else {
                (k - 1, k + 1)
            };
            let inv_dy = 1. / (ys[next] - ys[prev]);
            for (i, dst) in row.iter_mut().enumerate() {
                *dst = (pts[next][i] - pts[prev][i]) * inv_dy;
            }
        }
        Self { ys, pts, tangents }
    }
    /// Position and derivative `dp/dy` of curve `i` at local height `h`.
    fn eval(&self, i: usize, h: f64) -> (DVec2, DVec2) {
        let m = self.ys.len();
        let k = self
            .ys
            .partition_point(|&y| y <= h)
            .saturating_sub(1)
            .min(m - 2);
        let dy = self.ys[k + 1] - self.ys[k];
        let t = ((h - self.ys[k]) / dy).clamp(0., 1.);
        let (t2, t3) = (t * t, t * t * t);
        let p0 = self.pts[k][i];
        let p1 = self.pts[k + 1][i];
        let v0 = self.tangents[k][i] * dy;
        let v1 = self.tangents[k + 1][i] * dy;
        let pos = p0 * (2. * t3 - 3. * t2 + 1.)
            + v0 * (t3 - 2. * t2 + t)
            + p1 * (-2. * t3 + 3. * t2)
            + v1 * (t3 - t2);
        let dp_dt = p0 * (6. * t2 - 6. * t)
            + v0 * (3. * t2 - 4. * t + 1.)
            + p1 * (-6. * t2 + 6. * t)
            + v1 * (3. * t2 - 2. * t);
        (pos, dp_dt / dy)
    }
}

fn turn_vec(v: DVec2, turn: u8) -> DVec2 {
    match turn {
        0 => v,
        1 => DVec2::new(v.y, -v.x),
        2 => -v,
        _ => DVec2::new(-v.y, v.x),
    }
}

fn pose_steps(p: DVec2, pose: Pose) -> DVec2 {
    let [x, z] = [(p.x * SUB as f64).round(), (p.y * SUB as f64).round()];
    let v = turn_vec(DVec2::new(x, z), pose.turn);
    DVec2::new(
        v.x + pose.at[0] as f64 * SUB as f64,
        v.y + pose.at[2] as f64 * SUB as f64,
    )
}

/// One middle-polygon edge of a skin, stored under the cells it crosses.
#[derive(Clone, Copy)]
struct SkinSpan {
    skin: usize,
    index: usize,
    from: DVec2,
    dir: DVec2,
    length: f64,
}

impl SkinSpan {
    fn along(&self, p: DVec2) -> Option<(f64, f64)> {
        let d = p - self.from;
        let t = d.dot(self.dir);
        let off = d.perp_dot(self.dir).abs();
        if off <= STRAY && (-STRAY..=self.length + STRAY).contains(&t) {
            let clamped = t.clamp(0., self.length);
            let err = off.hypot(t - clamped);
            Some((clamped / self.length, err))
        } else {
            None
        }
    }
}

/// One lofted step's rings, normals, UVs and per-layer middle polygons, all
/// posed into world lattice steps.
struct Skin {
    y_lo: i32,
    n: usize,
    /// `L + 1` rings of `n` XZ points in steps, from `y_lo` to `y_hi`.
    rings: Vec<Vec<DVec2>>,
    /// Normal at each ring point for the incoming edge (`i - 1`) and outgoing
    /// edge (`i`). Equal at smooth corners, split at corners sharper than 35°.
    n_in: Vec<Vec<DVec3>>,
    n_out: Vec<Vec<DVec3>>,
    /// Cumulative distance round each ring from point 0, in steps (`n + 1` entries).
    u: Vec<Vec<f64>>,
    /// Cumulative distance up the skin along each point's curve, in steps.
    v: Vec<Vec<f64>>,
    /// Middle polygon of each layer `0..L`, in steps.
    middles: Vec<Vec<DVec2>>,
}

/// All section skins collected while building a plan.
#[derive(Default)]
pub(super) struct Skins {
    list: Vec<Skin>,
    /// Per world layer Y, per cell `[x, z]`, the skin middle edges passing near it.
    lines: BTreeMap<i32, FastMap<[i32; 2], Vec<SkinSpan>>>,
    /// Per internal layer boundary height `h`, the Xor strips to subtract from caps.
    strips: BTreeMap<i32, Vec<IntShape<i32>>>,
}

/// A matched stretch of a skin for one wall seg.
pub(super) struct BandMatch {
    skin: usize,
    start: f64,
    diff: f64,
}

impl Skins {
    pub(super) fn exclude_bands(&self, walls: &mut Vec<super::Collider>, unit: f32) {
        for skin in &self.list {
            let (lo, hi) = skin.rings.iter().flatten().fold(
                (DVec2::INFINITY, DVec2::NEG_INFINITY), |(lo, hi), &p| (lo.min(p), hi.max(p)));
            let scale = f64::from(unit) / SUB as f64;
            let bottom = skin.y_lo as f32 * unit;
            let top = (skin.y_lo + skin.middles.len() as i32) as f32 * unit;
            walls.retain(|b| b.max[1] <= bottom || b.min[1] >= top
                || b.max[0] <= (lo.x * scale) as f32 || b.min[0] >= (hi.x * scale) as f32
                || b.max[2] <= (lo.y * scale) as f32 || b.min[2] >= (hi.y * scale) as f32);
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.list.is_empty()
    }
    pub(super) fn has_layer(&self, y: i32) -> bool {
        self.lines.contains_key(&y)
    }
    /// Unioned cap-subtraction strip at each internal layer boundary height,
    /// padded by 2 steps so 1-step cell-clipping slivers along the strip's
    /// edges are removed too.
    pub(super) fn cap_strips(&self) -> BTreeMap<i32, Region> {
        self.strips
            .iter()
            .filter_map(|(&h, shapes)| {
                let r = outline::union(shapes);
                if r.is_empty() {
                    return None;
                }
                let mut padded = r.clone();
                let pad = 2.;
                for contour in r.iter().flatten() {
                    let m = contour.len();
                    for i in 0..m {
                        let a = DVec2::new(contour[i].x as f64, contour[i].y as f64);
                        let b = DVec2::new(
                            contour[(i + 1) % m].x as f64,
                            contour[(i + 1) % m].y as f64,
                        );
                        let Some(d) = (b - a).try_normalize() else {
                            continue;
                        };
                        let n = DVec2::new(-d.y, d.x);
                        let quad = [
                            a - d * pad - n * pad,
                            b + d * pad - n * pad,
                            b + d * pad + n * pad,
                            a - d * pad + n * pad,
                        ]
                        .map(|p| {
                            i_overlay::i_float::int::point::IntPoint::new(
                                p.x.round() as i32,
                                p.y.round() as i32,
                            )
                        });
                        padded.push(vec![quad.to_vec()]);
                    }
                }
                let out = outline::union(&padded);
                (!out.is_empty()).then_some((h, out))
            })
            .collect()
    }
    /// If both ends of seg `a -> b` in layer `y` lie along the same skin's
    /// middle edges, return the match for the skin written last.
    pub(super) fn match_seg(&self, y: i32, a: Xz, b: Xz) -> Option<BandMatch> {
        let layer_lines = self.lines.get(&y)?;
        let cell = |p: Xz| {
            [
                p[0].div_euclid(SUB as i64) as i32,
                p[1].div_euclid(SUB as i64) as i32,
            ]
        };
        let spans_a = layer_lines.get(&cell(a))?;
        let spans_b = layer_lines.get(&cell(b))?;
        let pa_v = DVec2::new(a[0] as f64, a[1] as f64);
        let pb_v = DVec2::new(b[0] as f64, b[1] as f64);
        let ab = pb_v - pa_v;
        let ab_len = ab.length();
        if ab_len < 1e-6 {
            return None;
        }
        let ab_dir = ab / ab_len;
        let mut ma: Vec<(usize, f64, f64)> = vec![];
        for sp in spans_a {
            if let Some((frac, err)) = sp.along(pa_v) {
                let n = self.list[sp.skin].n as f64;
                ma.push((sp.skin, (sp.index as f64 + frac).rem_euclid(n), err));
            }
        }
        if ma.is_empty() {
            return None;
        }
        let mut mb: Vec<(usize, f64, f64)> = vec![];
        for sp in spans_b {
            if let Some((frac, err)) = sp.along(pb_v) {
                let n = self.list[sp.skin].n as f64;
                mb.push((sp.skin, (sp.index as f64 + frac).rem_euclid(n), err));
            }
        }
        if mb.is_empty() {
            return None;
        }
        // Candidate skins appearing at both ends, latest written first.
        let mut skins: Vec<usize> = ma
            .iter()
            .map(|m| m.0)
            .filter(|id| mb.iter().any(|m| m.0 == *id))
            .collect();
        skins.sort_unstable();
        skins.dedup();
        for &skin_idx in skins.iter().rev() {
            let skin = &self.list[skin_idx];
            let layer_idx = (y - skin.y_lo) as usize;
            let mid = &skin.middles[layer_idx];
            let n = skin.n as f64;
            let mut best: Option<(f64, bool, f64, f64)> = None;
            for &(_, pa, ea) in ma.iter().filter(|m| m.0 == skin_idx) {
                for &(_, pb, eb) in mb.iter().filter(|m| m.0 == skin_idx) {
                    let mut d_short = (pb - pa).rem_euclid(n);
                    if d_short > n * 0.5 {
                        d_short -= n;
                    }
                    let d_long = if d_short > 0. {
                        d_short - n
                    } else {
                        d_short + n
                    };
                    for (is_short, diff) in [(true, d_short), (false, d_long)] {
                        if !valid_path(pa, diff, pa_v, ab_dir, ab_len, mid) {
                            continue;
                        }
                        let score = ea + eb;
                        let better = match best {
                            None => true,
                            Some((bs, bshort, ..)) => {
                                (is_short && !bshort) || (is_short == bshort && score < bs)
                            }
                        };
                        if better {
                            best = Some((score, is_short, pa, diff));
                        }
                    }
                }
            }
            if let Some((_, _, start, diff)) = best {
                return Some(BandMatch {
                    skin: skin_idx,
                    start,
                    diff,
                });
            }
        }
        None
    }

    /// Emit the band quads for a matched seg from ring `y` to ring `y + 1`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn emit_band<F>(
        &self,
        m: &BandMatch,
        y: i32,
        a: Xz,
        b: Xz,
        paint: u16,
        unit: f32,
        emit: &mut F,
    ) -> Result<(), String>
    where
        F: FnMut([Vec3; 3], [[f32; 3]; 3], [[f32; 2]; 3], Vec3, u16) -> Result<(), String>,
    {
        let skin = &self.list[m.skin];
        let r = (y - skin.y_lo) as usize;
        let n = skin.n;
        let scale = unit as f64 / SUB as f64;
        let y0 = y as f32 * unit;
        let y1 = (y + 1) as f32 * unit;
        let d = DVec2::new((b[0] - a[0]) as f64, (b[1] - a[1]) as f64);
        let facing = Vec3::new(d.y as f32, 0., -d.x as f32);
        let forward = m.diff > 0.;
        let sign = if forward { -1. } else { 1. };
        let y_lo_m = skin.y_lo as f64 * unit as f64;

        let pos = |ring: usize, i: usize, f: f64, ym: f32| -> Vec3 {
            let p = skin.rings[ring][i].lerp(skin.rings[ring][(i + 1) % n], f);
            Vec3::new((p.x * scale) as f32, ym, (p.y * scale) as f32)
        };
        let norm = |ring: usize, i: usize, f: f64| -> [f32; 3] {
            let n0 = skin.n_out[ring][i];
            let n1 = skin.n_in[ring][(i + 1) % n];
            let v = n0.lerp(n1, f).try_normalize().unwrap_or(n0) * sign;
            [v.x as f32, v.y as f32, v.z as f32]
        };
        let uv = |ring: usize, i: usize, f: f64| -> [f32; 2] {
            let u_steps = skin.u[ring][i] + f * (skin.u[ring][i + 1] - skin.u[ring][i]);
            let v_steps = skin.v[ring][i] + f * (skin.v[ring][(i + 1) % n] - skin.v[ring][i]);
            [
                (sign * u_steps * scale) as f32,
                -(y_lo_m + v_steps * scale) as f32,
            ]
        };

        let mut cur = m.start;
        let end = m.start + m.diff;
        if forward {
            while cur < end - 1e-9 {
                let edge_raw = cur.floor() as isize;
                let next = ((edge_raw + 1) as f64).min(end);
                let i = edge_raw.rem_euclid(n as isize) as usize;
                let f0 = (cur - edge_raw as f64).clamp(0., 1.);
                let f1 = (next - edge_raw as f64).clamp(0., 1.);
                cur = next;
                if (f1 - f0).abs() < 1e-7 {
                    continue;
                }
                let (a0, b0, b1, a1) = (
                    pos(r, i, f0, y0),
                    pos(r, i, f1, y0),
                    pos(r + 1, i, f1, y1),
                    pos(r + 1, i, f0, y1),
                );
                let (na0, nb0, nb1, na1) = (
                    norm(r, i, f0),
                    norm(r, i, f1),
                    norm(r + 1, i, f1),
                    norm(r + 1, i, f0),
                );
                let (ua0, ub0, ub1, ua1) = (
                    uv(r, i, f0),
                    uv(r, i, f1),
                    uv(r + 1, i, f1),
                    uv(r + 1, i, f0),
                );
                emit(
                    [a0, b0, b1],
                    [na0, nb0, nb1],
                    [ua0, ub0, ub1],
                    facing,
                    paint,
                )?;
                emit(
                    [a0, b1, a1],
                    [na0, nb1, na1],
                    [ua0, ub1, ua1],
                    facing,
                    paint,
                )?;
            }
        } else {
            while cur > end + 1e-9 {
                let edge_raw = cur.ceil() as isize - 1;
                let next = (edge_raw as f64).max(end);
                let i = edge_raw.rem_euclid(n as isize) as usize;
                let f0 = (cur - edge_raw as f64).clamp(0., 1.);
                let f1 = (next - edge_raw as f64).clamp(0., 1.);
                cur = next;
                if (f1 - f0).abs() < 1e-7 {
                    continue;
                }
                let (a0, b0, b1, a1) = (
                    pos(r, i, f0, y0),
                    pos(r, i, f1, y0),
                    pos(r + 1, i, f1, y1),
                    pos(r + 1, i, f0, y1),
                );
                let (na0, nb0, nb1, na1) = (
                    norm(r, i, f0),
                    norm(r, i, f1),
                    norm(r + 1, i, f1),
                    norm(r + 1, i, f0),
                );
                let (ua0, ub0, ub1, ua1) = (
                    uv(r, i, f0),
                    uv(r, i, f1),
                    uv(r + 1, i, f1),
                    uv(r + 1, i, f0),
                );
                emit(
                    [a0, b0, b1],
                    [na0, nb0, nb1],
                    [ua0, ub0, ub1],
                    facing,
                    paint,
                )?;
                emit(
                    [a0, b1, a1],
                    [na0, nb1, na1],
                    [ua0, ub1, ua1],
                    facing,
                    paint,
                )?;
            }
        }
        Ok(())
    }
}

/// Check that walking from `pa` by `diff` along `mid` actually follows the
/// segment `a -> b` (intermediate vertices lie within `STRAY` and arc length
/// agrees with `ab_len`).
fn valid_path(pa: f64, diff: f64, a: DVec2, ab_dir: DVec2, ab_len: f64, mid: &[DVec2]) -> bool {
    if diff.abs() < 1e-7 {
        return false;
    }
    let n = mid.len();
    let mut cur = pa;
    let end = pa + diff;
    let mut arc = 0.;
    let mut first = true;
    if diff > 0. {
        while cur < end - 1e-9 {
            let edge_raw = cur.floor() as isize;
            let next = ((edge_raw + 1) as f64).min(end);
            let i = edge_raw.rem_euclid(n as isize) as usize;
            if !first {
                let d = mid[i] - a;
                let t = d.dot(ab_dir);
                if d.perp_dot(ab_dir).abs() > STRAY || !(-STRAY..=ab_len + STRAY).contains(&t) {
                    return false;
                }
            }
            first = false;
            arc += (next - cur) * mid[i].distance(mid[(i + 1) % n]);
            cur = next;
        }
    } else {
        while cur > end + 1e-9 {
            let edge_raw = cur.ceil() as isize - 1;
            let next = (edge_raw as f64).max(end);
            let i = edge_raw.rem_euclid(n as isize) as usize;
            if !first {
                let v = (edge_raw + 1).rem_euclid(n as isize) as usize;
                let d = mid[v] - a;
                let t = d.dot(ab_dir);
                if d.perp_dot(ab_dir).abs() > STRAY || !(-STRAY..=ab_len + STRAY).contains(&t) {
                    return false;
                }
            }
            first = false;
            arc += (cur - next) * mid[i].distance(mid[(i + 1) % n]);
            cur = next;
        }
    }
    arc >= ab_len * 0.5 && arc <= ab_len * 1.5 + 2. * STRAY
}

impl Builder<'_> {
    pub(super) fn sections(
        &mut self,
        sections: &[Section],
        outline: Option<&[[f64; 2]]>,
        paint: Option<&str>,
        pose: Pose,
    ) -> Result<(), String> {
        if !(MIN_SECTIONS..=MAX_SECTIONS).contains(&sections.len()) {
            return Err(format!(
                "sections: need {MIN_SECTIONS} to {MAX_SECTIONS} sections, got {}",
                sections.len()
            ));
        }
        if let Some(p) = paint
            && !self.slots.contains_key(p)
        {
            return Err(format!("unknown paint {p}"));
        }
        // Check heights: finite, strictly ascending, lowest and highest whole.
        let last = sections.len() - 1;
        for (k, s) in sections.iter().enumerate() {
            if !s.y.is_finite() || s.y.abs() > LIMIT as f64 {
                return Err(format!("section {k} (y {}): height out of range", s.y));
            }
            if k > 0 && s.y <= sections[k - 1].y {
                return Err(format!(
                    "section {k} (y {}): heights must be strictly ascending",
                    s.y
                ));
            }
        }
        if sections[0].y.fract() != 0. {
            return Err(format!(
                "section 0 (y {}): lowest height must be a whole cell",
                sections[0].y
            ));
        }
        if sections[last].y.fract() != 0. {
            return Err(format!(
                "section {last} (y {}): highest height must be a whole cell",
                sections[last].y
            ));
        }
        let y_lo_local = sections[0].y as i32;
        let y_hi_local = sections[last].y as i32;
        let y_lo = pose.point([0, y_lo_local, 0])?[1];
        let y_hi = pose.point([0, y_hi_local, 0])?[1];

        // Resolve top-level outline if present (validate when present).
        let base = match outline {
            Some(raw) => Some(validate_outline(raw, "sections outline")?),
            None => None,
        };
        let base_sign = base
            .as_deref()
            .map_or(1., |b| if signed_area2(b) >= 0. { 1. } else { -1. });

        // Resolve each section to its polygon in local cells.
        let mut resolved: Vec<Vec<DVec2>> = Vec::with_capacity(sections.len());
        for (k, s) in sections.iter().enumerate() {
            resolved.push(resolve_section(k, s, base.as_deref(), base_sign)?);
        }

        // Match points between sections.
        let first_len = resolved[0].len();
        let want_sign = if signed_area2(&resolved[0]) >= 0. {
            1.
        } else {
            -1.
        };
        let matched: Vec<Vec<DVec2>> = if resolved.iter().all(|p| p.len() == first_len) {
            for (k, pts) in resolved.iter().enumerate().skip(1) {
                if signed_area2(pts) * want_sign < 0. {
                    return Err(format!("section {k} runs the other way round"));
                }
            }
            resolved
        } else {
            let target_n = resolved
                .iter()
                .map(Vec::len)
                .max()
                .unwrap()
                .min(MAX_RESAMPLE_POINTS);
            self.charge(resolved.len() * target_n)?;
            resolved
                .iter()
                .map(|pts| resample_polygon(pts, target_n, want_sign))
                .collect()
        };

        let n = matched[0].len();
        let ys: Vec<f64> = sections.iter().map(|s| s.y).collect();
        let curves = Curves::new(ys, matched);

        // Apply solid layer by layer as outlines, collecting middle polygons
        // and internal cap-subtraction strips.
        let num_layers = (y_hi - y_lo) as usize;
        let mut middles: Vec<Vec<DVec2>> = Vec::with_capacity(num_layers);
        let mut new_strips: Vec<(i32, Region)> = vec![];
        let mut prev_contour: Option<IntContour<i32>> = None;
        for layer_idx in 0..num_layers {
            let y_local = y_lo_local + layer_idx as i32;
            let y_world = y_lo + layer_idx as i32;
            let h_mid = y_local as f64 + 0.5;
            let mut poly_local = Vec::with_capacity(n);
            let mut mid_steps = Vec::with_capacity(n);
            for i in 0..n {
                let (p, _) = curves.eval(i, h_mid);
                poly_local.push([p.x, p.y]);
                mid_steps.push(pose_steps(p, pose));
            }
            let contour = self
                .outline_inner(&poly_local, [y_local, y_local + 1], paint, pose, false)
                .map_err(|e| format!("sections at height {y_local}: {e}"))?;
            if let Some(prev) = &prev_contour
                && *prev != contour
            {
                let strip = outline::xor_contours(prev, &contour);
                if !strip.is_empty() {
                    new_strips.push((y_world, strip));
                }
            }
            prev_contour = Some(contour);
            middles.push(mid_steps);
        }

        // Build rings, ring normals, u and v for the smooth skin.
        let smooth = SMOOTH.to_radians().cos();
        let h_min = y_lo_local as f64 + 0.5;
        let h_max = y_hi_local as f64 - 0.5;
        let mut rings: Vec<Vec<DVec2>> = Vec::with_capacity(num_layers + 1);
        let mut n_in: Vec<Vec<DVec3>> = Vec::with_capacity(num_layers + 1);
        let mut n_out: Vec<Vec<DVec3>> = Vec::with_capacity(num_layers + 1);
        let mut u: Vec<Vec<f64>> = Vec::with_capacity(num_layers + 1);
        let mut v: Vec<Vec<f64>> = Vec::with_capacity(num_layers + 1);

        for r in 0..=num_layers {
            let h = (y_lo_local + r as i32) as f64;
            let h_clamped = h.clamp(h_min, h_max);
            let mut ring = Vec::with_capacity(n);
            let mut ups = Vec::with_capacity(n);
            for i in 0..n {
                let (p, dp_dh) = curves.eval(i, h_clamped);
                ring.push(pose_steps(p, pose));
                let dp = turn_vec(dp_dh, pose.turn);
                ups.push(DVec3::new(dp.x, 1., dp.y));
            }
            // Edge unit directions in XZ.
            let mut dirs: Vec<Option<DVec2>> = (0..n)
                .map(|i| (ring[(i + 1) % n] - ring[i]).try_normalize())
                .collect();
            // Fill any degenerate zero-length edge from its nearest non-zero neighbour.
            if dirs.iter().any(Option::is_none) {
                for i in 0..n {
                    if dirs[i].is_none() {
                        dirs[i] = (1..n)
                            .find_map(|d| dirs[(i + d) % n].or(dirs[(i + n - d) % n]))
                            .or(Some(DVec2::X));
                    }
                }
            }
            let dirs: Vec<DVec2> = dirs.into_iter().map(|d| d.unwrap_or(DVec2::X)).collect();
            let mut r_in = Vec::with_capacity(n);
            let mut r_out = Vec::with_capacity(n);
            for i in 0..n {
                let e_prev = dirs[(i + n - 1) % n];
                let e_next = dirs[i];
                let up = ups[i];
                let cross = |e: DVec2| {
                    DVec3::new(e.x, 0., e.y)
                        .cross(up)
                        .try_normalize()
                        .unwrap_or(DVec3::X)
                };
                if e_prev.dot(e_next) > smooth {
                    let across = (e_prev + e_next).try_normalize().unwrap_or(e_next);
                    let normal = cross(across);
                    r_in.push(normal);
                    r_out.push(normal);
                } else {
                    r_in.push(cross(e_prev));
                    r_out.push(cross(e_next));
                }
            }
            let mut r_u = Vec::with_capacity(n + 1);
            r_u.push(0.);
            for i in 0..n {
                r_u.push(r_u[i] + ring[i].distance(ring[(i + 1) % n]));
            }
            // Rings above the first take theirs from the ring below, after.
            let r_v = vec![0.; n];
            rings.push(ring);
            n_in.push(r_in);
            n_out.push(r_out);
            u.push(r_u);
            v.push(r_v);
        }
        // The texture runs round every ring as round the bottom one, and up
        // by the ring's mean distance from the ring below, the same all
        // round. Points slide sideways between sections and lean by
        // different amounts; a pattern that followed each point would shear
        // with them, one way on one strip and the other way on the next.
        let dy2 = (SUB as f64).powi(2);
        for r in 1..rings.len() {
            let (below, ring) = (&rings[r - 1], &rings[r]);
            let up = (0..n)
                .map(|i| {
                    let along = (below[(i + 1) % n] - below[(i + n - 1) % n])
                        .try_normalize()
                        .unwrap_or(DVec2::X);
                    let out = (ring[i] - below[i]).perp_dot(along);
                    (out * out + dy2).sqrt()
                })
                .sum::<f64>()
                / n as f64;
            u[r] = u[0].clone();
            v[r] = vec![v[r - 1][0] + up; n];
        }

        // Index each layer's middle edges by the cells they cross.
        let skin_idx = self.skins.list.len();
        let s = SUB as i64;
        let cell = |val: i64| val.div_euclid(s) as i32;
        for (layer_idx, mid) in middles.iter().enumerate() {
            let y_world = y_lo + layer_idx as i32;
            let layer_map = self.skins.lines.entry(y_world).or_default();
            for i in 0..n {
                let (from, to) = (mid[i], mid[(i + 1) % n]);
                let d = to - from;
                let length = d.length();
                if length < 1e-6 {
                    continue;
                }
                let span = SkinSpan {
                    skin: skin_idx,
                    index: i,
                    from,
                    dir: d / length,
                    length,
                };
                let a = [from.x.round() as i64, from.y.round() as i64];
                let b = [to.x.round() as i64, to.y.round() as i64];
                let lo = [a[0].min(b[0]) - MARGIN, a[1].min(b[1]) - MARGIN];
                let hi = [a[0].max(b[0]) + MARGIN, a[1].max(b[1]) + MARGIN];
                for x in cell(lo[0])..=cell(hi[0]) {
                    for z in cell(lo[1])..=cell(hi[1]) {
                        let (x0, z0) = (x as i64 * s - MARGIN, z as i64 * s - MARGIN);
                        let (x1, z1) = (x0 + s + 2 * MARGIN, z0 + s + 2 * MARGIN);
                        let side = |p: Xz| {
                            ((b[0] - a[0]) as i128 * (p[1] - a[1]) as i128
                                - (b[1] - a[1]) as i128 * (p[0] - a[0]) as i128)
                                .signum()
                        };
                        let sides = [[x0, z0], [x1, z0], [x1, z1], [x0, z1]].map(side);
                        if sides.iter().any(|&v| v >= 0) && sides.iter().any(|&v| v <= 0) {
                            layer_map.entry([x, z]).or_default().push(span);
                        }
                    }
                }
            }
        }
        for (h, strip) in new_strips {
            self.skins.strips.entry(h).or_default().extend(strip);
        }
        self.skins.list.push(Skin {
            y_lo,
            n,
            rings,
            n_in,
            n_out,
            u,
            v,
            middles,
        });
        Ok(())
    }
}
