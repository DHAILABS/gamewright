struct Volume { ball:vec4f, light:vec4f, axis:vec4f }
struct Motion { unit:mat4x4f, back:mat4x4f }
struct Params { inv:mat4x4f, previous:mat4x4f, lens:vec4f, band:vec4f, grade:vec4f, vp:mat4x4f, water:vec4f, tint:vec4f, shore:vec4f, volumes:array<Volume,4>, contact:vec4f, count:vec4f, motion:array<Motion,8>, indirect:vec4f, gloss_center:vec4f, gloss_box:vec4f, gloss_axis:vec4f, drops:Ripples }
@group(0) @binding(0) var<uniform> u:Params;
@group(0) @binding(1) var scene:texture_2d<f32>;
@group(0) @binding(2) var depth:texture_2d<f32>;
@group(0) @binding(3) var history:texture_2d<f32>;
@group(0) @binding(5) var mirror:texture_2d<f32>;
@group(0) @binding(4) var linear_sampler:sampler;
@group(0) @binding(8) var reflections:texture_2d<f32>;
@group(0) @binding(9) var shafts:texture_2d<f32>;
@vertex fn vs(@builtin(vertex_index) i:u32)->@builtin(position) vec4f{
    let uv=vec2f(f32((i<<1u)&2u),f32(i&2u));
    return vec4f(uv*2.-1.,0.,1.);
}
struct Out { @location(0) color:vec4f, @location(1) next:vec4f }
fn sample_at(uv:vec2f)->vec3f{return textureSampleLevel(scene,linear_sampler,uv,0.).rgb;}
fn projected(h:vec4f)->vec3f{
    return vec3f(h.xy/max(.001,h.w)*vec2f(.5,-.5)+.5,h.w);
}
fn visible(q:vec3f)->bool{
    return q.z>0. && all(q.xy>vec2f(0.)) && all(q.xy<vec2f(1.));
}
fn unproject_depth(uv:vec2f)->vec4f{
    let size=vec2f(textureDimensions(depth));
    let pixel=floor(uv*size);
    let z=textureLoad(depth,vec2i(pixel),0).x;
    let p=u.inv*vec4f(((pixel+.5)/size)*vec2f(2.,-2.)+vec2f(-1.,1.),z,1.);
    return p;
}
fn point_at(uv:vec2f)->vec3f{
    let p=unproject_depth(uv);
    return p.xyz/max(p.w,.00001);
}
// Use a growing step for long reflections and evenly spaced samples for contact.
fn trace(origin:vec3f,ray:vec3f,reach:f32,count:i32,gloss:bool,n:vec3f)->vec3f{
    let start=u.vp*vec4f(origin,1.);
    let along=u.vp*vec4f(ray,0.);
    var last=0.;
    for(var i=1;i<=count;i++){
        let f=f32(i)/f32(count);
        let t=reach*select(f,f*f,gloss);
        let q=projected(start+along*t);
        if !visible(q){break;}
        let surface=unproject_depth(q.xy);
        // The inverse homogeneous component is the original clip W.
        // Reuse it in the depth test instead of projecting each sample again.
        let depth_w=1./max(surface.w,.00001);
        let p=surface.xyz*depth_w;
        let gap=q.z-depth_w;
        if gap>.008 && gap<.04+1.4*(t-last) && dot(p-origin,n)>.012{
            if gloss {
                // Refine a coarse reflection hit before sampling across a silhouette.
                var a=last;
                var b=t;
                for(var j=0;j<4;j++){
                    let mid=(a+b)*.5;
                    let h=projected(start+along*mid);
                    if h.z*unproject_depth(h.xy).w>1. {b=mid;} else {a=mid;}
                }
                return vec3f(projected(start+along*b).xy,f);
            }
            return vec3f(q.xy,f);
        }
        last=t;
    }
    return vec3f(0.);
}
fn lake_distance(eye:vec3f,ray:vec3f)->f32{
    return (u.water.x-eye.y)/select(ray.y,.00001,abs(ray.y)<.00001);
}
fn lake_waves(p:vec3f)->vec2f{
    let phase=u.shore.y;
    return vec2f(sin(2.2*p.x+1.4*p.z+phase)+.34*sin(9.*p.z-phase),
                 cos(4.*p.z-1.6*phase)+.5*cos(7.*p.x+phase));
}
fn lake_hit(p:vec3f,refl:vec3f)->vec4f{
    let hit=trace(p,refl,36.,i32(u.count.y),true,vec3f(0.,1.,0.));
    if hit.z<=0. {return vec4f(0.);}
    let edge=min(hit.xy,1.-hit.xy);
    return vec4f(sample_at(hit.xy),1.)*smoothstep(0.,.04,min(edge.x,edge.y));
}
fn reflected_at(uv:vec2f)->vec4f{
    let pixel=floor(uv*vec2f(textureDimensions(depth)));
    let sample_uv=(pixel*.5+.5)/vec2f(textureDimensions(reflections));
    return textureSampleLevel(reflections,linear_sampler,sample_uv,0.);
}
fn lake(c:vec3f,eye:vec3f,ray:vec3f,d:f32,uv:vec2f)->vec3f{
    let level=u.water.x;
    let surface=lake_distance(eye,ray);
    let through=surface>=0. && surface<d;
    let below=eye.y<level;
    if !through && !below{return c;}
    let path=select(d,select(d-surface,surface,below),through);
    let fog=1.-exp(-u.tint.w*path);
    if !through{return mix(c,u.tint.xyz,fog);}
    let p=eye+ray*surface;
    let waves=lake_waves(p);
    let ripple=waves*u.water.y/(1.+surface*.045);
    let bend=clamp(uv+u.water.w*ripple*.4*min(1.,path),vec2f(.001),vec2f(.999));
    let refracted=select(c,sample_at(bend),below || point_at(bend).y<level);
    var color=mix(refracted,u.tint.xyz,fog);
    if below{return color;}
    let normal=normalize(vec3f(ripple.x,1.,ripple.y));
    let refl=reflect(ray,normal);
    let fresnel=pow(1.-clamp(dot(-ray,normal),0.,1.),5.);
    if u.water.z>0. {
        var reflection=mix(vec3f(.58,.71,.82),vec3f(.17,.37,.64),clamp(refl.y,0.,1.));
        if u.shore.w>0. {
            let reflected=vec2f(uv.x,1.-uv.y)+ripple*.48;
            reflection=textureSampleLevel(mirror,linear_sampler,reflected,0.).rgb;
        } else {
            // A separate polished receiver can occupy the same pixel below
            // the lake. Only that combination needs a second ray.
            var hit:vec4f;
            if u.gloss_center.w>0. {hit=lake_hit(p,refl);}
            else {hit=reflected_at(uv);}
            reflection=reflection*(1.-hit.a)+hit.rgb;
        }
        color=mix(color,reflection,u.water.z*(.19+.81*fresnel));
    }
    if u.shore.x>0. {
        let h=level-(eye+ray*d).y;
        let foam=1.-smoothstep(0.,u.shore.x*(1.+.26*waves.x),h);
        color=mix(color,vec3f(.83,.92,.91),foam*(.64+.19*waves.y));
    }
    return color;
}
fn receiver(world:vec3f,ray:vec3f,normal:vec3f)->f32 {
    let q=abs(world-u.gloss_center.xyz)/u.gloss_box.xyz;
    let border=max(q.x,max(q.y,q.z));
    if border>=1. || !(dot(normal,normal)>.95) {return 0.;}
    let n=select(normal,-normal,dot(normal,ray)>0.);
    let axis=u.gloss_axis.xyz;
    if dot(axis,axis)>.5 && dot(n,axis)<.8660254 {return 0.;}
    return u.gloss_center.w*(1.-smoothstep(.82,1.,border));
}
// Store premultiplied reflected light. A miss leaves the sharp scene intact.
fn polished(world:vec3f,ray:vec3f,normal:vec3f)->vec4f {
    if receiver(world,ray,normal)<=0. {return vec4f(0.);}
    var n=select(normal,-normal,dot(normal,ray)>0.);
    if u.drops.timing.y>0. && n.y>0.99 {
        let slope=drip_slope(world,u.drops);
        n=normalize(n+vec3f(slope.x,0.,slope.y));
    }
    let dir=reflect(ray,n);
    let hit=trace(world+n*.016,dir,u.gloss_box.w,i32(u.count.y),true,n);
    if hit.z<=0. {return vec4f(0.);}
    let edge=min(hit.xy,1.-hit.xy);
    let strength=(1.-smoothstep(.78,1.,hit.z))*smoothstep(0.,.06,min(edge.x,edge.y));
    let rough=u.gloss_axis.w;
    var c=sample_at(hit.xy);
    if rough>.01 {
        let dx=(rough*(1.+hit.z*10.))/vec2f(textureDimensions(scene));
        let a=vec2f(dx.x,0.);
        let b=vec2f(0.,dx.y);
        c=(c*2.+sample_at(hit.xy+a)+sample_at(hit.xy-a)+sample_at(hit.xy+b)+sample_at(hit.xy-b))/6.;
    }
    let fresnel=.26+.74*pow(1.-clamp(-dot(ray,n),0.,1.),5.);
    return vec4f(c,1.)*(strength*fresnel*(1.-rough*.7));
}
// One ray per 2x2 square, always at a real depth sample, even at odd extents.
struct Rays { @location(0) gloss:vec4f, @location(1) air:vec4f }
@fragment fn rays(@builtin(position) pixel:vec4f)->Rays {
    let uv=(floor(pixel.xy)*2.+.5)/vec2f(textureDimensions(depth));
    let world=point_at(uv);
    let n=normalize(cross(dpdy(world),dpdx(world)));
    let origin=u.inv*vec4f(0.,0.,1.,0.);
    var result=Rays(vec4f(0.),vec4f(0.,0.,0.,1.));
    if abs(origin.w)<.00001{return result;}
    let eye=origin.xyz/origin.w;
    let ray=normalize(world-eye);
    let d=length(world-eye);
    if u.gloss_center.w>0. {
        result.gloss=polished(world,ray,n);
    } else if u.water.z>0. && u.shore.w==0. && eye.y>=u.water.x {
        let surface=lake_distance(eye,ray);
        if surface>=0. && surface<d {
            let p=eye+ray*surface;
            let ripple=lake_waves(p)*u.water.y/(1.+surface*.045);
            result.gloss=lake_hit(p,reflect(ray,normalize(vec3f(ripple.x,1.,ripple.y))));
        }
    }
    if u.count.z==0. {return result;}
    for(var j=0;j<4;j++){
        let volume=u.volumes[j];
        let radius=volume.ball.w;
        if radius<=0. || volume.light.w<=0.{continue;}
        let v=volume.ball.xyz-eye;
        let t=dot(v,ray);
        let delta=radius*radius-dot(v,v)+t*t;
        if delta<=0.{continue;}
        let start=max(t-sqrt(delta),0.);
        let step=(min(d,t+sqrt(delta))-start)/u.count.z;
        if step<=0.{continue;}
        var thickness=0.;
        for(var i=0;i<i32(u.count.z);i++){
            let offset=ray*(start+(f32(i)+.5)*step)-v;
            let falloff=1.-dot(offset,offset)/(radius*radius);
            let axis=volume.axis.xyz;
            let cross_section=length(offset-axis*dot(axis,offset))/volume.axis.w;
            let weight=select(1.,exp(-cross_section*cross_section),dot(axis,axis)>.5);
            // Thin the upper part of each volume with increasing height.
            thickness+=falloff*weight*exp(-.65*offset.y/radius);
        }
        let amount=1.-exp(-thickness*step*volume.light.w);
        // Keep at least 40% of the background through a beam. Uniform
        // mist (zero axis) still uses the full optical depth.
        let beam=dot(volume.axis.xyz,volume.axis.xyz)>.5;
        result.air=mix(result.air,vec4f(volume.light.xyz,0.),select(amount,min(amount,0.6),beam));
    }
    return result;
}
fn shaft_light(uv:vec2f,world:vec3f)->vec4f {
    let size=vec2f(textureDimensions(depth));
    let pixel=floor(uv*size)*.5;
    let z=(u.vp*vec4f(world,1.)).w;
    var total=0.;
    var light=vec4f(0.);
    for(var i=0;i<4;i++){
        let q=vec2i(pixel)+vec2i(i%2,i/2);
        let w=1.-abs(vec2f(q)-pixel);
        if w.x*w.y==0. || any(q*2>=vec2i(size)) {continue;}
        let sample_depth=unproject_depth((vec2f(q)*2.+.5)/size);
        let gap=abs(1.-z*max(sample_depth.w,.00001));
        let weight=w.x*w.y*(1.-smoothstep(.01,.05,gap));
        light+=weight*textureLoad(shafts,q,0);
        total+=weight;
    }
    if total<=0. {return vec4f(0.,0.,0.,1.);}
    return light/total;
}
fn optics(input:vec3f,world:vec3f,uv:vec2f)->vec3f{
    let n=normalize(cross(dpdy(world),dpdx(world)));
    let origin=u.inv*vec4f(0.,0.,1.,0.);
    if abs(origin.w)<.00001{return input;}
    let eye=origin.xyz/origin.w;
    let ray=normalize(world-eye);
    let d=length(world-eye);
    var c=input;
    if u.contact.w>0. && d<80. {
        let hit=trace(world,u.contact.xyz,u.contact.w,10,false,select(n,-n,dot(n,ray)>0.));
        if hit.z>0.{c*=.52+.48*hit.z;}
    }
    if u.gloss_center.w>0. {
        let mask=receiver(world,ray,n);
        if mask>0. {
            let reflection=reflected_at(uv)*mask;
            c=c*(1.-reflection.a)+reflection.rgb;
        }
    }
    if u.shore.z>0.{c=lake(c,eye,ray,d,uv);}
    if u.count.z>0. {
        let air=shaft_light(uv,world);
        c=c*air.a+air.rgb;
    }
    return c;
}
fn reproject(world:vec4f)->vec4f{
    var prior=world;
    for(var i=0;i<i32(u.count.x);i++){
        let q=u.motion[i].unit*world;
        if all(abs(q.xyz)<=vec3f(q.w*1.0001)){
            prior=u.motion[i].back*world;
            break;
        }
    }
    return u.previous*prior;
}
@fragment fn current(@builtin(position) pixel:vec4f)->@location(0) vec4f {
    let uv=pixel.xy/vec2f(textureDimensions(scene));
    let c=textureLoad(scene,vec2i(pixel.xy),0).rgb;
    return vec4f(optics(c,point_at(uv),uv),1.);
}
@fragment fn fs(@builtin(position) pixel:vec4f)->Out{
    return resolve_lens(pixel,vec3f(0.));
}
fn resolve_lens(pixel:vec4f,bounce:vec3f)->Out{
    let texel=1./vec2f(textureDimensions(scene));
    let uv=pixel.xy*texel;
    let z=textureLoad(depth,vec2i(pixel.xy),0).x;
    let world=u.inv*vec4f(uv*vec2f(2.,-2.)+vec2f(-1.,1.),z,1.);
    let old=reproject(world);
    let old_uv=old.xy/max(old.w,.0001)*vec2f(.5,-.5)+.5;
    let valid=old.w>0. && all(old_uv>=vec2f(0.)) && all(old_uv<=vec2f(1.));
    let distance_m=1./max(world.w,.00001);
    var c=sample_at(uv);
    if u.lens.x>0. && valid{
        let old_sample=textureSampleLevel(history,linear_sampler,old_uv,0.);
        let expected=old.w*distance_m;
        if abs(old_sample.a-expected)<max(.05,.025*expected){
            var sum=c;
            var squares=c*c;
            var lo=c;
            var hi=c;
            for(var i=0;i<4;i++){
                let axis=select(vec2f(0.,1.),vec2f(1.,0.),i<2);
                let neighbor=sample_at(uv+texel*axis*select(-1.,1.,i%2==0));
                lo=min(lo,neighbor);hi=max(hi,neighbor);
                sum+=neighbor;
                squares+=neighbor*neighbor;
            }
            // Lower the history weight on high contrast disocclusions and fast pans.
            // Limit outliers near narrow bright details, then clip along the
            // line from today's colour to history to preserve its hue.
            let mean=sum*.2;
            let sigma=sqrt(max(vec3f(0.),squares*.2-mean*mean));
            lo=min(c,max(lo,mean-1.35*sigma));
            hi=max(c,min(hi,mean+1.35*sigma));
            let delta=old_sample.rgb-c;
            let extent=select(c-lo,hi-c,delta>vec3f(0.));
            let scale=extent/max(abs(delta),vec3f(.00001));
            let allowed=select(scale,vec3f(1.),abs(delta)<vec3f(.00001));
            let clipped=c+delta*min(1.,min(allowed.r,min(allowed.g,allowed.b)));
            let residual=length(old_sample.rgb-clipped)/max(.1,length(c));
            let velocity=length((uv-old_uv)/texel);
            let trust=(1.-.72*smoothstep(.04,.65,residual))*(1.-.4*smoothstep(3.,22.,velocity));
            c=mix(c,clipped,u.lens.x*trust);
        }
    }
    let saved=vec4f(c,min(65000.,distance_m));
    // The bounce comes from this frame only. Never feed it back into history.
    c=optics(c+bounce,world.xyz*distance_m,uv);
    return Out(vec4f(c,1.),saved);
}
// All spatial taps read the resolved HDR scene including water and mist.
@fragment fn blur(@builtin(position) pixel:vec4f)->@location(0) vec4f{
    let texel=1./vec2f(textureDimensions(scene));
    let uv=pixel.xy*texel;
    let z=textureLoad(depth,vec2i(pixel.xy),0).x;
    let world=u.inv*vec4f(uv*vec2f(2.,-2.)+vec2f(-1.,1.),z,1.);
    let old=reproject(world);
    let old_uv=old.xy/max(old.w,.0001)*vec2f(.5,-.5)+.5;
    let valid=old.w>0. && all(old_uv>=vec2f(0.)) && all(old_uv<=vec2f(1.));
    let velocity=select(vec2f(0.),clamp(old_uv-uv,vec2f(-.06),vec2f(.06)),valid);
    let distance_m=1./max(world.w,.00001);
    var c=sample_at(uv);
    let radius=u.lens.w*min(1.,abs(1.-u.lens.z/distance_m));
    if radius>.15 || length(velocity/texel)*u.lens.y>.2{
        var total=2.;
        c*=2.;
        for(var i=0;i<12;i++){
            let f=(f32(i)+.5)/12.;
            let angle=2.399963*f32(i);
            let offset=vec2f(cos(angle),sin(angle))*sqrt(f)*radius*texel;
            let q=clamp(uv+offset+velocity*(f-.5)*u.lens.y,texel*.5,1.-texel*.5);
            let d=textureLoad(depth,vec2i(q/texel),0).x;
            if d<=z+.001 {c+=sample_at(q);total+=1.;}
        }
        c/=total;
    }
    if u.grade.z>0. {
        let delta=vec2f((uv.x-.5)*texel.y/texel.x,uv.y-u.band.x);
        let d=abs(dot(delta,vec2f(-sin(u.band.z),cos(u.band.z))));
        let edge=.5*u.band.y;
        let blur=u.band.w*smoothstep(edge,edge+.28,d);
        if blur>.1 {
            var weight=1.;
            for(var i=0;i<48;i++){
                let f=(f32(i)+.5)/48.;
                let angle=2.399963*f32(i);
                let offset=vec2f(cos(angle),sin(angle))*sqrt(f)*blur*texel;
                let w=1.-.85*f;
                c+=w*sample_at(clamp(uv+offset,.5*texel,1.-.5*texel));
                weight+=w;
            }
            c/=weight;
        }
        let gray=dot(c,vec3f(.2126,.7152,.0722));
        c=max(vec3f(0.),(mix(vec3f(gray),c,u.grade.x)-.18)*u.grade.y+.18);
    }
    return vec4f(c,1.);
}
