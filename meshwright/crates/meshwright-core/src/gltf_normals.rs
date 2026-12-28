//! Slice 32b: the tangent-space convention of the normal maps meshwright writes into glTF.
//!
//! glTF 2.0 says a normal texture's "+X is right and +Y is up" in the image, and that the
//! bitangent is `cross(normal, tangent.xyz) * tangent.w`. With glTF's UV origin at the top left,
//! "up" is decreasing `v`, so a correct `TANGENT` gives a bitangent pointing toward `-v`. Khronos's
//! `NormalTangentMirrorTest` does (all 5240 triangles), and Godot's own MikkTSpace tangents agree
//! with it on every vertex.
//!
//! The bake builds its tangent frames with the bitangent toward `+v`, and composes and renders its
//! normals in that frame, so the engine's own picture is right. Until v2026.12.06.11 the glb carried
//! that frame too: the green channel pointed down the image and `tangent.w` had the opposite sign.
//! Viewers that read `TANGENT` (three.js, Godot, Babylon) undid one flip with the other and showed
//! the same relief; viewers that build their own tangents, as the specification allows when none
//! are given and Blender always does, showed bumps as dents. Now both are flipped on the way out:
//! the image's green is inverted and `w` negated, which leaves `cross(N, T) * w * green` unchanged.
//! So every viewer, and the engine's picture, reconstructs the same world normal.

/// The `TANGENT` written to glTF for an engine tangent (handedness flipped, see the module doc).
#[inline]
pub fn gltf_tangent(t: [f32; 4]) -> [f32; 4] {
    [t[0], t[1], t[2], -t[3]]
}

/// The normal texture's RGB as written to glTF: green inverted (`g -> 255 - g`, exactly `y -> -y`
/// in the decoded `2 * g / 255 - 1`).
pub fn gltf_normal_rgb(rgb: &[u8]) -> Vec<u8> {
    let mut out = rgb.to_vec();
    for px in out.chunks_exact_mut(3) {
        px[1] = 255 - px[1];
    }
    out
}

/// The glTF 2.0 reconstruction of a shading normal from a tangent-space texel (the specification's
/// formula, written independently of the renderer for tests): `normalize(T * x + B * y + N * z)` with
/// `B = cross(N, T) * w`, after `T` is made orthogonal to `N`.
pub fn gltf_spec_normal(n: [f64; 3], t: [f64; 4], texel: [f64; 3]) -> [f64; 3] {
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let norm = |a: [f64; 3]| {
        let l = dot(a, a).sqrt().max(1e-12);
        [a[0] / l, a[1] / l, a[2] / l]
    };
    let n = norm(n);
    let t3 = [t[0], t[1], t[2]];
    let d = dot(n, t3);
    let tt = norm([t3[0] - n[0] * d, t3[1] - n[1] * d, t3[2] - n[2] * d]);
    let c = [n[1] * tt[2] - n[2] * tt[1], n[2] * tt[0] - n[0] * tt[2], n[0] * tt[1] - n[1] * tt[0]];
    let b = [c[0] * t[3], c[1] * t[3], c[2] * t[3]];
    norm([
        tt[0] * texel[0] + b[0] * texel[1] + n[0] * texel[2],
        tt[1] * texel[0] + b[1] * texel[1] + n[1] * texel[2],
        tt[2] * texel[0] + b[2] * texel[1] + n[2] * texel[2],
    ])
}

#[inline]
fn normalize3(a: [f32; 3]) -> [f32; 3] {
    let len = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
    if len > 1e-8 {
        [a[0] / len, a[1] / len, a[2] / len]
    } else {
        [0.0, 1.0, 0.0]
    }
}

/// The renderer's tangent frame `(T, B)` at a pixel from the interpolated normal and tangent and
/// the tangent's handedness (the engine's frame: `B` toward `+v`).
#[inline]
pub fn renderer_frame(n_interp: [f32; 3], raw_t: [f32; 3], sign_w: f32) -> ([f32; 3], [f32; 3]) {
    let ndott = n_interp[0] * raw_t[0] + n_interp[1] * raw_t[1] + n_interp[2] * raw_t[2];
    let t_vec = normalize3([
        raw_t[0] - n_interp[0] * ndott,
        raw_t[1] - n_interp[1] * ndott,
        raw_t[2] - n_interp[2] * ndott,
    ]);
    let sign = if sign_w < 0.0 { -1.0_f32 } else { 1.0_f32 };
    let c = [
        n_interp[1] * t_vec[2] - n_interp[2] * t_vec[1],
        n_interp[2] * t_vec[0] - n_interp[0] * t_vec[2],
        n_interp[0] * t_vec[1] - n_interp[1] * t_vec[0],
    ];
    (t_vec, [c[0] * sign, c[1] * sign, c[2] * sign])
}

/// The renderer's per-pixel normal from a frame and a tangent-space texel (`pbr.rs` calls this).
#[inline]
pub fn renderer_apply(t_vec: [f32; 3], b_vec: [f32; 3], n_interp: [f32; 3], nts: [f32; 3]) -> [f32; 3] {
    normalize3([
        t_vec[0] * nts[0] + b_vec[0] * nts[1] + n_interp[0] * nts[2],
        t_vec[1] * nts[0] + b_vec[1] * nts[1] + n_interp[1] * nts[2],
        t_vec[2] * nts[0] + b_vec[2] * nts[1] + n_interp[2] * nts[2],
    ])
}

/// The renderer's per-pixel normal from an interpolated normal, an interpolated tangent and a
/// tangent-space texel, exactly as `pbr.rs` computes it.
pub fn renderer_normal(n_interp: [f32; 3], raw_t: [f32; 3], sign_w: f32, nts: [f32; 3]) -> [f32; 3] {
    let (t_vec, b_vec) = renderer_frame(n_interp, raw_t, sign_w);
    renderer_apply(t_vec, b_vec, n_interp, nts)
}
