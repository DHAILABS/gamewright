//! Slice 11b: deposits as hard bands in the toon style.
//!
//! The toon style quantised a deposit (`mw.near(..., "soot")`, crevice soot and rust) into three
//! levels per vertex, but stored them as vertex colours, which every renderer (the preview and
//! Godot alike) interpolates across a triangle: soot on a toon wall came out as a soft smudge.
//! Now each triangle is cut along the band boundaries of the deposit's strength (interpolated
//! linearly from its corners), and every piece takes its band's flat strength, so the colour
//! steps cleanly at the boundary in any viewer.

use crate::math::Vec3;
use crate::scene::Triangle;

/// Per-triangle cover blend (weights and colours per corner), carried through the cuts.
pub(crate) type CoverBlend = Option<([f32; 3], [[f32; 3]; 3])>;

/// A convex piece of the triangle in barycentric coordinates.
type Piece = Vec<[f64; 3]>;

#[inline]
fn field(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Cut a convex barycentric polygon by `field(a, b) = t` into the parts below and at or above.
fn clip(poly: &Piece, a: [f64; 3], t: f64) -> (Piece, Piece) {
    let mut below = Vec::with_capacity(poly.len() + 1);
    let mut above = Vec::with_capacity(poly.len() + 1);
    let n = poly.len();
    for i in 0..n {
        let p = poly[i];
        let q = poly[(i + 1) % n];
        let fp = field(a, p) - t;
        let fq = field(a, q) - t;
        if fp < 0.0 {
            below.push(p);
        } else {
            above.push(p);
        }
        if (fp < 0.0) != (fq < 0.0) {
            let s = fp / (fp - fq);
            let x = [p[0] + (q[0] - p[0]) * s, p[1] + (q[1] - p[1]) * s, p[2] + (q[2] - p[2]) * s];
            below.push(x);
            above.push(x);
        }
    }
    (below, above)
}

/// Cut the unit triangle along the levels `thresholds` (ascending) of each field in `fields`;
/// returns the pieces with, per field, the band each lies in (0 below the first threshold).
pub(crate) fn band_pieces(fields: &[[f64; 3]], thresholds: &[f64]) -> Vec<(Piece, Vec<usize>)> {
    let mut pieces: Vec<(Piece, Vec<usize>)> = vec![(vec![[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], Vec::new())];
    for &a in fields {
        let mut next = Vec::with_capacity(pieces.len() * 2);
        for (poly, bands) in pieces {
            let mut rest = poly;
            for (k, &t) in thresholds.iter().enumerate() {
                let (below, above) = clip(&rest, a, t);
                if below.len() >= 3 {
                    let mut b = bands.clone();
                    b.push(k);
                    next.push((below, b));
                }
                rest = above;
                if rest.len() < 3 {
                    break;
                }
            }
            if rest.len() >= 3 {
                let mut b = bands.clone();
                b.push(thresholds.len());
                next.push((rest, b));
            }
        }
        pieces = next;
    }
    pieces
}

fn lerp3(v: [Vec3; 3], b: [f64; 3]) -> Vec3 {
    v[0].scale(b[0]).add(v[1].scale(b[1])).add(v[2].scale(b[2]))
}

fn lerpc(c: [[f32; 3]; 3], b: [f64; 3]) -> [f32; 3] {
    let w = [b[0] as f32, b[1] as f32, b[2] as f32];
    [
        c[0][0] * w[0] + c[1][0] * w[1] + c[2][0] * w[2],
        c[0][1] * w[0] + c[1][1] * w[1] + c[2][1] * w[2],
        c[0][2] * w[0] + c[1][2] * w[1] + c[2][2] * w[2],
    ]
}

/// The sub-triangle of `tri` with corners at barycentric `b` (attributes interpolated).
pub(crate) fn sub_triangle(tri: &Triangle, cover: CoverBlend, b: [[f64; 3]; 3]) -> (Triangle, CoverBlend) {
    let v = [lerp3(tri.v, b[0]), lerp3(tri.v, b[1]), lerp3(tri.v, b[2])];
    let n = |bb: [f64; 3]| lerp3(tri.v_normals, bb).normalize();
    let uv = |bb: [f64; 3]| {
        [
            tri.uv[0][0] * bb[0] + tri.uv[1][0] * bb[1] + tri.uv[2][0] * bb[2],
            tri.uv[0][1] * bb[0] + tri.uv[1][1] * bb[1] + tri.uv[2][1] * bb[2],
        ]
    };
    let out = Triangle {
        v,
        v_normals: [n(b[0]), n(b[1]), n(b[2])],
        uv: [uv(b[0]), uv(b[1]), uv(b[2])],
        vertex_colors: tri.vertex_colors.map(|c| [lerpc(c, b[0]), lerpc(c, b[1]), lerpc(c, b[2])]),
        ..*tri
    };
    let cov = cover.map(|(cw, cc)| {
        let w = |bb: [f64; 3]| (cw[0] as f64 * bb[0] + cw[1] as f64 * bb[1] + cw[2] as f64 * bb[2]) as f32;
        ([w(b[0]), w(b[1]), w(b[2])], [lerpc(cc, b[0]), lerpc(cc, b[1]), lerpc(cc, b[2])])
    });
    (out, cov)
}

/// Fan-triangulate a convex piece (barycentric corners), dropping slivers.
pub(crate) fn fan(piece: &Piece) -> Vec<[[f64; 3]; 3]> {
    let mut out = Vec::with_capacity(piece.len().saturating_sub(2));
    for k in 1..piece.len().saturating_sub(1) {
        let (a, b, c) = (piece[0], piece[k], piece[k + 1]);
        // Twice the area in barycentric space (relative to the parent triangle).
        let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let ac = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let cr = [ab[1] * ac[2] - ab[2] * ac[1], ab[2] * ac[0] - ab[0] * ac[2], ab[0] * ac[1] - ab[1] * ac[0]];
        if (cr[0] * cr[0] + cr[1] * cr[1] + cr[2] * cr[2]).sqrt() < 1e-9 {
            continue;
        }
        out.push([a, b, c]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_cover_the_triangle_and_sit_in_one_band_each() {
        let fields = [[0.0, 0.6, 1.0]];
        let pieces = band_pieces(&fields, &[0.18, 0.52]);
        let mut area = 0.0;
        for (p, bands) in &pieces {
            for t in fan(p) {
                let c = [
                    (t[0][0] + t[1][0] + t[2][0]) / 3.0,
                    (t[0][1] + t[1][1] + t[2][1]) / 3.0,
                    (t[0][2] + t[1][2] + t[2][2]) / 3.0,
                ];
                let f = field(fields[0], c);
                let band = if f < 0.18 { 0 } else if f < 0.52 { 1 } else { 2 };
                assert_eq!(band, bands[0]);
                // Area in the (b1, b2) plane.
                area += 0.5 * ((t[1][1] - t[0][1]) * (t[2][2] - t[0][2]) - (t[2][1] - t[0][1]) * (t[1][2] - t[0][2])).abs();
            }
        }
        assert!((area - 0.5).abs() < 1e-9, "{area}");
        assert_eq!(pieces.len(), 3);
    }
}
