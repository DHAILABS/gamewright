//! Slice 38, item 4: near-plane clipping for the flat, toon and dial rasterisers.
//!
//! Slice 35's inside views (`inside at=... look=...`) and focus directions put the camera among
//! the geometry; the realistic and painted rasteriser clips triangles at the near plane
//! (`focus_view::clip_near`), the others dropped any triangle reaching behind it, so the floor
//! under the camera was missing in flat, toon and turned looks. [`split`] cuts one triangle at the
//! same plane and gives each piece's corners as barycentric weights of the original corners, so
//! every rasteriser can carry its own attributes ([`mix`], [`mix_v3`], ...). Only an active view
//! override that asks for clipping turns it on ([`plane`]); every other view draws as before.

use crate::math::Vec3;

/// The near plane of an inside or focus view: points at least `near` in front of `eye`.
#[derive(Debug, Clone, Copy)]
pub struct NearPlane {
    pub eye: Vec3,
    pub forward: Vec3,
    pub near: f64,
}

/// The plane to clip at, when this thread's view asks for clipping and the camera is perspective.
pub fn plane(is_ortho: bool, eye: Vec3, forward: Vec3, near: f64) -> Option<NearPlane> {
    if !is_ortho && crate::focus_view::clips_near() {
        Some(NearPlane { eye, forward, near })
    } else {
        None
    }
}

/// Barycentric weights of a piece's three corners in the original triangle.
pub type Piece = [[f64; 3]; 3];

/// `None` when the whole triangle lies in front of the plane (draw it as it is); otherwise the
/// pieces in front (none when it lies wholly behind), fanned from the first kept corner.
pub fn split(v: &[Vec3; 3], np: &NearPlane) -> Option<Vec<Piece>> {
    // The same margin as `focus_view::clip_near`, so every style cuts at one plane.
    let plane = np.near * 1.001;
    let d = [0, 1, 2].map(|i| v[i].sub(np.eye).dot(np.forward) - plane);
    if d.iter().all(|&x| x >= 0.0) {
        return None;
    }
    if d.iter().all(|&x| x < 0.0) {
        return Some(Vec::new());
    }
    let corner = |i: usize| {
        let mut w = [0.0; 3];
        w[i] = 1.0;
        w
    };
    let mut poly: Vec<[f64; 3]> = Vec::with_capacity(4);
    for i in 0..3 {
        let j = (i + 1) % 3;
        let (a_in, b_in) = (d[i] >= 0.0, d[j] >= 0.0);
        if a_in {
            poly.push(corner(i));
        }
        if a_in != b_in {
            let f = (d[i] / (d[i] - d[j])).clamp(0.0, 1.0);
            let mut w = [0.0; 3];
            w[i] = 1.0 - f;
            w[j] = f;
            poly.push(w);
        }
    }
    let mut out = Vec::with_capacity(2);
    for k in 1..poly.len().saturating_sub(1) {
        out.push([poly[0], poly[k], poly[k + 1]]);
    }
    Some(out)
}

/// Clip a list of triangles of any attribute layout: `pos` gives a triangle's corners, `piece`
/// builds a piece of it from barycentric weights.
pub fn apply<T>(
    tris: Vec<T>,
    np: &NearPlane,
    pos: impl Fn(&T) -> [Vec3; 3],
    piece: impl Fn(&T, &Piece) -> T,
) -> Vec<T> {
    let mut out = Vec::with_capacity(tris.len());
    for t in tris {
        match split(&pos(&t), np) {
            None => out.push(t),
            Some(pieces) => out.extend(pieces.iter().map(|p| piece(&t, p))),
        }
    }
    out
}

/// A point of the original triangle from barycentric weights.
#[inline]
pub fn mix_v3(a: &[Vec3; 3], w: &[f64; 3]) -> Vec3 {
    Vec3::new(
        a[0].x * w[0] + a[1].x * w[1] + a[2].x * w[2],
        a[0].y * w[0] + a[1].y * w[1] + a[2].y * w[2],
        a[0].z * w[0] + a[1].z * w[1] + a[2].z * w[2],
    )
}

/// A unit normal from barycentric weights.
#[inline]
pub fn mix_n(a: &[Vec3; 3], w: &[f64; 3]) -> Vec3 {
    mix_v3(a, w).normalize()
}

/// Any fixed-size attribute (uv, colour, tangent) from barycentric weights.
#[inline]
pub fn mix<const N: usize, T>(a: &[[T; N]; 3], w: &[f64; 3]) -> [T; N]
where
    T: Copy + Into<f64> + FromF64,
{
    let mut out = a[0];
    for c in 0..N {
        out[c] = T::from_f64(a[0][c].into() * w[0] + a[1][c].into() * w[1] + a[2][c].into() * w[2]);
    }
    out
}

/// Conversion back from `f64` for [`mix`].
pub trait FromF64 {
    fn from_f64(v: f64) -> Self;
}

impl FromF64 for f64 {
    fn from_f64(v: f64) -> Self {
        v
    }
}

impl FromF64 for f32 {
    fn from_f64(v: f64) -> Self {
        v as f32
    }
}

/// Map the three corners of a piece.
#[inline]
pub fn corners<T>(p: &Piece, f: impl Fn(&[f64; 3]) -> T) -> [T; 3] {
    [f(&p[0]), f(&p[1]), f(&p[2])]
}

/// Compose barycentric weights: weights `b` within a piece to weights in the original triangle.
#[inline]
pub fn compose(p: &Piece, b: [f64; 3]) -> [f64; 3] {
    [
        p[0][0] * b[0] + p[1][0] * b[1] + p[2][0] * b[2],
        p[0][1] * b[0] + p[1][1] * b[1] + p[2][1] * b[2],
        p[0][2] * b[0] + p[1][2] * b[1] + p[2][2] * b[2],
    ]
}
