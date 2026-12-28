struct Stage { view:vec4f, params:vec4f, options:vec4f }
@group(0) @binding(0) var<uniform> stage:Stage;
@group(0) @binding(1) var paint_map:texture_2d<f32>;
@group(0) @binding(2) var paint_sampler:sampler;
@group(0) @binding(3) var normal_map:texture_2d<f32>;
@group(0) @binding(4) var rough_map:texture_2d<f32>;
@group(0) @binding(5) var occlusion_map:texture_2d<f32>;
@group(0) @binding(6) var glow_map:texture_2d<f32>;
@vertex fn vs(@builtin(vertex_index)i:u32)->@builtin(position) vec4f{
    return vec4f(f32(i&1u)*4.-1.,f32(i>>1u)*4.-1.,0.,1.);
}
// Object coordinates are stable across turntable frames.
fn local(v:vec3f)->vec3f{
    let q=gw_rotate(v.xz,stage.view.w);
    return vec3f(q.x,v.y,q.y);
}
fn model(v:vec3f)->f32{
    let p=local(v);
    let form=i32(stage.options.x);
    let r=length(p.xz);
    if form==1{
        let q=gw_rotate(p.yz,.26);
        return length(vec2f(length(vec2f(p.x,q.x))-.685,q.y))-.318;
    }
    if form==2{
        let y=p.y;
        let radius=.34+.45*exp(-pow(abs((y+.31)*1.52),2.))-.095*exp(-pow(abs((y-.62)*4.5),2.))+.042*exp(-pow(abs((y-.95)*35.),2.));
        let shell=abs(r-radius)-.036;
        return max(max(min(shell,max(y+.92,r-radius)),abs(y)-.98),r-.84)*.66;
    }
    if form==3{
        let q=abs(p)-.595;
        return length(max(q,vec3f(0.)))+min(max(q.x,max(q.y,q.z)),0.)-.155;
    }
    if form==4{
        let q=p.xzy;
        let a=atan2(q.z,q.x);
        let z=gw_rotate(vec2f(length(q.xz)-.63,q.y),1.5*a+.6);
        return (length(vec2f(abs(z.x)-.262,z.y))-.158)*.49;
    }
    if form==6{
        let a=atan2(p.z,p.x);
        return (length(p)-.933-.082*sin(a*14.+p.y*4.)*r)*.49;
    }
    return length(p)-1.;
}
fn field_normal(p:vec3f)->vec3f{
    let e=vec2f(.00045,0.);
    return normalize(vec3f(model(p+e.xyy)-model(p-e.xyy),model(p+e.yxy)-model(p-e.yxy),model(p+e.yyx)-model(p-e.yyx)));
}
fn shadow(p:vec3f,n:vec3f,light:vec3f)->f32{
    var occ=1.;var t=.025;
    for(var j=0;j<13;j++){
        let h=model(p+n*.008+light*t);
        occ=min(occ,5.*h/t);
        t+=max(.04,h);
        if t>2.||occ<.01{break;}
    }
    return saturate(occ);
}
fn enclosure(p:vec3f,n:vec3f)->f32{
    var oc=0.;
    for(var i=1;i<=5;i++){
        let d=.018*f32(i*i);
        oc+=saturate(1.-model(p+n*d)/d);
    }
    return max(.12,1.-oc*.195);
}
fn boxlight(v:vec3f,center:vec3f,wide:vec2f,r:f32)->f32{
    let z=normalize(center);
    let x=normalize(cross(vec3f(0.,1.,0.),z));
    let y=cross(z,x);
    let d=abs(vec2f(dot(x,v),dot(y,v)))-wide;
    let softness=.012+r*r*.75;
    let f=1.-smoothstep(-softness,softness,max(d.x,d.y));
    return f*smoothstep(.05,.45,dot(v,z))/(1.+r*r*8.);
}
fn light(n:vec3f,v:vec3f,m:GwSurface,ao:f32,key:f32)->vec3f{
    let l=normalize(vec3f(-.65,.82,.52));
    let fill=normalize(vec3f(1.,.38,-.45));
    let dir=reflect(-v,n);
    let rough=clamp(m.rough,.045,1.);
    let mtl=saturate(m.metal);
    let nv=saturate(dot(n,v));
    let warm=vec3f(1.,.87,.7);
    let cool=vec3f(.52,.77,1.);
    let diff=ao*(mix(vec3f(.15,.115,.10),vec3f(.4,.5,.68),saturate(.55+.45*n.y))
        +warm*key*max(0.,dot(n,l))*1.44+cool*max(0.,dot(n,fill))*.55);
    var env=mix(vec3f(.028,.023,.026),vec3f(.44,.57,.74),smoothstep(-.15-rough*.3,.58,dir.y));
    env+=vec3f(.13,.12,.14)*(1.-smoothstep(-.5,-.12,dir.y));
    env+=warm*boxlight(dir,vec3f(-.74,.95,.35),vec2f(.64,.14),rough)*6.*key;
    env+=warm*boxlight(dir,vec3f(-.86,.52,.45),vec2f(.60,.025),rough)*4.*key;
    env+=cool*boxlight(dir,vec3f(1.,.32,-.55),vec2f(.14,.74),rough)*5.;
    env+=cool*boxlight(dir,vec3f(-.52,.26,-.92),vec2f(.32,.55),rough)*3.;
    env+=vec3f(1.,.58,.24)*boxlight(dir,vec3f(.22,-.67,-.86),vec2f(.6,.1),rough)*1.7;
    env+=warm*pow(saturate(dot(dir,l)),mix(270.,7.,rough))*key*2.;
    let f0=mix(vec3f(.04),max(m.base,vec3f(0.)),mtl);
    let f=f0+(1.-f0)*pow(1.-nv,5.)*(1.-.7*rough);
    return mix(m.base*diff*(1.-mtl),env*ao,f)+m.glow;
}
fn tone(v:vec3f)->vec3f{
    let c=max(vec3f(0.),v);
    return saturate((c*(2.51*c+.03))/(c*(2.43*c+.59)+.14));
}
@fragment fn fs(@builtin(position)pixel:vec4f)->@location(0) vec4f {
    let res=stage.view.xy;
    let screen=pixel.xy/res;
    let st=(pixel.xy-.5*res)*vec2f(1.,-1.)/min(res.x,res.y);
    let form=i32(stage.options.x);
    let flat=form==5||form>=8;
    let eye=vec3f(0.,1.26,5.7);
    let f=normalize(-eye);
    let ray=normalize(f+vec3f(st.x,-st.y*f.z,st.y*f.y)*.434/stage.options.y);
    var dist=3.97;
    for(var i=0;i<112 && !flat;i++){
        let d=model(eye+ray*dist);
        if d<.00029||dist>7.6{break;}
        dist+=d;
    }
    let hit=dist<7.6;
    let point=eye+ray*min(dist,7.6);
    let n=field_normal(point);
    var p=local(point);
    var uv=vec2f(.5+atan2(p.x,p.z)/6.283185,.5-asin(clamp(p.y,-1.,1.))/3.141593);
    if form==2{uv.y=.5-.5*p.y;}
    if flat {p=vec3f(st*2.,0.);uv=screen;}
    let m=gw_material(GwInputs(select(point,p,flat),p,select(local(n),vec3f(0.,0.,1.),flat),uv,stage.view.z,stage.params,local(-ray)));
    if form==8{return vec4f(m.base,saturate(m.alpha));}
    if form==9||form==10{
        let raw=saturate(select(vec3f(m.ao,m.rough,m.metal),m.n*.5+.5,form==9));
        // Undo the color attachment's sRGB encoding for data maps.
        return vec4f(select(pow((raw+.055)/1.055,vec3f(2.4)),raw/12.92,raw<=vec3f(.04045)),1.);
    }
    if form==11{return vec4f(m.glow,1.);}
    if form==7{return vec4f(tone(goblet(eye,ray,st,m)),1.);}
    if flat{return vec4f(m.base+m.glow,1.);}
    let ambient=vec3f(.075,.105,.155);
    let orient=vec2f(st.x+.34,st.y-.16);
    var sky=ambient*(.17+.61*exp(-1.7*dot(orient,orient)));
    let floor_y=select(-1.065,-.78,form==3);
    let floorp=eye+ray*(floor_y-eye.y)/min(-.0001,ray.y);
    let d=length(floorp.xz);
    let projected=length(floorp.xz-vec2f(.33,-.24));
    sky+=vec3f(.042,.048,.066)*exp(-d*.56);
    sky*=1.-.71*exp(-projected*projected*1.56);
    sky*=1.-.84*exp(-d*d*4.);
    sky*=1.-.62*smoothstep(.1,.92,length(st));
    if !hit{return vec4f(tone(sky),1.);}
    let q=gw_rotate(m.n.xz,-stage.view.w);
    let normal=normalize(vec3f(q.x,m.n.y,q.y));
    let occ=enclosure(point,n)*(.32+.68*smoothstep(floor_y-.07,floor_y+.48,point.y));
    let key=shadow(point,n,normalize(vec3f(-.65,.82,.52)));
    let surface=light(normal,-ray,m,occ*saturate(m.ao),key);
    var back=vec3f(0.);
    var mat=m;
    if m.layer.trans.a>0.{
        let path=transmitted(point,normal,ray,clamp(m.layer.spec.a,1.001,3.));
        back=mix(path.rgb,vec3f(.32,.41,.57),saturate(m.rough*m.rough));
        mat.layer.depth.x*=path.a;
    }
    var shaded=gw_optics(surface,mat,local(-ray),local(normalize(vec3f(-.65,.82,.52))),back);
    shaded+=mat.layer.trans.a*crystal_env(reflect(ray,normal))*(.054+.84*pow(1.-saturate(dot(normal,-ray)),5.));
    return vec4f(tone(mix(sky,shaded,saturate(m.alpha))),1.);
}

// Glass study. Intersect the curved bowl, its clipped liquid volume and the free surface.
fn crystal_env(d:vec3f)->vec3f{
    var c=mix(vec3f(.055,.036,.03),vec3f(.86,.96,1.1),smoothstep(-.34,.55,d.y));
    c+=vec3f(1.,.8,.6)*boxlight(d,vec3f(-.85,.25,.46),vec2f(.15,.82),.12)*7.;
    c+=vec3f(.65,.86,1.)*boxlight(d,vec3f(.92,.4,-.5),vec2f(.085,.69),.1)*9.;
    c+=vec3f(.94,.72,.49)*boxlight(d,vec3f(-.9,.35,-.46),vec2f(.04,.73),.1)*6.;
    return c;
}
// Trace back faces of the same implicit shape, including internal reflection.
// The returned alpha is optical path length in model units.
fn transmitted(entry:vec3f,n:vec3f,ray:vec3f,ior:f32)->vec4f{
    var d=refract(ray,n,1./ior);
    var p=entry;
    var path=0.;
    for(var bounce=0;bounce<3;bounce++){
        var t=.003;
        for(var i=0;i<68;i++){
            let dist=-model(p+d*t);
            if dist<.0002||t>3.{break;}
            t+=dist*.87;
        }
        p+=d*t;
        path+=t;
        let inward=-field_normal(p);
        let outdir=refract(d,inward,ior);
        if dot(outdir,outdir)>.5{
            let line=smoothstep(-.055,.13,outdir.y);
            var c=mix(vec3f(.023,.016,.02),vec3f(.19,.29,.45),line);
            c+=crystal_env(outdir)*(.05+.32*line);
            c+=vec3f(.87,.52,.24)*boxlight(outdir,vec3f(.22,-.67,-.86),vec2f(.6,.1),.026);
            return vec4f(c,path);
        }
        d=reflect(d,inward);
    }
    return vec4f(.018,.023,.038,path);
}
fn glass_shape(x:vec3f)->f32{
    let q=x-vec3f(0.,.523,0.);
    let shell=abs(length(q*vec3f(1.,.87,1.))-.65)-.008;
    let stem=length(x.xz)-.035-.072*exp(-18.*abs(x.y+.907))-.064*exp(-22.*abs(x.y+.23));
    let foot=length(vec2f(length(x.xz),8.*(x.y+.953)))-.464;
    return min(max(q.y-.428,shell),min(max(abs(x.y+.58)-.378,stem),foot*.125));
}
fn goblet(eye:vec3f,ray:vec3f,st:vec2f,m:GwSurface)->vec3f{
    let light=normalize(vec3f(-.54,.4,.75));
    let plane=eye+ray*(-1.01-eye.y)/min(ray.y,-.0001);
    let grain=.042*gw_noise(plane*vec3f(1.6,0.,35.));
    var back=mix(vec3f(.085,.13,.205),vec3f(.62,.46,.32),(1.-smoothstep(-.65,.15,st.y)));
    back+=vec3f(.67,.65,.53)*exp(-7.*dot(st-vec2f(-.17,.12),st-vec2f(-.17,.12)));
    back+=grain*(1.-smoothstep(-.42,.06,st.y));
    back*=1.-.64*exp(-3.*dot(plane.xz,plane.xz));
    var t=4.7;
    for(var i=0;i<120;i++){let d=glass_shape(eye+t*ray);if d<.00022||t>7.25{break;}t+=d;}
    if t>7.25 || glass_shape(eye+t*ray)>.001{return back;}
    let x=eye+ray*t;
    let k=vec2f(.00015,0.);
    let n=normalize(vec3f(glass_shape(x+k.xyy)-glass_shape(x-k.xyy),glass_shape(x+k.yxy)-glass_shape(x-k.yxy),glass_shape(x+k.yyx)-glass_shape(x-k.yyx)));
    let front=crystal_env(reflect(ray,n));
    let nv=abs(dot(n,ray));
    let refl=.038+.87*pow(1.-nv,4.);
    var col=mix(back*.88,crystal_env(refract(ray,n,.66)),.48);
    if x.y<-.20{col=mix(vec3f(.04,.025,.02),crystal_env(reflect(ray,n)),.25+.75*pow(abs(n.x),4.));}
    let center=vec3f(0.,.523,0.);
    let level=.49;
    let surface=eye+(level-eye.y)/min(-.0001,ray.y)*ray;
    let top=length(surface.xz)<.637 && surface.z<x.z+.02;
    if (x.y>-.212 && x.y<level)||top{
        let q=(x-center)*vec3f(1.,.87,1.);
        let path=select(max(.02,-2.*dot(q,ray)),.62*sqrt(max(.0,1.-dot(surface.xz,surface.xz)/.42)),top);
        var s=m;
        s.n=select(n,vec3f(0.,1.,0.),top);
        s.layer.depth.x*=max(.02,path);
        let incoming=mix(back*1.4,crystal_env(refract(ray,n,1./max(1.,s.layer.spec.w))),.34);
        let tint=select(.66+.25*dot(n,light),1.,top);
        col=gw_optics(m.base*tint,s,-ray,light,incoming);
        let beer=pow(max(vec3f(.00005),m.layer.trans.rgb),vec3f(1.65*path/max(m.layer.depth.y,.01)));
        let scatter=m.layer.scatter.rgb*(.65+.33*dot(s.n,light)+.23*pow(1.-abs(dot(s.n,ray)),2.));
        col=mix(col,incoming*beer+.013*front,saturate(s.layer.trans.a));
        col=mix(col,scatter,saturate(s.layer.scatter.a));
        if top {col+=vec3f(.07,.09,.11)+.26*front*smoothstep(.6,.639,length(surface.xz));}
        if abs(x.y-level)<.006{col+=.24*front;}
    }
    if x.y>.938||abs(x.y+.95)<.013{col+=front*.19;}
    return mix(col,front,refl)+vec3f(.026)*pow(1.-nv,2.);
}
