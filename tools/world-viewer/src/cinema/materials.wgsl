// A layer carries a normal and a specular response as well as pigment.
struct Finish { dye:vec3f, normal:vec3f, metal:f32, rough:f32, film:f32 }
fn layer(a:Finish,b:Finish,t:f32)->Finish{
    let n=mix(a.normal,b.normal,t);
    return Finish(mix(a.dye,b.dye,t),n*inverseSqrt(max(.00001,dot(n,n))),mix(a.metal,b.metal,t),
        sqrt(mix(a.rough*a.rough,b.rough*b.rough,t)),mix(a.film,b.film,t));
}
fn deposit(a:Finish,water:f32,snow:f32,soil:f32,grain:vec3f)->Finish{
    let loam=Finish(vec3f(.113,.052,.025)*(.6+grain.x),a.normal,0.,.88,0.);
    var b=layer(a,loam,saturate(soil));
    b.dye*=1.-.54*water*(1.-b.metal);
    b.film=max(b.film,water);
    b.rough=mix(b.rough,.095,water*.86);
    let drift=Finish(vec3f(.82,.89,1.)*(.75+.23*grain.z),normalize(b.normal+grain*.13),0.,.79,0.);
    return layer(b,drift,smoothstep(.12,.42,snow*b.normal.y+.31*grain.x-.27));
}
// An oriented sole, with a separate heel. Age lets water refill the print.
fn impressions(p:vec2f)->f32{
    var ink=0.;
    for(var i=0;i<16;i++){
        let print=frame.tracks[i];
        let d=p-print.xy;
        if dot(d,d)>.04 {continue;}
        let q=gw_rotate(d,print.z);
        let toe=length((q-vec2f(0.,.043))*vec2f(18.,10.8));
        let heel=length((q+vec2f(0.,.085))*vec2f(22.,22.));
        ink=max(ink,(1.-smoothstep(.78,1.,min(toe,heel)))*saturate(1.-.1*(frame.now.eye.w-print.w)));
    }
    return ink;
}
fn shadow(p:vec3f,n:vec3f)->f32{
    let clip=frame.sun*vec4f(p+n*.018,1.);
    let uv=project(clip);
    let z=clip.z/clip.w-.001;
    let dim=vec2i(textureDimensions(shadow_map));
    let center=vec2i(uv*vec2f(dim));
    if any(center<vec2i(2))||any(center>=dim-2)||z<0.||z>1.{return 1.;}
    var lit=0.;
    let r=select(1,0,economy);
    for(var x=-r;x<=r;x++){
        for(var y=-r;y<=r;y++){
            lit+=textureSampleCompareLevel(shadow_map,shadow_sampler,(vec2f(center+vec2i(x,y))+.5)/vec2f(dim),z);
        }
    }
    return lit/f32((1+2*r)*(1+2*r));
}
fn fresnel(f0:vec3f,nv:f32)->vec3f{return f0+(1.-f0)*pow(1.-saturate(nv),5.);}
fn direct(a:Finish,v:vec3f,l:vec3f)->vec3f{
    let h=normalize(l+v);
    let nl=saturate(dot(a.normal,l));
    let nh=saturate(dot(a.normal,h));
    let nv=max(.03,dot(a.normal,v));
    let f=fresnel(mix(vec3f(.04),a.dye,a.metal),dot(h,v));
    let r=max(.032,a.rough*a.rough);
    let k=r*.5;
    let den=1.-nh*nh*(1.-r*r);
    let spec=r*r/max(.00001,den*den*4.*mix(nl,1.,k)*mix(nv,1.,k));
    return nl*((1.-f)*a.dye*(1.-a.metal)+f*spec+vec3f(a.film*pow(nh,120.)*.8));
}
// Skin wrap and warm transmission at thin edges. Hair uses two shifted lobes.
fn portrait(kind:u32,a:Finish,v:vec3f,l:vec3f,tangent:vec3f,uv:vec2f)->vec3f{
    let n=a.normal;
    let h=normalize(l+v);
    let nh=saturate(dot(n,h));
    let nl=dot(n,l);
    let nv=saturate(dot(n,v));
    if kind==10u{
        let wrap=saturate((nl+vec3f(.48,.26,.17))/vec3f(1.48,1.26,1.17));
        let back=pow(saturate(dot(-l,v)),3.)*(1.-nv);
        return a.dye*(wrap+vec3f(.95,.18,.08)*back)+vec3f(.039*pow(nh,36.)+.115*pow(nh,185.));
    }
    if kind==11u{
        let iris=uv-.5+.052*vec2f(dot(v,tangent),v.y);
        let r=length(iris);
        let fibers=sin(atan2(iris.y,iris.x)*38.+r*18.);
        let pigment=mix(a.dye*(.7+.3*fibers)*smoothstep(.068,.096,r),vec3f(.74,.74,.69),smoothstep(.185,.2,r));
        return pigment*saturate(.17+nl)+vec3f(3.8*pow(nh,220.)+.38*pow(1.-nv,4.));
    }
    if kind==12u||kind==13u{
        let shift=dot(h,tangent);
        let lobe=exp(-66.*(shift+.11)*(shift+.11))+.44*exp(-24.*(shift-.22)*(shift-.22));
        let fur=kind==13u;
        return a.dye*(.29+.64*nl+.66*pow(1.-nv,3.))+lobe*select(.064,.038,fur)*saturate(.36+nl);
    }
    if kind==14u{
        let threads=sin(uv.x*650.)*sin(uv.y*870.);
        return a.dye*(.95+.05*threads)*saturate(nl)+vec3f(.13*pow(1.-nv,3.)*saturate(nl+.35));
    }
    if kind==15u{return vec3f(.91,.83,.69)*saturate(nl*.72+.19)+vec3f(.49*pow(nh,60.));}
    return direct(a,v,l);
}
// Reflected light from a diffuse pool immediately below the lamp.
fn bounce(p:vec3f,n:vec3f,light:Light)->vec3f{
    let d=vec3f(light.at.x,.03,light.at.z)-p;
    return light.energy.rgb*light.energy.a*.12*saturate(.42+dot(n,normalize(d)))/(1.+.6*dot(d,d));
}
fn shaft(p:vec3f,origin:vec3f,light:Light)->vec3f{
    let ray=p-origin;
    let d=light.at.xyz-origin;
    let t=saturate(dot(ray,d)/max(.0001,dot(ray,ray)));
    let miss=t*ray-d;
    let r2=dot(miss,miss)/max(.01,light.at.w*light.at.w);
    return light.energy.rgb*light.energy.a*exp(-r2*1.6)*saturate(t*length(ray))*.022;
}
// Motion follows a bending stem. Contact displaces the upper leaves.
fn foliage(p:vec3f,height:f32,wind:vec2f,actor:vec3f)->vec3f{
    let delta=p.xz-actor.xz;
    let bend=wind+delta*max(0.,1.-dot(delta,delta)*1.6);
    return p+vec3f(bend.x,-.5*dot(bend,bend),bend.y)*height*height;
}

// Two independent cellular wave trains.
fn ripples(p:vec2f,t:f32)->vec2f{
    var slope=vec2f(0.);
    for(var i=0u;i<2u;i++){
        let uv=p*vec2f(2.8,2.5)+vec2f(.49,.51)*f32(i);
        let seed=dot(floor(uv),vec2f(155.,9.11));
        let age=fract(t*1.43+cell_seed(seed));
        let delta=fract(uv)-.5;
        let r=length(delta);
        let d=r-age*.49;
        slope+=delta/(.03+r)*sin(66.*d)*exp(-abs(d)*21.)*(1.-age);
    }
    return slope;
}

fn cell_seed(a:f32)->f32{
    var v=bitcast<u32>(a)*2654435761u;
    v=(v^(v>>16u))*2246822519u;
    return f32(v^(v>>13u))/4294967296.;
}
// Linearly widening fog cone. Integrate near the closest point of the
// finite eye segment and the optical axis, stopping at the shaded surface.
fn beam(eye:vec3f,ray:vec3f,end:f32,light:vec3f,dir:vec3f,spread:f32)->f32{
    let theta=dot(ray,dir);
    let d=light-eye;
    let along=clamp((dot(ray,d)-theta*dot(d,dir))/max(.0001,1.-theta*theta),0.,end);
    let q=ray*along-d;
    let z=dot(q,dir);
    let r=.16+max(z,0.)*spread;
    let radial=q-z*dir;
    return smoothstep(-.14,.05,z)*exp(-1.8*dot(radial,radial)/(r*r))*
           smoothstep(0.,r,end-along+.18)*.25/(.4+z*z*.24);
}
