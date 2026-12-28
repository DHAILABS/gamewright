// Rule-grown opaque plants. Interpolate height, not the gradient itself:
// even a single long triangle should keep its own colour above the root.
struct Plant {
    @builtin(position) @invariant clip:vec4f,
    @location(0) p:vec3f,
    @location(1) paint:vec4f,
    @location(2) @interpolate(flat) face:vec3f,
    @location(3) @interpolate(flat) up:vec3f,
    @location(4) @interpolate(flat) soil:vec4f,
    @location(5) @interpolate(flat) style:vec3f,
}

fn plant_rotate(q:vec4f,v:vec3f)->vec3f {
    return v+2.*cross(q.xyz,cross(q.xyz,v)+q.w*v);
}

@vertex fn vs_plant(@location(0) p:vec3f,@location(1) colour:vec3f,
    @location(2) at:vec3f,@location(3) size:vec3f,@location(4) turn:vec3f,
    @location(6) third:vec3f,@location(8) melt:f32,@location(10) tint:vec3f,
    @location(11) blade:vec4f,@location(12) style:vec3f)->Plant {
    let q=vec4f(size.yz,turn.xy);
    let pos=at+size.x*plant_rotate(q,p);
    let bits=u32(third.z);
    let xz=vec2f(vec2u(bits&4095u,bits>>12u))/2047.-1.;
    let up=vec3f(xz.x,sqrt(max(0.,1.-dot(xz,xz))),xz.y);
    return Plant(cam.vp*vec4f(pos,1.),pos,vec4f(colour*tint,blade.w),
        plant_rotate(q,blade.xyz),up,vec4f(turn.z,third.xy,melt),style);
}

// Below -1.5 the live map holds only who stands and moves. The land and the models
// that belong to it shade through the bake, as they do on the ground below.
fn plant_sun(day:vec4f)->f32 { return select(day.z,day.x,cam.sun_far_cfg.x< -1.5); }
fn plant_colour(v:Plant,face:vec3f,thin:f32)->vec4f {
    let h=v.paint.w;
    let root=v.style.x*(1.-smoothstep(0.,.4,h));
    let tip=v.style.y*smoothstep(.55,1.,h);
    let leaf=mix(v.paint.rgb,v.soil.rgb,root)*(1.-.52*root)*(1.+tip);
    let base=mix(leaf,v.soil.rgb,v.soil.a);
    if cam.environment.w>.5 {return vec4f(base,1.);}
    let blend=mix(face,v.up,mix(v.style.z,1.,v.soil.a));
    let n=select(v.up,normalize(blend),dot(blend,blend)>.0001);
    let key=cam.key.xyz;
    let facing=dot(n,key);
    let wrap=max(0.,(facing+.22)/1.22);
    let through=max(0.,dot(normalize(v.p-cam.eye_time.xyz),key));
    let back=max(0.,-dot(face,key));
    let transmit=through*through*(.12+.48*back)*smoothstep(.05,.7,h);
    let direct=mix(max(0.,facing),wrap+transmit,thin*(1.-v.soil.a));

    // A single filtered live comparison and the fixed daylight bake.
    // Cover receives shadows without a blocker search on every blade.
    let q=(cam.sun*vec4f(v.p+v.up*.035,1.)).xyz;
    var vis=1.;
    if max(abs(q.x),abs(q.y))<1. && q.z>0. && q.z<1. {
        let uv=q.xy*vec2f(.5,-.5)+.5;
        let shadow=textureSampleCompareLevel(depth_map,sun_sampler,uv,q.z-.00024);
        vis=mix(shadow,1.,smoothstep(.8,1.,max(abs(q.x),abs(q.y))));
    }
    let day=daylight_at(v.p);
    let fill=fill_light(cam.pal[4].rgb,cam.pal[5].rgb,n)*day.w+ground_fill(v.p,n);
    let sun=cam.pal[1].rgb*direct*vis*plant_sun(day);
    let calm=quiet_grass(base,distance(v.p,cam.eye_time.xyz),vis*plant_sun(day));
    return vec4f(haze(calm*(fill+sun+local_light(v.p,n)),v.p),1.);
}

@fragment fn fs_plant(v:Plant,@builtin(front_facing) front:bool)->@location(0) vec4f {
    return plant_colour(v,select(-v.face,v.face,front),1.);
}
@fragment fn fs_plant_solid(v:Plant)->@location(0) vec4f {
    return plant_colour(v,v.face,0.);
}

// The same plants with their light worked out at the corners. A face is
// flat and turned one way, so the sun, the sky and the lamps are the same all
// over it. Daylight, fill and air follow a metre grid or the distance, and a
// blade is far smaller than either. The pixel keeps what does change across
// a blade: the colour from root to tip, the shadow edge and the glow by height.
// Only for the open air of a zone (see plant::clear). Other air stays above.
struct LitPlant {
    @builtin(position) @invariant clip:vec4f,
    @location(0) paint:vec4f,
    @location(1) @interpolate(flat) soil:vec4f,
    @location(2) @interpolate(flat) style:vec2f,
    @location(3) fill:vec3f,
    @location(4) map:vec3f, // place in the sun's shadow map
    @location(5) sun:vec3f, // even part, part that grows with height, chroma
    @location(6) air:vec4f, // light added by the air, share that passes
}

fn plant_corner(p:vec3f,colour:vec3f,at:vec3f,size:vec3f,turn:vec3f,third:vec3f,melt:f32,
    tint:vec3f,blade:vec4f,style:vec3f,leaf:f32)->LitPlant {
    let q=vec4f(size.yz,turn.xy);
    let pos=at+size.x*plant_rotate(q,p);
    let bits=u32(third.z);
    let xz=vec2f(vec2u(bits&4095u,bits>>12u))/2047.-1.;
    let up=vec3f(xz.x,sqrt(max(0.,1.-dot(xz,xz))),xz.y);
    let delta=pos-cam.eye_time.xyz;
    // The side that is seen. All three corners agree, the eye is on one
    // side of the plane through them.
    var face=plant_rotate(q,blade.xyz);
    if leaf>0. && dot(face,delta)>0. {face=-face;}
    let thin=leaf*(1.-melt);
    let blend=mix(face,up,mix(style.z,1.,melt));
    let n=select(up,normalize(blend),dot(blend,blend)>.0001);
    let key=cam.key.xyz;
    let facing=dot(n,key);
    let through=max(0.,dot(delta/max(length(delta),.001),key));
    let back=max(0.,-dot(face,key));
    let day=daylight_at(pos);
    let even=mix(max(0.,facing),max(0.,(facing+.22)/1.22),thin);
    let glow=through*through*(.12+.48*back)*thin;
    let fill=fill_light(cam.pal[4].rgb,cam.pal[5].rgb,n)*day.w+ground_fill(pos,n)+local_light(pos,n);
    // zone_haze is a sum of what the air adds, what it lets through and
    // a little chroma. All three depend on the place alone.
    let air=zone_air(delta,false);
    var chroma=0.;
    if round2_lighting && cam.outdoor.counts.w>0. && air.a<.94 {
        chroma=.52*sqrt(air.a)*smoothstep(.06,.28,1.-air.a)*min(air.r,min(air.g,air.b));
    }
    return LitPlant(cam.vp*vec4f(pos,1.),vec4f(colour*tint,blade.w),vec4f(turn.z,third.xy,melt),
        style.xy,fill,(cam.sun*vec4f(pos+up*.035,1.)).xyz,vec3f(vec2f(even,glow)*plant_sun(day),chroma),air);
}
@vertex fn vs_plant_corner(@location(0) p:vec3f,@location(1) colour:vec3f,
    @location(2) at:vec3f,@location(3) size:vec3f,@location(4) turn:vec3f,
    @location(6) third:vec3f,@location(8) melt:f32,@location(10) tint:vec3f,
    @location(11) blade:vec4f,@location(12) style:vec3f)->LitPlant {
    return plant_corner(p,colour,at,size,turn,third,melt,tint,blade,style,1.);
}
@vertex fn vs_plant_corner_solid(@location(0) p:vec3f,@location(1) colour:vec3f,
    @location(2) at:vec3f,@location(3) size:vec3f,@location(4) turn:vec3f,
    @location(6) third:vec3f,@location(8) melt:f32,@location(10) tint:vec3f,
    @location(11) blade:vec4f,@location(12) style:vec3f)->LitPlant {
    return plant_corner(p,colour,at,size,turn,third,melt,tint,blade,style,0.);
}
fn plant_lit(v:LitPlant)->vec4f {
    let h=v.paint.w;
    let root=v.style.x*(1.-smoothstep(0.,.4,h));
    let tip=v.style.y*smoothstep(.55,1.,h);
    let leaf=mix(v.paint.rgb,v.soil.rgb,root)*(1.-.52*root)*(1.+tip);
    let base=mix(leaf,v.soil.rgb,v.soil.a);
    if cam.environment.w>.5 {return vec4f(base,1.);}
    var vis=1.;
    let q=v.map;
    let edge=max(abs(q.x),abs(q.y));
    if edge<1. && q.z>0. && q.z<1. {
        let shadow=textureSampleCompareLevel(depth_map,sun_sampler,q.xy*vec2f(.5,-.5)+.5,q.z-.00024);
        vis=mix(shadow,1.,smoothstep(.8,1.,edge));
    }
    let direct=v.sun.x+v.sun.y*smoothstep(.05,.7,h);
    let c=quiet_grass(base,1./v.clip.w,vis*saturate(2.5*v.sun.x))*(v.fill+cam.pal[1].rgb*(direct*vis));
    let y=dot(c,vec3f(.2126,.7152,.0722));
    return vec4f(v.air.rgb+v.air.a*c+(c-y)*(v.sun.z/max(y,.04)),1.);
}
// The optional depth step. The vertex step is the one of the colour step and
// its position is invariant, so both land on the same depth.
@fragment fn fs_plant_depth()->@location(0) vec4f {return vec4f(0.);}
@fragment fn fs_plant_depth_solid()->@location(0) vec4f {return vec4f(0.);}
@fragment fn fs_plant_corner(v:LitPlant)->@location(0) vec4f {return plant_lit(v);}
@fragment fn fs_plant_corner_solid(v:LitPlant)->@location(0) vec4f {return plant_lit(v);}
