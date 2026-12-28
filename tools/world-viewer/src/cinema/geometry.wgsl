// Coordinates are metres, +Y up. Previous transforms are the last presented pose.
struct Pose { vp:mat4x4f, eye:vec4f, joints:array<mat4x4f,96> }
struct Light { at:vec4f, energy:vec4f }
struct AmbientProbe { center:vec4f, faces:array<vec4f,6> }
struct Frame {
    now:Pose, last:Pose, sun:mat4x4f, right:vec4f, up:vec4f,
    // frame time, history validity, surface water, snow
    state:vec4f, events:vec4f, actor:vec4f,
    // Focus distance, lens aperture, inverse horizontal and vertical focal lengths.
    lens:vec4f, previous_actor:vec4f,
    lamps:array<Light,16>, tracks:array<vec4f,16>,
    direction:vec4f, sunlight:vec4f, sky_light:vec4f, wind:vec4f, extinction:vec4f,
    camera:vec4f, counts:vec4f, probes:array<AmbientProbe,8>
}
@group(0) @binding(0) var<uniform> frame:Frame;
@group(0) @binding(23) var shadow_sampler:sampler_comparison;
@group(0) @binding(10) var shadow_map:texture_depth_2d;
@group(0) @binding(11) var reflection_map:texture_2d<f32>;
@group(0) @binding(12) var scene_map:texture_2d<f32>;
@group(0) @binding(13) var motion_map:texture_2d<f32>;
@group(0) @binding(14) var previous_map:texture_2d<f32>;
@group(0) @binding(15) var resolved_map:texture_2d<f32>;
@group(0) @binding(16) var bloom_map:texture_2d<f32>;
struct Point {
    @location(0) p:vec3f, @location(1) n:vec3f, @location(2) uv:vec2f,
    @location(3) tint:vec3f, @location(4) instance:vec4f, @location(5) bones:vec4u, @location(6) weights:vec4f
}
struct Vertex {
    @builtin(position) clip:vec4f, @location(0) p:vec3f, @location(1) n:vec3f,
    @location(2) uv:vec2f, @location(3) tint:vec3f, @location(4) @interpolate(flat) instance:vec4f,
    @location(5) prior:vec4f
}
struct Lit { @location(0) hdr:vec4f, @location(1) motion:vec4f }
struct Screen { @builtin(position) clip:vec4f, @location(0) uv:vec2f }
fn project(clip:vec4f)->vec2f { return .5+vec2f(.5,-.5)*clip.xy/max(.0001,clip.w); }
fn place(v:Point)->Vertex {

    let bone=skin(v,false);
    let p=bone*vec4f(deform(v,frame.now.eye.w,frame.actor.xyz),1.);
    return Vertex(frame.now.vp*p,p.xyz,(bone*vec4f(v.n,0.)).xyz,v.uv,v.tint,v.instance,vec4f(0.));
}
@vertex fn scene_vs(v:Point)->Vertex {
    var o=place(v);
    if frame.counts.y==8. {o.instance.y=0.;}
    o.prior=frame.last.vp*skin(v,true)*vec4f(deform(v,frame.last.eye.w,frame.previous_actor.xyz),1.);
    return o;
}
@vertex fn mirror_vs(v:Point)->Vertex{
    var o=place(v);
    o.clip=frame.now.vp*vec4f(o.p.x,2.*frame.wind.z-o.p.y,o.p.z,1.);
    return o;
}
@vertex fn shadow_vs(v:Point)->Vertex{
    var o=place(v);
    o.clip=frame.sun*vec4f(o.p,1.);
    return o;
}
@fragment fn cutout(v:Vertex){ if !covered(v){discard;} }
@fragment fn mirror_fs(v:Vertex)->@location(0) vec4f {
    if v.p.y<=frame.wind.z+.006 || !covered(v){discard;}
    return vec4f(reflected(v),1.);
}
@fragment fn scene_fs(v:Vertex)->Lit{
    let clip=frame.now.vp*vec4f(v.p,1.);
    if frame.counts.y==8. {
        // Six bits per component survive the half-float and sRGB targets.
        let k=u32(v.instance.y);
        let rgb=vec3f(f32(k&63u),f32((k>>6u)&63u),f32(k>>12u))/63.;
        return Lit(vec4f(rgb,1.),vec4f(0.));
    }
    let result=illuminate(v);
    return Lit(result,vec4f(project(clip)-project(v.prior),clip.w,v.prior.w));
}
@vertex fn screen(@builtin(vertex_index) id:u32)->Screen{
    let uv=vec2f(f32((id<<1u)&2u),f32(id&2u));
    return Screen(vec4f(uv*vec2f(2.,-2.)+vec2f(-1.,1.),1.,1.),uv);
}
@fragment fn sky(v:Screen)->Lit{
    if frame.counts.y==8. {return Lit(vec4f(0.),vec4f(0.));}
    return Lit(vec4f(horizon(v.uv),1.),vec4f(0.,0.,200.,200.));
}
struct Sprite {
    @builtin(position) clip:vec4f, @location(0) uv:vec2f, @location(1) tint:vec4f,
    @location(2) extra:vec4f
}
@vertex fn particles(@builtin(vertex_index) id:u32)->Sprite{
    let corner=array<vec2f,6>(vec2f(-1,-1),vec2f(1,-1),vec2f(1,1),vec2f(-1,-1),vec2f(1,1),vec2f(-1,1))[id%6u];
    return emit(id/6u,corner);
}
@fragment fn weather(s:Sprite)->@location(0) vec4f{
    if frame.counts.y==8. { discard; }
    let distance=textureLoad(motion_map,vec2i(s.clip.xy),0).z-1./s.clip.w;
    let alpha=opacity(s)*saturate(distance/max(.002,s.extra.w))*s.tint.a;
    return vec4f(s.tint.rgb,1.)*alpha;
}
fn skin(v:Point,prior:bool)->mat4x4f{
    let b=v.bones;let w=v.weights;
    if prior{
        if w.x==1.{return frame.last.joints[b.x];}
        return frame.last.joints[b.x]*w.x+frame.last.joints[b.y]*w.y+frame.last.joints[b.z]*w.z+frame.last.joints[b.w]*w.w;
    }
    if w.x==1.{return frame.now.joints[b.x];}
    return frame.now.joints[b.x]*w.x+frame.now.joints[b.y]*w.y+frame.now.joints[b.z]*w.z+frame.now.joints[b.w]*w.w;
}
