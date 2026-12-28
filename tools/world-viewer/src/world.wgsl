@group(0) @binding(0) var<uniform> view_projection: mat4x4f;
@group(1) @binding(0) var albedo: texture_2d<f32>;
@group(1) @binding(1) var filtering: sampler;
@group(1) @binding(2) var<uniform> tint: vec4f;

struct Vertex {
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
    @location(3) a: vec4f,
    @location(4) b: vec4f,
    @location(5) c: vec4f,
}

struct Surface {
    @builtin(position) clip: vec4f,
    @location(0) normal: vec3f,
    @location(1) uv: vec2f,
}

@vertex fn vs(v: Vertex) -> Surface {
    let p = vec4f(v.position, 1.0);
    let world = vec3f(dot(v.a, p), dot(v.b, p), dot(v.c, p));
    // Rows of the inverse transpose up to the determinant's magnitude.
    let x = cross(v.b.xyz, v.c.xyz);
    let y = cross(v.c.xyz, v.a.xyz);
    let z = cross(v.a.xyz, v.b.xyz);
    let n = vec3f(dot(x, v.normal), dot(y, v.normal), dot(z, v.normal));
    return Surface(view_projection * vec4f(world, 1.0), n * sign(dot(v.a.xyz, x)), v.uv);
}

@fragment fn fs(s: Surface) -> @location(0) vec4f {
    let color = textureSample(albedo, filtering, s.uv) * tint;
    if color.a < 0.5 { discard; }
    let n = s.normal * inverseSqrt(max(dot(s.normal, s.normal), 1e-20));
    let sun = normalize(vec3f(0.4, 0.8, 0.3));
    let light = 0.35 + 0.65 * max(0.0, dot(n, sun));
    return vec4f(light * color.rgb, 1.0);
}
