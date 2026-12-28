struct Volume { centre:vec4f, inv:vec4f, tint:vec4f, motion:vec4f }
struct Camera { right:vec4f, up:vec4f, forward:vec4f, cfg:vec4f, volumes:array<Volume,8>, bands:array<vec4u,16> }
@group(0) @binding(0) var<uniform> u:Camera;
@group(0) @binding(1) var source:texture_2d<f32>;
@group(0) @binding(2) var surface:texture_2d<f32>;
@group(0) @binding(3) var noise_map:texture_3d<f32>;
@group(0) @binding(4) var linear_sampler:sampler;
@group(0) @binding(5) var scatter_map:texture_2d<f32>;
@group(0) @binding(6) var path_map:texture_2d<f32>;

@vertex fn vs(@builtin(vertex_index) i:u32)->@builtin(position) vec4f{
    return vec4f(vec2f(f32((i<<1u)&2u),f32(i&2u))*2.-1.,0.,1.);
}
fn noise(p:vec3f)->f32{return textureSampleLevel(noise_map,linear_sampler,p/64.,0.).r;}
fn distance_z(pixel:vec2i)->f32{
    return u.cfg.x/max(textureLoad(surface,pixel,0).x+u.forward.w,.000001);
}
// Intersection of the columns and rows touched by the selected volumes.
// The low bit is the nearest cloud, as in the original compositing order.
fn clouds(uv:vec2f)->u32 {
    let b=min(vec2u(uv*32.),vec2u(31u));
    return u.bands[b.x/4u][b.x%4u] & u.bands[8u+b.y/4u][b.y%4u];
}
// March once per 2x2 block. Keep the scene itself out of this filter, including
// the fine spray, which is already blended into it.
struct Media {
    @location(0) scatter:vec4f, // premultiplied light and transmittance
    @location(1) path:vec4f, // refraction, nearest entry and opaque camera depth
}
@fragment fn march(@builtin(position) clip:vec4f)->Media {
    let wh=vec2f(textureDimensions(surface));
    let pixel=vec2i(clip.xy)*2;
    let uv=(vec2f(pixel)+.5)/wh;
    let ndc=uv*vec2f(2.,-2.)+vec2f(-1.,1.);
    let view_ray=u.forward.xyz+ndc.x*u.right.w*u.right.xyz+ndc.y*u.up.w*u.up.xyz;
    let ray=normalize(view_ray);
    let z=distance_z(pixel);
    let far=z*length(view_ray);
    var rgb=vec3f(0.);
    var trans=1.;
    var bend=vec2f(0.);
    var nearest=far;
    let jitter=fract(52.982*fract(dot(clip.xy,vec2f(.06711,.00583))));
    var bits=clouds(uv);
    while bits!=0u && trans>=.012 {
        let i=firstTrailingBit(bits);
        bits&=bits-1u;
        let v=u.volumes[i];
        let o=-v.centre.xyz*v.inv.xyz;
        let d=ray*v.inv.xyz;
        let a=dot(d,d);
        let b=dot(o,d);
        let det=b*b-a*(dot(o,o)-1.);
        if det<=0. {continue;}
        let span=sqrt(det);
        let front=max(0.,(-b-span)/a);
        let back=min(far,(-b+span)/a);
        if front>=back {continue;}
        nearest=min(nearest,front);
        let step=(back-front)/u.cfg.z;
        let clock=v.centre.w;
        // Rotation changes by a constant angle from one sample to the next.
        let start=o+d*(front+step*jitter);
        let advance=d*step;
        let angle=v.motion.x*(clock-.55*start.y);
        let delta=-.55*v.motion.x*advance.y;
        var turn=vec2f(cos(angle),sin(angle));
        let next=mat2x2f(cos(delta),sin(delta),-sin(delta),cos(delta));
        for(var j=0u;j<u32(u.cfg.z);j++){
            let p=start+advance*f32(j);
            let xz=mat2x2f(turn.x,-turn.y,turn.y,turn.x)*p.xz;
            turn=next*turn;
            let q=vec3f(xz.x,p.y-clock*.79,xz.y)*4.3+v.motion.z*43.;
            let warp=noise(q+vec3f(0.,clock*.52,0.));
            let n=.52*warp+.29*noise(2.13*q+warp*1.7)+.14*noise(q*4.53-clock)+.05*noise(q*9.21);
            let body=1.-dot(p,p);
            let density=smoothstep(.42,.69,n+.22*body-.13)*sqrt(max(0.,body));
            let hot=smoothstep(.49,.96,n+.24*body-.15*p.y)*v.tint.w;
            let emission=vec3f(1.,.18,.017)*hot+vec3f(.21,.31,.12)*hot*hot*.21;
            let shade=.51+.42*p.y+.29*n;
            let alpha=1.-exp(-step*density*v.inv.w);
            rgb+=trans*alpha*(v.tint.rgb*shade+emission);
            bend+=trans*step*v.motion.y*body*vec2f(n-.5,warp-.5);
            trans*=1.-alpha;
            if trans<.012 {break;}
        }
    }
    return Media(vec4f(rgb,trans),vec4f(bend,min(nearest,65000.),min(z,65000.)));
}

@fragment fn compose(@builtin(position) clip:vec4f)->@location(0) vec4f {
    let pixel=vec2i(clip.xy);
    var bg=textureLoad(source,pixel,0).rgb;
    if clouds(clip.xy/vec2f(textureDimensions(source)))==0u {return vec4f(bg,1.);}
    let z=min(distance_z(pixel),65000.);
    let limit=vec2i(textureDimensions(path_map))-1;
    // Interpolate only between rays that ended at a similar depth. If a
    // thin foreground object has no matching sample, leave it clear.
    let half_px=vec2f(pixel)*.5;
    var scatter=vec4f(0.);
    var path=vec3f(0.);
    var total=0.;
    for(var i=0;i<4;i++){
        let q=vec2i(half_px)+vec2i(i%2,i/2);
        let w=1.-abs(vec2f(q)-half_px);
        if w.x*w.y==0. || any(q>limit) {continue;}
        let sample_path=textureLoad(path_map,q,0);
        let gap=abs(sample_path.w-z)/max(.01,z);
        let weight=w.x*w.y*(1.-smoothstep(.01,.05,gap));
        scatter+=weight*textureLoad(scatter_map,q,0);
        path+=weight*sample_path.xyz;
        total+=weight;
    }
    if total<=0. {return vec4f(bg,1.);}
    scatter/=total;
    let bend=path.xy/total;
    if dot(bend,bend)>1e-11 {
        let wh=vec2f(textureDimensions(source));
        let uv=clip.xy/wh;
        let bent=clamp(uv+bend,0.5/wh,1.-0.5/wh);
        let xy=(uv*vec2f(2.,-2.)+vec2f(-1.,1.))*vec2f(u.right.w,u.up.w);
        if distance_z(vec2i(bent*wh))*length(vec3f(xy,1.))>path.z/total {
            bg=textureSampleLevel(source,linear_sampler,bent,0.).rgb;
        }
    }
    return vec4f(scatter.rgb+scatter.a*bg,1.);
}
