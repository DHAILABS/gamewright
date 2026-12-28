struct SheetCamera {
    vp: mat4x4f,
    eye: vec4f, // XYZ and draw distance
    projection: vec4f, // Z and W coefficients of the projection
    fog: vec4f, // factor on the colour of the mist
    shaft: vec4f, // factor on the light of the shafts
}
@group(0) @binding(22) var<uniform> sheet: SheetCamera;
@group(0) @binding(23) var scene: texture_depth_2d;

struct Layer {
    @location(0) start: vec4f,
    @location(1) end: vec4f,
    @location(2) tint: vec4f,
    @location(3) span: vec4f,
}
struct SheetVertex {
    @builtin(position) clip: vec4f,
    @location(0) point: vec3f,
    @location(1) shape: vec4f,
    @location(2) @interpolate(flat) tint: vec4f,
    @location(3) @interpolate(flat) axis: vec4f,
    @location(4) along: f32,
}
fn depth(z: f32) -> f32 {
    let p=sheet.projection;
    return (p.y-z*p.w)/(p.x-z*p.z);
}
fn fade(v: SheetVertex, softness: f32) -> f32 {
    let background=textureLoad(scene,vec2i(v.clip.xy),0);
    let gap=depth(background)-depth(v.clip.z);
    let range=distance(sheet.eye.xyz,v.point);
    return smoothstep(0.,softness,gap)*smoothstep(1.,8.,range)
        *(1.-smoothstep(sheet.eye.w*.70,sheet.eye.w,range));
}

// World-anchored value noise. No time input or moving screen pattern.
fn grain(p:vec2f)->f32 {
    let a=fract(vec3f(p.xyx)*vec3f(.1031,.1030,.0973));
    let b=a+dot(a,a.yzx+33.33);
    return fract((b.x+b.y)*b.z);
}
fn veil(p:vec2f)->f32 {
    let cell=floor(p);
    let f=fract(p);
    let u=f*f*(3.-2.*f);
    return mix(mix(grain(cell),grain(cell+vec2f(1.,0.)),u.x),
               mix(grain(cell+vec2f(0.,1.)),grain(cell+1.),u.x),u.y);
}

// Tangent of an elliptical cross-section. A low eye sees the thickness,
// a high eye sees the width, with no stack of intersecting planes.
@vertex fn vs_mist(m: Layer, @builtin(vertex_index) id: u32) -> SheetVertex {
    // Overlap adjacent segments through a small feathered join.
    let along=select(f32(id>>1u),mix(-.16,1.16,f32(id>>1u)),soft_air);
    let side=f32(id&1u)*2.-1.;
    let axis=normalize(m.end.xyz-m.start.xyz);
    let lateral=vec3f(-axis.z,0.,axis.x);
    let to_eye=sheet.eye.xyz-m.start.xyz;
    let half_size=.5*vec2f(m.start.w,m.end.w);
    let tangent=vec2f(-to_eye.y,dot(to_eye,lateral))*half_size;
    let delta=half_size*tangent/max(length(tangent),.00001);
    let across=lateral*delta.x+vec3f(0.,delta.y,0.);
    let normal=cross(axis,across)/max(length(across),.00001);
    let p=mix(m.start.xyz,m.end.xyz,along)+side*across;
    let span=vec4f(mix(m.span.x,m.span.y,along),side,m.span.zw);
    return SheetVertex(sheet.vp*vec4f(p,1.),p,span,m.tint,vec4f(normal,m.start.w),along);
}
// Depth in the private attachment measures coverage, never world Z.
// Select the strongest segment at crossings and shade it exactly once.
fn coverage(v:SheetVertex)->f32 {
    let s=v.shape;
    let view=normalize(sheet.eye.xyz-v.point);
    let facing=abs(dot(view,v.axis.xyz));
    let uv=v.point.xz*.14+vec2f(.19,-.31)*v.point.y;
    let wisp=.68*veil(uv)+.32*veil(uv*2.7+13.);
    let shift=.38*(wisp-.5)*(1.-abs(s.y));
    let falloff=1.-smoothstep(0.,.94,abs(s.y+shift));
    let tips=smoothstep(0.,s.w,min(s.x,s.z-s.x));
    let join=smoothstep(-.16,0.,min(v.along,1.-v.along));
    let body=falloff*falloff*tips*join*smoothstep(.10,.55,facing);
    let soft=fade(v,max(8.,v.axis.w*.8));
    let footprint=1.-smoothstep(.3,1.,fwidth(s.y));
    return min(.18,v.tint.w*.5)*body*(.25+.75*wisp)*soft*footprint;
}
@fragment fn fs_coverage(v:SheetVertex)->@builtin(frag_depth) f32 {
    return coverage(v);
}
struct MistSample {
    @builtin(frag_depth) opacity:f32,
    @location(0) scatter:vec4f,
}
@fragment fn fs_lit_mist(v:SheetVertex)->MistSample {
    let alpha=coverage(v);
    if alpha<=0. {discard;}
    let delta=v.point-sheet.eye.xyz;
    let air=zone_air(delta,false);
    // Add only scattered light. In shadow use the actual integrated air
    // at this depth. In sun add the local source through that same air.
    let grid=cam.sun_far[0][0];
    let sun=air_sun(v.point.xz-grid.xy,grid.zw);
    let light=air_phase(delta,length(delta))*sun;
    let extra=air.rgb+air.a*v.tint.rgb*sheet.fog.rgb*light;
    return MistSample(alpha,vec4f(extra*alpha,0.));
}
@fragment fn fs_mist(v: SheetVertex) -> @location(0) vec4f {
    let s=v.shape;
    let edge=.085*sin(.092*s.x+v.point.z*.033)+.06*sin(.22*s.x);
    let thickness=1.-smoothstep(.18,.96,abs(s.y+edge));
    let ends=smoothstep(0.,s.w,min(s.x,s.z-s.x));
    let alpha=min(1.,v.tint.w*thickness*ends*fade(v,5.));
    // Fully occluded sheets and transparent margins spend no stencil layer.
    if alpha<.002 { discard; }
    return vec4f(v.tint.rgb*sheet.fog.rgb,alpha);
}

// A single front shell, sixteen sides and no caps. Soften the silhouette
// with the radial normal and taper the brightness at both ends.
@vertex fn vs_cone(m: Layer, @builtin(vertex_index) id: u32) -> SheetVertex {
    let axis=normalize(m.end.xyz-m.start.xyz);
    let basis=select(vec3f(0.,1.,0.),vec3f(1.,0.,0.),abs(axis.y)>.95);
    let right=normalize(cross(axis,basis));
    let angle=f32(id>>1u)*.3926990817;
    let radial=cos(angle)*right+sin(angle)*cross(right,axis);
    let t=f32(id&1u);
    let radius=m.start.w*mix(.16,1.,t);
    let p=mix(m.start.xyz,m.end.xyz,t)+radius*radial;
    return SheetVertex(sheet.vp*vec4f(p,1.),p,vec4f(radial,t),m.tint,vec4f(axis,m.start.w),t);
}
@fragment fn fs_cone(v: SheetVertex) -> @location(0) vec4f {
    let t=v.shape.w;
    if soft_air {
        let view=normalize(sheet.eye.xyz-v.point);
        // Project across the shaft, independently of its angle to the eye.
        let across=cross(view,v.axis.xyz);
        let x=dot(v.shape.xyz,across)*inverseSqrt(max(.0001,dot(across,across)));
        let profile=1.-smoothstep(.0,.96,abs(x));
        let ends=4.*t*(1.-t);
        let alignment=dot(view,v.axis.xyz);
        let phase=.045+.33*alignment*alignment;
        let uv=v.point.xz*.29+vec2f(.21,-.16)*v.point.y;
        let mist=.28+.75*veil(uv);
        let fade_out=fade(v,max(9.,v.axis.w*3.));
        let intensity=v.tint.w*profile*profile*ends*ends*phase*mist*fade_out;
        return vec4f(v.tint.rgb*sheet.shaft.rgb*intensity,0.);
    }
    let facing=abs(dot(v.shape.xyz,normalize(sheet.eye.xyz-v.point)));
    let ends=smoothstep(0.,.11,t)*(1.-smoothstep(.72,1.,t));
    let intensity=v.tint.w*facing*facing*ends*fade(v,7.)*(1.-.55*t);
    return vec4f(v.tint.rgb*sheet.shaft.rgb*intensity,0.);
}
