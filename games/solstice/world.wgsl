struct Uniforms {
 vp:mat4x4f, sun:mat4x4f, eye:vec4f, forward:vec4f, right:vec4f, light:vec4f, player:vec4f, origin:vec4f, aim:vec4f, events:vec4f, tracks:array<vec4f,28>,garden_vp:mat4x4f,portal_map:mat4x4f,portal_plane:vec4f,aperture:vec4f
}
@group(0) @binding(0) var<uniform> u:Uniforms;
@group(0) @binding(1) var shadows:texture_depth_2d;
@group(0) @binding(2) var linear_sampler:sampler;
@group(0) @binding(3) var opaque:texture_2d<f32>;
@group(0) @binding(4) var depth:texture_depth_2d;
@group(0) @binding(5) var lake:texture_2d<f32>;
@group(0) @binding(6) var garden_color:texture_2d<f32>;
@group(0) @binding(7) var garden_depth:texture_depth_2d;
const pi=3.14159265;
const up=vec3f(0.,1.,0.);
const pale=vec3f(.69,.86,1.);
const cyan=vec3f(.042,1.39,2.18);
const fire=vec3f(2.27,.384,.038);
fn dawn()->f32{return smoothstep(.25,4.6,u.events.w);}
fn gw_ctx(p:vec3f,n:vec3f,uv:vec2f,s:f32)->GwInputs{
 return GwInputs(p,p,n,uv,u.eye.w,vec4f(s,0.,0.,0.),normalize(u.eye.xyz-p));
}
fn light_color()->vec3f{return mix(vec3f(1.18,.645,.39),vec3f(1.52,1.09,.57),dawn());}
fn shade(p:vec3f)->f32{
 let q=(u.sun*vec4f(p,1.)).xyz;
 let size=textureDimensions(shadows);
 let off=(q.xy*vec2f(.5,-.5)+.5)*vec2f(size)-.5;
 let uv=vec2i(floor(off));let d=fract(off);
 if any(uv<vec2i(0))||any(uv>=vec2i(size)-1){return 1.;}
 let r=vec4f(textureLoad(shadows,uv,0),textureLoad(shadows,uv+vec2i(1,0),0),textureLoad(shadows,uv+vec2i(0,1),0),textureLoad(shadows,uv+vec2i(1),0));
 let v=smoothstep(vec4f(q.z-.0021),vec4f(q.z-.00045),r);
 return mix(mix(v.x,v.y,d.x),mix(v.z,v.w,d.x),d.y);
}
fn sky(dir:vec3f)->vec3f{
 let x=max(.01,dir.y);
 let d=normalize(vec3f(-.45,.37,.83));
 let sun=max(0.,dot(d,dir));
 let hue=mix(vec3f(.76,.414,.33),vec3f(1.82,1.16,.62),dawn());
 let blue=mix(vec3f(.018,.054,.174),vec3f(.064,.28,.55),dawn());
 var c=mix(hue,blue,smoothstep(-.14,.51,x));
 let p=dir/(x+.13);
 let n=gw_fbm(p*2.5+vec3f(u.eye.w*.018,0.,0.),4u,2.15,.45);
 c+=smoothstep(-.1,.9,n)*mix(vec3f(.25,.14,.18),vec3f(.31,.29,.25),dawn())*smoothstep(0.,.38,x);
 let bend=.35+.08*sin(4.*dir.x+dir.z*5.+sin(dir.x*5.+u.eye.w*.24));
 let aurora=exp(-abs(dir.y-bend)*13.)*(.33+.47*gw_noise(vec3f(p.x*34.,dir.z*18.,n*1.5))+n*.14)*smoothstep(-.1,.4,x);
 c+=vec3f(.057,.73,.59)*aurora*(1.-dawn());
 c+=pow(sun,14.)*vec3f(.98,.44,.23)+pow(sun,250.)*vec3f(1.4,.8,.32);
 c+=smoothstep(.9981,.9985,sun)*vec3f(6.,3.,1.);
 c+=step(.9975,gw_hash(floor(dir*428.)).r)*smoothstep(.27,.59,x)*pale;
 return c;
}
fn ray(uv:vec2f)->vec3f{
 let st=uv*vec2f(2.,-2.)+vec2f(-1.,1.);
 return normalize(u.forward.xyz+u.forward.w*(u.right.xyz*st.x*u.right.w+cross(u.forward.xyz,u.right.xyz)*st.y));
}
struct Full{@builtin(position) clip:vec4f,@location(0) uv:vec2f}
@vertex fn full(@builtin(vertex_index)i:u32)->Full{
 let p=vec2f(f32((i<<1u)&2u),f32(i&2u));
 return Full(vec4f(p*2.-1.,.999999,1.),vec2f(p.x,1.-p.y));
}
@fragment fn horizon(v:Full)->@location(0) vec4f{return vec4f(sky(ray(v.uv)),1.);}
struct Raw{@location(0) p:vec3f,@location(1) n:vec3f,@location(2) c:vec3f,@location(3) kind:f32}
struct Geo{@builtin(position) clip:vec4f,@location(0) p:vec3f,@location(1) n:vec3f,@location(2) c:vec3f,@location(3) @interpolate(flat) kind:f32}
fn freeze(p:vec3f)->f32{return smoothstep(0.,.035,u.light.w)*(1.-smoothstep(-.68,.63,distance(p.xz,vec2f(0.,19.))+.27*sin(p.x*4.)-u.light.w*25.))*(1.-dawn()*smoothstep(2.5,6.,abs(p.x)));}
// Heat moves through the seal from the impact, long before the last facets collapse.
fn heat_front(p:vec3f)->f32{
 let d=length((p-vec3f(0.,1.62,39.6))*vec3f(.79,.91,1.24));
 return d*.39+.13*gw_noise(p*3.8)-u.events.z;
}
fn fissures(p:vec3f)->f32{
 let w=p*vec3f(1.6,1.2,1.6);
 let v=abs(gw_noise(w)+.19*gw_noise(w*3.12)+.055*gw_noise(w*8.));
 return 1.-smoothstep(.012,.064,v);
}
fn move_point(a:Raw)->vec3f{
 var p=a.p;
 if a.kind==7.{
    let heat=u.events.z-abs(p.x)*.27;
    let slump=smoothstep(.33,1.52,heat);
    let bend=sin(p.x*4.+p.z*7.);
    p.x+=p.y*(.087*bend+.115*sign(p.x))*slump;
    p.z+=p.y*.09*slump*bend;
    p.y=mix(p.y,.27,slump);
 }
 if a.kind==2.||a.kind==13.{
   p+=sway(gw_ctx(p,a.n,p.xz,0.)).base*select(.57,1.24,a.kind==13.);
 }
 return p;
}
@vertex fn solid(a:Raw)->Geo{
 let p=move_point(a);
 return Geo(u.vp*vec4f(p,1.),p,a.n,a.c,a.kind);
}
@vertex fn shadow(a:Raw)->Geo{
 let p=move_point(a);
 return Geo(u.sun*vec4f(p,1.),p,a.n,a.c,a.kind);
}
fn vanishing(v:Geo)->f32{
 let t=select(u.events.x,u.events.z,v.kind==7.);
 return v.p.y*.206+.44*gw_noise(v.p*3.9)+.35-t*.91;
}
fn evaporated(v:Geo)->bool{
 if u.events.w>0.&&v.p.z>u.aperture.z+.002&&u.eye.z>=u.aperture.z{return true;}
 if v.kind==6.{return vanishing(v)<0.;}
 if v.kind==7.{return u.events.z>2.68 || (u.events.z>.45&&heat_front(v.p)<-.76-.16*gw_noise(v.p*6.));}
 if v.kind==8.{return u.events.w<0. || length(v.p.xy-vec2f(0.,2.72))<smoothstep(.46,2.03,u.events.w)*u.aperture.w;}
 return false;
}
@fragment fn cast_shadow(v:Geo){if evaporated(v){discard;}}
fn orb()->vec3f{
 let t=saturate(u.aim.w/.58);
 return mix(u.origin.xyz,u.aim.xyz,t)+up*.85*sin(t*pi);
}
fn magic()->vec3f{return select(cyan,fire,u.origin.w==1.);}
fn pulse()->f32{return smoothstep(0.,.23,u.aim.w)*(1.-smoothstep(.72,2.15,u.aim.w));}
fn fog(c:vec3f,p:vec3f)->vec3f{
 let vec=p-u.eye.xyz;
 let d=length(vec);
 let skyward=max(0.,dot(normalize(vec),normalize(vec3f(-.53,.38,.91))));
 let sunset=mix(vec3f(.43,.45,.62),vec3f(.71,.69,.57),dawn());
 let air=sunset+pow(skyward,4.)*vec3f(.41,.23,.06);
 let amount=1.-exp(-max(d-3.,0.)*(.0109-.004*dawn()));
 return mix(c,air,amount);
}
fn lamp(p:vec3f,z:f32)->f32{
 let v=vec3f(abs(p.x)-2.83,p.y-1.67,p.z-z);
 return 1./(1.+dot(v,v)*2.);
}
@fragment fn paint(v:Geo,@builtin(front_facing)front:bool)->@location(0) vec4f{
 let p=v.p;let k=v.kind;let dir=normalize(u.eye.xyz-p);
 var n=normalize(v.n);
 if dot(n,dir)<0.{n=-n;}
 let t=u.eye.w;
 let l=u.light.xyz;
 let s=shade(p+n*.029);
 let ndl=saturate(dot(l,n));
 let rim=pow(1.-saturate(dot(n,dir)),3.);
 var base=patina(gw_ctx(v.c,n,p.xz,dawn())).base;
 var glow=vec3f(0.);
 let clear=dawn();
 if k==1.{
    let dist=abs(p.x-sin(.42*p.z));
    let snow=mix(.27,.79,smoothstep(.62,1.83,dist))+.11*sin(t*.22+.17*p.z)-clear*.54;
    base=soil(gw_ctx(p,n,p.xz,snow)).base;
    let paving=vec2f(p.x+.45*floor(p.z*1.58),p.z*1.58);
    let cracks=abs(fract(paving)-.5);
    base*=1.-.23*(1.-smoothstep(1.,1.8,dist))*smoothstep(.443,.495,max(cracks.x,cracks.y));
    base*=.85+.15*gw_hash(floor(p*24.)).r;
    if abs(p.z-u.player.z)<30. && abs(p.x)<8.{
        for(var i=0;i<28;i++){
            let q=(u.tracks[i].xz-p.xz)*vec2f(1.65,1.);
            base*=.46+.54*smoothstep(.105,.189,length(q));
        }
    }
    base*=.51+.49*smoothstep(0.,.85,distance(p.xz,u.player.xz));
    if abs(p.z-39.6)<3.5 && u.events.z>0.{
        let d=length((p.xz-vec2f(0.,39.6))*vec2f(.59,1.));
        let size=2.62*smoothstep(.05,2.4,u.events.z);
        let pool=1.-smoothstep(size-.22,size+.06,d+.32*gw_noise(p*3.7));
        let rings=sin(24.*d-12.*t+gw_noise(p*6.));
        let ripple=pow(saturate(rings),8.)*(1.-smoothstep(1.,5.,u.events.z));
        base=mix(base,vec3f(.013,.088,.112),pool);
        glow+=pool*(mix(vec3f(.047,.084,.14),vec3f(.32,.55,.74),rim)+ripple*cyan*.29+fire*.27*exp(-abs(d-size+.25)*6.)*(1.-smoothstep(1.,3.,u.events.z)));
    }
    if p.y<.082{base*=vec3f(.26,.65,.68);}
 }
 if k==6.{
    let burn=saturate((u.events.x+.01)*1.33+.27*gw_noise(p*3.));
    glow+=fire*burn*(.18+.92*smoothstep(.1,.9,gw_noise(p*vec3f(4.,2.,4.)-up*t*4.)));
 }
 if k==2.{
    if base.r>.3{
        base=mix(base,vec3f(.021,.17,.087),smoothstep(.21,.96,clear+.16*gw_hash(floor(p)).x));
        base*=.77+.23*smoothstep(0.,6.,p.y);
    }
 }
 if k==3.{glow+=vec3f(1.,.67,.15)*(.14+.52*rim+pow(max(0.,dot(n,normalize(dir+l))),16.)*s);}
 if k==4.||k==5.{glow=base*select(3.9,1.32,k==5.)*(.965+.035*sin(t*9.+p.x));}
 if k==14.{glow=cyan*.85;}
 if k==6.{
    let e=vanishing(v);
    glow+=fire*(1.-smoothstep(.01,.22,e));
 }
 if k==7.{
    let v0=heat_front(p);
    let flash=smoothstep(-.4,.1,-v0)*smoothstep(-.76,-.22,v0);
    let leak=smoothstep(.0,.5,-v0);
    let crack=fissures(p);
    let bead=gw_noise(p*vec3f(24.,3.,22.)+up*t*4.);
    let wet=smoothstep(.48,.86,bead);
    let glaze=pow(saturate(dot(reflect(-dir,n),l)),36.);
    base=mix(vec3f(.006,.048,.18),vec3f(.14,.52,.73),.55+.45*sin(p.y*1.76+n.x*4.));
    base*=1.-.62*leak;
    glow+=vec3f(.026,.31,.51)*(.27+rim*2.+crack*.46+glaze*2.5);
    glow+=crack*(vec3f(.16,1.,2.6)*exp(-abs(v0-.19)*6.)+vec3f(4.2,1.12,.21)*flash);
    glow+=vec3f(.95,.14,.039)*flash*(.24+.84*wet);
    glow+=vec3f(.35,1.35,1.45)*(rim+wet+.9)*smoothstep(.53,.86,-v0);
    glow+=wet*(.28+leak)*pale;

 }
 if k==8.{
    let q=p.xy-vec2f(0.,2.72);
    glow=seal(gw_ctx(p,n,q*.65,0.)).base+cyan*pow(length(q)*.423,7.);
    glow*=smoothstep(.0,.37,u.events.w);
 }
 if k==11.{base*=.68+.35*abs(sin(p.y*32.));}
 let sunlit=light_color()*ndl*s;
 let bounce=mix(vec3f(.09,.081,.126),vec3f(.213,.307,.56),saturate(n.y*.47+.53));
 let kick=vec3f(.71,.39,.216)*rim*max(0.,dot(-l,dir));
 let lantern=lamp(p,0.)+lamp(p,5.)+lamp(p,11.5)+lamp(p,15.)+lamp(p,37.6)+lamp(p,42.)+lamp(p,47.);
 let firelight=fire*.72*lantern+magic()*pulse()*1.45/(.66+dot(p-orb(),p-orb())*.28);
 var rgb=base*(sunlit+bounce+firelight+kick)+glow;
 if k==13. || k==12.{rgb+=light_color()*.19*s;}
 return vec4f(fog(rgb,p),1.);
}
@vertex fn sea(a:Raw)->Geo{
 let p=a.p+wave(gw_ctx(a.p,up,a.p.xz,0.)).base*(1.-freeze(a.p));
 return Geo(u.vp*vec4f(p,1.),p,a.n,a.c,a.kind);
}
fn zeye(z:f32)->f32{return .07/(1.-z*.9996);}
fn sample_scene(st:vec2f)->vec3f{return textureSampleLevel(opaque,linear_sampler,st,0.).rgb;}
@fragment fn water(v:Geo)->@location(0) vec4f{
 let p=v.p;
 let n=normalize(cross(dpdy(p),dpdx(p)));
 let st=v.clip.xy/vec2f(textureDimensions(opaque));
 let own=zeye(v.clip.z);
 let h=zeye(textureLoad(depth,vec2i(v.clip.xy),0))-own;
 if h<0.{discard;}
 let ice=freeze(p);let t=u.eye.w;
 let view=normalize(u.eye.xyz-p);
 let ripple=p*vec3f(1.7,1.,2.3);
 let q=mix(gw_noise(ripple+t*.41),gw_noise(ripple),ice);
 let wobble=(n.xz*.076+vec2f(q*.016))*(1.-ice);
 let path=st+wobble*saturate(h);
 let bed=sample_scene(select(st,path,zeye(textureLoad(depth,vec2i(path*vec2f(textureDimensions(depth))),0))>own));
 let deep=mix(vec3f(.018,.34,.33),vec3f(.003,.073,.165),smoothstep(.05,3.,h));
 let slope=normalize(select(n,-n,n.y<0.)+vec3f(q*.18*(1.-ice),0.,0.));
 let rd=reflect(-view,slope);
 var reflected=mix(vec3f(.31,.47,.67),vec3f(.05,.19,.37),saturate(rd.y));
 let probe=p+rd*12.;
 let uv=u.vp*vec4f(probe,1.);
 let sc=uv.xy/uv.w*vec2f(.5,-.5)+.5+wobble;
 if all(sc>vec2f(0.))&&all(sc<vec2f(1.))&&sc.y<st.y{reflected=mix(reflected,sample_scene(sc),.74);}
 let spec=pow(max(0.,dot(rd,u.light.xyz)),62.);
 var rgb=mix(mix(bed,deep,1.-exp(-h*.96)),reflected,.21+.54*pow(1.-max(0.,dot(slope,view)),3.));
 rgb+=light_color()*spec*1.9;
 let foam=(1.-smoothstep(.02,.36,h+.14*q))*(.5+.5*sin(h*24.+q*3.-t*3.));
 rgb+=vec3f(.58,.78,.84)*foam;
 let veins=1.-smoothstep(0.,.051,abs(gw_noise(p*1.34)+gw_noise(p*4.)*.18));
 let frost=mix(vec3f(.038,.205,.42),vec3f(.37,.755,1.),.5+.4*q);
 rgb=mix(rgb,frost*.54+reflected*.24+veins*vec3f(.24,.58,.83),ice);
 rgb*=.49+.51*shade(p+up*.08);
 rgb+=4.*ice*(1.-ice)*cyan;
 rgb*=.64+.36*smoothstep(.02,.94,distance(p.xz,u.player.xz));
 for(var i=0;i<28;i++){
    let footprint=(u.tracks[i].xz-p.xz)*vec2f(1.6,1.);
    rgb+=ice*vec3f(.08,.26,.38)*(1.-smoothstep(.09,.166,length(footprint)));
 }
 rgb+=magic()*pulse()*.43*exp(-distance(p,orb())*.38);
 return vec4f(fog(rgb,p),1.);
}

struct Fx{@builtin(position) clip:vec4f,@location(0) uv:vec2f,@location(1) c:vec3f,@location(2) plume:f32}
@vertex fn flakes(@builtin(vertex_index)i:u32)->Fx{
 let id=i/6u;
 let r=gw_hash(vec3f(f32(id),18.,76.));
 let phase=gw_hash(vec3f(f32(id)+13.,11.,6.));
 let t=u.eye.w;
 let q=vec2f(f32((0x32u>>(i%6u))&1u),f32((0x1cu>>(i%6u))&1u))*2.-1.;
 let span=vec3f(26.,14.,26.);
 var center=u.eye.xyz+(fract(r+vec3f(t*.064,-t*(.09+.09*phase.x),t*.024)-u.eye.xyz/span)-.5)*span;
 center.x+=sin(phase.z*26.+t*2.)*.23;
 var shape=vec2f(1.);var plume=0.;
 var scale=.012+phase.z*.035;
 var color=mix(pale*1.18,vec3f(1.93,.69,.14),dawn())*smoothstep(.88,2.8,distance(center,u.eye.xyz))*(1.-.67*dawn());
 if id>=2700u{
    let age=u.aim.w;
    let impact=age-.58;
    let life=phase.x*1.38+.6;
    let a=r.x*6.283;
    let outwards=vec3f(cos(a),0.,sin(a));
    let radius=1.3+4.*r.y;
    let progress=saturate(impact/life);
    center=u.aim.xyz+outwards*radius*progress+up*(.08+r.z*3.6*sin(progress*pi));
    scale=(.035+.076*phase.z)*(1.-progress);
    color=select(ember(gw_ctx(center,up,q,progress)).base,cyan*2.,u.origin.w!=1.)*step(0.,impact)*(1.-progress);
    if id>=3300u{
        let tau=(age-r.y*.37)/.58;
        let s=saturate(tau);
        center=mix(u.origin.xyz,u.aim.xyz,s)+up*.85*sin(s*pi);
        center+=vec3f(cos(a),sin(a),0.)*.36*r.y;
        color=magic()*.56*step(0.,tau)*(1.-smoothstep(.94,1.18,tau));
        scale=.066+.1*phase.z;
    }
    if id>=3550u{
        let radius2=select(3.8,13.,u.origin.w==2.);
        center=u.aim.xyz+outwards*(.12+min(1.,progress)*radius2)+up*.06;
        center.y=select(.54,.15,u.origin.w==2.);
        color=magic()*step(0.,impact)*(1.-progress)*2.;
        scale=.115;
    }
    if id>=3900u{
        let s=fract(phase.y+t*.34);
        center=vec3f((r.y-.5)*5.,s*4.,49.+1.8*phase.x);
        let lift=smoothstep(.52,2.35,u.events.w);
        center+=lift*vec3f(6.*(r.z-.5),r.x*8.,3.*r.y);
        color=mix(cyan*4.,vec3f(4.,1.52,.16),lift)*sin(pi*s)*smoothstep(.01,.41,u.events.w)*(1.-.85*lift);scale=.05;
    }
 }
 if id>=4200u{
    let at=(r.x-.5)*7.3;
    let age=u.events.z-abs(at)*.29-phase.x*.83;
    let s=saturate(age/1.78);
    center=vec3f(at+.73*s*s, .55+2.6*s+.51*r.z,38.82+phase.z*1.2);
    scale=(.31+.54*s)*(.55+r.y);
    color=mix(vec3f(.17,.31,.46),vec3f(.63,.41,.21),phase.y)*.43*sin(pi*s);
    plume=1.;
    if id>=4272u{
       let fall=saturate(age/.85);
       let height=.65+r.z*2.6;
       center=vec3f(at+phase.z*fall*.51,.45+height*(1.-fall*fall),38.4+phase.y*1.6);
       shape=vec2f(.48,1.+fall*4.);scale=.027+r.y*.026;
       color=mix(vec3f(1.85,.6,.24),pale*2.,fall)*sin(pi*fall);
       plume=0.;
       if id>=4620u{
          let a=saturate((age-.63)/.78);
          center+=vec3f((phase.y-.5)*a*1.7,.23*sin(pi*a),-a*r.z);
          center.y=.5+sin(pi*a)*.39*r.z;
          shape=vec2f(1.);color=pale*1.9*sin(pi*a);
       }
    }
    if age<=0.||age>=1.78{scale=0.;}
 }
 let p=center+(shape.x*q.x*u.right.xyz+shape.y*q.y*cross(u.forward.xyz,u.right.xyz))*scale;
 return Fx(u.vp*vec4f(p,1.),q,color,plume);
}
@fragment fn fx(v:Fx)->@location(0)vec4f{
 let d=textureLoad(depth,vec2i(v.clip.xy),0);
 let fade=saturate((zeye(d)-zeye(v.clip.z))*5.);
 let g=saturate(1.-dot(v.uv,v.uv));
 var softness=1.;
 if v.plume>.5{softness=saturate(.52+gw_fbm(vec3f(v.uv*2.5+vec2f(.0,-u.eye.w*1.2),u.eye.w*.36),3u,2.1,.5));}
 return vec4f(g*g*fade*v.c*softness,0.);
}
fn composite(uv:vec2f)->vec3f{
 let overlay=textureSampleLevel(lake,linear_sampler,uv,0.);
 return sample_scene(uv)*(1.-overlay.w)+overlay.rgb;
}
fn filmic(c:vec3f)->vec3f{
 let x=max(vec3f(0.),c);
 return saturate((x*(2.51*x+.03))/(x*(2.43*x+.59)+.14));
}
@fragment fn finish(v:Full)->@location(0) vec4f{
 let st=v.uv;let t=u.eye.w;
 let z=zeye(textureLoad(depth,vec2i(v.clip.xy),0));
 let dir=ray(st);
 let delta=orb()-u.eye.xyz;
 let along=dot(dir,delta);
 let rad=length(delta-along*dir);
 let hot=pulse()*smoothstep(.0,.3,z-along)*step(0.,along);
 let offset=vec2f(sin(72.*st.y+t*26.),sin(54.*st.x-t*25.))*.008*hot*exp(-rad);
 var c=composite(st+offset);
 var bloom=vec3f(0.);
 for(var i=0;i<14;i++){
    let a=f32(i)*2.4;
    let off=vec2f(cos(a)/u.right.w,sin(a))*(.002+f32(i*i)*.000225);
    let bright=composite(st+off);
    bloom+=max(vec3f(0.),bright-.86);
 }
 let shell=u.player.xyz+up*1.1-u.eye.xyz;
 let depth_shell=dot(shell,dir);
 let local=dir*depth_shell-shell;
 let radius=1.28+.19*smoothstep(0.,.73,u.aim.w);
 let h=radius*radius-dot(local,local);
 if h>0.&&u.aim.w<1.22&&u.aim.w>=0.&&depth_shell>0. {
    let a=sqrt(h);
    let normal=(local-dir*a)/radius;
    let rim=pow(1.-a/radius,2.);
    let mask=smoothstep(0.,.09,u.aim.w)*(1.-smoothstep(.41,1.22,u.aim.w))*smoothstep(0.,.017,h);
    let lines=ward(gw_ctx(normal*4.+up*t,normal,st,0.)).base.r;
    let active_mask=mask*smoothstep(.0,.06,z-(depth_shell-a)*dot(dir,u.forward.xyz));
    c=mix(c,composite(st+.009*normal.xy),active_mask*rim);
    c+=magic()*active_mask*(.012+rim*1.25+.045*lines);
 }
 c+=.044*bloom;
 c+=magic()*hot*(exp(-rad*rad*10.)+.24*exp(-rad*1.5));
 var haze=0.;
 for(var i=0;i<6;i++){
    let s=(f32(i)+.45)*.16667;
    let p=u.eye.xyz+dir*min(z,32.)*s;
    let fogdensity=mist(gw_ctx(p+vec3f(.76*t,0.,.4*t),up,st,0.)).base.x;
    haze+=saturate(fogdensity)*exp(-max(.0,p.y)*.39)*(.3+shade(p)*.7);
 }
 c=mix(c,vec3f(.69,.75,.91),saturate(haze*.084*min(z/22.,1.))*(1.-dawn()));
 c=passage(c,st,dir,z);
 let cold=grade(gw_ctx(c,up,st,dawn())).base;
 let p=st-.5;
 let vig=1.-.47*dot(p,p);
 let rgb=filmic(cold*vig*.8);
 return vec4f(rgb,1.);
}

// The second camera sees a separate world, expressed in the exit frame.
@vertex fn garden_vs(a:Raw)->Geo{
 var p=a.p;
 if a.kind==27.{
    let seed=a.c.z*31.;
    p.y-=13.*fract((u.eye.w*.79+seed)/13.)-6.5;
    p+=u.portal_map[0].xyz*.76*sin(u.eye.w*1.73+seed);
 }
 return Geo(u.garden_vp*vec4f(p,1.),p,a.n,a.c,a.kind);
}
@vertex fn traveler_vs(a:Raw)->Geo{
 let p=u.portal_map*vec4f(a.p,1.);
 return Geo(u.garden_vp*p,p.xyz,(u.portal_map*vec4f(a.n,0.)).xyz,a.c,a.kind);
}
@fragment fn garden_sky(v:Full)->@location(0) vec4f{
 let d=ray(v.uv);
 let h=d.y;
 let sun=normalize(vec3f(-.27,.225,1.));
 let dist=length(d-sun);
 let clouds=gw_fbm(d*vec3f(4.,19.,4.)+vec3f(u.eye.w*.024,1.43,0.),4u,2.24,.49);
 let top=mix(vec3f(1.4,.36,.29),vec3f(.092,.045,.32),smoothstep(.03,.62,h));
 var c=mix(vec3f(.28,.088,.19),top,smoothstep(-.61,-.015,h));
 c+=mix(vec3f(.43,.15,.082),vec3f(.54,.17,.35),saturate(h*2.))*smoothstep(-.32,.72,clouds);
 c+=vec3f(1.,.46,.093)*(1.94*exp(-dist*4.)+4.6*(1.-smoothstep(.127,.131,dist)));
 c+=vec3f(.74,.27,.16)*(1.-smoothstep(-.1,.12,h+clouds*.11));
 return vec4f(c,1.);
}
@fragment fn garden_fs(v:Geo)->@location(0) vec4f{
 if dot(u.portal_plane,vec4f(v.p,1.))<-.002{discard;}
 let eye=(u.portal_map*vec4f(u.eye.xyz,1.)).xyz;
 let rel=v.p-eye;
 let d=length(rel);
 let n=normalize(v.n);
 let l=(u.portal_map*vec4f(normalize(vec3f(-.31,.85,.63)),0.)).xyz;
 let k=v.kind;
 var rgb=v.c*(vec3f(.29,.21,.39)+vec3f(1.66,.88,.42)*max(0.,dot(n,l)));
 let q=vec3f(dot(rel,u.portal_map[0].xyz),rel.y,dot(rel,u.portal_map[2].xyz))+u.eye.xyz;
 let t=u.eye.w;
 if k==21.{
    let sunlit=.48+.5*smoothstep(-.46,.4,gw_noise(q*.57-t*.03));
    let trim=smoothstep(1.94,2.,abs(q.x))-smoothstep(2.1,2.14,abs(q.x));
    rgb*=sunlit*(.91+.08*gw_noise(q*vec3f(.52,1.,19.)));
    rgb+=trim*vec3f(1.,.51,.16);
    rgb*=.26+.74*smoothstep(.05,1.24,distance(q.xz,u.player.xz));
 }
 if k==4.||k==14.{rgb+=v.c*2.8;}
 if k==3.{rgb+=vec3f(.42,.16,.025);}
 if k==25.{
    let f=gw_noise(v.p*vec3f(7.,.37,7.)+up*t*2.6);
    rgb=vec3f(.35,.68,.96)*(.72+.56*f);
 }
 if k==26.{rgb*=1.6;}
 if k==27.{rgb=vec3f(1.6,.53,.46);}
 let air=1.-exp(-max(0.,d-5.)*.012-max(0.,-q.y)*.2);
 rgb=mix(rgb,vec3f(1.26,.41,.31),air);
 return vec4f(rgb,1.);
}
// Intersect the finite portal in source space. Test distance against the camera-side
// depth buffer before fetching the reprojected pixel. No feedback or recursive lookup.
fn passage(c:vec3f,st:vec2f,dir:vec3f,z:f32)->vec3f{
 if u.events.w<=0.{return c;}
 let offset=u.aperture.xyz-u.eye.xyz;
 let beyond=offset.z<=0.;
 let travel=offset.z/select(dir.z,.000001,abs(dir.z)<.000001);
 let radius=u.aperture.w*smoothstep(.46,2.03,u.events.w);
 let d=length(dir.xy*travel-offset.xy);
 let far_z=zeye(textureLoad(garden_depth,vec2i(st*vec2f(textureDimensions(garden_depth))),0));
 let front_z=select(z,far_z,beyond);
 let path=travel*dot(dir,u.forward.xyz);
 let visible=travel>0.&&path<front_z+.004;
 let entered=visible&&d<radius;
 if !beyond&&!visible{return c;}
 let rim=select(0.,exp(-abs(d-radius)*13.),visible)*smoothstep(.02,.32,radius);
 let uv=clamp(st+rim*.004*vec2f(cos(st.y*115.+u.eye.w*6.),sin(st.x*137.)),vec2f(0.),vec2f(1.));
 let destination=textureSampleLevel(garden_color,linear_sampler,uv,0.).rgb;
 var result=select(c,destination,entered!=beyond);
 result+=rim*mix(cyan,vec3f(2.,.68,.14),.55+.44*sin(u.eye.w*2.+6.*d));
 return result;
}
