// Height is linear alpha. Sample a fixed world footprint, independent of
// screen gradients, so each grid sample stays put as the eye moves.
fn relief_alpha(layer:i32,xz:vec2f,size:f32,taps:Taps)->f32 {
    let lod=max(0.,log2(.0625*f32(textureDimensions(surfaces,0).x)/size));
    let uv=xz/size;
    let a=textureSampleLevel(surfaces,tile,turned(taps.ra,uv)+taps.a,3*layer,lod).a;
    if taps.w<=0. {return a;}
    let b=textureSampleLevel(surfaces,tile,turned(taps.rb,uv)+taps.b,3*layer,lod).a;
//%if vary
    return mix(a,b,ground_cell_weight(taps.w,a,b));
//%old     return mix(a,b,taps.w);
//%end
}

fn relief_sample(i:i32,xz:vec2f,taps:Taps)->vec2f {
    let size=-cam.tile_tints[i].w;
    let scale=soil.material[i].w*size;
    if scale<=0. {return vec2f(.5,0.);}
    let h=relief_alpha(i,xz,size,taps);
    // Seat the lower third below the walk surface. A neutral field
    // stands a little proud of a protected, undisplaced tread.
    return vec2f(h,(h-1./3.)*scale);
}

fn relief_vertex(pos:vec3f,grade:vec3f,info:vec3f,lighting:bool)->Ground {
    var v=ground_vertex(pos,grade,info);
    let metres=distance(pos,cam.eye_time.xyz);
    let gain=(-2.*info.x-1.)*(1.-smoothstep(cam.bands.z*2./3.,cam.bands.z,metres/cam.bands.y));
    if gain<=0. {return v;}
    let top=ground_layers(v);
//%if vary
    let feather=ground_feather(metres);
    let taps=ground_taps(pos.xz,1,feather);
//%old     let feather=1.;
//%old     let unit=vec2f(1.,0.);
//%old     let taps=Taps(vec2f(0.),vec2f(0.),unit,unit,0.);
//%end
    let a=relief_sample(top.first,pos.xz,taps);
    var h=a.y;
    var other=0.;
    if top.b>.001 && feather>0. {
        let b=relief_sample(top.second,pos.xz,taps);
        let edge=top.b-top.a+.72*(b.x-a.x);
        other=smoothstep(-.24,.24,edge)*smoothstep(0.,.15,top.b)*feather;
        h=mix(h,b.y,other);
    }
    v.p.y+=gain*clamp(h,-.4,.4);
    v.clip=cam.vp*vec4f(v.p,1.);
    if lighting {
        // Differentiate only the extra relief, preserving the metre grid's
        // smooth lighting across page joins and throughout the fade.
        let dx=vec2f(.125,0.);
        var slope=relief_slope(top.first,pos.xz,dx,taps);
        if other>0. {slope=mix(slope,relief_slope(top.second,pos.xz,dx,taps),other);}
        v.grade-=vec3f(slope.x,0.,slope.y)*(gain*grade.y);
    }
    return v;
}
fn relief_slope(i:i32,p:vec2f,d:vec2f,taps:Taps)->vec2f {
    return 4.*vec2f(relief_sample(i,p+d,taps).y-relief_sample(i,p-d,taps).y,
                    relief_sample(i,p+d.yx,taps).y-relief_sample(i,p-d.yx,taps).y);
}
