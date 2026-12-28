// Both the water material and screen-space reflection need the same normal.
// A single travelling crest tilts the surface in opposite directions on its
// two sides. There is no colour, opacity or emission attached to the wave.
struct Ripples {
    timing:vec4f,
    points:array<vec4f,8>,
}
fn drip_slope(p:vec3f, drops:Ripples)->vec2f {
    var slope=vec2f(0.);
    for(var i=0u;i<u32(drops.timing.y);i++){
        let point=drops.points[i];
        if abs(p.y-point.y)>0.06 {continue;}
        let age=drops.timing.x-point.w;
        let delta=p.xz-point.xz;
        let r=length(delta);
        let wave=(r-0.62*age)/(0.038+0.022*age);
        if abs(wave)<1. {
            let fade=smoothstep(0.,0.06,age)*(1.-smoothstep(0.15,1.5,age));
            slope+=delta/max(r,0.001)*(0.095*sin(wave*3.141593)*fade);
        }
    }
    return slope;
}
