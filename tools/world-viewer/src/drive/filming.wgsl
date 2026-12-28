// A shown picture as video: its brightness, and its colour at half the size (BT.709, limited range).
// LINEAR is written before this text. It says whether sampling takes the picture's sRGB curve away.
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var filtering: sampler;

struct Corner {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
}

@vertex fn vs(@builtin(vertex_index) i: u32) -> Corner {
    let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return Corner(vec4f(uv * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0), 0.0, 1.0), uv);
}

// The mean of the picture over one pixel of the film. One tap covers two pixels each way.
fn colour(uv: vec2f) -> vec3f {
    let pixel = vec2f(dpdx(uv.x), dpdy(uv.y));
    let across = abs(pixel) * vec2f(textureDimensions(picture));
    let taps = clamp(vec2i(ceil(across * 0.5 - 0.01)), vec2i(1), vec2i(8));
    var sum = vec3f(0.0);
    for (var y = 0; y < taps.y; y++) {
        for (var x = 0; x < taps.x; x++) {
            let at = (vec2f(f32(x), f32(y)) + 0.5) / vec2f(taps) - 0.5;
            sum += textureSampleLevel(picture, filtering, uv + pixel * at, 0.0).rgb;
        }
    }
    let c = clamp(sum / f32(taps.x * taps.y), vec3f(0.0), vec3f(1.0));
    if !LINEAR { return c; }
    return select(1.055 * pow(c, vec3f(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3f(0.0031308));
}

fn brightness(c: vec3f) -> f32 { return dot(c, vec3f(0.2126, 0.7152, 0.0722)); }

@fragment fn luma(p: Corner) -> @location(0) vec4f {
    return vec4f((16.0 + 219.0 * brightness(colour(p.uv))) / 255.0);
}

@fragment fn chroma(p: Corner) -> @location(0) vec4f {
    let c = colour(p.uv);
    let y = brightness(c);
    let blue = (c.b - y) / 1.8556;
    let red = (c.r - y) / 1.5748;
    return vec4f((128.0 + 224.0 * vec2f(blue, red)) / 255.0, 0.0, 0.0);
}
