#version 300 es
precision highp float;
precision highp int;
uniform bool reflecting, polished;
uniform float floorY;
uniform sampler2D reflection, grain;
uniform vec2 size;
uniform vec3 eye, energy[32];
uniform vec4 lights[32];
uniform int count, material;
in vec3 world, base, face;
out vec4 result;

vec3 film(vec3 x) {
    return sqrt(clamp((x * (2.51*x + .03)) / (x * (2.43*x + .59) + .14), 0., 1.));
}
void main() {
    if (reflecting && world.y < floorY + .012) discard;
    vec3 toEye = eye - world;
    vec3 v = normalize(toEye);
    vec3 n = normalize(face);
    if (dot(n,v) < 0.) n = -n;
    vec2 uv = gl_FragCoord.xy / size;
    vec3 shaded = base;
    if (material != 3) {
        vec3 diffuse = vec3(.16,.235,.36) * (.82 + .32*n.y);
        vec3 spec = vec3(0.);
        for (int i=0; i<count; ++i) {
            vec3 delta = lights[i].xyz - world;
            float d = max(.01,length(delta));
            if (d >= lights[i].w) continue;
            float fade = 1. - d / lights[i].w;
            vec3 l = delta / d;
            vec3 power = energy[i] * fade * fade / (.82 + .45*d*d);
            diffuse += power * (.14 + .86*max(0.,dot(n,l)));
            spec += power * pow(max(0.,dot(n,normalize(l+v))), 48.);
        }
        if (material == 1) {
            vec2 xy = world.xy + vec2(.76,-.61)*world.z;
            float a = texture(grain, xy*.12).r;
            float b = texture(grain, xy*.39 + .04*a).r;
            float c = texture(grain, xy*1.7).r;
            shaded *= .68 + .32*a + .21*b + .11*c;
        }
        bool metal = material == 2 || (material == 0 && base.r > base.b*1.6);
        if (metal) {
            float band = reflect(-v,n).y;
            diffuse += .21 + .94*pow(abs(band),4.) + .56*pow(1.-abs(band-.25)*.75,12.);
        }
        shaded = shaded * diffuse + spec * (metal ? base : vec3(.09));
    }
    vec3 rgb = film(shaded);
    if (polished && !reflecting && material==1 && abs(world.y-floorY)<.005 && n.y>.8) {
        vec2 wobble = (texture(grain,world.xz*.035).rr - .5) * vec2(.002,.006);
        vec3 reflected = texture(reflection,uv+wobble).rgb;
        rgb = mix(rgb, reflected, .21+.56*pow(1.-dot(n,v),3.));
    }
    float haze = 1.-exp(-.00125*dot(toEye,toEye));
    rgb = mix(rgb,vec3(.25,.41,.52),haze*.82);
    vec2 edge = uv - .5;
    result = vec4(rgb*(1.-.52*dot(edge,edge)),1.);
}
