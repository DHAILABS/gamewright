
// Reach in metres, bounce strength, HDR ceiling and sample spacing in pixels.
// One sample per block, always at its first pixel, including odd extents.
@group(0) @binding(6) var geometry:texture_2d<f32>;
@group(0) @binding(7) var diffuse:texture_2d<f32>;

// Positive camera depth and a y-down view basis. The first two row lengths
// recover the projection scale from the rotated view-projection matrix.
fn view_scale()->vec2f{
    let rows=transpose(u.vp);
    return 1./vec2f(length(rows[0].xyz),length(rows[1].xyz));
}
fn view_point(px:vec2i,size:vec2f,scale:vec2f,d:f32)->vec3f{
    let xy=((vec2f(px)+.5)*(2./size)-1.)*scale;
    return vec3f(xy,1.)*d;
}
fn camera_depth(px:vec2i,size:vec2f)->f32{
    let z=textureLoad(depth,px,0).x;
    let xy=(vec2f(px)+.5)*(2./size)-1.;
    let p=u.inv*vec4f(xy.x,-xy.y,z,1.);
    return select(0.,1./max(p.w,.00001),z>0. && p.w>1./60000.);
}
// At a silhouette take the derivative on the more continuous side.
fn tangent(px:vec2i,step_px:vec2i,size:vec2f,scale:vec2f,p:vec3f)->vec3f{
    let limit=vec2i(size)-1;
    let a=clamp(px-step_px,vec2i(0),limit);
    let b=clamp(px+step_px,vec2i(0),limit);
    let da=camera_depth(a,size);
    let db=camera_depth(b,size);
    let ea=select(1e10,abs(da-p.z),da>0. && any(a!=px));
    let eb=select(1e10,abs(db-p.z),db>0. && any(b!=px));
    if min(ea,eb)>.12*p.z{return vec3f(0.);}
    return select(view_point(b,size,scale,db)-p,p-view_point(a,size,scale,da),ea<eb);
}
@fragment fn surfaces(@builtin(position) pixel:vec4f)->@location(0) vec4f{
    let size=vec2f(textureDimensions(depth));
    let px=vec2i(pixel.xy)*i32(u.indirect.w);
    let d=camera_depth(px,size);
    if d<=0.{return vec4f(0.);}
    let scale=view_scale();
    let p=view_point(px,size,scale,d);
    let dx=tangent(px,vec2i(1,0),size,scale,p);
    let dy=tangent(px,vec2i(0,1),size,scale,p);
    let n=cross(dy,dx);
    let unit=n*inverseSqrt(max(1e-24,dot(n,n)));
    return vec4f(select(unit,-unit,dot(n,p)>0.),d);
}

// Perspective-correct segment depth at three intermediate screen pixels.
// An intervening surface can hide the emitter even when both endpoints show.
fn unobstructed(a:vec2i,b:vec2i,za:f32,zb:f32)->bool{
    for(var k=1;k<=3;k++){
        let t=f32(k)*.25;
        let q=vec2i(round(mix(vec2f(a),vec2f(b),t)));
        let actual=textureLoad(geometry,q,0).w;
        let expected=za*zb/mix(zb,za,t);
        if actual>0. && actual+max(.025,.008*expected)<expected{return false;}
    }
    return true;
}
@fragment fn gather(@builtin(position) pixel:vec4f)->@location(0) vec4f{
    let px=vec2i(pixel.xy);
    let receiver=textureLoad(geometry,px,0);
    if receiver.w<=0.{return vec4f(0.);}
    let size=vec2f(textureDimensions(scene));
    let extent=vec2i(textureDimensions(geometry));
    let scale=view_scale();
    let p=view_point(px*i32(u.indirect.w),size,scale,receiver.w);
    let reach=u.indirect.x;
    let disk=min(reach,.7*scale.y*p.z);
    let radius_px=disk*size/(2.*u.indirect.w*scale*p.z);
    if max(radius_px.x,radius_px.y)<1.{return vec4f(0.);}
    // Fixed spatial rotation avoids temporal flicker on a stationary camera.
    let angle=6.2831853*fract(52.982*fract(dot(pixel.xy,vec2f(.06711056,.00583715))));
    var direction=vec2f(cos(angle),sin(angle));
    let count=24;
    var sum=vec3f(0.);
    for(var i=0;i<count;i++){
        let f=(f32(i)+.5)/f32(count);
        let q=px+vec2i(round(direction*(radius_px*f)));
        direction=vec2f(-.7373689*direction.x-.6754903*direction.y,
                         .6754903*direction.x-.7373689*direction.y);
        if any(q<vec2i(0)) || any(q>=extent) || all(q==px){continue;}
        let emitter=textureLoad(geometry,q,0);
        if emitter.w<=0.{continue;}
        let s=view_point(q*i32(u.indirect.w),size,scale,emitter.w);
        let offset=s-p;
        let d2=dot(offset,offset);
        if d2>=reach*reach || d2<.0001{continue;}
        let incoming=dot(receiver.xyz,offset);
        let outgoing=-dot(emitter.xyz,offset);
        if min(incoming,outgoing)<max(.006,.0015*p.z){continue;}
        if !unobstructed(px,q,p.z,s.z){continue;}
        // Integrate projected area over concentric rings. The two cosines
        // reject coplanar samples and surfaces facing away from one another.
        let facing=max(.25,-dot(emitter.xyz,normalize(s)));
        let ratio=s.z/p.z;
        let area=2.*disk*disk*f*ratio*ratio/(f32(count)*facing);
        let falloff=1.-d2/(reach*reach);
        let weight=min(.18,area*incoming*outgoing/(d2*d2))*falloff*falloff;
        let rgb=max(textureLoad(scene,q*i32(u.indirect.w),0).rgb,vec3f(0.));
        let peak=max(max(rgb.r,rgb.g),rgb.b);
        sum+=rgb*(weight*u.indirect.z/max(u.indirect.z,peak));
    }
    return vec4f(sum*u.indirect.y,1.);
}

// Separate the filter axes and stop at depth and normal discontinuities.
// Keeping this spatial avoids borrowing light from a previous camera pose.
fn smooth_light(px:vec2i,axis:vec2i)->vec4f{
    let limit=vec2i(textureDimensions(geometry))-1;
    let centre=textureLoad(geometry,px,0);
    if centre.w<=0.{return vec4f(0.);}
    var total=0.;
    var sum=vec3f(0.);
    for(var i=-5;i<=5;i++){
        let q=clamp(px+i*axis,vec2i(0),limit);
        let g=textureLoad(geometry,q,0);
        let aligned=smoothstep(.78,.99,dot(g.xyz,centre.xyz));
        let distance=abs(g.w-centre.w)/max(.08,centre.w);
        let weight=exp2(-.10*f32(i*i))*aligned*(1.-smoothstep(.02,.09,distance));
        sum+=textureLoad(diffuse,q,0).rgb*weight;
        total+=weight;
    }
    return vec4f(sum/max(.001,total),1.);
}
@fragment fn smooth_x(@builtin(position) pixel:vec4f)->@location(0) vec4f{
    return smooth_light(vec2i(pixel.xy),vec2i(1,0));
}
@fragment fn smooth_y(@builtin(position) pixel:vec4f)->@location(0) vec4f{
    return smooth_light(vec2i(pixel.xy),vec2i(0,1));
}

// Resolve against the receiver plane, so dark foreground edges do not pick
// up radiance from the floor behind them.
fn bounce_at(px:vec2i)->vec3f{
    let size=vec2f(textureDimensions(depth));
    let d=camera_depth(px,size);
    if d<=0.{return vec3f(0.);}
    let scale=view_scale();
    let p=view_point(px,size,scale,d);
    let extent=vec2i(textureDimensions(geometry));
    var total=0.;
    var sum=vec3f(0.);
    for(var i=0;i<4;i++){
        let q=vec2i(vec2f(px)/u.indirect.w)+vec2i(i%2,i/2);
        if any(q<vec2i(0)) || any(q>=extent){continue;}
        let g=textureLoad(geometry,q,0);
        let delta=view_point(q*i32(u.indirect.w),size,scale,g.w)-p;
        let error=abs(dot(delta,g.xyz));
        if g.w<=0. || abs(delta.z)>max(.10,.08*d) || error>max(.012,.003*d){continue;}
        let weight_xy=1.-abs(vec2f(q)-vec2f(px)/u.indirect.w);
        // Reject nearly parallel but separated receiver planes at creases.
        let plane=1.-smoothstep(.002,max(.012,.003*d),error);
        let weight=weight_xy.x*weight_xy.y*plane;
        total+=weight;
        sum+=weight*textureLoad(diffuse,q,0).rgb;
    }
    // Approximate the receiver tint from shaded HDR colour. No separate
    // albedo buffer is required in the forward renderer.
    let base=max(textureLoad(scene,px,0).rgb,vec3f(0.));
    let tint=.12+.88*base/(base+.18);
    return tint*sum/max(.5,total);
}
@fragment fn lit_lens(@builtin(position) pixel:vec4f)->Out{
    return resolve_lens(pixel,bounce_at(vec2i(pixel.xy)));
}
