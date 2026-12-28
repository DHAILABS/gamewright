fn decode_srgb(c:vec3f)->vec3f {
    return select(pow((c+0.055)/1.055,vec3f(2.4)),c/12.92,c<=vec3f(0.04045));
}
// Linear radiance, GGX microfacets and Schlick Fresnel.
struct Surface {
    base: vec3f,
    normal: vec3f,
    rough: f32,
    metal: f32,
    ao: f32,
}
@group(0) @binding(1) var maps: texture_2d_array<f32>;
@group(0) @binding(2) var repeat_filter: sampler;

fn mapped(layer:i32, uv:vec2f, n:vec3f, t:vec3f, strength:f32)->Surface{
    let rgb=textureSample(maps,repeat_filter,uv,layer*3).rgb;
    let normal=textureSample(maps,repeat_filter,uv,layer*3+1).xyz*2.-1.;
    let arm=textureSample(maps,repeat_filter,uv,layer*3+2).rgb;
    let detail=normalize(n+strength*(t*normal.x+cross(n,t)*normal.y));
    return Surface(decode_srgb(rgb),detail,arm.g,arm.b,arm.r);
}

fn direct(m:Surface,v:vec3f,delta:vec3f,radiance:vec3f,radius:f32)->vec3f{
    let d2=max(0.001,dot(delta,delta));
    let l=delta*inverseSqrt(d2);
    let h=normalize(l+v);
    let nl=clamp(dot(m.normal,l),0.,1.);
    let nv=clamp(dot(m.normal,v),0.01,1.);
    let nh=clamp(dot(m.normal,h),0.,1.);
    let vh=clamp(dot(v,h),0.,1.);
    let f0=mix(vec3f(.04),m.base,m.metal);
    let fresnel=f0+(1.-f0)*pow(1.-vh,5.);
    let a=clamp(m.rough*m.rough+radius*.12*inverseSqrt(d2),.04,1.);
    let denom=1.+nh*nh*(a*a-1.);
    let ggx=a*a/(3.14159*denom*denom);
    let g=.5/max(.001,nl*mix(nv,1.,a)+nv*mix(nl,1.,a));
    let diffuse=m.base*(1.-m.metal)*(1.-fresnel)/3.14159;
    return (diffuse+ggx*g*fresnel)*radiance*nl/(d2+radius*radius);
}

// Vertical box proxies. Evaluate penumbra from the closest approach along the light segment.
struct Blocker { pose:vec4f, size:vec4f }
fn local_xz(b:Blocker,p:vec2f)->vec2f{
    let d=p-b.pose.xy;
    return vec2f(dot(d,b.pose.zw),dot(d,vec2f(-b.pose.w,b.pose.z)));
}
fn visibility(b:Blocker,p:vec3f,light:vec3f)->f32{
    let a=vec3f(local_xz(b,p.xz),p.y-b.size.z*.5);
    let d=vec3f(local_xz(b,light.xz)-a.xy,light.y-p.y);
    let ext=vec3f(b.size.xy,b.size.z*.5);
    let inv=select(vec3f(-1.),vec3f(1.),d>=vec3f(0.))/max(abs(d),vec3f(.0001));
    let mid=-a*inv;
    let span=ext*abs(inv);
    let near=mid-span;
    let far=mid+span;
    let enter=max(max(near.x,near.y),near.z);
    let exit=min(min(far.x,far.y),far.z);
    if enter<=0. || enter>=1. || exit<=0. {return 1.;}
    let t=clamp((enter+exit)*.5,0.,1.);
    let edge=max(abs(a+d*t)-ext,vec3f(0.));
    return smoothstep(0.,.012+t*.15,length(edge));
}
fn film(x:vec3f)->vec3f{
    return clamp(x*(2.51*x+.03)/(x*(2.43*x+.59)+.14),vec3f(0.),vec3f(1.));
}
