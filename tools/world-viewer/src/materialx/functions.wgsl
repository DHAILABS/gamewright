struct GwInputs {
    p:vec3f, object:vec3f, n:vec3f, uv:vec2f, time:f32, params:vec4f, eye:vec3f
}
struct GwLayer {
    coat:vec4f,coat_n:vec4f,spec:vec4f,fibre:vec4f,film:vec4f,trans:vec4f,depth:vec4f,scatter:vec4f,velvet:vec4f
}
struct GwSurface {
    base:vec3f, metal:f32, rough:f32, n:vec3f, glow:vec3f, alpha:f32, ao:f32, layer:GwLayer
}
fn gw_rotate(v:vec2f,a:f32)->vec2f{
    let cs=vec2f(cos(a),sin(a));
    return v.x*cs+v.y*vec2f(-cs.y,cs.x);
}
fn gw_checker(p:vec2f)->f32{return fract(dot(floor(p),vec2f(.5)))*2.;}
fn gw_rgbtohsv(c:vec3f)->vec3f {
    let hi=max(c.x,max(c.y,c.z));
    let d=hi-min(c.x,min(c.y,c.z));
    if d<=1e-8{return vec3f(0.,0.,hi);}
    var h=4.+(c.x-c.y)/d;
    if hi==c.y{h=2.+(c.z-c.x)/d;}
    if hi==c.x{h=(c.y-c.z)/d;}
    return vec3f(fract(h/6.),d/max(hi,.00001),hi);
}
fn gw_hsvtorgb(c:vec3f)->vec3f {
    let f=abs(fract(c.xxx+vec3f(0.,2./3.,1./3.))*6.-3.);
    return c.z*mix(vec3f(1.),saturate(f-1.),c.y);
}
// World-space height gradient. The unit normal is the fallback for a degenerate footprint.
fn gw_bump(p:vec3f,n:vec3f,h:f32,s:f32)->vec3f{
    let x=dpdx(p);
    let y=dpdy(p);
    let a=cross(y,n);
    let b=cross(n,x);
    let det=dot(x,a);
    let dh=dpdx(h)*a+dpdy(h)*b;
    return normalize(n-dh*(sign(det)*s/max(1e-10,abs(det))));
}
fn gw_normalmap(p:vec3f,uv:vec2f,n:vec3f,m:vec3f,s:vec2f)->vec3f{
    let a=cross(dpdy(p),n);
    let b=cross(n,dpdx(p));
    let side=sign(dot(dpdx(p),a));
    let x=a*dpdx(uv.x)+b*dpdy(uv.x);
    let y=a*dpdx(uv.y)+b*dpdy(uv.y);
    let t=m*2.-1.;
    if dot(x,x)<1e-20||dot(y,y)<1e-20{return n;}
    return normalize(side*(normalize(x)*t.x*s.x-normalize(y)*t.y*s.y)+n*t.z);
}
fn gw_hash(p:vec3f)->vec3f {
    var v=fract(p*vec3f(.1031,.1030,.0973));
    v+=dot(v,v.yxz+33.33);
    return fract((v.xxy+v.yxx)*v.zyx);
}
fn gw_grad(q:vec3f,v:vec3f)->f32 {
    return dot(gw_hash(q)*2.-1.,v);
}
fn gw_noise(p:vec3f)->f32 {
    let b=floor(p);
    let f=fract(p);
    let t=f*f*f*(f*(f*6.-15.)+10.);
    let x=vec3f(1.,0.,0.);let y=x.zxy;let z=x.yzx;
    let l=mix(mix(gw_grad(b,f),gw_grad(b+x,f-x),t.x),mix(gw_grad(b+y,f-y),gw_grad(b+x+y,f-x-y),t.x),t.y);
    let u=mix(mix(gw_grad(b+z,f-z),gw_grad(b+x+z,f-x-z),t.x),mix(gw_grad(b+y+z,f-y-z),gw_grad(b+1.,f-1.),t.x),t.y);
    return mix(l,u,t.z)*1.65;
}
fn gw_fbm(p:vec3f,oct:u32,l:f32,d:f32)->f32 {
    var q=p;var a=1.;var sum=0.;
    for(var i=0u;i<oct;i++){sum+=a*gw_noise(q);q*=l;a*=d;}
    return sum;
}
fn gw_worley(p:vec3f,jitter:f32,volume:bool)->f32{
    var nearest=8.;
    let base=floor(p);
    let span=select(0,1,volume);
    for(var z=-span;z<=span;z++){
        for(var y=-1;y<=1;y++){
            for(var x=-1;x<=1;x++){
                let cell=vec3f(f32(x),f32(y),f32(z));
                var d=cell+.5+(gw_hash(base+cell)-.5)*jitter-fract(p);
                if !volume{d.z=0.;}
                nearest=min(nearest,dot(d,d));
            }
        }
    }
    return sqrt(nearest);
}

// Reoriented normal mapping in tangent space. A flat detail leaves the base intact.
fn gw_reorient(base:vec3f,detail:vec3f,weight:f32)->vec3f{
    let t=base+vec3f(0.,0.,1.);
    let u=mix(vec3f(0.,0.,1.),detail,saturate(weight))*vec3f(-1.,-1.,1.);
    if t.z<=1e-6{return base;}
    return normalize(t*dot(t,u)-u*t.z);
}
fn gw_opacity(a:f32,mode:i32,cut:f32)->f32{
    if mode==1{return step(cut,a);}
    return select(saturate(a),1.,mode==0);
}
fn gw_address(q:vec2f,mode:vec2i,size:vec2f,nearest:bool)->vec2f{
    let p=select(q,clamp(q,.5/size,1.-.5/size),mode==vec2i(1));
    let a=select(p,clamp(1.-abs(2.*fract(p*.5)-1.),.5/size,1.-.5/size),mode==vec2i(2));
    return select(a,(floor(a*size)+.5)/size,nearest);
}
fn gw_weights(n:vec3f,k:f32)->vec3f{
    let w=pow(abs(n),vec3f(max(.001,k)));
    return w/max(.0001,dot(w,vec3f(1.)));
}
fn gw_parallax(tex:texture_2d<f32>,s:sampler,c:GwInputs,uv:vec2f,k:f32)->vec2f{
    let a=dpdx(c.p);let b=dpdy(c.p);
    let du=dpdx(uv);let dv=dpdy(uv);
    let det=du.x*dv.y-du.y*dv.x;
    if abs(det)<1e-12||k==0.{return uv;}
    let t=normalize((a*dv.y-b*du.y)*sign(det)+vec3f(1e-12));
    let y=normalize((b*du.x-a*dv.x)*sign(det)+vec3f(1e-12));
    let facing=dot(c.n,c.eye);
    let delta=k*vec2f(dot(t,c.eye),dot(y,c.eye))*smoothstep(.0,.28,facing)/max(.24,facing);
    let start=uv+delta*.5;
    var last=0.;
    for(var i=0;i<12;i++){
        let depth=f32(i)/11.;
        let gap=1.-depth-textureSampleLevel(tex,s,start-depth*delta,0.).r;
        if gap<=0. {
            if i==0{return start;}
            let hit=depth+gap/max(1e-7,last-gap)/11.;
            return start-hit*delta;
        }
        last=gap;
    }
    return start-delta;
}
// Composite thin-film interference, brushed specular, wrap scattering, velvet and dielectric coat.
fn gw_optics(src:vec3f,m:GwSurface,v:vec3f,l:vec3f,through:vec3f)->vec3f{
    if m.layer.depth.w>.5{return gw_strand(m,v,l);}
    let o=m.layer;
    if o.spec.a==0.{return src;}
    let n=m.n;
    let h=normalize(v+l);
    let nv=saturate(dot(n,v));
    let nl=dot(n,l);
    let nh=saturate(dot(n,h));
    let f=pow(1.-nv,5.);
    let f0=pow(abs((o.spec.w-1.)/(o.spec.w+1.)),2.);
    let fres=f0+(1.-f0)*f;
    let t0=normalize(o.fibre.xyz+vec3f(.0001));
    let tang=t0*cos(o.film.w)+cross(n,t0)*sin(o.film.w);
    let line=dot(tang,h);
    let br=exp(-(1.-nh*nh+o.fibre.w*line*line*18.)/(.001+pow(max(.01,m.rough),4.)));
    var lit=src+max(vec3f(-.03),o.spec.rgb*f0-.04)*br*3.;
    lit+=br*abs(o.fibre.w)*mix(o.spec.rgb,m.base,m.metal)*1.6;
    let interference=.5+.5*cos(12.56637*o.film.y*.001*sqrt(max(.001,o.film.z*o.film.z+nv*nv-1.))*vec3f(1.54,1.89,2.26));
    lit+=saturate(o.film.x)*interference*(.19+.9*f);
    let absorption=pow(clamp(o.trans.rgb,vec3f(.0001),vec3f(1.)),vec3f(max(.01,o.depth.x)/max(.0001,o.depth.y)/max(nv,.2)));
    let prism=through+o.depth.z*.12*vec3f(n.x,0.,-n.x);
    lit=mix(lit,prism*absorption*(1.-fres)+o.spec.rgb*fres*(.24+4.*br),saturate(o.trans.w));
    let wrap=saturate((nl+.68)/1.68);
    lit=mix(lit,o.scatter.rgb*(.16+wrap+pow(1.-nv,2.)*.38)+lit*.25,saturate(o.scatter.w));
    lit+=o.velvet.rgb*pow(1.-nv,4.-3.*saturate(o.velvet.w))*(.32+.68*wrap);
    let coat=pow(saturate(dot(o.coat_n.xyz,h)),2./max(.001,o.coat.w*o.coat.w));
    let dielectric=pow(abs((o.coat_n.w-1.)/(o.coat_n.w+1.)),2.);
    return lit+o.coat.rgb*(dielectric+(1.-dielectric)*f)*(.26+6.*coat);
}

// Stochastic tiling on a triangular lattice. Each shared lattice vertex
// selects a stable transform, so adjacent triangles agree along their edge.
fn gw_hextile(tex:texture_2d<f32>,s:sampler,p:vec2f,rotation:f32,angles:vec2f,
    scaling:f32,scales:vec2f,offset:f32,offsets:vec2f,falloff:f32,contrast:f32,coeff:vec3f)->vec4f{
    let q=vec2f(p.x-.57735027*p.y,1.15470054*p.y);
    let f=fract(q);
    let upper=f.x+f.y>1.;
    let cell=floor(q)+select(vec2f(0.),vec2f(1.),upper);
    let sign_axis=select(1.,-1.,upper);
    let bary=select(f,1.-f,upper);
    let weights=vec3f(max(0.,1.-bary.x-bary.y),bary);
    var result=vec4f(0.);
    var total=0.;
    for(var i=0u;i<3u;i++){
        let id=cell+sign_axis*array<vec2f,3>(vec2f(0.),vec2f(1.,0.),vec2f(0.,1.))[i];
        let pivot=vec2f(id.x+.5*id.y,.8660254*id.y);
        let seed=gw_hash(vec3f(id,.57));
        let angle=rotation*radians(mix(angles.x,angles.y,seed.x));
        let stretch=mix(1.,mix(scales.x,scales.y,seed.y),scaling);
        let shift=offset*mix(vec2f(offsets.x),vec2f(offsets.y),seed.zx);
        let uv=gw_rotate((p-pivot)*stretch,angle)+pivot+shift;
        let color=textureSampleLevel(tex,s,fract(uv),0.);
        let lum=saturate(dot(color.rgb,coeff));
        let weight=pow(weights[i],1.+saturate(falloff)*3.)*exp2((lum-.5)*contrast*4.);
        result+=weight*color;
        total+=weight;
    }
    return result/max(.00001,total);
}

// Fibre coefficients are stored in the otherwise unused dielectric layer.
// The three lobes approximate reflection, transmission and internal reflection.
fn gw_melanin(amount:f32,redness:f32,dark:vec3f,red:vec3f)->vec3f{
    let concentration=-log(max(.0001,1.-saturate(amount)));
    let pigment=mix(log(clamp(dark,vec3f(.0001),vec3f(1.))),log(clamp(red,vec3f(.0001),vec3f(1.))),saturate(redness));
    return -pigment*concentration;
}
fn gw_fibre_absorption(color:vec3f,beta:f32)->vec3f{
    let x=saturate(beta);
    let distance=5.969+x*(-.215+x*(2.532+x*(-10.73+x*(5.574+.245*x))));
    let a=log(clamp(color,vec3f(.0001),vec3f(1.)))/max(.01,distance);
    return a*a;
}
fn gw_fibre(n:vec3f,t:vec3f,sigma:vec3f,r:vec3f,tt:vec3f,trt:vec3f,
    br:vec2f,btt:vec2f,btrt:vec2f,ior:f32,cuticle:f32)->GwSurface{
    var layer=GwLayer();
    layer.spec=vec4f(r,max(1.,ior));
    layer.fibre=vec4f(t,cuticle);
    layer.trans=vec4f(tt,0.);
    layer.velvet=vec4f(trt,0.);
    layer.depth=vec4f(btrt,0.,1.);
    layer.film=vec4f(br,btt);
    let attenuation=exp(-2.*sqrt(max(vec3f(0.),sigma)));
    return GwSurface(attenuation,0.,br.x,n,vec3f(0.),1.,1.,layer);
}
fn gw_surface_opacity(s:GwSurface,opacity:f32)->GwSurface{
    var out=s;out.alpha=saturate(opacity);return out;
}
fn gw_strand_lobe(angle:f32,azimuth:f32,width:vec2f)->f32{
    let spread=clamp(width,vec2f(.035),vec2f(1.));
    let x=angle/spread.x;
    return exp(-.5*x*x)*pow(saturate(azimuth),1./spread.y);
}
fn gw_strand(m:GwSurface,v:vec3f,l:vec3f)->vec3f{
    let o=m.layer;
    let t=normalize(o.fibre.xyz+vec3f(.00001));
    let vl=dot(t,v);
    let ll=dot(t,l);
    let az=.5+.5*clamp((dot(v,l)-vl*ll)/sqrt(max(.00001,(1.-vl*vl)*(1.-ll*ll))),-1.,1.);
    let angle=.5*(asin(clamp(vl,-1.,1.))+asin(clamp(ll,-1.,1.)));
    let shift=radians(o.fibre.w);
    let f=pow(abs((o.spec.w-1.)/(o.spec.w+1.)),2.);
    let r=o.spec.rgb*gw_strand_lobe(angle+2.*shift,az,o.film.xy)*f;
    let tt=o.trans.rgb*gw_strand_lobe(angle-shift,1.-az,o.film.zw)*m.base*(1.-f)*(1.-f);
    let trt=o.velvet.rgb*gw_strand_lobe(angle-4.*shift,az,o.depth.xy)*m.base*m.base*f;
    return (r+tt+trt+.28*m.base)*sqrt(max(0.,1.-ll*ll));
}
