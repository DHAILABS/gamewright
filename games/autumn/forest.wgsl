// High-latitude morning. Geometry, water and atmospheric passes share a sun direction.
const daylight=vec3f(.432,.452,.781);
fn seed2(p:vec2f)->f32{
    var k=fract(p.xyx*vec3f(.1031,.11369,.13787));
    k+=dot(k,k.yzx+19.19);return fract((k.x+k.y)*k.z);
}
fn grain(p:vec2f)->f32{
    let i=floor(p);let f=fract(p);let w=f*f*(3.-2.*f);
    return mix(mix(seed2(i),seed2(i+vec2f(1.,0.)),w.x),mix(seed2(i+vec2f(0.,1.)),seed2(i+1.),w.x),w.y);
}
fn cloud(p:vec2f)->f32{
    return .54*grain(p)+.27*grain(p*2.14+17.2)+.14*grain(p*4.83)+.05*grain(p*11.);
}
fn ray(uv:vec2f)->vec3f{
    let x=frame.right.xyz;let y=frame.up.xyz;
    let q=(uv-.5)*vec2f(2.,-2.)*frame.lens.zw;
    return cross(x,y)+q.x*x+q.y*y;
}
fn deform(v:Point,t:f32,actor:vec3f)->vec3f{
    var p=v.p;
    let k=v.instance.x;
    if k==10.{
        let tm=min(t,10.5)+.56*saturate((t-10.5)/6.5)+max(0.,t-17.);
        p.y+=fract((v.instance.z-.64*tm)/9.)*9.-v.instance.z;
        p.x+=.54*sin(tm*1.4+p.z)+.047*tm;p.z+=.37*cos(tm*1.7+p.x);
    }
    if k==3.||k==7.{
        let tm=min(t,10.5)+.56*saturate((t-10.5)/6.5)+max(0.,t-17.);
        let amount=select(.013,.022+v.instance.z*.028,k==3.);
        p.x+=amount*sin(tm*1.08+p.y*1.2+p.z+p.x)*saturate(p.y*1.4);
    }
    return p;
}
fn nature(v:Vertex)->vec4f{
    let tile=v.instance.y;
    let uv=(vec2f(tile%6.,floor(tile/6.))+.002+.996*fract(v.uv))/6.;
    return read_at(gw_tex_0,uv);
}
fn covered(v:Vertex)->bool{
    if v.instance.x==3.{return nature(v).a>.38;}
    return true;
}
fn sky_color(dir:vec3f)->vec3f{
    let glow=pow(saturate(dot(dir,daylight)),21.);
    return mix(vec3f(.54,.62,.66),vec3f(.103,.218,.315),smoothstep(-.1,.78,dir.y))+vec3f(1.9,1.26,.59)*glow;
}
fn horizon(uv:vec2f)->vec3f{return sky_color(normalize(ray(uv)));}
fn air(p:vec3f,raw:vec3f)->vec3f{
    let delta=p-frame.now.eye.xyz;
    let d=length(delta);
    let sun=pow(saturate(dot(normalize(delta),daylight)),7.);
    let haze=vec3f(.29,.37,.391)+vec3f(.52,.32,.114)*sun;
    let vapor=exp(-max(0.,p.y-.25)*.95)*(.24+.76*cloud(p.xz*.24+frame.events.z*.027));
    let a=(.047+vapor*.098)*max(d-2.4,0.)*(1.-.56*frame.events.x);
    return mix(raw,haze,1.-exp(-a*a*.57));
}
fn reflected(v:Vertex)->vec3f{
    var color=v.tint;
    if v.instance.y>=0.{color*=nature(v).rgb;}
    return air(v.p,color*(.24+.84*abs(dot(v.n,daylight))));
}
fn illuminate(v:Vertex)->vec4f{
    let p=v.p;
    let k=i32(v.instance.x);
    let view=normalize(frame.now.eye.xyz-p);
    let sun=normalize(daylight);
    var n=normalize(v.n);
    if dot(n,view)<0.{n=-n;}
    var color=v.tint;
    var gloss=.018;
    let leaf=k==3||k==7||k==10;
    let fres=pow(1.-saturate(dot(n,view)),3.);

    if v.instance.y>=0.{color*=nature(v).rgb;}
    let local=p.xy+p.zz*vec2f(.73,.27);
    let speck=grain(local*181.);
    if k==1{
        let turf=cloud(p.xz*1.74);
        let rock=cloud(p.xz*27.1);
        color=mix(vec3f(.062,.037,.019),vec3f(.144,.156,.034),smoothstep(.3,.76,turf));
        color*=.18+rock*1.2;
        color*=.64+.56*speck;
        color*=.42+.58*smoothstep(.0,.15,p.y);
        // Occlusion under the bull and the observer.
        let shade=length((p.xz-vec2f(.0,6.))*vec2f(.68,1.73));
        color*=.24+.76*smoothstep(.09,1.21,shade);
        color*=.35+.65*smoothstep(.02,.59,distance(p.xz,vec2f(-.82,-5.08)));
        n=normalize(n+vec3f(speck-.5,0.,rock-.5)*.53);
    }
    if k==2{
        color*=.62+.91*cloud(local*vec2f(31.,6.));
        color*=.57+.67*speck;
        n=normalize(n+.27*(vec3f(speck,.5,grain(local*48.))-.5));
    }
    if k==4{
        let hair=grain(vec2f((p.x+p.z*.78-p.y*.28)*261.,p.y*42.));
        color*=.45+.65*hair+.45*speck;
        color*=.81+.34*grain(local*18.);
        gloss=.007;
    }
    if k==5{color*=.51+.56*grain(local*vec2f(207.,104.))+.59*cloud(local*44.);}
    if k==8{gloss=.24;}
    if k==9{return vec4f(1.81,1.64,1.38,0.);}
    if k>=11{
        let moss=cloud(local*14.);
        if k==11{color*=.51+smoothstep(.33,.56,moss)*.77;}
        if k==12{color*=.68+.35*smoothstep(.42,.47,moss);}
        if k==14{color*=.71+.29*sin(atan2(p.z+5.,p.x+.82)*86.);}
        color*=.72+.46*speck;
    }
    let visibility=shadow(p,n);
    let nl=saturate(dot(n,sun));
    let light=vec3f(2.6,1.67,.83)*visibility;
    let ao=.58+.42*smoothstep(.02,1.18,p.y);
    let hemisphere=mix(vec3f(.19,.164,.146),vec3f(.53,.685,.83),.5+.5*n.y);
    var c=color*(hemisphere*ao+light*(nl+.042));
    if leaf{
        let trans=pow(saturate(dot(-view,sun)),2.);
        c+=color*light*(.28+.46*trans+.25*abs(dot(n,sun)));
    }
    if k==4||k==11||k==14{
        let rim=pow(1.-saturate(dot(n,view)),2.)*(.3+nl);
        c+=vec3f(.23,.151,.089)*rim*(.2+.8*visibility)*(.1+speck*1.38);
    }
    if k==4||k==5{
        let fill=normalize(vec3f(-.47,.91,-.45));
        c+=color*vec3f(.54,.53,.52)*saturate(dot(n,fill));
        c+=vec3f(.48,.29,.14)*fres*saturate(n.y+.19)*(.43+speck);
    }
    if k==3{c=mix(c,vec3f(dot(c,vec3f(.36,.55,.09))),.33)*.68;}
    c+=light*pow(saturate(dot(n,normalize(sun+view))),49.)*gloss;
    if k==8{c+=sky_color(reflect(-view,n))*(.031+.33*fres)*smoothstep(-.1,.54,n.y);}
    if k==6{
        let t=frame.events.w;
        let radial=p.xz-vec2f(.354,2.203);
        let r=length(radial);
        let ring=sin(r*59.-t*45.)*exp(-pow(abs(r-t*.75)*5.,2.))*exp(-1.25*t)*smoothstep(0.,.14,t);
        let wave=normalize(radial+vec2f(.0001))*ring*.047;
        let fine=vec2f(grain(p.xz*vec2f(7.,36.)+frame.events.z*.58),grain(p.zx*vec2f(21.,5.)+frame.events.z*.37))-.5;
        let uv=project(frame.now.vp*vec4f(p,1.))+wave+fine*.009;
        let mirror=read_at(reflection_map,clamp(uv,vec2f(.001),vec2f(.999))).rgb;
        c=mix(vec3f(.022,.033,.024),mirror,.36+.59*fres)+.16*max(0.,ring);
    }
    return vec4f(air(p,c),select(.0,.71,k==6||leaf));
}
fn emit(i:u32,corner:vec2f)->Sprite{
    let t=frame.events.z;
    let a=cell_seed(f32(i)+.87);let b=cell_seed(f32(i)+.33);let c=cell_seed(f32(i)+.184);
    var p=vec3f((a-.5)*20.+sin(c*6.+t*.35),fract(b-.075*t)*5.,(c-.5)*23.+2.);
    var size=.0021+.005*b;
    var alpha=.38;
    var color=vec3f(1.4,1.14,.68);
    if i<340u{
        let h=fract(c+t*.063);
        p=vec3f((a-.5)*24.+t*.23,.36+.77*b,15.*h-.5);
        size=1.11+2.7*b;
        color=vec3f(.57,.65,.69);
        alpha=.023*sin(h*3.14);
    }else if i<480u{
        let phase=fract(t*.53+b*.64);
        let side=select(-1.,1.,i%2u==0u);
        let start=frame.now.joints[2]*vec4f(1.807,1.505,6.+.123*side,1.);
        let curl=phase*phase;
        let breath=vec3f(.39*phase,.40*curl-.22*phase,side*.21*phase);
        p=start.xyz+(frame.now.joints[2]*vec4f(breath,0.)).xyz+vec3f(.37*curl,0.,-.16*curl)
            +vec3f(a-.5,b-.5,c-.5)*(.019+phase*.41);
        size=.023+.23*phase;
        color=vec3f(.91,.84,.73);
        alpha=.012*(1.-phase)*smoothstep(.0,.18,phase)*smoothstep(.09,.94,sin(t*2.98-2.7*phase));
    }
    if i>=480u && i<542u{
        let dt=frame.events.w-.008*a;
        let speed=1.06+.73*c;
        let angle=6.28318*b;
        let rise=dt*(speed-4.905*dt);
        let dir=vec2f(cos(angle),sin(angle))*(.016+dt*(.22+a*.37));
        p=vec3f(.354+dir.x,rise,2.203+dir.y);
        alpha=select(0.,.72,rise>0.);
        size=.001+.0036*c;
        color=vec3f(.89,.94,1.03);
    }
    let q=p+(frame.right.xyz*corner.x+frame.up.xyz*corner.y*select(1.,.22,i<340u))*size;
    return Sprite(frame.now.vp*vec4f(q,1.),corner,vec4f(color,alpha),vec4f(a,b,c,max(.015,size)));
}
fn opacity(s:Sprite)->f32{return pow(saturate(1.-dot(s.uv,s.uv)),2.);}
// Sample a short shaft of mist through the same moving canopy as the ground.
fn mist(uv:vec2f)->vec3f{
    let segment=ray(uv);
    let march=min(24.,read_at(resolved_map,uv).w);
    let start=frame.sun*vec4f(frame.now.eye.xyz,1.);
    let delta=frame.sun*vec4f(segment*march/12.,0.);
    var point=start+delta*seed2(uv*1422.);
    var exposure=0.;
    for(var i=0;i<12;i++){
        let tc=project(point);
        let illuminated=textureSampleCompareLevel(shadow_map,shadow_sampler,tc,point.z-.0004);
        exposure+=illuminated;
        point+=delta;
    }
    return vec3f(1.,.729,.38)*exposure*march*.00056*(.13+1.55*pow(saturate(dot(normalize(segment),daylight)),4.));
}
fn grade(uv:vec2f,c:vec3f,halo:vec3f)->vec3f{
    var source=c+halo*.161+mist(uv);
    let coord=(uv-.5)*vec2f(1.7778,1.);
    let radius=length(coord);
    if frame.events.y>.5{
        // Analytic water bead, projected into the macro camera. View-dependent
        // sky and scene refraction turn with the camera as it circles.
        let distance_to_drop=distance(frame.actor.xyz,frame.now.eye.xyz);
        let r=.0088/(2.*distance_to_drop*frame.lens.w);
        let q=coord*vec2f(1.,.94+.033*sin(frame.now.eye.w*4.))/r;
        let d=length(q);
        if d<1.03{
            let normal=normalize(vec3f(q.x,-q.y,sqrt(saturate(1.-d*d))));
            let mirrored=reflect(vec3f(0.,0.,-1.),normal);
            let dir=frame.right.xyz*mirrored.x+frame.up.xyz*mirrored.y-cross(frame.right.xyz,frame.up.xyz)*mirrored.z;
            let sample=clamp(.5-q*vec2f(.38,.51)*(.62+.49*d),vec2f(.01),vec2f(.99));
            let inside=read_at(resolved_map,sample).rgb;
            let arc=.64*pow(saturate(dot(normal,normalize(vec3f(-.39,-.75,.46)))),22.);
            let gleam=pow(saturate(dot(normalize(dir),daylight)),49.);
            let glass=vec3f(.96,.87,.66)*arc+inside*(1.1-.45*d)+sky_color(dir)*(.06+pow(d,5.)*.89)+vec3f(3.,2.7,1.5)*gleam;
            source=mix(source,glass,1.-smoothstep(.981,1.01,d));
        }
    }
    let film=tonemap(max(vec3f(.0),source*vec3f(1.03,1.,.97)-.003)*1.04);
    var result=mix(vec3f(dot(film,vec3f(.26,.67,.07))),film,1.08)*(1.-.44*radius*radius);
    result+=.009*(seed2(uv*3023.+fract(frame.now.eye.w))-.5);
    if frame.events.x>.5{
        result*=1.-.55*smoothstep(.395,.501,radius);
        let glint=.09*exp(-abs(radius-.50)*341.);
        result=mix(result,vec3f(.002,.002,.003),smoothstep(.488,.50,radius))+glint*vec3f(.5,.77,.86);
    }
    return result;
}
