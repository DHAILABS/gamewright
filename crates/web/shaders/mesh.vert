#version 300 es
layout(location=0) in vec3 position;
layout(location=1) in vec3 color;
layout(location=2) in vec3 normal;
uniform mat4 vp, model;
uniform bool reflecting;
uniform float floorY;
out vec3 world, base, face;
void main() {
    world = (model * vec4(position, 1.)).xyz;
    base = color;
    face = transpose(inverse(mat3(model))) * normal;
    vec3 p = world;
    if (reflecting) p.y = 2. * floorY - p.y;
    gl_Position = vp * vec4(p, 1.);
}
