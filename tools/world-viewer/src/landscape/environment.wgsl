// A compile-time switch for measuring the cost of carrying the optional
// lighting paths in shared pipelines, even when their uniforms are off.
const round2_lighting = true;
// True only in the copy of this source that draws plain land under open sky.
// It leaves out rooms, panel lights, decals, water, cliff skins, wet or
// weathered ground, the overhead map and the old moor. open_land.rs decides which tiles may use it, frame by frame, so
// every test on this constant must agree with the conditions there.
const open_land = false;
// True only in the copy that draws plain model surfaces in a closed room. It leaves out the
// sun, the sky, weather, panel lights, broken repeats and relief. closed_room.rs decides when it
// may be used, so every test on this constant must agree with the conditions there.
const closed_room = false;
// Packed by landscape/environment.rs. Only sky and ground read the panorama.
// Models, effects, sky and ground share the fixed-sun grid.
struct HeightLayer { profile:vec4f, colour:vec4f }
struct AirBank { eye:vec4f, turn:vec4f, shape:vec4f, colour:vec4f }
struct HazeStop { tint:vec4f, distance_m:vec4f }
struct Outdoor {
    sky:vec4f, // kind (0 disabled), draw distance, panorama, inverse haze reach
    counts:vec4f, // height layers, visible banks, curve stops, sunlit air
    layers:array<HeightLayer,2>,
    banks:array<AirBank,8>,
    stops:array<HazeStop,32>,
    shade:vec4f, // RGB multiplier, 2g/(1+g²)
    lit:vec4f,
    options:vec4f, // soft filter, clear haze distance, nearest bank, terrain casts into live map
    lens:vec4f, // strength, angular limit (radians), spare, spare
    clouds:vec4f, // share of the sun, one over the size in metres, drift so far (x, z)
    grass:vec4f, // share of green lost far off and in shade, metres from and to
    people:vec4f, // extra sky light, edge, share kept in the sun, finer clouds or not
    paint:vec4f, // factor on the painted sky
}
// Shadows of clouds with soft edges that wander over the land. Without a share
// no noise is asked.
fn cloud_pass(p:vec3f)->f32 {
    let c=cam.outdoor.clouds;
    if c.x<=0. {return 1.;}
    let q=(p.xz-c.zw)*c.y;
    var n=cloud_noise(q);
    if cam.outdoor.people.w>0. {n=.78*n+.22*cloud_noise(q*2.7);}
    return 1.-c.x*smoothstep(.40,.60,n);
}
// Grass never leads by itself: its full green stays near the feet and in the sun.
// Other colours pass unchanged.
fn quiet_grass(c:vec3f,metres:f32,sun:f32)->vec3f {
    let g=cam.outdoor.grass;
    if g.x<=0. && g.y<=0. {return c;}
    let green=smoothstep(.55,.95,c.g/max(c.r,.001))*smoothstep(.35,.75,(c.g-c.b)/max(c.g,.001));
    let away=smoothstep(g.z,g.w,metres);
    let quiet=green*(1.-(1.-g.x*away)*(1.-g.y*(1.-saturate(sun))));
    return mix(c,dot(c,vec3f(.2126,.7152,.0722))*vec3f(.96,1.,1.07),quiet);
}

fn haze_stop(d:f32)->vec4f {
    var prev=cam.outdoor.stops[0];
    if d<=prev.distance_m.x {return prev.tint;}
    for (var i=1u;i<u32(cam.outdoor.counts.z);i++) {
        let next=cam.outdoor.stops[i];
        if d<=next.distance_m.x {
            return mix(prev.tint,next.tint,(d-prev.distance_m.x)/(next.distance_m.x-prev.distance_m.x));
        }
        prev=next;
    }
    return prev.tint;
}

// Mean density on the segment. Split at the floor, integrating constant
// density below and exp2(-height / falloff) above. The midpoint limit keeps
// long, near-horizontal rays stable as the two exponentials converge.
fn height_mean(y:f32,dy:f32,inv_falloff:f32)->f32 {
    let low=y+min(0.,dy);
    let high=y+max(0.,dy);
    if high<=0. {return 1.;}
    let start=max(0.,low);
    let span=(high-start)*inv_falloff;
    var above=exp2(-(start*inv_falloff+.5*span));
    if span>.002 {
        above=exp2(-start*inv_falloff)*(1.-exp2(-span))/(span*.69314718);
    }
    if low>=0. {return above;}
    return (high*above-low)/abs(dy);
}

// In unit-sphere space, let t=0 be the ray's nearest approach. Inside
// the chord, 1-r² = h-q*t². The core is constant and the outer fraction
// of the radius tapers to zero. Integrate the quadratic exactly, replacing
// its central portion with a flat core. Both intersections are clipped to
// the eye/surface segment, including when either endpoint lies in the bank.
// Return mean density and the side-light multiplier.
fn bank_mean(b:AirBank,delta:vec3f)->vec2f {
    let d=vec3f(dot(delta.xz,b.turn.xy),delta.y*b.shape.x,dot(delta.xz,b.turn.zw));
    let q=max(dot(d,d),1.e-20);
    let t=-dot(b.eye.xyz,d)/q;
    let nearest=b.eye.xyz+t*d;
    let h=1.-dot(nearest,nearest);
    if h<=0. {return vec2f(0.);}
    let half_span=sqrt(h/q);
    let lo=max(-t,-half_span);
    let hi=min(1.-t,half_span);
    if lo>=hi {return vec2f(0.);}
    // Project the vector toward the sun into the same ellipsoid. The
    // sunward skin receives more light than the rest of the chord. Use
    // the entry region so the transition holds as the eye enters a cloud.
    var side=1.;
    if round2_lighting && cam.outdoor.counts.w>0. {
        let key=cam.key.xyz;
        let light=vec3f(dot(key.xz,b.turn.xy),key.y*b.shape.x,dot(key.xz,b.turn.zw));
        let facing=dot(nearest+d*mix(lo,hi,.20),normalize(light));
        side=.63+.80*smoothstep(-.60,.62,facing);
        // Four Gauss nodes integrate the cubic feather along the
        // clipped chord. Its slope vanishes at both the core and rim.
        let u=.5*(lo+hi)+.5*(hi-lo)*vec4f(-.861136,-.339981,.339981,.861136);
        let feather=.60+.40*b.shape.y;
        let radial=saturate((h-q*u*u)/feather);
        let profile=radial*radial*(3.-2.*radial);
        let density=dot(profile,vec4f(.173927,.326073,.326073,.173927));
        let point=cam.eye_time.xyz+delta*(t+.5*(lo+hi));
        let noise=cloud_noise(point.xz*.065+point.y*vec2f(.07,-.12));
        return vec2f((hi-lo)*density*(.48+.88*noise),side);
    }
    let edge=b.shape.y;
    if edge<=0. {return vec2f(hi-lo,side);}
    let core=sqrt(max(0.,h-edge)/q);
    let a=clamp(-core,lo,hi);
    let z=clamp(core,lo,hi);
    let left=(a-lo)*(h-(q/3.)*(lo*lo+lo*a+a*a));
    let right=(hi-z)*(h-(q/3.)*(hi*hi+hi*z+z*z));
    return vec2f(clamp(z-a+(left+right)/edge,0.,hi-lo),side);
}

// The bake already contains both occlusion and the painted light breaks.
// The second slice holds one bilinear footprint per cell (see air_quads).
fn sun_quad(local:vec2f,size:vec2f,offset:i32)->f32 {
    let xy=clamp(local-.5,vec2f(0.),size-1.);
    let i=offset+i32(xy.y)*i32(size.x)+i32(xy.x);
    let v=textureLoad(cascade_depth,vec2i(i&1023,i>>10u),1,0);
    let pair=mix(v.xy,v.zw,fract(xy.y));
    return mix(pair.x,pair.y,fract(xy.x));
}

fn air_sun(local:vec2f,size:vec2f)->f32 {
    return sun_quad(local,size,0);
}

// Fixed strata. Moving these towards an intersected bank sweeps all the
// shadow boundaries across its feather, even for nearly transparent chords.
fn air_light(delta:vec3f,range:f32,opacity:f32,sky:bool)->vec3f {
    if opacity<=.03 {return vec3f(0.);}
    let grid=cam.sun_far[0][0];
    let mid=cam.eye_time.xz-grid.xy+delta.xz*.5;
    let step=delta.xz*(1./3.);
    // Projecting individual ground cells to infinity draws vertical
    // stripes. Approach a low-frequency footprint at the far plane.
    let broad=select(smoothstep(.52,1.,range/cam.outdoor.sky.y),1.,sky);
    var sun=0.;
    if broad<1. {
        sun=(air_sun(mid-step,grid.zw)+air_sun(mid,grid.zw)+air_sun(mid+step,grid.zw))*(1./3.);
    }
    if broad>0. {
        let size=min(grid.zw,vec2f(16.));
        let offset=i32(grid.z)*i32(grid.w);
        let scale=size/grid.zw;
        let wide=sun_quad((mid-step)*scale,size,offset)+sun_quad(mid*scale,size,offset)
                +sun_quad((mid+step)*scale,size,offset);
        sun=mix(sun,wide*(1./3.),broad);
    }
    return air_phase(delta,range)*sun;
}

fn air_phase(delta:vec3f,range:f32)->vec3f {
    let cosine=clamp(dot(delta,cam.key.xyz)/max(range,.001),-1.,1.);
    let inv=inverseSqrt(1.-cam.outdoor.shade.a*cosine);
    // HG is one at right angles. Compress just the forward excess
    // with a continuous slope, approaching a peak of 1.625.
    let phase=inv*inv*inv;
    let excess=max(phase-1.,0.);
    return cam.outdoor.lit.rgb*(min(phase,1.)+excess/(1.+1.6*excess));
}

fn layer_depth(layer:HeightLayer,dy:f32)->vec4f {
    let k=layer.profile;
    return vec4f(layer.colour.rgb,1.)*(k.z*height_mean(k.x,dy,k.y));
}

// The two layer slots have fixed indices. Avoid dynamic camera indexing
// on the foreground and bypass all bank and haze work on clear rays.
fn zone_air(delta:vec3f,sky:bool)->vec4f {
    let range=length(delta);
    let lit=round2_lighting && cam.outdoor.counts.w>0. && cam.sun_far_cfg.x<0.;
    var medium=vec4f(0.);
    if cam.outdoor.counts.x>0. {medium=layer_depth(cam.outdoor.layers[0],delta.y);}
    if cam.outdoor.counts.x>1. {medium+=layer_depth(cam.outdoor.layers[1],delta.y);}
    let distance_m=range*cam.outdoor.sky.w;
    if lit && range<cam.outdoor.options.z && distance_m<=cam.outdoor.options.y && medium.w*range<=.03045 {
        let amount=1.-exp(-medium.w*range);
        return vec4f(medium.rgb*cam.outdoor.shade.rgb*(amount/max(medium.w,1.e-12)),1.-amount);
    }
    var haze_tint=haze_stop(distance_m);
    if sky {
        let altitude=abs(delta.y)/max(.001,range);
        haze_tint.a*=1.-smoothstep(0.,.46,altitude);
        // Leave a little transmission for the refracted roots even when
        // the final haze stop would hide the entire panorama.
        if cam.outdoor.lens.x>0. {
            let band=1.-smoothstep(0.,cam.outdoor.lens.y,asin(min(altitude,1.)));
            haze_tint.a*=1.-.72*cam.outdoor.lens.x*band;
        }
    }
    var cloud=vec4f(0.);
    if range>=cam.outdoor.options.z {
        for (var i=0u;i<u32(cam.outdoor.counts.y);i++) {
            if range<=cam.outdoor.banks[i].shape.z {continue;}
            let bank=cam.outdoor.banks[i];
            let chord=bank_mean(bank,delta);
            let density=bank.eye.w*chord.x;
            cloud+=vec4f(bank.colour.rgb*chord.y,1.)*density;
        }
    }
    if !lit {medium+=cloud;}
    let through=exp(-medium.w*range);
    let scatter=medium.rgb*((1.-through)/max(medium.w,1.e-12));
    let transmission=through*(1.-haze_tint.a);
    if lit {
        // Keep haze and height fog independent of the bank. Only the
        // bank itself depends on the chord, including at grazing angles.
        let clear=1.-transmission;
        let depth=cloud.w*range;
        let light=air_light(delta,range,max(clear,min(1.,depth)),sky);
        let tint=cam.outdoor.shade.rgb+light*smoothstep(.03,.065,clear);
        // The horizon determines the hue of distant in-scattering. Keep
        // the painted stop's energy and the distinct colours of banks.
        let luma=vec3f(.2126,.7152,.0722);
        let horizon=cam.pal[8].rgb;
        let brightness=dot(horizon,luma);
        let hue=horizon/max(brightness,.0001);
        let haze=mix(haze_tint.rgb*tint,hue*dot(haze_tint.rgb*tint,luma),
                     select(0.,.72+.28*haze_tint.a,brightness>.0001));
        // Avoid applying the blue shade multiplier twice to tinted fog.
        // At distance both fog and haze converge on the horizon hue.
        let fog=scatter*tint;
        let cooled=mix(fog,hue*dot(fog,luma),select(0.,.8*haze_tint.a,brightness>.0001));
        let base=cooled+haze*(haze_tint.a*through);
        if depth>0. {
            let amount=1.-exp(-depth);
            let bank=cloud.rgb/max(cloud.w,1.e-12);
            let colour=bank*(cam.outdoor.shade.rgb+light*smoothstep(.03,.065,depth));
            // A thin bank must not obscure the in-scattering already
            // present along the ray. Feather only the extra radiance.
            return vec4f(base+amount*max(colour-base,vec3f(0.)),transmission*(1.-amount));
        }
        return vec4f(base,transmission);
    }
    return vec4f(scatter+haze_tint.rgb*(haze_tint.a*through),transmission);
}

fn zone_haze(c:vec3f,delta:vec3f,sky:bool)->vec3f {
    let a=zone_air(delta,sky);
    var result=a.rgb+a.a*c;
    // All surfaces use the same transmittance, including painted ground
    // and distant instances. Scatter restores a little relative chroma,
    // never luminance. Its share vanishes with the transmitted light.
    if round2_lighting && !sky && cam.outdoor.counts.w>0. && a.a<.94 {
        let y=dot(c,vec3f(.2126,.7152,.0722));
        let weight=.52*sqrt(a.a)*smoothstep(.06,.28,1.-a.a);
        result+=(c-y)*(weight*min(a.r,min(a.g,a.b))/max(y,.04));
    }
    if round2_lighting && sky && cam.outdoor.counts.w>0. {
        // Keep luminance detail even with a bright break behind a bank.
        let peak=max(result.r,max(result.g,result.b));
        let excess=max(0.,peak-.50);
        result*=(min(.50,peak)+excess/(1.+4.*excess))/max(peak,1.e-8);
    }
    return result;
}

fn sky_ray(uv:vec2f)->vec3f {
    if cam.sun_far_norm.w>0. {return cam.cut_view.xyz;}
    let vp=transpose(cam.vp);
    let x=vp[0].xyz;
    let y=vp[1].xyz;
    return normalize(vp[3].xyz+x*(uv.x/dot(x,x))+y*(uv.y/dot(y,y)));
}

// Refract the picture only. The horizon band is fixed to the sky.
// A close bank makes an extra arc where rays graze its upper shoulder.
// Use a smooth radial pulse instead of moving the lighting samples.
fn vault_uv(ray:vec3f,longitude:f32,elevation:f32)->vec2f {
    let lens=cam.outdoor.lens.xy;
    var angles=vec2f(longitude,elevation);
    if lens.x>0. && abs(elevation)<lens.y {
        let band=1.-smoothstep(0.,lens.y,abs(elevation));
        let sun=saturate(dot(ray,cam.key.xyz));
        var arc=0.;
        for (var i=0u;i<u32(cam.outdoor.counts.y);i++) {
            let b=cam.outdoor.banks[i];
            if b.shape.w<=0. {continue;}
            let d=vec3f(dot(ray.xz,b.turn.xy),ray.y*b.shape.x,dot(ray.xz,b.turn.zw));
            let t=max(0.,-dot(b.eye.xyz,d)/max(dot(d,d),1.e-20));
            let q=b.eye.xyz+t*d;
            let radial=dot(q,q)-.80;
            let pulse=exp2(-32.*radial*radial);
            arc=max(arc,b.shape.w*smoothstep(0.,10.,t)*pulse);
        }
        // Longitude wraps continuously through south. The apparent
        // elevation at the horizon comes from higher up the root picture.
        let shift=lens.x*min(.55,lens.y)*band;
        angles.x+=shift*(.32*dot(ray.xz,vec2f(-cam.key.z,cam.key.x))+.64*arc);
        angles.y=min(1.570796,angles.y+shift*(.46+.30*sun+.76*arc));
    }
    return vec2f(.5,.5)+angles*vec2f(.159154943,-.318309886);
}

fn zone_sky(ray:vec3f)->vec3f {
    let kind=cam.outdoor.sky.x;
    let h=max(0.,ray.y);
    let top=cam.pal[6].rgb;
    let base=cam.pal[8].rgb;
    var sky=mix(base,top,sqrt(h));
    if kind>1.5 {
        let p=ray.xz/max(.16,h);
        let axis=vec2f(dot(p,vec2f(.83,-.55)),dot(p,vec2f(.55,.83)));
        let warp=cloud_noise(axis*1.2);
        let drift=axis*vec2f(1.45,3.4)+warp*.62;
        let veil=.69*cloud_noise(drift)+.31*cloud_noise(drift*2.54);
        if kind>2.5 {
            // Dark vault with a soft opening towards the key, no sun disc.
            let glow=pow(saturate(dot(ray,cam.key.xyz)*.5+.5),7.);
            let opening=smoothstep(.48,.85,veil);
            let light=base*.58+cam.pal[0].rgb*(.35*glow);
            let roof=mix(top*(.76+.48*warp),light,opening);
            sky=mix(base,roof,smoothstep(.03,.65,h));
        } else {
            sky*=1.+(veil-.5)*.35*smoothstep(0.,.4,h);
        }
    }
    if cam.outdoor.sky.z>0. {
        // sRGB texture, alpha over the linear gradient. Repeat across south.
        let lon=atan2(ray.x,select(-ray.z,1.e-8,all(ray.xz==vec2f(0.))));
        let uv=vault_uv(ray,lon,asin(clamp(ray.y,-1.,1.)));
        var rgba=textureSampleLevel(paint_map,paint_sampler,uv,0.);
        if cam.outdoor.lens.x>0. {
            let seam=abs(fract(uv.x+.5)-.5);
            if seam<.006 {
                let across=textureSampleLevel(paint_map,paint_sampler,vec2f(-uv.x,uv.y),0.);
                rgba=mix(rgba,across,.5*(1.-smoothstep(0.,.006,seam)));
            }
        }
        sky=mix(sky,rgba.rgb*cam.outdoor.paint.rgb,rgba.a);
    }
    return sky;
}

// Opaque zone water only. Warp two small ripples by broad, irregular
// patches of wind and filter their slopes with the projected footprint.
// Depth attenuates the bed continuously, with no periodic shore highlight.
fn zone_water(v:Ground,light:f32,visibility:f32,lamps:vec3f)->vec3f {
    let view=toward_eye(v.p);
    let footprint=distance(cam.eye_time.xyz,v.p)/max(.03,view.y);
    let depth=max(0.,v.water.y+v.grade.x);
    let fetch=smoothstep(.02,.55,depth);
    let uv=v.p.xz;
    let t=cam.eye_time.w;
    let gust=cloud_noise(uv*.17);
    let turn=cloud_noise(uv*.43+8.);
    let broad=sin(dot(uv,vec2f(1.35,-.69))+gust*7.+turn*3.-t*.6);
    let fine=cos(dot(uv,vec2f(3.7,6.1))+turn*6.+broad+t*1.3);
    let slope=vec2f(.89,-.45)*broad*(1.-smoothstep(48.,240.,footprint))
             +vec2f(.45,.89)*fine*(1.-smoothstep(15.,76.,footprint));
    let tilt=slope*((.005+.014*gust)*fetch);
    let n=normalize(vec3f(tilt.x,1.,tilt.y));
    let ray=reflect(-view,n);
    let sky=zone_sky(ray)*visibility;
    let fresnel=pow(1.-saturate(dot(n,view)),3.);
    let bed=vec3f(.068,.058,.042)*(.86+.28*turn);
    let pool=mix(vec3f(.009,.019,.021),bed,exp(-depth*4.))*(.7*visibility+.3*light);
    let glint=pow(saturate(dot(ray,cam.key.xyz)),220.)*.19*light*fetch;
    return mix(pool,sky,(.055+.43*fresnel)*(.65+.35*fetch))
          +cam.pal[0].rgb*glint+lamps*mix(.10,.032,fetch);
}

// Two opposed blocker probes. Contacts use only the hardware bilinear
// comparison. The wider four-tap pattern fades in as the gap grows.
fn soft_sun(uv:vec2f,z:f32,slope:vec2f)->f32 {
    let size=vec2i(textureDimensions(depth_map));
    let px=vec2i(uv*vec2f(size));
    let d=vec2i(1,2);
    let lo=clamp(px-d,vec2i(0),size-1);
    let hi=clamp(px+d,vec2i(0),size-1);
    let a=tap_depth(z,slope,(vec2f(lo)+.5)/vec2f(size)-uv)-textureLoad(sun_depth,lo,0).x;
    let b=tap_depth(z,slope,(vec2f(hi)+.5)/vec2f(size)-uv)-textureLoad(sun_depth,hi,0).x;
    let center=textureSampleCompareLevel(depth_map,sun_sampler,uv,z);
    let gap=149.9*max(a,b);
    if gap<=.08 {return center;}
    let radius=min(.68+1.55*gap,3.5)/vec2f(size);
    let x=radius*vec2f(.81,.32);
    let y=radius*vec2f(-.32,.81);
    let wide=textureSampleCompareLevel(depth_map,sun_sampler,uv+x,tap_depth(z,slope,x))
            +textureSampleCompareLevel(depth_map,sun_sampler,uv-x,tap_depth(z,slope,-x))
            +textureSampleCompareLevel(depth_map,sun_sampler,uv+y,tap_depth(z,slope,y))
            +textureSampleCompareLevel(depth_map,sun_sampler,uv-y,tap_depth(z,slope,-y));
    return mix(center,wide*.25,.82*smoothstep(.08,.45,gap));
}

// Replace the metre-grid model silhouette only where the live map covers
// it. Both channels include terrain occlusion and the painted mask.
fn ground_sun(p:vec3f,daylight:vec4f,triangle:vec3f)->f32 {
    let plane=select(vec3f(0.),triangle,cam.outdoor.options.w>0.);
    if round2_lighting && (open_land || (cam.outdoor.options.x>0. && cam.sun_far_cfg.x<0.)) {
        if daylight.z<=0. {return 0.;}
        let q=(cam.sun*vec4f(p,1.)).xyz;
        let edge=max(max(abs(q.x),abs(q.y)),distance(p,cam.eye_time.xyz)/24.);
        if edge<1. && q.z>0. && q.z<1. {
            let shadow=soft_sun(q.xy*vec2f(.5,-.5)+.5,q.z-.00024,shadow_gradient(cam.sun,plane));
            return mix(shadow*daylight.z,daylight.x,smoothstep(.8,1.,edge));
        }
        return daylight.x;
    }
    return mapped_sun(p,vec3f(0.),0.,plane)*daylight.x;
}

//%if far
// Unlike binding 14 this array is always filterable, in metre-grid order.
// The clamped sampler centres its first texel at local (0.5,0.5).
@group(0) @binding(24) var terrain_light:texture_2d_array<f32>;
fn terrain_lookup(p:vec3f,layer:i32)->vec4f {
    let grid=cam.sun_far[0][0];
    let local=p.xz-grid.xy;
    if cam.sun_far_cfg.x>=0. || any(local<vec2f(0.)) || any(local>grid.zw) {
        return select(vec4f(0.),vec4f(1.),layer==0);
    }
    return textureSampleLevel(terrain_light,decal_sampler,local/grid.zw,layer,0.);
}
fn terrain_daylight(p:vec3f)->vec4f {
    let v=terrain_lookup(p,0);
    let open=cloud_pass(p);
    return vec4f(v.x*open,.25+.75*v.y,v.z*open,.25+.75*v.w);
}
fn terrain_fill(p:vec3f,n:vec3f)->vec3f {
    let strength=cam.outdoor.lit.w;
    if !round2_lighting || strength<=0. {return vec3f(0.);}
    let delta=p-cam.eye_time.xyz;
    let d2=dot(delta,delta);
    if d2>=48400. {return vec3f(0.);}
    return bounce_colour(terrain_lookup(p,1),n,strength,d2);
}
//%end
// Read the last layer after the optional air quads. One filtered lookup,
// independent of the number of emitters. Upward faces receive less of the
// lower hemisphere than the sides and undersides of models.
fn ground_fill(p:vec3f,n:vec3f)->vec3f {
    let strength=cam.outdoor.lit.w;
    if !round2_lighting || strength<=0. {return vec3f(0.);}
    let delta=p-cam.eye_time.xyz;
    let d2=dot(delta,delta);
    if d2>=48400. {return vec3f(0.);}
    let probe=daylight_lookup(p,1+i32(cam.outdoor.counts.w));
//%if far
    return bounce_colour(probe,n,strength,d2);
}
fn bounce_colour(probe:vec4f,n:vec3f,strength:f32,d2:f32)->vec3f {
//%end
    let bounce=probe.rgb*probe.rgb*cam.pal[0].rgb*(strength*(.46-.22*n.y));
    // The horizontal horizon bake undercounts the open side of a cliff.
    // Restore directional sky on its exposed facets, keeping hollows dark.
    let sky=cam.pal[2].rgb*probe.a*(.20+1.15*max(0.,n.y));
    return (sky+bounce)*(1.-smoothstep(19600.,48400.,d2));
}
