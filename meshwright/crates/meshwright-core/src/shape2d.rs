//! Slice 29c: 2D shapes for engraving and embossing (`mw.text(...)`, `mw.circle`, `mw.rect`, point
//! lists). A shape is a set of polygons, each an outer ring (counter-clockwise) with holes
//! (clockwise), in metres, x to the right and y up as the face is seen. Slice 13 is to add the 2D
//! booleans, offsets and strokes on this type.
//!
//! Text is the engine's own stroke font (slice 34, `text.rs`) thickened by `weight`: the distance
//! to the font's strokes is sampled on a fine grid, its outline at half the stroke width is traced
//! with marching squares (so overlapping strokes come out as one outline, with the counters of
//! A, B, O as holes), and each ring is simplified to a tolerance of a fiftieth of a stroke.

use std::collections::HashMap;

use crate::bool_tri;

#[derive(Debug, Clone, PartialEq)]
pub struct Poly2 {
    pub outer: Vec<[f64; 2]>,
    pub holes: Vec<Vec<[f64; 2]>>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Shape2D {
    pub polys: Vec<Poly2>,
    /// What the shape was made from, for messages (`text "ANNA"`, `outline`).
    pub label: String,
    /// True for text (its overflow is reported as `text_overflow`).
    pub is_text: bool,
}

fn area2(r: &[[f64; 2]]) -> f64 {
    let n = r.len();
    let mut a = 0.0;
    for i in 0..n {
        let p = r[i];
        let q = r[(i + 1) % n];
        a += p[0] * q[1] - q[0] * p[1];
    }
    a
}

fn in_ring(r: &[[f64; 2]], p: [f64; 2]) -> bool {
    let idx: Vec<usize> = (0..r.len()).collect();
    bool_tri::point_in_ring(r, &idx, p)
}

impl Shape2D {
    /// A shape from one outline (a point list, as `mw.circle` and `mw.rect` give).
    pub fn from_points(pts: &[(f64, f64)]) -> Result<Self, String> {
        let mut ring: Vec<[f64; 2]> = Vec::with_capacity(pts.len());
        for &(x, y) in pts {
            if !x.is_finite() || !y.is_finite() {
                return Err("shape: points must be finite numbers".into());
            }
            if ring.last().is_some_and(|l| l[0] == x && l[1] == y) {
                continue;
            }
            ring.push([x, y]);
        }
        if ring.len() > 1 && ring[0] == ring[ring.len() - 1] {
            ring.pop();
        }
        if ring.len() < 3 {
            return Err(format!("shape: an outline needs at least 3 distinct points (got {})", ring.len()));
        }
        let a = area2(&ring);
        if a.abs() < 1e-18 {
            return Err("shape: the outline has no area".into());
        }
        if a < 0.0 {
            ring.reverse();
        }
        Ok(Self { polys: vec![Poly2 { outer: ring, holes: Vec::new() }], label: "outline".into(), is_text: false })
    }

    pub fn bounds(&self) -> ([f64; 2], [f64; 2]) {
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        for p in &self.polys {
            for q in &p.outer {
                for k in 0..2 {
                    lo[k] = lo[k].min(q[k]);
                    hi[k] = hi[k].max(q[k]);
                }
            }
        }
        (lo, hi)
    }

    pub fn moved(&self, dx: f64, dy: f64) -> Self {
        let mv = |r: &Vec<[f64; 2]>| r.iter().map(|p| [p[0] + dx, p[1] + dy]).collect::<Vec<_>>();
        Self {
            polys: self.polys.iter().map(|p| Poly2 { outer: mv(&p.outer), holes: p.holes.iter().map(mv).collect() }).collect(),
            label: self.label.clone(),
            is_text: self.is_text,
        }
    }

    pub fn ring_count(&self) -> usize {
        self.polys.iter().map(|p| 1 + p.holes.len()).sum()
    }

    pub fn point_count(&self) -> usize {
        self.polys.iter().map(|p| p.outer.len() + p.holes.iter().map(|h| h.len()).sum::<usize>()).sum()
    }

    /// Smallest width of a stroke, approximated as twice the area over the perimeter of each
    /// polygon (exact for long strokes).
    pub fn area(&self) -> f64 {
        self.polys.iter().map(|p| area2(&p.outer) * 0.5 + p.holes.iter().map(|h| area2(h) * 0.5).sum::<f64>()).sum()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

impl Align {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "left" => Ok(Self::Left),
            "center" | "centre" | "middle" => Ok(Self::Center),
            "right" => Ok(Self::Right),
            other => Err(format!("align: unknown value {other:?}; expected 'left', 'center' or 'right'")),
        }
    }
}

/// `mw.text(string, height, weight=, spacing=, align=)`: the outline of `string` in the built-in
/// stroke font, cap height `height` metres, strokes `weight × height` wide, `spacing × height` extra
/// space between letters. The block is centred on (0, 0) (`align` moves its left or right end there).
/// Inner corners of letters are rounded with this radius, as a share of the stroke width: where
/// two strokes meet at a sharp angle (inside an A, a V, an R's leg) the wedge between them narrows
/// to nothing, which a printer cannot make and which fills with dirt on a tag.
const INNER_ROUND: f64 = 0.3;

/// Morphological closing of the shape `f <= 0` (a field sampled every `g`, negative inside) by a
/// disc of radius `r`: dilate by `r` (exact, from the field), then erode by `r` with an exact
/// Euclidean distance transform of the dilated set's outside. The closed shape is joined to the
/// original one grid step inside its own edge, so edges the closing does not move keep the
/// original's exact outline and only narrow inner wedges fill.
fn close_inner_corners(f: &mut [f64], nx: usize, ny: usize, g: f64, r: f64) {
    if r < 2.0 * g {
        return;
    }
    let inf = 1e30;
    // Squared distance (in grid units) to the nearest grid point outside the dilated shape.
    let mut d2: Vec<f64> = f.iter().map(|&v| if v <= r { inf } else { 0.0 }).collect();
    let mut buf_f = vec![0.0; nx.max(ny)];
    let mut buf_d = vec![0.0; nx.max(ny)];
    let mut v = vec![0usize; nx.max(ny)];
    let mut z = vec![0.0; nx.max(ny) + 1];
    let mut pass = |d2: &mut Vec<f64>, n: usize, at: &dyn Fn(usize) -> usize| {
        for (q, slot) in buf_f.iter_mut().enumerate().take(n) {
            *slot = d2[at(q)];
        }
        edt_1d(&buf_f[..n], &mut buf_d[..n], &mut v, &mut z);
        for q in 0..n {
            d2[at(q)] = buf_d[q];
        }
    };
    for i in 0..nx {
        pass(&mut d2, ny, &|j| j * nx + i);
    }
    for j in 0..ny {
        pass(&mut d2, nx, &|i| j * nx + i);
    }
    for k in 0..f.len() {
        if d2[k] >= inf * 0.5 || f[k] > r {
            continue;
        }
        let closed = r - d2[k].sqrt() * g + g;
        if closed < f[k] {
            f[k] = closed;
        }
    }
}

/// One-dimensional squared distance transform (Felzenszwalb and Huttenlocher): `out[q]` is
/// min over p of (q - p)^2 + `f[p]`.
fn edt_1d(f: &[f64], out: &mut [f64], v: &mut [usize], z: &mut [f64]) {
    let n = f.len();
    let inf = 1e30;
    let mut k = 0usize;
    let first = (0..n).find(|&q| f[q] < inf * 0.5);
    let Some(first) = first else {
        out.iter_mut().for_each(|o| *o = inf);
        return;
    };
    v[0] = first;
    z[0] = -inf;
    z[1] = inf;
    for q in first + 1..n {
        if f[q] >= inf * 0.5 {
            continue;
        }
        let fq = f[q] + (q * q) as f64;
        loop {
            let p = v[k];
            let s = (fq - (f[p] + (p * p) as f64)) / (2.0 * q as f64 - 2.0 * p as f64);
            if s <= z[k] && k > 0 {
                k -= 1;
                continue;
            }
            if s <= z[k] {
                // k == 0 and the new parabola wins everywhere left of the old one's start.
                v[0] = q;
                z[0] = -inf;
                z[1] = inf;
                break;
            }
            k += 1;
            v[k] = q;
            z[k] = s;
            z[k + 1] = inf;
            break;
        }
    }
    let mut k = 0usize;
    for (q, o) in out.iter_mut().enumerate() {
        while z[k + 1] < q as f64 {
            k += 1;
        }
        let p = v[k];
        let d = q as f64 - p as f64;
        *o = d * d + f[p];
    }
}

pub fn text_shape(text: &str, height: f64, weight: f64, spacing: f64, align: Align) -> Result<Shape2D, String> {
    if text.trim().is_empty() {
        return Err("text: give some characters to write (the text is empty)".into());
    }
    if text.chars().count() > 400 {
        return Err(format!("text: {} characters is too long for one call; split it (at most 400)", text.chars().count()));
    }
    if !(height.is_finite() && height > 0.0) {
        return Err(format!("height: invalid value {height}; must be a positive number of metres"));
    }
    if !(weight.is_finite() && (0.02..=0.5).contains(&weight)) {
        return Err(format!("weight: invalid value {weight}; the stroke width as a fraction of the height, 0.02 to 0.5"));
    }
    if !(spacing.is_finite() && (-0.2..=2.0).contains(&spacing)) {
        return Err(format!("spacing: invalid value {spacing}; extra space between letters as a fraction of the height, -0.2 to 2"));
    }
    let cap = crate::text::CAP_UNITS;
    let (segs, w_units, h_units) = crate::text::layout_tracked(text, crate::text::TRACKING + spacing * cap);
    let half = weight * cap * 0.5;
    // Grid: a twelfth of a stroke width, at most 0.1 units, at least 0.03.
    let g = (weight * cap / 12.0).clamp(0.03, 0.1);
    let pad = half + 2.0 * g + 1.6;
    let x0 = -pad;
    let y0 = -pad - 1.6;
    let nx = ((w_units + 2.0 * pad) / g).ceil() as usize + 2;
    let ny = ((h_units + 2.0 * pad + 1.6) / g).ceil() as usize + 2;
    if nx * ny > 12_000_000 {
        return Err("text: too long to outline at this weight; split it into several calls".into());
    }
    let big = 1e9;
    let mut f = vec![big; nx * ny];
    for &(a, b) in &segs {
        let (bx0, bx1) = (a[0].min(b[0]) - half - 2.0 * g, a[0].max(b[0]) + half + 2.0 * g);
        let (by0, by1) = (a[1].min(b[1]) - half - 2.0 * g, a[1].max(b[1]) + half + 2.0 * g);
        let i0 = (((bx0 - x0) / g).floor().max(0.0)) as usize;
        let i1 = ((((bx1 - x0) / g).ceil()) as usize).min(nx - 1);
        let j0 = (((by0 - y0) / g).floor().max(0.0)) as usize;
        let j1 = ((((by1 - y0) / g).ceil()) as usize).min(ny - 1);
        let d = [b[0] - a[0], b[1] - a[1]];
        let l2 = d[0] * d[0] + d[1] * d[1];
        for j in j0..=j1 {
            let py = y0 + j as f64 * g;
            for i in i0..=i1 {
                let px = x0 + i as f64 * g;
                let t = if l2 > 0.0 { (((px - a[0]) * d[0] + (py - a[1]) * d[1]) / l2).clamp(0.0, 1.0) } else { 0.0 };
                let (qx, qy) = (a[0] + d[0] * t - px, a[1] + d[1] * t - py);
                let dist = (qx * qx + qy * qy).sqrt() - half;
                let k = j * nx + i;
                if dist < f[k] {
                    f[k] = dist;
                }
            }
        }
    }
    close_inner_corners(&mut f, nx, ny, g, INNER_ROUND * 2.0 * half);
    // Never exactly zero, so every crossing lies strictly inside a grid edge.
    for v in f.iter_mut() {
        if *v == 0.0 {
            *v = 1e-12;
        }
    }
    let rings = march(&f, nx, ny, x0, y0, g);
    let tol = weight * cap / 50.0;
    let s = height / cap;
    let (ox, oy) = match align {
        Align::Center => (-w_units * 0.5, -h_units * 0.5),
        Align::Left => (0.0, -h_units * 0.5),
        Align::Right => (-w_units, -h_units * 0.5),
    };
    let mut outers: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut holes: Vec<Vec<[f64; 2]>> = Vec::new();
    for r in rings {
        let simp = simplify_ring(&r, tol);
        if simp.len() < 3 {
            continue;
        }
        let m: Vec<[f64; 2]> = simp.iter().map(|p| [(p[0] + ox) * s, (p[1] + oy) * s]).collect();
        let a = area2(&m);
        if a.abs() < 1e-24 {
            continue;
        }
        if a > 0.0 {
            outers.push(m);
        } else {
            holes.push(m);
        }
    }
    let mut polys: Vec<Poly2> = outers.into_iter().map(|o| Poly2 { outer: o, holes: Vec::new() }).collect();
    for h in holes {
        let probe = h[0];
        let mut best: Option<(f64, usize)> = None;
        for (k, p) in polys.iter().enumerate() {
            if in_ring(&p.outer, probe) {
                let a = area2(&p.outer);
                if best.is_none_or(|(ba, _)| a < ba) {
                    best = Some((a, k));
                }
            }
        }
        if let Some((_, k)) = best {
            polys[k].holes.push(h);
        }
    }
    if polys.is_empty() {
        return Err(format!("text: {text:?} has no letters the font can draw"));
    }
    Ok(Shape2D { polys, label: format!("text {text:?}"), is_text: true })
}

/// Marching squares on `f` (negative inside), oriented so the inside is on the left of every ring.
fn march(f: &[f64], nx: usize, ny: usize, x0: f64, y0: f64, g: f64) -> Vec<Vec<[f64; 2]>> {
    let val = |i: usize, j: usize| f[j * nx + i];
    // Edge ids: horizontal edge from (i, j) to (i+1, j) = 2*(j*nx+i); vertical from (i, j) to (i, j+1) = 2*(j*nx+i)+1.
    let h_id = |i: usize, j: usize| 2 * (j * nx + i);
    let v_id = |i: usize, j: usize| 2 * (j * nx + i) + 1;
    let mut pos: HashMap<usize, [f64; 2]> = HashMap::new();
    let mut point = |id: usize| -> [f64; 2] {
        *pos.entry(id).or_insert_with(|| {
            let cell = id / 2;
            let (i, j) = (cell % nx, cell / nx);
            let (a, b, dx, dy) = if id % 2 == 0 { (val(i, j), val(i + 1, j), 1.0, 0.0) } else { (val(i, j), val(i, j + 1), 0.0, 1.0) };
            let t = a / (a - b);
            [x0 + (i as f64 + t * dx) * g, y0 + (j as f64 + t * dy) * g]
        })
    };
    let mut next_of: HashMap<usize, usize> = HashMap::new();
    let mut starts: Vec<usize> = Vec::new();
    for j in 0..ny - 1 {
        for i in 0..nx - 1 {
            let c = [val(i, j), val(i + 1, j), val(i + 1, j + 1), val(i, j + 1)];
            let inside = [c[0] < 0.0, c[1] < 0.0, c[2] < 0.0, c[3] < 0.0];
            if inside.iter().all(|&b| b) || inside.iter().all(|&b| !b) {
                continue;
            }
            // Cell edges counter-clockwise: bottom, right, top, left (from corner k to k+1).
            let eids = [h_id(i, j), v_id(i + 1, j), h_id(i, j + 1), v_id(i, j)];
            let mut cross: Vec<(usize, bool)> = Vec::new(); // (edge id, true = exit)
            for k in 0..4 {
                let (a, b) = (inside[k], inside[(k + 1) % 4]);
                if a != b {
                    cross.push((eids[k], a));
                }
            }
            let centre_in = (c[0] + c[1] + c[2] + c[3]) * 0.25 < 0.0;
            let n = cross.len();
            for k in 0..n {
                if !cross[k].1 {
                    continue;
                }
                // Exit -> the next entry counter-clockwise when the centre is inside, else the
                // previous one (they are the same when there are two crossings).
                let to = if centre_in {
                    (1..n).map(|s| (k + s) % n).find(|&m| !cross[m].1)
                } else {
                    (1..n).map(|s| (k + n - s) % n).find(|&m| !cross[m].1)
                };
                if let Some(m) = to {
                    next_of.insert(cross[k].0, cross[m].0);
                    starts.push(cross[k].0);
                }
            }
        }
    }
    starts.sort_unstable();
    let mut used: std::collections::HashSet<usize> = std::collections::HashSet::new();
    let mut rings = Vec::new();
    for s in starts {
        if used.contains(&s) {
            continue;
        }
        let mut ring = Vec::new();
        let mut cur = s;
        loop {
            if !used.insert(cur) {
                break;
            }
            ring.push(point(cur));
            match next_of.get(&cur) {
                Some(&n) => cur = n,
                None => break,
            }
            if cur == s {
                break;
            }
        }
        if ring.len() >= 3 {
            rings.push(ring);
        }
    }
    rings
}

fn simplify_ring(r: &[[f64; 2]], tol: f64) -> Vec<[f64; 2]> {
    let n = r.len();
    if n < 8 {
        return r.to_vec();
    }
    // Split at the point farthest from the first.
    let mut far = 0;
    let mut dmax = -1.0;
    for (k, p) in r.iter().enumerate() {
        let d = (p[0] - r[0][0]).powi(2) + (p[1] - r[0][1]).powi(2);
        if d > dmax {
            dmax = d;
            far = k;
        }
    }
    let mut keep = vec![false; n];
    keep[0] = true;
    keep[far] = true;
    let idx_a: Vec<usize> = (0..=far).collect();
    let idx_b: Vec<usize> = (far..n).chain(std::iter::once(0)).collect();
    dp(r, &idx_a, tol, &mut keep);
    dp(r, &idx_b, tol, &mut keep);
    (0..n).filter(|&k| keep[k]).map(|k| r[k]).collect()
}

fn dp(r: &[[f64; 2]], idx: &[usize], tol: f64, keep: &mut [bool]) {
    if idx.len() < 3 {
        return;
    }
    let a = r[idx[0]];
    let b = r[idx[idx.len() - 1]];
    let d = [b[0] - a[0], b[1] - a[1]];
    let l = (d[0] * d[0] + d[1] * d[1]).sqrt();
    let mut best = 0;
    let mut dmax = 0.0;
    for k in 1..idx.len() - 1 {
        let p = r[idx[k]];
        let dist = if l > 0.0 {
            ((p[0] - a[0]) * d[1] - (p[1] - a[1]) * d[0]).abs() / l
        } else {
            ((p[0] - a[0]).powi(2) + (p[1] - a[1]).powi(2)).sqrt()
        };
        if dist > dmax {
            dmax = dist;
            best = k;
        }
    }
    if dmax > tol {
        keep[idx[best]] = true;
        dp(r, &idx[..=best], tol, keep);
        dp(r, &idx[best..], tol, keep);
    }
}
