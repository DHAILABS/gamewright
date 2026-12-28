// Instanced world packet. Each orientation is (cos yaw, sin yaw).
struct Placement {
    @location(7) pos:vec4f, @location(8) old:vec4f, @location(9) angles:vec4f, @location(10) rig:vec4u
}
struct JointPair { current:mat4x4f, previous:mat4x4f }
@group(0) @binding(25) var<storage,read> palettes:array<JointPair>;
fn joint(rig:vec4u,index:u32,old:bool)->mat4x4f {
    let i=rig.x+min(index,rig.y-1u);
    if old { return palettes[i].previous; }
    return palettes[i].current;
}
fn posed(v:Point,rig:vec4u,old:bool)->mat4x4f {
    if rig.y==0u{return skin(v,old);}
    let w=v.weights;
    let a=joint(rig,v.bones.x,old);
    if w.x==1.{return a;}
    return a*w.x+joint(rig,v.bones.y,old)*w.y+joint(rig,v.bones.z,old)*w.z+joint(rig,v.bones.w,old)*w.w;
}
struct Block { center:vec4f,halfsize:vec4f }
struct Source { origin:vec4f, delta:vec4f, tint:vec4f }
struct Stage {
    counts:vec4f, boxes:array<Block,32>, lamps:array<vec4f,16>,
    sources:array<Source,16>, wakes:array<vec4f,16>, captures:array<vec4f,520>, drift:vec4f, waves:array<vec4f,16>, panels:array<vec4f,16>
}
@group(0) @binding(24) var<uniform> stage:Stage;
fn rotate_y(p:vec3f,r:vec2f)->vec3f {
    return vec3f(dot(p.xz,vec2f(r.x,-r.y)),p.y,dot(p.xz,r.yx));
}
fn blockers()->u32{return select((1u<<u32(stage.counts.x))-1u,0xffffffffu,stage.counts.x>=32.);}
fn open_path(a:vec3f,b:vec3f)->f32 {return test_ray(a,b,blockers());}
fn test_ray(a:vec3f,b:vec3f,mask:u32)->f32 {
    var remaining=mask;
    while remaining!=0u {
        let i=countTrailingZeros(remaining);
        remaining&=remaining-1u;
        let box=stage.boxes[i];
        let rotation=vec2f(box.center.w,-box.halfsize.w);
        let p=rotate_y(a-box.center.xyz,rotation);
        let d=rotate_y(b-a,rotation);
        let inv=1./select(d,vec3f(1.e-7),abs(d)<vec3f(1.e-7));
        let t0=(-box.halfsize.xyz-p)*inv;
        let t1=(box.halfsize.xyz-p)*inv;
        let lo=min(t0,t1);let hi=max(t0,t1);
        if max(.001,max(lo.x,max(lo.y,lo.z)))<min(.999,min(hi.x,min(hi.y,hi.z))){return 0.;}
    }
    return 1.;
}
fn local_visibility(p:vec3f,n:vec3f,i:u32)->f32{
    let l=frame.lamps[i];
    let delta=l.at.xyz-p;
    let spec=stage.lamps[i];
    if spec.x<=0.{return 1.;}
    var falloff=1.-smoothstep(spec.x*.69,spec.x,length(delta));
    let panel=stage.panels[i];
    if panel.w!=0.{
        let nl=dot(-unit_or(delta,n),panel.xyz);
        falloff*=select(max(0.,nl),abs(nl),panel.w<0.);
    }
    if falloff<=0. || spec.y==0.{return falloff;}
    var mask=blockers();
    if spec.z>0. {mask=(u32(spec.z)-1u)|(u32(spec.w)<<16u);}
    if mask==0u{return falloff;}
    let origin=p+n*.005;
    let offset=unit_or(cross(delta,vec3f(0.,1.,0.)),vec3f(1.,0.,0.))*l.at.w*.48;
    if economy{return falloff*test_ray(origin,l.at.xyz,mask);}
    return falloff*(.5*test_ray(origin,l.at.xyz,mask)+.25*(test_ray(origin,l.at.xyz+offset,mask)+test_ray(origin,l.at.xyz-offset,mask)));
}
fn ocean_override()->bool{return stage.drift.w>0.;}
fn wave_impulse(p:vec2f,t:f32)->vec3f{
    var wave=vec3f(0.);
    for(var i=0u;i<u32(stage.drift.z);i++){
        let w=stage.waves[i];
        let theta=dot(w.xy,p-stage.drift.xy*t)-sqrt(9.81*length(w.xy))*t+w.w;
        wave+=w.z*vec3f(sin(theta),w.xy*cos(theta));
    }
    for(var i=0u;i<u32(stage.counts.z);i++){
        let w=stage.wakes[i];
        let dt=t-w.z;
        if dt<0. || dt>6.{continue;}
        let d=p-w.xy;
        let r=length(d);
        let u=r-dt*2.4;
        let f=w.w*exp(-u*u*3.-dt*1.25);
        wave+=f*vec3f(sin(12.*u),d/max(r,.001)*(12.*cos(12.*u)-6.*u*sin(12.*u)));
    }
    return wave;
}
fn world_position(v:Point,rig:vec4u,pos:vec4f,r:vec2f,old:bool)->vec3f{
    var p=v.p;
    if rig.z>0u && v.instance.w>=1. && v.instance.w<=f32(rig.z*4u) {
        let i=u32(v.instance.w)-1u;
        let key=rig.x+rig.y+i/4u;
        if old {p+=palettes[key].previous[i%4u].xyz;}
        else {p+=palettes[key].current[i%4u].xyz;}
    }
    let a=(posed(v,rig,old)*vec4f(p,1.)).xyz;
    var q=v;
    q.p=pos.xyz+pos.w*rotate_y(a,r);
    return deform(q,select(frame.now.eye.w,frame.last.eye.w,old),select(frame.actor.xyz,frame.previous_actor.xyz,old));
}
fn placed(v:Point,x:Placement)->Vertex{
    let p=world_position(v,x.rig,x.pos,x.angles.xy,false);
    let n=rotate_y((posed(v,x.rig,false)*vec4f(v.n,0.)).xyz,x.angles.xy);
    return Vertex(frame.now.vp*vec4f(p,1.),p,n,v.uv,v.tint,v.instance,vec4f(0.));
}
@vertex fn world_scene_vs(v:Point,x:Placement)->Vertex{
    var o=placed(v,x);
    if frame.counts.y==8. {o.instance.y=select(0.,f32(x.rig.x+1u),x.rig.y!=0u);}
    o.prior=frame.last.vp*vec4f(world_position(v,x.rig,x.old,x.angles.zw,true),1.);
    return o;
}
@vertex fn world_mirror_vs(v:Point,x:Placement)->Vertex{
    var o=placed(v,x);
    o.clip=frame.now.vp*vec4f(o.p.x,2.*frame.wind.z-o.p.y,o.p.z,1.);
    return o;
}
@vertex fn world_shadow_vs(v:Point,x:Placement)->Vertex{
    var o=placed(v,x);
    o.clip=frame.sun*vec4f(o.p,1.);
    return o;
}
fn deform(v:Point,t:f32,actor:vec3f)->vec3f{return stock_deform(v,t,actor);}
fn illuminate(v:Vertex)->vec4f{return stock_illuminate(v);}
fn emit(id:u32,corner:vec2f)->Sprite{
    let count=u32(stage.counts.y);
    if count==0u{return Sprite(vec4f(-2.,0.,0.,1.),corner,vec4f(0.),vec4f(0.));}
    let s=stage.sources[id%count];
    let seed=f32(id/count)+s.delta.w;
    let h=fract(s.origin.w+cell_seed(seed+.7));
    let vel=vec3f(cell_seed(seed+.1)-.5,cell_seed(seed+.5),cell_seed(seed+.3)-.5);
    let p=s.origin.xyz+s.delta.xyz*h+h*(vel*stage.sources[id%count].tint.w-vec3f(0.,h*.42,0.));
    let q=p+(frame.right.xyz*corner.x+frame.up.xyz*corner.y)*(.012+.037*h);
    return Sprite(frame.now.vp*vec4f(q,1.),corner,vec4f(s.tint.rgb,sin(3.14159*h)),vec4f(0.,0.,0.,.06));
}
fn opacity(s:Sprite)->f32{let f=saturate(1.-dot(s.uv,s.uv));return f*f;}
fn grade(uv:vec2f,c:vec3f,halo:vec3f)->vec3f{
    let lens=uv-.5;
    return tonemap((c+frame.camera.z*halo)*exp2(frame.camera.x)*(1.-frame.camera.w*smoothstep(.05,.5,dot(lens,lens))));
}

fn room_reflection(p:vec3f,d:vec3f,rough:f32,base:vec3f)->vec3f{
    if rough>.88{return base;}
    var sum=vec3f(0.);var weight=0.;
    for(var i=0u;i<u32(stage.counts.w);i++){
        let ext=stage.captures[65u*i];
        if ext.w==0.{continue;}
        let origin=frame.probes[i].center.xyz;
        let local=p-origin;
        let edge=abs(local)/ext.xyz;
        if any(edge>=vec3f(1.))||open_path(p,origin)==0.{continue;}
        let r=select(d,vec3f(.00001),abs(d)<vec3f(.00001));
        let t=(sign(r)*ext.xyz-local)/r;
        let v=local+d*min(t.x,min(t.y,t.z));
        var oct=v.xy/max(.0001,dot(abs(v),vec3f(1.)));
        if v.z<0.{oct=(1.-abs(oct.yx))*select(vec2f(-1.),vec2f(1.),oct>=vec2f(0.));}
        let uv=clamp((oct+1.)*4.-.5,vec2f(0.),vec2f(6.999));
        let ix=1u+65u*i+u32(uv.y)*8u+u32(uv.x);
        let low=mix(stage.captures[ix],stage.captures[ix+1u],fract(uv.x));
        let high=mix(stage.captures[ix+8u],stage.captures[ix+9u],fract(uv.x));
        let w=1.-smoothstep(.72,1.,max(edge.x,max(edge.y,edge.z)));
        sum+=mix(low,high,fract(uv.y)).xyz*w;
        weight+=w;
    }
    return mix(base,sum/max(.00001,weight),saturate(weight)*(1.-smoothstep(.1,.88,rough)));
}
