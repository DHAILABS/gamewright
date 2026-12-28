// Integrate the directional probe lobes in world space. Radius falloff
// also blends the last probe into the surrounding sky at its boundary.
fn radiance(p:vec3f,n:vec3f,fallback:vec3f)->vec3f{
    var total=0.;
    var color=vec3f(0.);
    for(var i=0u;i<u32(frame.counts.x);i++){
        let ball=frame.probes[i].center;
        if ball.w<=0.{continue;}
        let delta=(p-ball.xyz)/ball.w;
        let weight=saturate(1.-dot(delta,delta));
        if weight==0. || open_path(p,ball.xyz)==0.{continue;}
        let side=vec3u(select(vec3i(1),vec3i(0),n>=vec3f(0.)));
        let x=frame.probes[i].faces[side.x].rgb;
        let y=frame.probes[i].faces[side.y+2u].rgb;
        let z=frame.probes[i].faces[side.z+4u].rgb;
        color+=(n.x*n.x*x+n.y*n.y*y+n.z*n.z*z)*weight;
        total+=weight;
    }
    return mix(fallback,color/max(total,.0001),saturate(total*2.));
}
fn view_ray(uv:vec2f)->vec3f{
    let xy=(uv-.5)*vec2f(2.,-2.)*frame.lens.zw;
    return normalize(cross(frame.right.xyz,frame.up.xyz)+frame.right.xyz*xy.x+frame.up.xyz*xy.y);
}
fn sky_light(dir:vec3f)->vec3f{
    let cosine=saturate(dot(frame.direction.xyz,dir));
    let daylight=frame.sky_light.rgb;
    let gradient=mix(daylight*1.8,daylight*.39,sqrt(saturate(dir.y)));
    return gradient+frame.sunlight.rgb*(.17*pow(cosine,16.)+4.*pow(cosine,1500.));
}
fn horizon(uv:vec2f)->vec3f{
    let dir=view_ray(uv);
    var c=sky_light(dir);
    if frame.sky_light.w>0. && dir.y>.01{
        // Ray-march a drifting cloud deck between two altitude planes.
        let origin=frame.now.eye.xyz;
        let steps=select(9u,3u,economy);
        var trans=1.;
        var clouds=vec3f(0.);
        for(var i=0u;i<steps;i++){
            let u=(.5+f32(i))/f32(steps);
            let d=(95.+u*39.-origin.y)/dir.y;
            if d<=0.{continue;}
            let drift=frame.wind.xy*frame.now.eye.w*2.;
            let p=(origin+dir*d-vec3f(drift.x,0.,drift.y))*.023;
            let noise=gw_fbm(p,select(4u,2u,economy),2.05,.49);
            let density=saturate((frame.sky_light.w+noise*.59-.28)*4.*u*(1.-u));
            let opacity=1.-exp(-density*5./f32(steps));
            let sunlight=frame.sunlight.rgb*(.37+.61*u+.24*saturate(dot(dir,frame.direction.xyz)));
            clouds+=trans*opacity*(sunlight+frame.sky_light.rgb*.31);
            trans*=1.-opacity;
        }
        c=mix(c,c*trans+clouds,smoothstep(.01,.15,dir.y));
    }
    return select(c,vec3f(.024,.15,.2),frame.wind.w>.5);
}
fn aerial(p:vec3f,c:vec3f)->vec3f{
    let delta=p-frame.now.eye.xyz;
    let d=length(delta);
    if frame.wind.w>.5{
        let trans=exp(-frame.extinction.xyz*d);
        let caustic=pow(saturate(.5+.5*sin(dot(p.xz,vec2f(12.,6.))+2.*frame.now.eye.w)
            *sin(dot(p.xz,vec2f(-3.,9.))-frame.now.eye.w)),8.);
        return c*trans*(1.+caustic*.65)+(1.-trans)*vec3f(.02,.125,.16);
    }
    if frame.direction.w<=0.{return c;}
    let steps=select(8u,3u,economy);
    var density=0.;
    var light=0.;
    for(var i=0u;i<steps;i++){
        let sample=frame.now.eye.xyz+delta*((f32(i)+.5)/f32(steps));
        let amount=exp(-max(0.,sample.y-frame.wind.z)*frame.sunlight.w);
        density+=amount;
        let v=frame.sun*vec4f(sample,1.);
        let tc=project(v);
        var lit=1.;
        if all(tc>=vec2f(0.))&&all(tc<vec2f(1.)){
            lit=textureSampleCompareLevel(shadow_map,shadow_sampler,tc,v.z/v.w-.0006);
        }
        light+=lit*amount;
    }
    let phase=pow(saturate(dot(delta/max(d,.0001),frame.direction.xyz)),8.);
    let inscatter=frame.sky_light.rgb*1.25+frame.sunlight.rgb*(.15+.85*phase)*light/max(.001,density);
    return mix(inscatter,c,exp(-density*d*frame.direction.w/f32(steps)));
}
fn reflected(v:Vertex)->vec3f{
    let a=surface_at(v);
    let l=saturate(dot(a.n,frame.direction.xyz))*shadow(v.p,a.n);
    return a.glow+a.base*(radiance(v.p,a.n,frame.sky_light.rgb*.34)+frame.sunlight.rgb*l);
}
fn lobe(n:vec3f,eye:vec3f,l:vec3f,r:f32)->f32{
    let half_vector=unit_or(l+eye,n);
    let nl=saturate(dot(n,l));
    let nv=saturate(dot(n,eye));
    let nh=saturate(dot(n,half_vector));
    let a=max(.003,r*r);
    let d=1.-nh*nh*(1.-a*a);
    return min(200.,nl*a*a/max(.0000001,4.*d*d*mix(nl,1.,.5*a)*mix(nv,1.,.5*a)));
}
// Separate dielectric top interface, anisotropic sheen and back-lit fibres.
fn lit_surface(k:u32,s:GwSurface,b:Finish,v:vec3f,l:vec3f,t:vec3f,uv:vec2f)->vec3f{
    if s.layer.depth.w>.5{return gw_strand(s,v,l);}
    let h=unit_or(v+l,b.normal);
    let n=b.normal;
    let nl=dot(n,l);
    let nv=saturate(dot(n,v));
    let vh=saturate(dot(v,h));
    let ior=max(1.,s.layer.spec.w);
    let f0=(ior-1.)/(ior+1.);
    var tint=mix(s.layer.spec.rgb*f0*f0,b.dye,b.metal);
    if s.layer.film.x>0.{
        let fringe=vec3f(12.56637*s.layer.film.y*max(1.,s.layer.film.z)*vh)/vec3f(650.,510.,475.);
        tint*=mix(vec3f(1.),vec3f(1.)+.75*cos(fringe),saturate(s.layer.film.x));
    }
    let spec=fresnel(saturate(tint),vh);
    let axis=t*cos(s.layer.film.w)+cross(n,t)*sin(s.layer.film.w);
    let rough=clamp(b.rough*(1.+s.layer.fibre.w*(2.*abs(dot(h,axis))-1.)),.05,1.);
    var diffuse=b.dye*saturate(nl);
    var amount=saturate(s.layer.scatter.a);
    var scatter=s.layer.scatter.rgb;
    if k==10u{amount=max(amount,.52);scatter=mix(vec3f(1.,.39,.19),scatter,saturate(s.layer.scatter.a));}
    if k==7u{amount=max(.52,amount);scatter=b.dye;}
    // Wavelength-dependent wrapped diffusion plus transmission at thin edges.
    let wrap=saturate((nl+vec3f(.71,.32,.16))/vec3f(1.71,1.32,1.16));
    let back=pow(saturate(dot(-l,v)),3.)*(1.-.8*nv);
    diffuse=mix(diffuse,b.dye*wrap+scatter*back*.72,amount);
    var c=diffuse*(1.-spec)*(1.-b.metal)+spec*lobe(n,v,l,rough);
    if k>=11u&&k<=15u{c=portrait(k,b,v,l,t,uv);}
    if k==12u||k==13u{
        c+=b.dye*pow(saturate(dot(-l,v)),5.)*(1.-nv)*.56;
    }
    if k==11u{
        c+=.028*lobe(n,v,l,.086);
    }
    let sheen=pow(1.-vh,mix(8.,2.,saturate(s.layer.velvet.w)));
    c+=s.layer.velvet.rgb*sheen*saturate(nl+.25);
    let coat=max(s.layer.coat.xyz,vec3f(b.film));
    if any(coat>vec3f(0.)){
        let cn=unit_or(s.layer.coat_n.xyz,n);
        let ci=max(1.01,s.layer.coat_n.w);
        let fc=(ci-1.)/(ci+1.);
        let weight=fresnel(vec3f(fc*fc),vh)*saturate(coat);
        c=c*(1.-weight)+weight*lobe(cn,v,l,max(.08,s.layer.coat.w));
    }
    return c;
}
fn stock_illuminate(v:Vertex)->vec4f{
    let s=surface_at(v);
    let k=is_kind(v);
    let eye=unit_or(frame.now.eye.xyz-v.p,vec3f(0.,0.,-1.));
    let n=unit_or(s.n,v.n);
    var tangent=s.layer.fibre.xyz;
    if dot(tangent,tangent)<.00001||abs(dot(n,tangent))>.999{
        tangent=select(vec3f(0.,1.,0.),vec3f(1.,0.,0.),abs(n.y)>.97);
    }
    let t=unit_or(tangent-n*dot(n,tangent),vec3f(1.,0.,0.));
    var track=0.;
    if k==5u{track=impressions(v.p.xz);}
    let raw=Finish(s.base,n,saturate(s.metal),saturate(s.rough),0.);
    let b=deposit(raw,frame.state.z*saturate(.26+n.y),frame.state.w*(1.-track),v.instance.z,vec3f(.5));
    let sun=frame.direction.xyz;
    let vis=shadow(v.p,n);
    let ambient=radiance(v.p,n,frame.sky_light.rgb*(.16+.19*saturate(n.y)));
    var c=ambient*b.dye*s.ao*(1.-b.metal);
    c+=lit_surface(k,s,b,eye,sun,t,v.uv)*frame.sunlight.rgb*vis;
    let dir=reflect(-eye,n);
    let env=room_reflection(v.p,dir,b.rough,radiance(v.p,dir,sky_light(dir)));
    let f=fresnel(mix(vec3f(.04),b.dye,b.metal),saturate(dot(n,eye)));
    c+=env*f*(1.-.79*b.rough)*s.ao;
    if k==5u && frame.state.z>0.{
        let uv=project(frame.now.vp*vec4f(v.p,1.));
        let slope=ripples(v.p.xz,frame.now.eye.w);
        let mirror=read_at(reflection_map,uv+slope*.024);
        c+=mix(env,mirror.rgb,mirror.a)*frame.state.z*(.12+.7*pow(1.-saturate(dot(eye,n)),3.));
    }
    for(var i=0u;i<16u;i++){
        let lamp=frame.lamps[i];
        if lamp.energy.w<=0.{continue;}
        let amount=local_visibility(v.p,n,i);
        if amount==0.{continue;}
        let delta=lamp.at.xyz-v.p;
        let l=unit_or(delta,n);
        c+=amount*lit_surface(k,s,b,eye,l,t,v.uv)*lamp.energy.rgb*lamp.energy.w/(1.+dot(delta,delta));
        if !economy {c+=amount*shaft(v.p,frame.now.eye.xyz,lamp);}
    }
    // Negative alpha reserves a diffusion strength. Positive alpha stays
    // available to the temporal filter for fast-changing reflections and rain.
    let scattering=max(saturate(s.layer.scatter.w),select(0.,.63,k==10u));
    let reaction=select(0.,.78,k==5u&&frame.state.z>0.);
    return vec4f(aerial(v.p,c+s.glow),select(reaction,-scattering,scattering>0.));
}
