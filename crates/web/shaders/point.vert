#version 300 es
uniform mat4 vp;
uniform vec3 center;
uniform float age, scale;
uniform int kind;
out float strength;
void main() {
    float id = float(gl_VertexID);
    float angle = id * 2.399963;
    float seed = fract(id*.71637+.21);
    vec3 p = center;
    float width = 2.5;
    strength = 1.;
    if (kind == 0) {
        angle += age * (.25+seed);
        p += vec3(cos(angle), sin(angle), sin(id*23.+age*.5)) * (.45+.64*seed);
        strength = .45+.45*sin(id+age*3.);
        width = .013+.045*seed;
    } else if (kind == 1) {
        vec3 dir = normalize(vec3(sin(angle),cos(angle),seed*2.-1.));
        p += dir * age * (1.+3.*seed) - vec3(0,age*age*1.6,0);
        strength = 1.-age;
        width = .028+.078*seed;
    } else if (kind == 2) {
        // Push the halo just in front of the light itself.
        p += vec3(vp[0][3],vp[1][3],vp[2][3]) * -.37;
    }
    gl_Position = vp * vec4(p,1.);
    gl_PointSize = clamp(scale * width / max(.02,gl_Position.w),1.,900.);
}
