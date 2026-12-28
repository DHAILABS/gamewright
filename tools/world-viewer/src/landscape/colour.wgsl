// Metre-grid terrain. The picture is sampled once, with linear filtering
// in linear light. Its alpha is wetness, independent of albedo.
struct GroundColour {
    grid:vec4f, // NW corner x,z, authored picture flag, contact flag
    material:array<vec4f,6>, // linear mean and depth in repeats (-1: no height)
    variation:vec4f, // inverse cell metres (0 disables), radians, blend, normal.ba contains AO and roughness
//%if march
    cover:vec4f, // mask of dense ground-cover materials, full cover shade, spare
//%end
}
@group(0) @binding(20) var ground_colour:texture_2d_array<f32>;
@group(0) @binding(21) var<uniform> soil:GroundColour;
//%if sampler
@group(0) @binding(22) var ground_sampler:sampler;
//%end
//%if contact
@group(0) @binding(23) var ground_contact:texture_2d<f32>;

// grid.w enables the contact field. It always uses unwarped coordinates.
fn ground_visibility(v:Ground,n:vec3f,px:vec3f,py:vec3f)->vec2f {
    let dist=distance(v.p,cam.eye_time.xyz);
    if soil.grid.w==0. || dist>=72. || is_wet(v) || n.y<=0. || inside_room(v.p) {return vec2f(1.);}
    let inv=vec2f(1.)/vec2f(textureDimensions(ground_colour,0));
    let coords=(v.p.xz-soil.grid.xy)*inv;
    let shade=textureSampleGrad(ground_contact,ground_sampler,coords,px.xz*inv,py.xz*inv).r;
    return 1.-vec2f(.5,1.)*(shade*smoothstep(0.,.6,n.y)*(1.-smoothstep(48.,72.,dist)));
}
//%end

fn ground_mean(i:i32)->vec3f {
    return soil.material[i].rgb*cam.tile_tints[i].rgb;
}

struct Layers { first:i32, second:i32, a:f32, b:f32 }
fn layer_rank(top:Layers,i:i32,w:f32)->Layers {
    if w>top.a {return Layers(i,top.first,w,top.a);}
    if w>top.b {return Layers(top.first,i,top.a,w);}
    return top;
}
fn ground_layers(v:Ground)->Layers {
    var t=Layers(0,0,v.a.x,0.);
    t=layer_rank(t,1,v.a.y);
    t=layer_rank(t,2,v.a.z);
    t=layer_rank(t,3,v.b.x);
    t=layer_rank(t,4,v.b.y);
    return layer_rank(t,5,v.b.z);
}

// Project on the strongest two components of the actual face normal.
// On nearly horizontal or axis-aligned ground only one tap survives.
struct Axes { major:i32, minor:i32, share:f32 }
fn ground_axes(face:vec3f)->Axes {
    let n=abs(face);
    var major=select(0,1,n.y>n.x);
    var minor=1-major;
    if n.z>n[major] {minor=major; major=2;}
    else if n.z>n[minor] {minor=2;}
    let a=n[major];
    let b=n[minor];
    let threshold=max(.55*a,min(n[3-major-minor],.95*a));
    let w=max(vec2f(a,b)-threshold,vec2f(0.));
    return Axes(major,minor,w.x*w.x/dot(w,w));
}
fn ground_plane(p:vec3f,axis:i32)->vec2f {
    if axis==0 {return p.zy;}
    if axis==1 {return p.xz;}
    return p.xy;
}
fn ground_slope(n:vec2f,axis:i32)->vec3f {
    if axis==0 {return vec3f(0.,-n.y,n.x);}
    if axis==1 {return vec3f(n.x,0.,-n.y);}
    return vec3f(n.x,-n.y,0.);
}

//%if march
// Only alpha follows the ray. Use the geometric mean of the two pixel
// spans for a single isotropic lookup. Final colour, normal and ORM keep
// the original anisotropic gradients. Only the winning cell ever marches.
fn march_height(q:vec2f,layer:i32,lod:f32)->f32 {
    return 1.-textureSampleLevel(surfaces,tile,q,layer,lod).a;
}
fn ground_parallax(uv:vec2f,gx:vec2f,gy:vec2f,layer:i32,ray:vec2f,vn:f32,depth:f32,range:f32,relief:f32)->vec2f {
    let graz=smoothstep(.05,.25,vn);
    if graz<=0. {return uv;}
    let shift=-ray*(depth*graz/max(vn,.25));
    let area=abs(gx.x*gy.y-gx.y*gy.x);
    // area / Frobenius norm is a lower bound on the short pixel axis.
    if dot(shift,shift)*(dot(gx,gx)+dot(gy,gy))<=.015625*area*area {return uv;}
    let side=f32(textureDimensions(surfaces,0).x);
    let lod=.5*log2(max(1.,area*side*side));
    // Deeper tiles (scree and heather on the Moor) cross more ridges.
    // Spend two extra steps there while the displacement is still large.
    let near=9.-6.*vn+2.*smoothstep(.03,.045,relief);
    let steps=i32(round(mix(near,2.,smoothstep(3.,10.,range))));
    let step=1./f32(steps);
    let delta=shift*step;
    var gap=march_height(uv,layer,lod);
    if gap<=0. {return uv;}
    var q=uv;
    for(var i=1;i<=steps;i++){
        let prev=gap;
        q+=delta;
        gap=march_height(q,layer,lod)-f32(i)*step;
        if gap<=0. {
            return q-delta*clamp(-gap/max(prev-gap,1e-6),0.,1.);
        }
    }
    return q;
}
//%old // Same 5–14 step march and linear crossing refinement as indoor pom_march.
//%old // The terrain pipeline has no indoor material group. Height lives in the
//%old // spare alpha of the opaque albedo layer, sampled at the unshifted gradients.
//%old fn ground_parallax(uv:vec2f,gx:vec2f,gy:vec2f,layer:i32,ray:vec2f,vn:f32,depth:f32)->vec2f {
//%old     let graz=smoothstep(.05,.25,vn);
//%old     if graz<=0. {return uv;}
//%old     let steps=floor(mix(14.,5.,vn)+.5);
//%old     let step=1./steps;
//%old     let delta=-ray*(depth*graz*step/max(vn,.25));
//%old     var q=uv;
//%old     var d=0.;
//%old     var gap=1.-textureSampleGrad(surfaces,tile,q,layer,gx,gy).a;
//%old     var prev=gap;
//%old     for(var i=0;i<14;i++){
//%old         if gap<=0. || f32(i)>=steps {break;}
//%old         prev=gap;
//%old         q+=delta;
//%old         d+=step;
//%old         gap=1.-textureSampleGrad(surfaces,tile,q,layer,gx,gy).a-d;
//%old     }
//%old     return q-delta*clamp(-gap/max(prev-gap,1e-6),0.,1.);
//%old }
//%end

// Half the width, in blend weight, over which one material gives way to the
// next. With narrow_blend it halves between 5 and 14 metres, evenly about the
// same line, so fewer distant pixels read the pictures of both.
const narrow_blend = false;
fn blend_width(metres:f32)->f32 {
    if !narrow_blend {return .24;}
    return .24-.12*smoothstep(5.,14.,metres);
}

struct SoilTile { rgb:vec3f, bump:vec3f, arm:vec3f, height:f32 }
//%if vary
// Shared by the relief vertices and the painted top projection.
fn ground_feather(metres:f32)->f32 {
    return select(1.,1.-smoothstep(28.,36.,metres),soil.variation.x>0.);
}
fn ground_cell_weight(w:f32,a:f32,b:f32)->f32 {
    return w+w*(1.-w)*(b-a);
}

// Rank three scalar barycentric weights without dynamically indexing a
// local matrix (which SPIR-V may lower to an addressable temporary).
fn ground_taps(p:vec2f,major:i32,feather:f32)->Taps {
    let v=soil.variation;
    let unit=vec2f(1.,0.);
    var taps=Taps(vec2f(0.),vec2f(0.),unit,unit,0.);
    if v.x==0. || major!=1 {return taps;}
    let grid=vec2f(p.x-p.y*.57735027,p.y*1.15470054)*v.x;
    let f=fract(grid);
    let upper=f.x+f.y>1.;
    let corner=floor(grid)+select(0.,1.,upper)+vec2f(17.,53.);
    let step_uv=select(1.,-1.,upper);
    let uv=select(f,1.-f,upper);
    let w=1.-uv.x-uv.y;
    let u_first=uv.x>=uv.y;
    let u=corner+vec2f(step_uv,0.);
    let z=corner+vec2f(0.,step_uv);
    let high=max(uv.x,uv.y);
    let low=min(uv.x,uv.y);
    let near=select(z,u,u_first);
    let far=select(u,z,u_first);
    let first=select(near,corner,w>=high);
    let h=vary_hash(first);
    taps.a=h.xy;
    taps.ra=vec2f(cos(h.z*v.y),sin(h.z*v.y));
    // Keep the winning cell and its frame as the feather disappears.
    if feather<=0. {return taps;}
    let second=select(select(far,corner,w>=low),near,w>=high);
    let a=max(w,high);
    let b=clamp(w,low,high);
    let c=min(w,low);
    // Narrow the feather where three hexagons meet.
    taps.w=feather*.5*(1.-smoothstep(0.,max(1e-6,min(v.z,a-c)),a-b));
    if taps.w>0. {
        let other=vary_hash(second);
        taps.b=other.xy;
        taps.rb=vec2f(cos(other.z*v.y),sin(other.z*v.y));
    }
    return taps;
}

//%end

// Shared with rock even when all optional ground passes are off.
// A side projection tipped towards the bank. Rotate the XZ frame around
// the contour, keeping a metre across and a metre along the incline.
// Fixed orientations keep world UVs stable over neighbouring triangles.
// cs = (cos, sin) of the inclination, d points downhill in the XZ plane.
struct SoilFrame { u:vec3f, v:vec3f }
struct SoilPlanes { primary:SoilFrame, secondary:SoilFrame, share:f32 }
fn bank_frame(d:vec2f,cs:vec2f)->SoilFrame {
    let turn=vec3f(d.x*(cs.x-1.),-cs.y,d.y*(cs.x-1.));
    return SoilFrame(vec3f(1.,0.,0.)+d.x*turn,vec3f(0.,0.,1.)+d.y*turn);
}
fn bank_uv(frame:SoilFrame,p:vec3f)->vec2f {
    return vec2f(dot(frame.u,p),dot(frame.v,p));
}
fn soil_planes(face:vec3f)->SoilPlanes {
    // face comes from cross(dpdy(position),dpdx(position)) in both passes.
    // The interpolated grade is for lighting only. Keep flat XZ unchanged.
    let y=abs(face.y);
    let flat=SoilFrame(vec3f(1.,0.,0.),vec3f(0.,0.,1.));
    if y>=.95105652 {return SoilPlanes(flat,flat,1.);}
    let h=select(face.xz,-face.xz,face.y<0.);
    let d=normalize(round(h*(2./max(abs(h.x),abs(h.y)))));
    // Bank, steep bank and wall at 35, 60 and 90 degrees. Blend only
    // around their boundaries (18–26, 44–52 and 70–80 degrees).
    let bank=vec2f(.81915204,.57357644);
    let steep=vec2f(.5,.8660254);
    var a=vec2f(1.,0.);
    var b=bank;
    var w=smoothstep(.89879405,.95105652,y);
    if y<.81915204 {
        a=bank;
        b=steep;
        w=smoothstep(.61566148,.7193398,y);
    }
    if y<.5 {
        a=steep;
        b=vec2f(0.,1.);
        w=smoothstep(.17364818,.34202014,y);
    }
    let first=w>=.5;
    let side=min(w,1.-w);
    let share=1.-side*smoothstep(.1,.2,side);
    return SoilPlanes(bank_frame(d,select(b,a,first)),bank_frame(d,select(a,b,first)),share);
}

//%if any
fn soil_sample(layer:i32,frame:SoilFrame,q:vec2f,gx:vec2f,gy:vec2f,r:vec2f,detail:f32,has_height:bool)->SoilTile {
    let scan=textureSampleGrad(surfaces,tile,q,layer,gx,gy);
    return soil_finish(scan,layer,frame,q,gx,gy,r,detail,has_height);
}

fn soil_finish(scan:vec4f,layer:i32,frame:SoilFrame,q:vec2f,gx:vec2f,gy:vec2f,r:vec2f,detail:f32,has_height:bool)->SoilTile {
    var orm=vec3f(1.,.9,0.);
    var bump=vec3f(0.);
    if detail>0. {
        let normal=textureSampleGrad(surfaces,tile,q,layer+1,gx,gy);
        var finish=vec3f(normal.ba,0.);
        if soil.variation.w==0. {
            finish=textureSampleGrad(surfaces,tile,q,layer+2,gx,gy).rgb;
        }
        orm=mix(orm,finish,detail);
        let tilt=unturned(r,normal.xyz*2.-1.).xy;
        bump=(frame.u*tilt.x-frame.v*tilt.y)*detail;
    }
    return SoilTile(decode_srgb(scan.rgb),bump,orm,select(.5+(orm.x-1.)*.5,scan.a,has_height));
}

//%if tiles
// Bound the second material's final height. Set the other cell and
// secondary plane to white. The weight grows with the other height,
// so even at three-way corners this cannot discard a visible layer.
fn visible_feather(h:f32,w:f32,share:f32,needed:f32)->bool {
    let remaining=(1.-w)*(1.-w*(1.-h))*share;
    return 1.-(1.-h)*remaining+.00001>=needed;
}
//%end

fn soil_tile(i:i32,axes:SoilPlanes,p:vec3f,px:vec3f,py:vec3f,face:vec3f,detail:f32,pom:f32,taps:Taps,close:f32,needed:f32)->SoilTile {
    let layer=3*i;
    let k=1./(-cam.tile_tints[i].w);
    let props=soil.material[i];
    let has_height=props.w>=0.;
    let major=axes.primary;
    let minor=axes.secondary;
    let uv=bank_uv(major,p)*k;
    let dx=bank_uv(major,px)*k;
    let dy=bank_uv(major,py)*k;
    let unit=vec2f(1.,0.);
    let r=taps.ra;
    let gx=turned(r,dx);
    let gy=turned(r,dy);
    var q=turned(r,uv)+taps.a;
    let depth=props.w*pom*(1.-smoothstep(.05,.5,taps.w));
    if depth>1e-6 {
        let view=toward_eye(p);
//%if march
        let ray=turned(r,bank_uv(major,view-face*dot(view,face)));
        q=ground_parallax(q,gx,gy,layer,ray,clamp(dot(view,face),0.,1.),
                          depth,distance(p,cam.eye_time.xyz)/cam.bands.y,props.w);
//%old         q=ground_parallax(q,gx,gy,layer,turned(r,bank_uv(major,view-face*dot(view,face))),clamp(dot(view,face),0.,1.),depth);
//%end
    }
    // No projection loop around the parallax march or array samples.
//%if tiles
    let scan=textureSampleGrad(surfaces,tile,q,layer,gx,gy);
    if needed>0. && has_height && !visible_feather(scan.a,taps.w,axes.share,needed) {
        // No normal, ORM, second cell or side tap can contribute. A zero
        // height forces the caller's material weight to exactly zero.
        return SoilTile(vec3f(0.),vec3f(0.),vec3f(0.),0.);
    }
    var a=soil_finish(scan,layer,major,q,gx,gy,r,detail,has_height);
//%old     var a=soil_sample(layer,major,q,gx,gy,r,detail,has_height);
//%end
//%if vary
    if taps.w>0. {
        let other=soil_sample(layer,major,turned(taps.rb,uv)+taps.b,
            turned(taps.rb,dx),turned(taps.rb,dy),taps.rb,detail,has_height);
        let t=ground_cell_weight(taps.w,a.height,other.height);
        a.rgb=mix(a.rgb,other.rgb,t);
        a.bump=mix(a.bump,other.bump,t);
        a.arm=mix(a.arm,other.arm,t);
        a.height=mix(a.height,other.height,t);
//%if contrast
        if close>0. {
            let gain=mix(1.,inverseSqrt(t*t+(1.-t)*(1.-t)),close);
            a.rgb=max(vec3f(0.),props.rgb+(a.rgb-props.rgb)*gain);
            a.bump*=gain;
        }
//%end
    }
//%end
    if axes.share<.999 {
        let b=soil_sample(layer,minor,bank_uv(minor,p)*k,bank_uv(minor,px)*k,
                          bank_uv(minor,py)*k,unit,detail,has_height);
        a.rgb=mix(b.rgb,a.rgb,axes.share);
        a.bump=mix(b.bump,a.bump,axes.share);
        a.arm=mix(b.arm,a.arm,axes.share);
        a.height=mix(b.height,a.height,axes.share);
    }
    var rgb=a.rgb;
    let bump=a.bump;
    let arm=a.arm;
    let height=a.height;
//%old fn soil_tile(i:i32,axes:Axes,p:vec3f,px:vec3f,py:vec3f,face:vec3f,detail:f32,pom:f32)->SoilTile {
//%old     let layer=3*i;
//%old     let k=1./(-cam.tile_tints[i].w);
//%old     let props=soil.material[i];
//%old     var rgb=vec3f(0.);
//%old     var bump=vec3f(0.);
//%old     var arm=vec3f(0.);
//%old     var height=0.;
//%old     for(var j=0;j<2;j++){
//%old         let axis=select(axes.major,axes.minor,j==1);
//%old         let w=select(axes.share,1.-axes.share,j==1);
//%old         if w<=.001 {break;}
//%old         let gx=ground_plane(px,axis)*k;
//%old         let gy=ground_plane(py,axis)*k;
//%old         var q=ground_plane(p,axis)*k;
//%old         if j==0 && props.w*pom>1e-6 {
//%old             let view=toward_eye(p);
//%old             q=ground_parallax(q,gx,gy,layer,ground_plane(view,axis),clamp(dot(view,face),0.,1.),props.w*pom);
//%old         }
//%old         let scan=textureSampleGrad(surfaces,tile,q,layer,gx,gy);
//%old         rgb+=decode_srgb(scan.rgb)*w;
//%old         var orm=vec3f(1.,.9,0.);
//%old         if detail>0. {
//%old             orm=mix(orm,textureSampleGrad(surfaces,tile,q,layer+2,gx,gy).rgb,detail);
//%old             let n=textureSampleGrad(surfaces,tile,q,layer+1,gx,gy).xy*2.-1.;
//%old             bump+=ground_slope(n,axis)*(w*detail);
//%old         }
//%old         arm+=orm*w;
//%old         height+=select(.5+(orm.x-1.)*.5,scan.a,props.w>=0.)*w;
//%old     }
//%end
    if soil.grid.z>0. {
        // For black channels with no detail the picture alone wins.
        rgb=select(vec3f(1.),rgb/max(props.rgb,vec3f(.0001)),props.rgb>vec3f(.0001));
    } else {
        rgb*=cam.tile_tints[i].rgb;
    }
    return SoilTile(rgb,bump,arm,height);
}

//%if march
fn zone_paint(v:Ground,base:vec3f,face:vec3f,compact:bool,px:vec3f,py:vec3f,visibility:vec2f)->GroundPaint {
//%old fn zone_paint(v:Ground,base:vec3f,face:vec3f,compact:bool,px:vec3f,py:vec3f)->GroundPaint {
//%end
//%if any
    // Texture reads per land pixel, varied nonmetal tiles, full lighting.
    // Always 1 colour map, plus 1 contact below 72 m if enabled.
    // <15 m: 2..12 tile reads (1..2 materials x 1..3 projections x 2).
//%if march
    // <10 m: add 1..12 isotropic height reads for one optional march.
//%old     // <10 m: add 1..15 height reads for one optional parallax march.
//%end
    // 15..36 m: 2..9 (second material reads only albedo/height).
    // 36 m to detail fade end: 2. Then 1 until albedo fades.
//%if far
    // Beyond: 0 on gentle ground. On painted banks the last tap
    // fades to zero by 230 haze metres at normal detail.
//%old     // Beyond: 0 on gentle ground, 1 on steep faces.
//%end
    // A metallic set adds 1 ORM per detailed projection. Hex on dominant plane only.
    let metres=distance(v.p,cam.eye_time.xyz);
    let close=1.-smoothstep(12.,15.,metres);
//%end
    if is_wet(v) {return GroundPaint(vec3f(0.),vec3f(0.),vec3f(0.),0.);}
    // Texel centres already fall half a cell from the NW corner.
    let inv=vec2f(1.)/vec2f(textureDimensions(ground_colour,0));
//%if warp
    var point=v.p.xz;
    if soil.variation.x>0. && soil.grid.z>0. && close>0. {
        // Only displace the broad colour field. Keep the tile's footprint
        // and the contact map locked to the actual surface.
        let p=turned(vec2f(.8,.6),point)*1.65;
        let warp=vec2f(cloud_noise(p),cloud_noise(p+vec2f(41.3,23.7)))-.5;
        point+=warp*(.9*close);
    }
    let uv=(point-soil.grid.xy)*inv;
//%old     let uv=(v.p.xz-soil.grid.xy)*inv;
//%end
    let field=textureSampleGrad(ground_colour,ground_sampler,uv,0,px.xz*inv,py.xz*inv);
    let wet=field.a;
    let dry=vec3f(1.,.9,0.);
    var far=field.rgb;
    if soil.grid.z==0. {
        // The neutral bake stores gain/2. Preserve the existing paint warp,
        // including independent cliff weights, without fetching any tiles.
        far*=2.*(v.a.x*ground_mean(0)+v.a.y*ground_mean(1)+v.a.z*ground_mean(2)
              +v.b.x*ground_mean(3)+v.b.y*ground_mean(4)+v.b.z*ground_mean(5));
    }
    var rgb=far;
    var bump=vec3f(0.);
    var arm=dry;
//%if haze_detail
    let actual=metres;
    let near_range=actual/cam.bands.y;
    var range=near_range;
    if soil.variation.x>0. && cam.outdoor.sky.x>0. && range>40. && range<216. {
        let amount=haze_stop(actual*cam.outdoor.sky.w).a;
        range=near_range/mix(1.6,1.,smoothstep(.05,.35,amount));
    }
//%old     let range=distance(v.p,cam.eye_time.xyz)/cam.bands.y;
//%end
//%if any
    // A horizontal colour texel alone can run down an entire cliff.
    // Retain a single mip-filtered luminance sample past the usual fade.
//%if far
    // Keep the side projection longer in clear air above the valley.
    // Once faded, skip projection, layer ranking, cell hashes and tiles.
    var bank_detail=1.-smoothstep(.76604444,.8660254,abs(face.y));
    if soil.grid.z>0. && cam.outdoor.sky.x>0. {
        bank_detail*=1.-smoothstep(150.,230.,metres*cam.outdoor.sky.w);
    }
//%old     let bank_detail=1.-smoothstep(.76604444,.8660254,abs(face.y));
//%end
    if range<135. || bank_detail>0. {
        let axes=soil_planes(face);
//%old     if range<135. {
//%old         let axes=ground_axes(face);
//%end
        let top=ground_layers(v);
        let detail=select(1.-smoothstep(40.,84.,range),0.,compact);
        var pom=0.;
        if !compact && cam.intensity.w<.5 && range<10. {
            pom=(1.-smoothstep(6.,10.,range))*smoothstep(.6,.9,axes.share);
            pom*=smoothstep(.45,.75,top.a);
//%if march
            // Contact is expected coverage, not a depth test. Only suppress
            // the last uncovered slivers under dense vegetation. In terrain
            // shadow (without static props), less cover suffices. A bare
            // path still has full depth even when the sun is behind a hill.
            if soil.cover.y>0. && (u32(soil.cover.x)&(1u<<u32(top.first)))!=0u {
                let cover=(1.-visibility.x)/soil.cover.y;
                let sun=smoothstep(.01,.18,visibility.y);
                pom*=smoothstep(.0,.24,mix(.65,.96,sun)-cover);
            }
//%end
        }
//%if any
//%if vary
        let varied=soil.variation.x>0.;
        let feather=ground_feather(metres);
        // The primary plane is already unrolled into local XZ metres.
        let taps=ground_taps(bank_uv(axes.primary,v.p),1,feather);
//%old         let varied=false;
//%old         let feather=1.;
//%old         let taps=Taps(vec2f(0.),vec2f(0.),vec2f(1.,0.),vec2f(1.,0.),0.);
//%end
        let blend=select(feather,1.-smoothstep(28.,36.,metres),bank_detail>0.);
        let planes=SoilPlanes(axes.primary,axes.secondary,1.-(1.-axes.share)*blend);
        var a=soil_tile(top.first,planes,v.p,px,py,face,detail,pom,taps,close,0.);
        // No possible second height can move the edge above -edge_width here.
        let edge_width=blend_width(metres);
        let can_blend=top.a-top.b<edge_width+.72*(1.-a.height);
        if top.b>.001 && blend>0. && can_blend {
            let secondary=select(detail,detail*close,varied);
            let needed=a.height+(top.a-top.b-edge_width)/.72;
            let b=soil_tile(top.second,planes,v.p,px,py,face,secondary,0.,taps,close,needed);
//%old         var a=soil_tile(top.first,axes,v.p,px,py,face,detail,pom);
//%old         if top.b>.001 {
//%old             let b=soil_tile(top.second,axes,v.p,px,py,face,detail,0.);
//%end
            let edge=top.b-top.a+.72*(b.height-a.height);
//%if any
            let w=smoothstep(-edge_width,edge_width,edge)*smoothstep(0.,.15,top.b)*blend;
//%old             let w=smoothstep(-.24,.24,edge)*smoothstep(0.,.15,top.b);
//%end
            a.rgb=mix(a.rgb,b.rgb,w);
            a.arm=mix(a.arm,b.arm,w);
            a.bump=mix(a.bump,b.bump,w);
//%if contrast
            if soil.variation.x>0. && soil.grid.z>0. && close>0. {
                // Both materials have unit mean. Restore the contrast lost
                // in their cross-fade without changing the painted average.
                let gain=mix(inverseSqrt(w*w+(1.-w)*(1.-w)),1.,1.-close);
                a.rgb=max(vec3f(0.),1.+(a.rgb-1.)*gain);
                a.bump*=gain;
            }
//%end
        }
//%if any
        // Distant detail modulates brightness only. The painting retains
        // its channel ratios throughout the haze-dependent albedo fade.
        if soil.grid.z>0. && blend<1. {
            let value=dot(a.rgb,vec3f(.2126,.7152,.0722));
            a.rgb=mix(vec3f(value),a.rgb,blend);
        }
//%end
        let scale=select(2.,1.,soil.grid.z>0.);
//%if any
        rgb=mix(a.rgb*field.rgb*scale,far,smoothstep(72.,135.,range)*(1.-.6*bank_detail));
//%old         rgb=mix(a.rgb*field.rgb*scale,far,smoothstep(72.,135.,range));
//%end
        arm=a.arm;
        bump=a.bump-base*dot(base,a.bump);
    }
    arm.y=mix(arm.y,min(.24,arm.y),wet);
    return GroundPaint(rgb*(1.-.38*wet),bump,arm,1.);
}
//%if far
// Only for wholly distant, painted grid tiles. Visibility uses the
// nearest point on the tile bounds, past both the bank and albedo fades.
// The depth pass uses the same zone_fraction and position expression.
struct DistantGround {
    @builtin(position) @invariant clip:vec4f,
    @location(0) p:vec3f,
    @location(1) grade:vec3f,
}
@vertex fn vs_zone_far(@location(0) pos:vec3f,@location(1) tint:vec3f,@location(2) layer_uv:vec3f,
    @location(3) dest:vec3f,@location(4) grade:vec3f,@location(5) info:vec3f)->DistantGround {
    let t=zone_fraction(pos,info.x);
    let p=mix(pos,dest,t);
    let n=mix(tint,grade,t);
    return DistantGround(cam.vp*vec4f(p,1.),p,select(n,-n,layer_uv.x>=6.));
}
@fragment fn fs_zone_far(v:DistantGround)->@location(0) vec4f {
    let dx=dpdx(v.p);
    let dy=dpdy(v.p);
    let face=normalize(cross(dy,dx));
    var n=face;
    if v.grade.y>0. {n=normalize(v.grade);}
    if v.grade.y<0. && abs(face.y)>.573576 {n=normalize(-v.grade);}
    let inv=vec2f(1.)/vec2f(textureDimensions(ground_colour,0));
    let field=textureSampleGrad(ground_colour,ground_sampler,(v.p.xz-soil.grid.xy)*inv,0,dx.xz*inv,dy.xz*inv);
    let light=terrain_daylight(v.p);
    let diffuse=quiet_grass(field.rgb*(1.-.38*field.a),distance(v.p,cam.eye_time.xyz),light.x);
    let facing=max(0.,dot(n,cam.key.xyz));
    let direct=facing*select(0.,light.x,light.z>0.);
    let sun=cam.pal[0].rgb*direct;
    let sky=fill_light(cam.pal[2].rgb,cam.pal[3].rgb,n)*light.y;
    // The same wet shoreline and broad dielectric highlight as surface().
    let rough=mix(.9,.24,field.a);
    let spec=ground_shine(specular(n,v.p,cam.key.xyz,facing,rough,vec3f(.04))*sun);
    return vec4f(haze(diffuse*(sky+sun)+spec,v.p),1.);
}
//%end
