// Half-resolution screen-space ambient occlusion with separable bilateral blur.
struct AoParams {
    proj: mat4x4f,
    inv_proj: mat4x4f,
    // radius, strength, reach, pixel stride (2, 3 or 4)
    cfg: vec4f,
    // full_w, full_h, half_w, half_h
    size: vec4f,
}
@group(0) @binding(0) var<uniform> ao: AoParams;
@group(0) @binding(1) var half_depth: texture_2d<f32>;
@group(0) @binding(2) var ao_src: texture_2d<f32>;

@group(1) @binding(0) var scene_depth: texture_2d<f32>;

struct Corner { @builtin(position) clip: vec4f, @location(0) uv: vec2f }
@vertex fn vs(@builtin(vertex_index) i: u32) -> Corner {
    let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return Corner(vec4f(uv * vec2f(2., -2.) + vec2f(-1., 1.), 0., 1.), uv);
}

// Sky and cleared pixels both have reversed depth zero.
fn linearize(d: f32) -> f32 {
    if d <= 0. { return 0.; }
    let h = ao.inv_proj * vec4f(0., 0., d, 1.);
    return max(-h.z / h.w, 0.001);
}

@fragment fn fs_depth(p: Corner) -> @location(0) vec4f {
    let full = vec2i(ao.size.xy) - vec2i(1);
    let stride = i32(ao.cfg.w);
    let fc = min(vec2i(p.clip.xy) * stride, full);
    return vec4f(linearize(textureLoad(scene_depth, fc, 0).x), 0., 0., 1.);
}

// 2x2 tiled rotation so 8 disk samples cover 32 directions across every 2x2
// block, averaged evenly by the [0.5, 1, 0.5] separable blur.
const ROT = array<vec2f, 4>(
    vec2f(1.00000, 0.00000), vec2f(0.70711, 0.70711),
    vec2f(0.38268, 0.92388), vec2f(0.92388, 0.38268),
);
const DISK = array<vec2f, 8>(
    vec2f( 0.19375,  0.00000),
    vec2f(-0.22213,  0.20349),
    vec2f( 0.03574, -0.40718),
    vec2f( 0.31411,  0.40970),
    vec2f(-0.61422, -0.10865),
    vec2f( 0.61700, -0.39248),
    vec2f(-0.21774,  0.80999),
    vec2f(-0.43613, -0.83975),
);

@fragment fn fs_ssao(p: Corner) -> @location(0) vec4f {
    let hc = vec2i(p.clip.xy);
    let z = textureLoad(half_depth, hc, 0).x;
    let reach = ao.cfg.z;
    if z <= 0. || z >= reach { return vec4f(0., 0., 0., 1.); }

    let world_r = ao.cfg.x;
    let px_r = world_r * ao.proj[1][1] * ao.size.w * 0.5 / z;
    if px_r < 0.75 { return vec4f(0., 0., 0., 1.); }

    let ix = ao.inv_proj[0][0];
    let iy = ao.inv_proj[1][1];
    let inv_full = 1. / ao.size.xy;
    let stride = ao.cfg.w;
    let step = vec2f(2. * stride * inv_full.x * ix, -2. * stride * inv_full.y * iy);
    let orig = vec2f((inv_full.x - 1.) * ix, (1. - inv_full.y) * iy);
    let pos = vec3f((vec2f(hc) * step + orig) * z, -z);
    let dist_eye = length(pos);
    if dist_eye >= reach { return vec4f(0., 0., 0., 1.); }

    let max_c = vec2i(ao.size.zw) - vec2i(1);
    let zl = select(0., textureLoad(half_depth, hc - vec2i(1, 0), 0).x, hc.x > 0);
    let zr = select(0., textureLoad(half_depth, hc + vec2i(1, 0), 0).x, hc.x < max_c.x);
    let zu = select(0., textureLoad(half_depth, hc - vec2i(0, 1), 0).x, hc.y > 0);
    let zd = select(0., textureLoad(half_depth, hc + vec2i(0, 1), 0).x, hc.y < max_c.y);

    // Choose the smaller depth difference on each axis so edges do not smear.
    let dl = select(1e9, abs(z - zl), zl > 0.);
    let dr = select(1e9, abs(zr - z), zr > 0.);
    var dx: vec3f;
    if dr <= dl && zr > 0. {
        dx = vec3f((vec2f(hc + vec2i(1, 0)) * step + orig) * zr, -zr) - pos;
    } else if zl > 0. {
        dx = pos - vec3f((vec2f(hc - vec2i(1, 0)) * step + orig) * zl, -zl);
    } else {
        dx = vec3f(1., 0., 0.);
    }

    let du = select(1e9, abs(zu - z), zu > 0.);
    let dd = select(1e9, abs(z - zd), zd > 0.);
    var dy: vec3f;
    if du <= dd && zu > 0. {
        dy = vec3f((vec2f(hc - vec2i(0, 1)) * step + orig) * zu, -zu) - pos;
    } else if zd > 0. {
        dy = pos - vec3f((vec2f(hc + vec2i(0, 1)) * step + orig) * zd, -zd);
    } else {
        dy = vec3f(0., 1., 0.);
    }

    let raw_n = cross(dx, dy);
    let n_len2 = dot(raw_n, raw_n);
    if n_len2 < 1e-16 { return vec4f(0., 0., 0., 1.); }
    var n = raw_n * inverseSqrt(n_len2);
    if dot(n, pos) > 0. { n = -n; }

    // Cap screen radius at 22 half-res texels so near taps stay in L1 cache.
    let screen_r = min(px_r, 22.);
    let rot = ROT[(u32(hc.x) & 1u) + (u32(hc.y) & 1u) * 2u];
    let rx = vec2f(rot.x, rot.y) * screen_r;
    let ry = vec2f(-rot.y, rot.x) * screen_r;

    let inv_r2 = 1. / (world_r * world_r);
    let bias = 0.06 + 0.001 * z;
    var sum = 0.;
    for (var i = 0u; i < 8u; i++) {
        let k = DISK[i];
        let sc = clamp(hc + vec2i(round(rx * k.x + ry * k.y)), vec2i(0), max_c);
        let sz = textureLoad(half_depth, sc, 0).x;
        let q = vec3f((vec2f(sc) * step + orig) * sz, -sz);
        let v = q - pos;
        let vv = dot(v, v);
        let ndotv = dot(v, n) * inverseSqrt(vv + 1e-6);
        let falloff = max(0., 1. - vv * inv_r2);
        let valid = select(0., 1., sz > 0. && vv > 1e-6);
        sum += valid * max(0., ndotv - bias) * falloff;
    }
    let fade = 1. - smoothstep(reach * 0.6, reach, dist_eye);
    let occ = 1. - exp(-(sum / 8.) * 6.8);
    return vec4f(clamp(occ, 0., 1.) * fade, 0., 0., 1.);
}

// Separable 3-tap depth-aware blur. Weights [0.5, 1, 0.5] average both phases
// of the 2x2 rotation tile equally so no pattern remains.
fn blur(coord: vec2i, axis: vec2i) -> f32 {
    let z0 = textureLoad(half_depth, coord, 0).x;
    if z0 <= 0. { return 0.; }
    let max_c = vec2i(ao.size.zw) - vec2i(1);
    let edge = min(ao.cfg.x * 0.45, 0.035 * z0 + 0.025);
    let inv_e2 = 3. / (edge * edge);
    let c_prev = clamp(coord - axis, vec2i(0), max_c);
    let c_next = clamp(coord + axis, vec2i(0), max_c);
    let zp = textureLoad(half_depth, c_prev, 0).x;
    let zn = textureLoad(half_depth, c_next, 0).x;
    let dp = zp - z0;
    let dn = zn - z0;
    let wp = select(0., 0.5 / (1. + dp * dp * inv_e2), zp > 0.);
    let wn = select(0., 0.5 / (1. + dn * dn * inv_e2), zn > 0.);
    let sum = textureLoad(ao_src, coord, 0).x
        + textureLoad(ao_src, c_prev, 0).x * wp
        + textureLoad(ao_src, c_next, 0).x * wn;
    return sum / (1. + wp + wn);
}
@fragment fn fs_blur_h(p: Corner) -> @location(0) vec4f {
    return vec4f(blur(vec2i(p.clip.xy), vec2i(1, 0)), 0., 0., 1.);
}
@fragment fn fs_blur_v(p: Corner) -> @location(0) vec4f {
    return vec4f(blur(vec2i(p.clip.xy), vec2i(0, 1)), 0., 0., 1.);
}
