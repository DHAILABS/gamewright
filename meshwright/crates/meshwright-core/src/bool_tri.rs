//! Slice 29c: triangulating a polygon with holes in 2D (ear clipping, holes bridged to the outer
//! ring as in Eberly's "Triangulation by Ear Clipping"). Used for the faces a boolean cut leaves on
//! a triangle and for the caps of engraved and embossed outlines. Deterministic: every choice is
//! made in a fixed order with ties broken by position in the ring.

/// Twice the signed area of a ring (positive when counter-clockwise).
pub fn ring_area2(pts: &[[f64; 2]], ring: &[usize]) -> f64 {
    let n = ring.len();
    let mut a = 0.0;
    for i in 0..n {
        let p = pts[ring[i]];
        let q = pts[ring[(i + 1) % n]];
        a += p[0] * q[1] - q[0] * p[1];
    }
    a
}

#[inline]
fn cross(o: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

/// True when `p` lies inside the ring (even-odd rule).
pub fn point_in_ring(pts: &[[f64; 2]], ring: &[usize], p: [f64; 2]) -> bool {
    let n = ring.len();
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let a = pts[ring[i]];
        let b = pts[ring[j]];
        if (a[1] > p[1]) != (b[1] > p[1]) {
            let x = a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
            if p[0] < x {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

fn in_triangle(a: [f64; 2], b: [f64; 2], c: [f64; 2], p: [f64; 2]) -> bool {
    // Inside or on the boundary of the counter-clockwise triangle abc.
    cross(a, b, p) >= 0.0 && cross(b, c, p) >= 0.0 && cross(c, a, p) >= 0.0
}

/// As `in_triangle`, counting points within `eps` outside an edge as on it.
fn in_triangle_tol(a: [f64; 2], b: [f64; 2], c: [f64; 2], p: [f64; 2], eps: f64) -> bool {
    let d = |u: [f64; 2], v: [f64; 2]| {
        let l = ((v[0] - u[0]).powi(2) + (v[1] - u[1]).powi(2)).sqrt();
        if l > 0.0 { cross(u, v, p) / l } else { 0.0 }
    };
    d(a, b) >= -eps && d(b, c) >= -eps && d(c, a) >= -eps
}

/// A point strictly inside the polygon `outer` (counter-clockwise or not) with `holes`: the
/// leftmost corner v is convex; if no other corner lies in the triangle (prev, v, next), its
/// centroid is inside; otherwise the midpoint of v and the corner inside it closest to v is.
/// Independent of any triangulation.
pub fn interior_point(pts: &[[f64; 2]], outer: &[usize], holes: &[Vec<usize>]) -> [f64; 2] {
    let n = outer.len();
    let mut vi = 0;
    for k in 1..n {
        let p = pts[outer[k]];
        let q = pts[outer[vi]];
        if p[0] < q[0] || (p[0] == q[0] && p[1] < q[1]) {
            vi = k;
        }
    }
    let v = pts[outer[vi]];
    let a = pts[outer[(vi + n - 1) % n]];
    let b = pts[outer[(vi + 1) % n]];
    // Orient the triangle counter-clockwise for the inside test.
    let (t0, t1, t2) = if cross(a, v, b) > 0.0 { (a, v, b) } else { (b, v, a) };
    let strictly_in = |p: [f64; 2]| cross(t0, t1, p) > 0.0 && cross(t1, t2, p) > 0.0 && cross(t2, t0, p) > 0.0;
    let mut best: Option<(f64, [f64; 2])> = None;
    let skip = [outer[vi], outer[(vi + n - 1) % n], outer[(vi + 1) % n]];
    for &i in outer.iter().chain(holes.iter().flatten()) {
        if skip.contains(&i) {
            continue;
        }
        let p = pts[i];
        if strictly_in(p) {
            let d = (p[0] - v[0]).powi(2) + (p[1] - v[1]).powi(2);
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, p));
            }
        }
    }
    match best {
        Some((_, q)) => [(v[0] + q[0]) * 0.5, (v[1] + q[1]) * 0.5],
        None => [(a[0] + v[0] + b[0]) / 3.0, (a[1] + v[1] + b[1]) / 3.0],
    }
}

/// Bridge each hole into the outer ring, giving one weakly simple ring (bridge vertices appear
/// twice). `outer` must be counter-clockwise and every hole clockwise.
fn bridge_holes(pts: &[[f64; 2]], outer: &[usize], holes: &[Vec<usize>]) -> Vec<usize> {
    let mut ring: Vec<usize> = outer.to_vec();
    // Holes in order of their rightmost point, rightmost first (ties by index for determinism).
    let mut order: Vec<(usize, usize)> = holes
        .iter()
        .enumerate()
        .filter(|(_, h)| h.len() >= 3)
        .map(|(hi, h)| {
            let mut best = 0;
            for k in 1..h.len() {
                let p = pts[h[k]];
                let q = pts[h[best]];
                if p[0] > q[0] || (p[0] == q[0] && p[1] < q[1]) {
                    best = k;
                }
            }
            (hi, best)
        })
        .collect();
    order.sort_by(|a, b| {
        let pa = pts[holes[a.0][a.1]];
        let pb = pts[holes[b.0][b.1]];
        pb[0].partial_cmp(&pa[0]).unwrap_or(std::cmp::Ordering::Equal).then(a.0.cmp(&b.0))
    });
    for (hi, mi) in order {
        let hole = &holes[hi];
        let m = pts[hole[mi]];
        // Nearest edge hit by the ray from m towards +x.
        let n = ring.len();
        let mut best: Option<(f64, usize)> = None; // (x of hit, ring position of the chosen vertex)
        for i in 0..n {
            let a = pts[ring[i]];
            let b = pts[ring[(i + 1) % n]];
            // The outer ring is counter-clockwise, so edges crossing the ray from below to above
            // (a.y <= m.y < b.y is the wrong side); a hole sits left of edges going up.
            if (a[1] <= m[1] && b[1] >= m[1] && a[1] != b[1]) || (a[1] >= m[1] && b[1] <= m[1] && a[1] != b[1]) {
                let t = (m[1] - a[1]) / (b[1] - a[1]);
                let x = a[0] + t * (b[0] - a[0]);
                if x >= m[0] {
                    let pos = if a[0] >= b[0] { i } else { (i + 1) % n };
                    let better = match best {
                        None => true,
                        Some((bx, _)) => x < bx,
                    };
                    if better {
                        best = Some((x, pos));
                    }
                }
            } else if a[1] == m[1] && a[0] >= m[0] {
                let better = match best {
                    None => true,
                    Some((bx, _)) => a[0] < bx,
                };
                if better {
                    best = Some((a[0], i));
                }
            }
        }
        let Some((hit_x, mut pos)) = best else {
            continue;
        };
        // A reflex vertex inside the triangle (m, hit, p) would block the bridge: take the one
        // closest in angle to the ray instead.
        let p = pts[ring[pos]];
        if p[0] != hit_x || p[1] != m[1] {
            let hit = [hit_x, m[1]];
            let (t0, t1, t2) = if p[1] > m[1] { (m, hit, p) } else { (m, p, hit) };
            let mut best_ang = f64::INFINITY;
            let mut best_d = f64::INFINITY;
            for i in 0..n {
                let q = pts[ring[i]];
                if i == pos {
                    continue;
                }
                let prev = pts[ring[(i + n - 1) % n]];
                let next = pts[ring[(i + 1) % n]];
                let reflex = cross(prev, q, next) <= 0.0;
                if !reflex || q[0] < m[0] {
                    continue;
                }
                if in_triangle(t0, t1, t2, q) {
                    let dx = q[0] - m[0];
                    let dy = (q[1] - m[1]).abs();
                    let ang = dy.atan2(dx);
                    let d = dx * dx + dy * dy;
                    if ang < best_ang || (ang == best_ang && d < best_d) {
                        best_ang = ang;
                        best_d = d;
                        pos = i;
                    }
                }
            }
        }
        let mut next_ring = Vec::with_capacity(ring.len() + hole.len() + 2);
        next_ring.extend_from_slice(&ring[..=pos]);
        for k in 0..=hole.len() {
            next_ring.push(hole[(mi + k) % hole.len()]);
        }
        next_ring.push(ring[pos]);
        next_ring.extend_from_slice(&ring[pos + 1..]);
        ring = next_ring;
    }
    ring
}

/// Triangulate the polygon `outer` with `holes` (indices into `pts`). Rings may be given in either
/// orientation. Triangles come out counter-clockwise, as indices into `pts`.
pub fn triangulate(pts: &[[f64; 2]], outer: &[usize], holes: &[Vec<usize>]) -> Vec<[usize; 3]> {
    if outer.len() < 3 {
        return Vec::new();
    }
    let mut o = outer.to_vec();
    if ring_area2(pts, &o) < 0.0 {
        o.reverse();
    }
    let hs: Vec<Vec<usize>> = holes
        .iter()
        .filter(|h| h.len() >= 3)
        .map(|h| {
            let mut h = h.clone();
            if ring_area2(pts, &h) > 0.0 {
                h.reverse();
            }
            h
        })
        .collect();
    let ring = if hs.is_empty() { o } else { bridge_holes(pts, &o, &hs) };
    ear_clip(pts, &ring)
}

fn ear_clip(pts: &[[f64; 2]], ring: &[usize]) -> Vec<[usize; 3]> {
    let n = ring.len();
    let mut out = Vec::with_capacity(n.saturating_sub(2));
    if n < 3 {
        return out;
    }
    let mut prev: Vec<usize> = (0..n).map(|i| (i + n - 1) % n).collect();
    let mut next: Vec<usize> = (0..n).map(|i| (i + 1) % n).collect();
    let mut alive = n;
    let mut cur = 0usize;
    let mut since_clip = 0usize;
    let p = |i: usize| pts[ring[i]];
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for &r in ring {
        for k in 0..2 {
            lo[k] = lo[k].min(pts[r][k]);
            hi[k] = hi[k].max(pts[r][k]);
        }
    }
    let eps = 1e-9 * (hi[0] - lo[0]).max(hi[1] - lo[1]);
    let is_ear = |i: usize, prev: &[usize], next: &[usize]| -> bool {
        let (a, b, c) = (prev[i], i, next[i]);
        let (pa, pb, pc) = (p(a), p(b), p(c));
        // Corners that are flat to rounding (points along a straight edge) are never ears.
        if cross(pa, pb, pc) <= flat_tol(pa, pb, pc) {
            return false;
        }
        let mut k = next[c];
        while k != a {
            let pk = p(k);
            let same = |q: [f64; 2]| q[0] == pk[0] && q[1] == pk[1];
            if !same(pa) && !same(pb) && !same(pc) && in_triangle_tol(pa, pb, pc, pk, eps) {
                // Only a vertex that is reflex (or flat) can lie in an ear; one on or within
                // rounding of the ear's edges blocks it too, so a run of points along a straight
                // edge is never left as a flat remainder.
                let kp = p(prev[k]);
                let kn = p(next[k]);
                if cross(kp, pk, kn) <= flat_tol(kp, pk, kn) {
                    return false;
                }
                // A convex vertex strictly inside still blocks the ear.
                if cross(pa, pb, pk) > 0.0 && cross(pb, pc, pk) > 0.0 && cross(pc, pa, pk) > 0.0 {
                    return false;
                }
            }
            k = next[k];
        }
        true
    };
    while alive > 3 {
        if is_ear(cur, &prev, &next) {
            out.push([ring[prev[cur]], ring[cur], ring[next[cur]]]);
            let (a, c) = (prev[cur], next[cur]);
            next[a] = c;
            prev[c] = a;
            alive -= 1;
            cur = a;
            since_clip = 0;
            continue;
        }
        cur = next[cur];
        since_clip += 1;
        if since_clip > alive {
            // No ear (a ring that is flat to rounding): clip the most convex corner anyway, so the
            // loop always ends and every point stays in the mesh (a flat triangle is left for the
            // boolean's clean-up to flip away).
            let mut best = cur;
            let mut best_c = f64::NEG_INFINITY;
            let mut k = cur;
            for _ in 0..alive {
                let c = cross(p(prev[k]), p(k), p(next[k]));
                if c > best_c {
                    best_c = c;
                    best = k;
                }
                k = next[k];
            }
            push_tri(&mut out, [ring[prev[best]], ring[best], ring[next[best]]]);
            let (a, c) = (prev[best], next[best]);
            next[a] = c;
            prev[c] = a;
            alive -= 1;
            cur = a;
            since_clip = 0;
        }
    }
    let a = prev[cur];
    let c = next[cur];
    push_tri(&mut out, [ring[a], ring[cur], ring[c]]);
    out
}

/// Keep a triangle unless two of its corners are the same point (a bridge's two sides).
fn push_tri(out: &mut Vec<[usize; 3]>, t: [usize; 3]) {
    if t[0] != t[1] && t[1] != t[2] && t[0] != t[2] {
        out.push(t);
    }
}

fn flat_tol(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    let l1 = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
    let l2 = ((c[0] - b[0]).powi(2) + (c[1] - b[1]).powi(2)).sqrt();
    1e-9 * l1 * l2
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area_of(pts: &[[f64; 2]], tris: &[[usize; 3]]) -> f64 {
        tris.iter().map(|t| cross(pts[t[0]], pts[t[1]], pts[t[2]]) * 0.5).sum()
    }

    #[test]
    fn square_with_hole() {
        let mut pts = vec![[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]];
        let hole: Vec<usize> = (0..8)
            .map(|k| {
                let a = k as f64 * std::f64::consts::TAU / 8.0;
                pts.push([2.0 + a.cos(), 2.0 + a.sin()]);
                pts.len() - 1
            })
            .collect();
        let tris = triangulate(&pts, &[0, 1, 2, 3], &[hole.clone()]);
        let hole_area = ring_area2(&pts, &hole).abs() * 0.5;
        assert!((area_of(&pts, &tris) - (16.0 - hole_area)).abs() < 1e-9);
        // 12 corners plus the two bridge copies: 14 - 2 triangles.
        assert_eq!(tris.len(), 12);
    }

    #[test]
    fn concave_ring() {
        let pts = vec![[0.0, 0.0], [3.0, 0.0], [3.0, 3.0], [2.0, 3.0], [2.0, 1.0], [1.0, 1.0], [1.0, 3.0], [0.0, 3.0]];
        let ring: Vec<usize> = (0..8).collect();
        let tris = triangulate(&pts, &ring, &[]);
        assert_eq!(tris.len(), 6);
        assert!((area_of(&pts, &tris) - 7.0).abs() < 1e-12);
    }
}
