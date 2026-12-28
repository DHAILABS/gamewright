//! Holding a stuffed volume's fill against gravity (slice 34, finding 2.1).

use std::collections::{HashMap, HashSet};

use crate::math::Vec3;

use super::mesh_signed_volume;

/// Vertices around each ring of a 3D stuffed volume.
pub(super) const RING: usize = 20;

/// A brace: (a, b, rest, stiffness, push_only).
pub(super) type Brace = (usize, usize, f64, f64, bool);

/// Braces that keep a tied sack standing: bend links two rings apart down every column, so the
/// shoulder cannot fold into the belly, and push-only struts from the bottom centre to the shoulder,
/// neck and collar, which may shorten by the slump but no further. Ring 0 is the first ring, vertex 0
/// the bottom centre and the last vertex the top centre.
pub(super) fn tied_braces(pos: &[Vec3], slump: f64) -> Vec<Brace> {
    let n = pos.len();
    if n < 2 + RING * 7 || (n - 2) % RING != 0 {
        return Vec::new();
    }
    let rings = (n - 2) / RING;
    let at = |r: usize, k: usize| 1 + r * RING + k;
    let mut out = Vec::new();
    for r in 2..rings - 2 {
        for k in 0..RING {
            let (a, b) = (at(r, k), at(r + 2, k));
            out.push((a, b, pos[a].sub(pos[b]).length(), 0.45, false));
        }
    }
    let give = (0.90 - 0.30 * slump).clamp(0.55, 0.95);
    for r in 6..rings {
        for k in 0..RING {
            let b = at(r, k);
            out.push((0, b, pos[b].sub(pos[0]).length() * give, 1.0, true));
        }
    }
    out.push((0, n - 1, pos[n - 1].sub(pos[0]).length() * give, 1.0, true));
    out
}

/// One sweep over the braces.
pub(super) fn apply_braces(pos: &mut [Vec3], braces: &[Brace]) {
    for &(a, b, rest, stiff, push_only) in braces {
        let diff = pos[b].sub(pos[a]);
        let len = diff.length();
        if len <= 1e-12 || (push_only && len >= rest) {
            continue;
        }
        if push_only {
            // A strut stands on the bottom centre, which rests on what holds the sack up.
            pos[b] = pos[b].sub(diff.scale(((len - rest) / len) * stiff));
            continue;
        }
        let delta = diff.scale(((len - rest) / len) * stiff * 0.5);
        pos[a] = pos[a].add(delta);
        pos[b] = pos[b].sub(delta);
    }
}

/// Metre UVs of a settled 3D stuffed volume, read off its final shape (the old UVs gave every ring the
/// full circumference, the neck included, and wrapped u back over the texture at the seam: 25x to 300x
/// stretch on a sack, slice 34 finding 2.1). v runs down each column by its own arc length. Rows of
/// quads (between ring r and r+1) whose perimeters stay within 1.6x share one u scale and one chart
/// (at most about 1.26x round); a row whose two rings differ by more than 1.25x is unrolled as a cone;
/// a row either map still stretches past 1.45x is unfolded triangle by triangle, as are the caps
/// where planar (x, z) stretches.
pub(super) struct RingUvs {
    v: Vec<f64>,
    row_scale: Vec<f64>,
    row_offset: Vec<f64>,
    /// For a cone row: sin of the cone's half angle and the slant distance from the apex to each ring.
    row_cone: Vec<Option<(f64, [f64; 2])>>,
    /// Unfolded rows: UVs by triangle (its sorted vertex indices), in sorted-vertex order.
    strip: HashMap<[usize; 3], [[f64; 2]; 3]>,
}

/// Unfolds a strip of triangles (each sharing an edge with the one before) into the plane with
/// exact edge lengths, starting a new piece, `spacing` along u, if the strip would curl round on
/// itself (its running edge turns more than 270 degrees). The running edge is corner 0 to corner 2
/// of every `every`-th triangle: 2 for a ring strip, 1 for a fan round a pole.
fn unfold_strip(
    pos: &[Vec3],
    tris: &[[usize; 3]],
    base: f64,
    spacing: f64,
    every: usize,
) -> Vec<([usize; 3], [[f64; 2]; 3])> {
    let len = |a: usize, b: usize| pos[a].sub(pos[b]).length();
    let place = |a: [f64; 2], b: [f64; 2], da: f64, db: f64, away_from: Option<[f64; 2]>| -> [f64; 2] {
        let e = [b[0] - a[0], b[1] - a[1]];
        let ab = (e[0] * e[0] + e[1] * e[1]).sqrt().max(1e-12);
        let ex = [e[0] / ab, e[1] / ab];
        let x = (da * da - db * db + ab * ab) / (2.0 * ab);
        let y = (da * da - x * x).max(0.0).sqrt();
        let mut n = [-ex[1], ex[0]];
        if let Some(q) = away_from {
            if (q[0] - a[0]) * n[0] + (q[1] - a[1]) * n[1] > 0.0 {
                n = [-n[0], -n[1]];
            }
        } else {
            n = [ex[1], -ex[0]];
        }
        [a[0] + ex[0] * x + n[0] * y, a[1] + ex[1] * x + n[1] * y]
    };
    let mut out: Vec<([usize; 3], [[f64; 2]; 3])> = Vec::with_capacity(tris.len());
    let mut piece = 0usize;
    let mut heading_prev = 0.0_f64;
    let mut turned = 0.0_f64;
    for (n, &t) in tris.iter().enumerate() {
        let prev = if n == 0 || turned.abs() > 1.5 * std::f64::consts::PI { None } else { out.last().copied() };
        let uv = match prev {
            Some((pt, puv)) => {
                // The shared edge: the two corners of t also in the previous triangle.
                let shared: Vec<usize> = t.iter().copied().filter(|i| pt.contains(i)).collect();
                if shared.len() != 2 {
                    break;
                }
                let at_prev = |i: usize| puv[pt.iter().position(|&x| x == i).unwrap_or(0)];
                let third_prev = pt.iter().copied().find(|i| !shared.contains(i)).unwrap_or(pt[0]);
                let (a, b) = (shared[0], shared[1]);
                let c = t.iter().copied().find(|i| !shared.contains(i)).unwrap_or(t[0]);
                let pc = place(at_prev(a), at_prev(b), len(c, a), len(c, b), Some(at_prev(third_prev)));
                t.map(|i| if i == a { at_prev(a) } else if i == b { at_prev(b) } else { pc })
            }
            None => {
                if n > 0 {
                    piece += 1;
                    turned = 0.0;
                }
                let o = [base + spacing * 0.5 * piece as f64, 0.0];
                let p0 = o;
                let p1 = [o[0], o[1] + len(t[0], t[1])];
                let p2 = place(p0, p1, len(t[2], t[0]), len(t[2], t[1]), None);
                [p0, p1, p2]
            }
        };
        // Running heading of the strip along its first ring (corner 0 to corner 2 of every other
        // triangle, which runs round the ring).
        let d = [uv[2][0] - uv[0][0], uv[2][1] - uv[0][1]];
        let h = d[1].atan2(d[0]);
        if prev.is_none() {
            heading_prev = h;
        } else if n % every == 0 {
            let mut dh = h - heading_prev;
            while dh > std::f64::consts::PI {
                dh -= 2.0 * std::f64::consts::PI;
            }
            while dh < -std::f64::consts::PI {
                dh += 2.0 * std::f64::consts::PI;
            }
            turned += dh;
            heading_prev = h;
        }
        out.push((t, uv));
    }
    out
}

impl RingUvs {
    pub(super) fn new(pos: &[Vec3]) -> Option<Self> {
        let n = pos.len();
        if n < 2 + RING * 2 || (n - 2) % RING != 0 {
            return None;
        }
        let rings = (n - 2) / RING;
        let at = |r: usize, k: usize| 1 + r * RING + k;
        let mut perim = vec![0.0; rings];
        for (r, p) in perim.iter_mut().enumerate() {
            *p = (0..RING).map(|k| pos[at(r, (k + 1) % RING)].sub(pos[at(r, k)]).length()).sum::<f64>();
        }
        let mut v = vec![0.0; n];
        for k in 0..RING {
            let mut acc = pos[at(0, k)].sub(pos[0]).length();
            for r in 0..rings {
                if r > 0 {
                    acc += pos[at(r, k)].sub(pos[at(r - 1, k)]).length();
                }
                v[at(r, k)] = acc;
            }
        }
        let rows = rings - 1;
        let s: Vec<f64> = (0..rows).map(|r| (perim[r] * perim[r + 1]).max(1e-12).sqrt()).collect();
        let (mut row_scale, mut row_offset) = (vec![0.0; rows], vec![0.0; rows]);
        let spacing = perim.iter().cloned().fold(0.0_f64, f64::max) + 0.25;
        // A row whose rings differ by more than 1.25x is a cone frustum: unroll it as one.
        let tau = 2.0 * std::f64::consts::PI;
        let mut row_cone = vec![None; rows];
        for r in 0..rows {
            let (p0, p1) = (perim[r], perim[r + 1]);
            if p0.max(p1) / p0.min(p1).max(1e-9) <= 1.25 {
                continue;
            }
            let slant = (0..RING).map(|k| pos[at(r + 1, k)].sub(pos[at(r, k)]).length()).sum::<f64>() / RING as f64;
            let dr = (p0 - p1).abs() / tau;
            let sin_half = (dr / slant.max(1e-9)).clamp(1e-3, 1.0);
            row_cone[r] = Some((sin_half, [p0 / tau / sin_half, p1 / tau / sin_half]));
        }
        let (mut start, mut group) = (0, 0);
        while start < rows {
            if row_cone[start].is_some() {
                row_offset[start] = spacing * group as f64;
                group += 1;
                start += 1;
                continue;
            }
            let (mut lo, mut hi, mut end) = (s[start], s[start], start + 1);
            while end < rows && row_cone[end].is_none() && s[end].max(hi) / s[end].min(lo) <= 1.6 {
                lo = lo.min(s[end]);
                hi = hi.max(s[end]);
                end += 1;
            }
            for r in start..end {
                row_scale[r] = (lo * hi).sqrt();
                row_offset[r] = spacing * group as f64;
            }
            group += 1;
            start = end;
        }
        let mut me = RingUvs { v, row_scale, row_offset, row_cone, strip: HashMap::new() };
        // A row the band or cone map stretches past 1.45x anywhere (a pleated neck, a folded collar)
        // is unfolded as its own strip of triangles instead: exact lengths, a chart of its own.
        for r in 0..rows {
            let strip_tris: Vec<[usize; 3]> = (0..RING)
                .flat_map(|k| {
                    let kn = (k + 1) % RING;
                    [[at(r, k), at(r + 1, k), at(r, kn)], [at(r, kn), at(r + 1, k), at(r + 1, kn)]]
                })
                .collect();
            let worst = strip_tris
                .iter()
                .filter_map(|&t| crate::uv_visible::triangle_stretch(t.map(|i| pos[i]), me.mapped(r, t)))
                .map(|(s, _)| s)
                .fold(1.0_f64, f64::max);
            if worst > 1.45 {
                let base = spacing * (group + r) as f64;
                me.keep(unfold_strip(pos, &strip_tris, base, spacing, 2));
            }
        }
        // The caps: planar (x, z) as before unless that stretches past 1.45x (a tilted collar), then
        // the fan round the pole is unfolded the same way.
        let planar = |t: [usize; 3]| t.map(|i| [pos[i].x, pos[i].z]);
        for (pole, r) in [(0, 0), (n - 1, rings - 1)] {
            let fan: Vec<[usize; 3]> = (0..RING).map(|k| [pole, at(r, k), at(r, (k + 1) % RING)]).collect();
            let worst = fan
                .iter()
                .filter_map(|&t| crate::uv_visible::triangle_stretch(t.map(|i| pos[i]), planar(t)))
                .map(|(s, _)| s)
                .fold(1.0_f64, f64::max);
            if worst > 1.45 {
                let base = spacing * (group + rows + pole.min(1)) as f64;
                me.keep(unfold_strip(pos, &fan, base, spacing, 1));
            }
        }
        Some(me)
    }

    fn keep(&mut self, unfolded: Vec<([usize; 3], [[f64; 2]; 3])>) {
        for (t, uv) in unfolded {
            let mut key = t;
            key.sort_unstable();
            let mut by_vertex = [[0.0; 2]; 3];
            for (j, &i) in key.iter().enumerate() {
                by_vertex[j] = uv[t.iter().position(|&x| x == i).unwrap_or(0)];
            }
            self.strip.insert(key, by_vertex);
        }
    }

    /// A cap triangle's UVs: unfolded if its cap was, else the planar ones given.
    pub(super) fn cap_or(&self, t: [usize; 3], planar: [[f64; 2]; 3]) -> [[f64; 2]; 3] {
        let mut key = t;
        key.sort_unstable();
        match self.strip.get(&key) {
            Some(by_vertex) => t.map(|i| by_vertex[key.iter().position(|&x| x == i).unwrap_or(0)]),
            None => planar,
        }
    }

    /// A side triangle's UVs; across the seam (k = RING-1 next to k = 0) the k = 0 corners go round
    /// to k = RING instead of back over the texture.
    pub(super) fn side(&self, t: [usize; 3]) -> [[f64; 2]; 3] {
        let mut key = t;
        key.sort_unstable();
        if let Some(by_vertex) = self.strip.get(&key) {
            return t.map(|i| by_vertex[key.iter().position(|&x| x == i).unwrap_or(0)]);
        }
        let row = t.iter().map(|&i| (i - 1) / RING).min().unwrap_or(0).min(self.row_scale.len() - 1);
        self.mapped(row, t)
    }

    fn mapped(&self, row: usize, t: [usize; 3]) -> [[f64; 2]; 3] {
        let k = |i: usize| (i - 1) % RING;
        let seam = t.iter().any(|&i| k(i) == 0) && t.iter().any(|&i| k(i) == RING - 1);
        t.map(|i| {
            let kk = if seam && k(i) == 0 { RING } else { k(i) };
            let turn = kk as f64 / RING as f64;
            if let Some((sin_half, slant_at)) = self.row_cone[row] {
                let phi = 2.0 * std::f64::consts::PI * turn * sin_half;
                let l = slant_at[(i - 1) / RING - row];
                return [self.row_offset[row] + l * phi.cos(), l * phi.sin()];
            }
            [self.row_offset[row] + self.row_scale[row] * turn, self.v[i]]
        })
    }
}

/// One full projection of the closed mesh onto its target volume, the neck ring moving less.
pub(super) fn hold_volume(
    pos: &mut [Vec3],
    tris: &[[usize; 3]],
    grad: &mut [Vec3],
    v_target: f64,
    neck: &HashSet<usize>,
    gain: f64,
) {
    let c_vol = mesh_signed_volume(pos, tris) - v_target;
    if c_vol.abs() <= v_target * 0.002 {
        return;
    }
    for g in grad.iter_mut() {
        *g = Vec3::ZERO;
    }
    for &[a, b, c] in tris {
        let (pa, pb, pc) = (pos[a], pos[b], pos[c]);
        grad[a] = grad[a].add(pb.cross(pc).scale(1.0 / 6.0));
        grad[b] = grad[b].add(pc.cross(pa).scale(1.0 / 6.0));
        grad[c] = grad[c].add(pa.cross(pb).scale(1.0 / 6.0));
    }
    let weight = |i: usize| if neck.contains(&i) { 0.15 } else { 1.0 };
    let denom: f64 = (0..pos.len()).map(|i| weight(i) * grad[i].length_sq()).sum();
    if denom <= 1e-14 {
        return;
    }
    let lambda = -c_vol / denom * gain;
    for i in 0..pos.len() {
        let delta = grad[i].scale(lambda * weight(i));
        let dl = delta.length();
        pos[i] = pos[i].add(if dl > 0.012 { delta.scale(0.012 / dl) } else { delta });
    }
}
