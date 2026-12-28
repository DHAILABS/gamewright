// Opaque color and eye-space depth are frozen for the entire subpass.
// The nearest dielectric wins the depth test, independent of triangle order.
@group(0) @binding(21) var opaque_color:texture_2d<f32>;
@group(0) @binding(22) var opaque_motion:texture_2d<f32>;
@fragment fn transfer_fs(v:Screen)->Lit{
    let px=vec2i(v.clip.xy);
    return Lit(textureLoad(opaque_color,px,0),textureLoad(opaque_motion,px,0));
}
fn background_z(uv:vec2f)->f32{
    let size=textureDimensions(opaque_motion);
    return textureLoad(opaque_motion,vec2i(clamp(uv*vec2f(size),vec2f(0.),vec2f(size)-1.)),0).z;
}
fn edge_fade(uv:vec2f)->f32{
    let d=min(uv,1.-uv);
    return smoothstep(.0,.055,min(d.x,d.y));
}
// A short reflected ray with bracket refinement, fading to probes and sky
// when it exits the frame. Trace only surfaces inside the depth thickness.
fn traced(p:vec3f,dir:vec3f,fallback:vec3f)->vec3f{
    var last=.025;
    for(var i=1u;i<=14u;i++){
        let d=.04+.063*f32(i*i);
        let pos=frame.now.vp*vec4f(p+dir*d,1.);
        let uv=project(pos);
        if pos.w<=0.||edge_fade(uv)==0.{break;}
        let gap=pos.w-background_z(uv);
        if gap>=0. && gap<.05+.6*(d-last){
            var low=last;
            var high=d;
            var coord=uv;
            for(var j=0;j<4;j++){
                let mid=(low+high)*.5;
                let sample=frame.now.vp*vec4f(p+dir*mid,1.);
                coord=project(sample);
                if sample.w<background_z(coord){low=mid;}else{high=mid;}
            }
            return mix(fallback,read_at(opaque_color,coord).rgb,edge_fade(coord)*(1.-.04*d));
        }
        last=d;
    }
    return fallback;
}
fn behind(uv:vec2f,offset:vec2f,depth:f32)->vec3f{
    let tc=uv+offset;
    let confidence=smoothstep(.0,.13,background_z(tc)-depth)*edge_fade(tc);
    return read_at(opaque_color,uv+offset*confidence).rgb;
}
@fragment fn refract_fs(v:Vertex)->Lit{
    let m=profile(u32(v.instance.x));
    if m.medium==0u{discard;}
    let s=surface_at(v);
    if s.alpha<.001{discard;}
    let now=frame.now.vp*vec4f(v.p,1.);
    let uv=project(now);
    let eye=normalize(frame.now.eye.xyz-v.p);
    let t=frame.now.eye.w;
    let depth=max(0.,background_z(uv)-now.w);
    let path=depth/max(.1,dot(eye,-cross(frame.right.xyz,frame.up.xyz)));
    var n=unit_or(s.n,v.n);
    var foam=0.;
    var caustic=0.;
    if m.medium==2u{
        let wave=wave_field(v.p.xz,t,m);
        let drops=ripples(v.p.xz,t)*frame.state.z*.15;
        n=normalize(n-vec3f(wave.y+drops.x,0.,wave.z+drops.y));
        let shore=1.-smoothstep(.0,.45,depth);
        let crest=smoothstep(.76,1.56,wave.x/max(.0001,m.waves));
        let drift=v.p.xz*3.-m.flow*t*m.rate;
        let noise=gw_noise(vec3f(drift,t*.38));
        foam=m.foam*saturate((shore+crest)*1.27+noise*.37-.16);
        caustic=.54*pow(saturate(.5+.5*sin(drift.x+7.*n.x)*sin(drift.y+9.*n.z)),7.)*exp(-.63*depth);
    }else if m.medium==3u{
        let stream=gw_noise(vec3f(v.uv.x*39.,v.p.y*2.+t*m.rate,t*.68));
        n=normalize(n+vec3f(.21*stream,.15*stream,0.));
        foam=m.foam*smoothstep(-.35,.61,stream+.39*(1.-smoothstep(.0,.42,depth)));
    }else if m.medium==4u{
        let frost=gw_noise(v.p*25.);
        n=normalize(n+vec3f(.11*frost,-.08*frost,.03*frost));
        foam=.41*smoothstep(.35,.65,frost);
    }
    n=select(-n,n,dot(n,eye)>0.);
    let cosine=saturate(dot(n,eye));
    let thickness=select(path,min(path,m.thickness/max(.16,cosine)),m.thickness>0.);
    let ratio=select(1./m.ior,m.ior,frame.wind.w>.5&&m.medium==2u);
    let bent=refract(-eye,n,ratio);
    let target_uv=project(frame.now.vp*vec4f(v.p+bent*min(2.,thickness),1.));
    let shift=clamp(target_uv-uv,vec2f(-.095),vec2f(.095));
    var transmitted=behind(uv,shift,now.w);
    if !economy && s.layer.depth.z>0.{
        let spread=.11*saturate(s.layer.depth.z);
        transmitted.r=behind(uv,shift*(1.+spread),now.w).r;
        transmitted.b=behind(uv,shift*(1.-spread),now.w).b;
    }
    let trans=exp(-m.absorption*thickness);
    let dir=reflect(-eye,n);
    var reflection=radiance(v.p,dir,sky_light(dir));
    if m.medium==2u{
        let mirror=read_at(reflection_map,uv+shift*.62);
        reflection=mix(reflection,mirror.rgb,mirror.a*edge_fade(uv+shift*.62));
    }
    if !economy{reflection=traced(v.p+n*.021,dir,reflection);}
    let f0=(m.ior-1.)/(m.ior+1.);
    let f=select(f0*f0+(1.-f0*f0)*pow(1.-cosine,5.),1.,dot(bent,bent)<.0001);
    let illumination=frame.sky_light.rgb*.58+frame.sunlight.rgb*(.18+.69*saturate(dot(n,frame.direction.xyz)));
    let body=transmitted*(1.+caustic)*trans*s.base+m.scatter*illumination*(1.-trans);
    let shine=lobe(n,eye,frame.direction.xyz,clamp(s.rough*.44,.05,.52))*f*frame.sunlight.rgb;
    let surface=mix(body,reflection,f)+shine+s.glow;
    let result=mix(read_at(opaque_color,uv).rgb,mix(surface,illumination*.95,foam),saturate(s.alpha));
    return Lit(vec4f(result,.89),vec4f(uv-project(v.prior),now.w,v.prior.w));
}
