// Two pictures of a film, the second over the first as far as `turn` says.
struct Turn { turn: f32, a: f32, b: f32, c: f32 }
@group(0) @binding(0) var<uniform> look: Turn;
@group(0) @binding(1) var filtering: sampler;
@group(0) @binding(2) var y0: texture_2d<f32>;
@group(0) @binding(3) var u0: texture_2d<f32>;
@group(0) @binding(4) var v0: texture_2d<f32>;
@group(0) @binding(5) var y1: texture_2d<f32>;
@group(0) @binding(6) var u1: texture_2d<f32>;
@group(0) @binding(7) var v1: texture_2d<f32>;

struct Corner {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
}

@vertex fn vs(@builtin(vertex_index) i: u32) -> Corner {
    let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return Corner(vec4f(uv * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0), 0.0, 1.0), uv);
}

// BT.709 in the narrow range.
fn colour(yuv: vec3f) -> vec3f {
    let y = 1.1643 * (yuv.x - 0.062745);
    let u = yuv.y - 0.501961;
    let v = yuv.z - 0.501961;
    return clamp(vec3f(y + 1.7927 * v, y - 0.2132 * u - 0.5329 * v, y + 2.1124 * u), vec3f(0.0), vec3f(1.0));
}
fn linear(c: vec3f) -> vec3f {
    return select(pow((c + 0.055) / 1.055, vec3f(2.4)), c / 12.92, c <= vec3f(0.04045));
}

@fragment fn fs(p: Corner) -> @location(0) vec4f {
    // Four places in the pixel: in a small window no line of a larger film is left out.
    let x = dpdx(p.uv) * 0.25;
    let y = dpdy(p.uv) * 0.25;
    var at = array<vec2f, 4>(p.uv + x + y, p.uv + x - y, p.uv - x + y, p.uv - x - y);
    var one = vec3f(0.0);
    var two = vec3f(0.0);
    for (var i = 0; i < 4; i++) {
        one += vec3f(textureSampleLevel(y0, filtering, at[i], 0.0).r, textureSampleLevel(u0, filtering, at[i], 0.0).r, textureSampleLevel(v0, filtering, at[i], 0.0).r);
        two += vec3f(textureSampleLevel(y1, filtering, at[i], 0.0).r, textureSampleLevel(u1, filtering, at[i], 0.0).r, textureSampleLevel(v1, filtering, at[i], 0.0).r);
    }
    return vec4f(linear(mix(colour(one * 0.25), colour(two * 0.25), look.turn)), 1.0);
}
