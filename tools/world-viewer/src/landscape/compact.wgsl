// Compact samples coverage only. Lightweight adds albedo and emission. The world pass has no shadow,
// lighting-grid, graph, volume or post-processing inputs.
struct Stamp { center:vec4f, right:vec4f, down:vec4f, tint:vec4f, orm:vec4f, glow_height:vec4f, layers:vec4f }
struct Camera {
    vp: mat4x4f, player: vec4f, eye_time: vec4f, key: vec4f,
    fill: vec4f, sun: vec4f, air: vec4f, bands: vec4f,
    cut_view: vec4f, cut_screen: vec4f, cut_win: vec4f, cut_roof: vec4f,
    cut_floor: vec4f, environment: vec4f, cutaway: vec4f,
    lamp: vec4f, intensity: vec4f, terrain: array<vec4f,6>,
    stamp_count:vec4f, stamps:array<Stamp,16>,
}
@group(0) @binding(0) var<uniform> cam: Camera;
@group(0) @binding(1) var marks: texture_2d_array<f32>;
@group(0) @binding(2) var mark_sampler: sampler;
@group(1) @binding(0) var mask: texture_2d<f32>;
@group(1) @binding(1) var repeat_sampler: sampler;
struct Material {
    surface: vec4f, flags: vec4f, glow: vec4f, layers: vec4f,
    tint: vec4f, layer: vec4f, custom: vec4f, scroll: vec4f, optics: vec4f,
    // `mottle.w` is the repeats per metre of a picture laid by world position, else 0.
    vary: vec4f, mottle: vec4f, wash: array<vec4f,5>, relief: vec4f, life: vec4f,
}
@group(1) @binding(2) var<uniform> material: Material;
@group(1) @binding(6) var glow_map: texture_2d<f32>;
@group(1) @binding(7) var overlay_map: texture_2d<f32>;
@group(1) @binding(8) var clamp_sampler: sampler;
@group(1) @binding(9) var ground_maps: texture_2d_array<f32>;
@group(1) @binding(10) var tile_sampler: sampler;
struct Vertex {
    @builtin(position) clip: vec4f,
    @location(0) p: vec3f,
    @location(1) color: vec3f,
    @location(2) normal: vec3f,
    @location(3) keep_mesh: f32,
    @location(4) uv: vec4f,
    @location(5) weights: vec3f,
    @location(6) extra: vec3f,
    @location(7) @interpolate(flat) dimmed: f32,
}
fn terrain_position(pos:vec3f,levels:vec3f)->vec3f{
    if cam.bands.w<=0. {return pos;}
    let offset=abs(pos.xz-cam.player.xy)/cam.bands.w;
    let d=max(offset.x,offset.y);
    var y=pos.y;
    if d>cam.bands.x-.85 {y=mix(y,levels.x,smoothstep(cam.bands.x-.85,cam.bands.x-.12,d));}
    if d>cam.bands.y-.85 {y=mix(y,levels.y,smoothstep(cam.bands.y-.85,cam.bands.y-.12,d));}
    if d>cam.bands.z-.85 {y=mix(y,levels.z,smoothstep(cam.bands.z-.85,cam.bands.z-.12,d));}
    return vec3f(pos.x,y,pos.z);
}
fn machine_seconds()->f32 {return cam.intensity.w;}
fn model_point(p:vec3f,at:vec3f,size:vec3f,turn:vec3f,third:vec3f)->vec3f {
    if any(third!=vec3f(0.)) { return at+size*p.x+turn*p.y+third*p.z; }
    let c=cos(turn.x);let s=sin(turn.x);
    let even=at+vec3f(p.x*c-p.z*s,p.y,p.z*c+p.x*s)*size.x;
    let q=p*size;
    let stretched=at+vec3f(q.x*c-q.z*s,q.y,q.z*c+q.x*s);
    return select(stretched,even,size.x==size.y&&size.y==size.z);
}
fn bayer4(px:vec2u)->f32 {
    let x=px.x&3u;
    let y=px.y&3u;
    let z=x^y;
    let k=((z&1u)<<3u)|((y&1u)<<2u)|(z&2u)|((y&2u)>>1u);
    return (f32(k)+0.5)*(1./16.);
}
fn building_cuts(clip:vec2f,p:vec3f){
    let depth=dot(p-cam.eye_time.xyz,cam.cut_view.xyz);
    var strength=0.;
    var px=vec2f(0.);
    var have_px=false;
    if cam.cut_win.w>0.&&depth<cam.cut_win.z&&p.y>cam.cut_floor.x {
        px=floor(clip)+0.5;
        have_px=true;
        let sd=(px-cam.cut_screen.xy)*cam.cut_screen.zw;
        let d2=dot(sd,sd);
        if d2<cam.cut_win.x*cam.cut_win.x {
            var fade=1.;
            let inner=cam.cut_win.x-cam.cut_win.y;
            if d2>inner*inner {fade=(cam.cut_win.x-sqrt(d2))/cam.cut_win.y;}
            strength=fade*cam.cut_win.w;
        }
    }
    if cam.cut_roof.w>0.&&p.y>cam.cut_roof.z&&depth<cam.cut_view.w {
        let rd=p.xz-cam.player.xy;
        let r2=dot(rd,rd);
        if r2<cam.cut_roof.x*cam.cut_roof.x {
            var fade=1.;
            let inner=cam.cut_roof.x-cam.cut_roof.y;
            if r2>inner*inner {fade=(cam.cut_roof.x-sqrt(r2))/cam.cut_roof.y;}
            strength=max(strength,fade*cam.cut_roof.w);
        }
    }
    if strength>0. {
        if !have_px {px=floor(clip)+0.5;}
        if bayer4(vec2u(px))<strength {discard;}
    }
}
fn detail_mask(clip:vec2f,level:f32){
    if level<0. {
        let far=level< -2.;
        let t=select(-1.,-3.,far)-level;
        if (bayer4(vec2u(clip))<t)!=far {discard;}
    }
}
// Project the character's upright centre segment onto the plane normal
// to this pixel's ray. Every wall layer on the ray gets the same soft rim.
fn character_cut(p:vec3f)->f32 {
    let eye=cam.eye_time.xyz;
    let body=cam.cutaway.xyz-eye;
    let len=length(body);
    let delta=p-eye;
    let along=dot(delta,body)/len;
    if along<=0.2 || along>=len-0.4 {return 0.;}

    let ray=normalize(delta);
    let centre=body-ray*dot(body,ray);
    let up=vec3f(0.,1.,0.)-ray*ray.y;
    // Looking straight down, the segment projects to a point.
    let h=clamp(-dot(centre,up)/max(dot(up,up),1e-8),-0.55,0.55);
    let radius=cam.cutaway.w;
    let rim=1.-smoothstep(radius-0.12,radius,length(centre+up*h));
    let ends=smoothstep(0.2,0.4,along)*smoothstep(0.4,0.55,len-along);
    return rim*ends*smoothstep(1.5,2.,len);
}
fn cutout(v:Vertex){
    // From a quarter up nothing is cut out of it; from a half up it takes no marks either.
    if v.keep_mesh>0.25 {return;}
    detail_mask(v.clip.xy,v.keep_mesh);
    if cam.environment.y>0. {
        let strength=cam.environment.y*character_cut(v.p);
        if bayer4(vec2u(v.clip.xy))<strength {discard;}
    }
    if cam.cut_win.w+cam.cut_roof.w>0. {building_cuts(v.clip.xy,v.p);}
}
fn model_normal(n:vec3f,size:vec3f,turn:vec3f,third:vec3f)->vec3f {
    if any(third!=vec3f(0.)) { return cross(turn,third)*n.x+cross(third,size)*n.y+cross(size,turn)*n.z; }
    let c=cos(turn.x);let s=sin(turn.x);
    let q=n*size.yzx*size.zxy;
    return vec3f(q.x*c-q.z*s,q.y,q.z*c+q.x*s);
}
struct Model {
    @location(0) p: vec3f, @location(1) color: vec3f, @location(2) at: vec3f,
    @location(3) size: vec3f, @location(4) turn: vec3f, @location(6) third: vec3f,
    @location(8) keep: f32, @location(10) tint: vec3f, @location(13) own: vec2f,
}
fn model(m:Model,n:vec3f,uv:vec4f)->Vertex {
    var q:MachineVertex;
    if m.turn.z!=0. && all(m.third==vec3f(0.)) {q=machine_vertex(u32(m.turn.z),m.p,n);}
    else {q=MachineVertex(model_point(m.p,m.at,m.size,m.turn,m.third),model_normal(n,m.size,m.turn,m.third));}
    return Vertex(cam.vp*vec4f(q.p,1.),q.p,m.color*m.tint,q.n,m.keep,uv,vec3f(0.),vec3f(0.),machine_light(m.own,m.turn,m.third).y);
}
@vertex fn plain(m:Model)->Vertex { return model(m,vec3f(0.),vec4f(0.)); }
@vertex fn smooth_model(m:Model,@location(7) n:vec3f)->Vertex { return model(m,n,vec4f(0.)); }
@vertex fn painted(m:Model,@location(5) uv:vec4f)->Vertex { return model(m,vec3f(0.),uv); }
@vertex fn rounded(m:Model,@location(5) uv:vec4f,@location(7) n:vec3f)->Vertex { return model(m,n,uv); }
@vertex fn ground(@location(0) pos:vec3f,@location(1) rgb:vec3f,@location(2) layer:vec3f)->Vertex {
    let p=terrain_position(pos,rgb);
    var tint=select(rgb,vec3f(1.),cam.bands.w>0.);
    var normal=vec3f(0.);
    if cam.bands.w==0. && cam.bands.x<0. && layer.x>=0. {
        tint=unpack4x8unorm(u32(rgb.y)).rgb;
        normal=normalize(vec3f(rgb.x,1.,rgb.z));
    }
    let tile=cam.terrain[u32(clamp(round(layer.x),0.,5.))].rgb;
    let base=select(tile,vec3f(1.),cam.environment.z>.5 || layer.x<0.);
    let wet=select(0.,1.,layer.x<= -2.);
    let a=max(vec3f(0.),1.-abs(layer.x-vec3f(0.,1.,2.)));
    let b=max(vec3f(0.),1.-abs(layer.x-vec3f(3.,4.,5.)));
    return Vertex(cam.vp*vec4f(p,1.),p,tint*base,normal,1.,vec4f(wet,max(0.,-2.-layer.x),layer.yz),a,b,0.);
}
fn stroke(x:f32,w:f32)->f32 { return 1.-smoothstep(.3*w,w,abs(x)); }
fn sign_mask(q:vec2f,kind:u32)->f32 {
    let r=length(q);
    let ring=stroke(r-.84,.085);
    switch kind {
        case 1u,2u: {return max(stroke(r,.21),stroke(sin(atan2(q.y,q.x)*4.)*r,.052)*(1.-r));}
        case 3u: {return stroke(abs(q.x)-.28,.17)*stroke(q.y,.8);}
        case 4u: {return max(ring,stroke(r-.69,.025));}
        case 5u: {return max(ring,stroke(r-.65,.15)*stroke(sin(atan2(q.y,q.x)*12.),.7));}
        case 6u: {return max(stroke(r-.47,.23),stroke(r-.79,.035));}
        case 7u: {return max(stroke(q.x,.095)*stroke(q.y,.88),stroke(abs(q.x)-q.y-.66,.11)*step(q.y,-.12));}
        case 8u: {return (1.-r)*(.68+.3*sin(q.x*37.)*cos(q.y*29.));}
        case 9u: {return max(ring,stroke(r-.5,.07));}
        default: {return 1.-smoothstep(.25,.95,r);}
    }
}
// Resolve back to front on the visible receiver. No depth copy or overlay pass.
fn project_marks(p:vec3f,normal:vec3f,dx:vec3f,dy:vec3f,base:vec3f)->vec3f {
    var rgb=base;
    for(var i=i32(cam.stamp_count.x)-1;i>=0;i--){
        let s=cam.stamps[i];
        let rel=p-s.center.xyz;
        if dot(rel,rel)>2.*s.center.w*s.center.w+s.right.w*s.right.w {continue;}
        let axis=cross(s.down.xyz,s.right.xyz);
        let h=abs(dot(axis,rel))/s.right.w;
        if h>=1. || abs(dot(axis,normal))<.38 {continue;}
        let q=vec2f(dot(rel,s.right.xyz),dot(rel,s.down.xyz))/s.center.w;
        let opacity=s.tint.w*(1.-smoothstep(.75,1.,h));
        if s.down.w>=16. {
            if max(abs(q.x),abs(q.y))>=1. {continue;}
            let scale=.5/s.center.w;
            let ux=vec2f(dot(dx,s.right.xyz),dot(dx,s.down.xyz))*scale;
            let uy=vec2f(dot(dy,s.right.xyz),dot(dy,s.down.xyz))*scale;
            let paint=textureSampleGrad(marks,mark_sampler,q*.5+.5,i32(s.down.w)-16,ux,uy);
            rgb=rgb*(1.-paint.a*opacity)+(paint.rgb*s.tint.rgb+paint.a*s.glow_height.rgb)*opacity;
        } else if dot(q,q)<1. {
            let a=opacity*sign_mask(q,u32(s.down.w));
            rgb=rgb*(1.-a)+a*(min(vec3f(1.),s.tint.rgb)*rgb+max(vec3f(0.),s.tint.rgb-1.)+s.glow_height.rgb);
        }
    }
    return rgb;
}
// Compress the peak in linear light, scaling the channels together. Unit
// slope at the knee, with headroom for sRGB quantization and presentation.
fn shoulder(c:vec3f)->vec3f {
    let peak=max(max(c.r,c.g),c.b);
    if peak<=.56 {return c;}
    let x=peak-.56;
    return c*((.56+.405*x/(x+.405))/peak);
}
// Batch::heat stores an explicit emission in the negative range of the dimming slot.
fn heated(slot:f32,original:vec3f)->vec3f {
    if slot>=0. {return original;}
    let rgb=unpack4x8unorm(u32(-1.-slot)).rgb;
    return 4.*rgb*rgb;
}
fn shade(v:Vertex,albedo:vec3f,glow:vec3f,unlit:bool)->vec4f {
    let dx=dpdx(v.p);let dy=dpdy(v.p);let face=cross(dy,dx);
    var n=normalize(select(face,v.normal,dot(v.normal,v.normal)>1e-10));
    n=select(-n,n,dot(n,cam.eye_time.xyz-v.p)>=0.);
    let delta=cam.lamp.xyz-v.p;
    let falloff=max(0.,1.-length(delta)/max(.001,cam.lamp.w));
    let local=cam.intensity.rgb*falloff*falloff;
    let rgb=albedo*select(cam.fill.rgb+cam.sun.rgb*max(0.,dot(n,cam.key.xyz))+local,vec3f(1.),unlit)+heated(v.dimmed,glow);
    let d=distance(cam.eye_time.xyz,v.p);
    let haze=clamp((d-cam.air.w)*cam.fill.w,0.,1.)*cam.sun.w;
    return vec4f(mix(project_marks(v.p,n,dx,dy,shoulder(rgb)),cam.air.rgb,haze),1.);
}
fn light(v:Vertex,albedo:vec3f)->vec4f {
    return shade(v,albedo,vec3f(0.),false);
}
fn ground_color(v:Vertex,paint:vec3f)->vec4f {
    let water=mix(vec3f(.12,.43,.48),vec3f(.025,.11,.19),clamp(v.uv.y*.4,0.,1.));
    return light(v,mix(paint,water,smoothstep(.3,.65,v.uv.x)));
}
@fragment fn land(v:Vertex)->@location(0) vec4f {
    return ground_color(v,v.color);
}
@fragment fn textured_ground(v:Vertex)->@location(0) vec4f {
    let uv=v.uv.zw*.5;
    let dx=dpdx(uv);
    let dy=dpdy(uv);
    var tint=vec3f(0.);
    var total=0.;
    // Interpolate cover weights, never indices across biome or shore boundaries.
    for(var i=0u;i<6u;i++) {
        let weight=select(v.weights[i%3u],v.extra[i%3u],i>=3u);
        if weight>.001 {
            let c=textureSampleGrad(ground_maps,tile_sampler,uv,i32(i),dx,dy).rgb;
            tint+=weight*cam.terrain[i].rgb*c;
            total+=weight;
        }
    }
    return ground_color(v,v.color*select(vec3f(1.),tint/max(.001,total),total>.001));
}
// A picture laid by world position from three sides, blended by the way the face
// turns. Such a surface has no picture coordinates of its own.
fn world_picture(p:vec3f,k:f32)->vec4f {
    let dx=dpdx(p)*k;let dy=dpdy(p)*k;
    var w=pow(abs(normalize(cross(dy,dx))),vec3f(4.));
    w/=max(w.x+w.y+w.z,1e-6);
    let q=p*k;
    return textureSampleGrad(mask,repeat_sampler,q.zy,dx.zy,dy.zy)*w.x
        +textureSampleGrad(mask,repeat_sampler,q.xz,dx.xz,dy.xz)*w.y
        +textureSampleGrad(mask,repeat_sampler,q.xy,dx.xy,dy.xy)*w.z;
}
@fragment fn textured(v:Vertex)->@location(0) vec4f {
    let uv=v.uv.xy+material.scroll.xy+fract(material.life.xy*cam.eye_time.w);
    var tex:vec4f;
    if material.mottle.w>0. {tex=world_picture(v.p,material.mottle.w);}
    else {tex=textureSample(mask,repeat_sampler,uv);}
    var c=v.color*tex.rgb;
    if material.layers.x>.5 {
        c=min(vec3f(1.),c*2.*textureSample(overlay_map,clamp_sampler,v.uv.zw).rgb);
    }
    c=mix(c*material.tint.rgb,material.layer.rgb,material.layer.w);
    var glow=c*material.tint.w;
    if any(material.glow.rgb>vec3f(0.)) {
        var share=1.;
        if material.life.z==1. {share=1.-v.dimmed;}
        if material.life.z==2. {share=1.-cam.key.w;}
        glow+=material.glow.rgb*share*textureSample(glow_map,repeat_sampler,uv).rgb;
    }
    let lit=shade(v,c,glow,material.flags.w>.5);
    if tex.a<material.surface.x {discard;}
    cutout(v);
    return lit;
}
@fragment fn solid(v:Vertex)->@location(0) vec4f {
    let c=light(v,v.color);
    cutout(v);
    return c;
}
@fragment fn coverage(v:Vertex)->@location(0) vec4f {
    let c=light(v,v.color);
    let alpha=textureSample(mask,repeat_sampler,v.uv.xy).a;
    if alpha<material.surface.x {discard;}
    cutout(v);
    return c;
}
struct Cue { @builtin(position) clip:vec4f, @location(0) uv:vec2f, @location(1) rgba:vec4f, @location(2) mode:f32 }
@vertex fn cue(@location(0) p:vec3f,@location(1) uv:vec2f,@location(2) color:vec4f,@location(3) mode:f32)->Cue {
    return Cue(cam.vp*vec4f(p,1.),uv,color,mode);
}
@fragment fn hint(v:Cue)->@location(0) vec4f {
    let r=length(v.uv*2.-1.);
    let a=select(1.-smoothstep(.35,1.,r),1.-smoothstep(.035,.13,abs(r-.85)),v.mode==6.||v.mode==7.);
    return vec4f(v.rgba.rgb,v.rgba.a*select(a,1.,v.mode<0.));
}
