fn read_at(t:texture_2d<f32>,uv:vec2f)->vec4f{return textureSampleLevel(t,paint_sampler,uv,0.);}
fn tonemap(c:vec3f)->vec3f{
    let x=max(c,vec3f(0.));
    return saturate((x*(2.51*x+.03))/(x*(2.43*x+.59)+.14));
}
// Bound the old sample in luminance and two signed chroma axes. Chroma
// clipping prevents bright primary colors leaving complementary trails.
fn channels(rgb:vec3f)->vec3f{
    return vec3f(dot(rgb,vec3f(.25,.5,.25)),.5*(rgb.r-rgb.b),.5*rgb.g-.25*(rgb.r+rgb.b));
}
fn restore_rgb(v:vec3f)->vec3f{
    return vec3f(v.x+v.y-v.z,v.x+v.z,v.x-v.y-v.z);
}
// Reconstruct at output resolution. Current and previous eye-space depths
// distinguish moving geometry from a newly exposed background.
@fragment fn resolve(v:Screen)->@location(0) vec4f{
    let uv=v.uv;
    let px=1./vec2f(textureDimensions(scene_map));
    let here=read_at(scene_map,uv);
    let velocity=textureLoad(motion_map,vec2i(uv/px),0);
    let prev=uv-velocity.xy;
    let last=read_at(previous_map,prev);
    var lo=channels(here.rgb);
    var sum=lo;
    var squares=lo*lo;
    var reactive=here.a;
    var hi=lo;
    var avg=vec3f(0.);
    for(var i=0u;i<4u;i++){
        let off=array<vec2f,4>(vec2f(-1,0),vec2f(1,0),vec2f(0,-1),vec2f(0,1))[i];
        let tap=read_at(scene_map,uv+px*off);
        let c=channels(tap.rgb);
        sum+=c;squares+=c*c;
        reactive=max(reactive,tap.a*.65);
        avg+=tap.rgb*.25;lo=min(lo,c);hi=max(hi,c);
    }
    let valid=all(prev>vec2f(0.))&&all(prev<vec2f(1.))&&velocity.w>0.&&abs(last.w-velocity.w)<max(.025,.018*velocity.w);
    let feather=.01+.035*(hi-lo);
    let mean=sum*.2;
    let sigma=sqrt(max(vec3f(0.),squares*.2-mean*mean));
    let old=restore_rgb(clamp(channels(last.rgb),max(lo,mean-1.46*sigma)-feather,min(hi,mean+1.46*sigma)+feather));
    let speed=length(velocity.xy/px);
    let trust=select(0.,frame.state.y*mix(.82,.49,saturate(speed*.14))*(1.-saturate(reactive)*.94),valid);
    let pos=vec3f((uv-.5)*2.*frame.lens.zw,1.)*velocity.z;
    let normal=normalize(cross(dpdy(pos),dpdx(pos)));
    var input=here.rgb;
    if !economy && velocity.z<18.{
        input=gather(uv,input,velocity.z,normal);
    }
    if !economy && here.a<0. && frame.counts.w>0.{
        input=mix(input,diffuse_light(uv,velocity.z,here.rgb),saturate(-here.a));
    }
    if !economy && frame.counts.z>0. && velocity.z<32. {
        input*=contact(uv,velocity.z);
    }
    let fresh=input+select(.04,.14,economy)*(here.rgb-avg);
    return vec4f(max(vec3f(0.),mix(fresh,old,trust)),velocity.z);
}
@fragment fn glare(v:Screen)->@location(0) vec4f{
    let px=1./vec2f(textureDimensions(resolved_map));
    var c=vec3f(0.);
    for(var i=0u;i<16u;i++){
        let a=f32(i)*2.39996;
        let d=sqrt(f32(i))*2.75;
        let s=read_at(resolved_map,v.uv+vec2f(cos(a),sin(a))*d*px).rgb;
        c+=min(vec3f(9.),max(vec3f(0.),s-.42))*.0625;
    }
    return vec4f(c,1.);
}
@fragment fn display(v:Screen)->@location(0) vec4f{
    let uv=v.uv;
    let vel=textureLoad(motion_map,vec2i(uv*vec2f(textureDimensions(motion_map))),0);
    if frame.counts.y>0.{
        return vec4f(diagnostic_view(uv,vel),1.);
    }
    var c=read_at(resolved_map,uv).rgb;
    if !economy && frame.state.y>.5 && frame.camera.y>0. && dot(vel.xy,vel.xy)>1.e-9 {
        let dir=clamp(vel.xy*frame.camera.y/max(.004,frame.state.x),vec2f(-.014),vec2f(.014));
        var total=1.;
        for(var i=-2;i<=2;i++){
            if i==0{continue;}
            let t=read_at(resolved_map,uv+dir*f32(i)*.5);
            let weight=1.-smoothstep(.04,.16,abs(vel.z-t.w)/max(.01,vel.z));
            total+=weight;c+=weight*t.rgb;
        }
        c/=total;
    }
    if !economy{c=lens_blur(uv,c,vel.z);}
    var halo=read_at(bloom_map,uv).rgb*.34;
    let compact=economy && all(textureDimensions(resolved_map)==textureDimensions(motion_map));
    let steps=select(select(24u,10u,economy),4u,compact);
    for(var i=0u;i<steps;i++){
        let f=(f32(i)+.5)/f32(steps);
        let a=f32(i)*2.4;
        halo+=read_at(bloom_map,uv+vec2f(.054*cos(a),.084*sin(a))*f).rgb*.66/f32(steps);
        if !economy {
            halo+=read_at(bloom_map,uv+vec2f(.36*(f-.5),0.)).rgb*vec3f(.011,.009,.013);
        }
    }
    let color=grade(uv,c,halo);
    return vec4f(color,1.);
}
// Short-range view-space gather. Bent edges reject samples behind the tangent
// plane. Occluders contribute a little of their direct irradiance to neighbours.
fn gather(uv:vec2f,c:vec3f,depth:f32,normal:vec3f)->vec3f{
    let scale=frame.lens.zw;
    let radius=min(.089,.26/max(.3,depth));
    var transfer=vec3f(0.);var ao=0.;
    for(var i=0u;i<10u;i++){
        let angle=2.4*f32(i);
        let offset=radius*(.05+.095*f32(i))*vec2f(cos(angle),sin(angle));
        let z=read_at(motion_map,uv+offset).z;
        let delta=vec3f((offset*z+(uv-.5)*(z-depth))*2.*scale,z-depth);
        let d=length(delta);
        let visible=saturate((dot(delta,normal)-.007)/max(.005,d))*saturate(1.-d*1.45);
        let light=read_at(scene_map,uv+offset).rgb;
        transfer+=min(light,vec3f(4.))*visible*.047;
        ao+=visible*.192;
    }
    return c*(1.-min(.71,ao))+transfer*min(vec3f(1.),sqrt(max(c,vec3f(0.)))+.085);
}
fn lens_blur(uv:vec2f,c:vec3f,depth:f32)->vec3f{
    let focus=frame.lens.x;
    let coc=frame.lens.y*min(1.,abs(1.-focus/max(depth,.001)));
    if coc<.0015{return c;}
    var light=c;
    var total=1.;
    for(var i=0u;i<22u;i++){
        let a=f32(i)*2.4;
        let d=sqrt((f32(i)+.5)/22.)*coc;
        let dim=vec2f(textureDimensions(resolved_map));
        let sample=read_at(resolved_map,uv+vec2f(dim.y/dim.x*cos(a),sin(a))*d);
        let weight=smoothstep(.21,.48,abs(sample.w-focus)/max(.1,focus))+.025;
        light+=sample.rgb*weight;total+=weight;
    }
    return light/total;
}

// Depth-aware skin diffusion. Tag and depth gates reject hair, eyes and
// disocclusions. Red travels farther than blue at a fixed world radius.
fn diffuse_light(uv:vec2f,depth:f32,center:vec3f)->vec3f{
    let radius=frame.counts.w;
    let scale=min(vec2f(.08),radius/(2.*frame.lens.zw*max(.01,depth)));
    var result=center;
    var weights=vec3f(1.);
    for(var i=0u;i<12u;i++){
        let r=(.5+f32(i))/12.;
        let angle=f32(i)*2.399963;
        let tc=uv+scale*vec2f(cos(angle),sin(angle))*r;
        let tap=read_at(scene_map,tc);
        let z=read_at(motion_map,tc).z;
        let w=exp(-vec3f(2.,5.,11.)*r*r)*(1.-smoothstep(.3,2.,abs(z-depth)/radius))*step(.0001,-tap.a);
        result+=tap.rgb*w; weights+=w;
    }
    return result/weights;
}
fn contact(uv:vec2f,z:f32)->f32{
    let l=frame.direction.xyz;
    let light=vec3f(dot(l,frame.right.xyz),-dot(l,frame.up.xyz),dot(l,cross(frame.right.xyz,frame.up.xyz)));
    let start=vec3f((uv-.5)*2.*frame.lens.zw,1.)*z;
    var visibility=1.;
    for(var i=1u;i<=8u;i++){
        let u=f32(i)/8.;
        let pos=start+light*frame.counts.z*u;
        let tc=.5+pos.xy/(2.*frame.lens.zw*max(.001,pos.z));
        if pos.z<.01 || any(tc<=vec2f(0.))||any(tc>=vec2f(1.)){break;}
        let dz=pos.z-textureLoad(motion_map,vec2i(tc*vec2f(textureDimensions(motion_map))),0).z;
        if dz>max(.004,.0007*z)&&dz<.18*frame.counts.z{
            visibility=1.-.39*(1.-u*u);
            break;
        }
    }
    return visibility;
}
fn diagnostic_view(uv:vec2f,v:vec4f)->vec3f{
    let source=read_at(scene_map,uv);
    switch u32(frame.counts.y){
        case 1u:{return vec3f(.5+v.xy*10.,.5);}
        case 2u:{return vec3f(log2(1.+max(0.,v.z))*.125);}
        case 3u:{return vec3f(saturate(source.w));}
        case 4u:{return vec3f(saturate(-source.w));}
        case 5u:{return tonemap(read_at(reflection_map,uv).rgb);}
        case 6u:{return saturate(source.rgb);}
        case 8u:{return textureLoad(scene_map,vec2i(uv*vec2f(textureDimensions(scene_map))),0).rgb;}
        default:{return tonemap(read_at(bloom_map,uv).rgb);}
    }
}
