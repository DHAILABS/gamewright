#version 300 es
precision highp float;
precision highp int;
uniform vec3 tint;
uniform int kind;
in float strength;
out vec4 result;
void main() {
    vec2 q = gl_PointCoord*2.-1.;
    float r = max(0.,1.-length(q));
    float fall = kind==2 ? r*r*r : r*r + .4*r;
    result = vec4(tint * strength * fall, 1.);
}
